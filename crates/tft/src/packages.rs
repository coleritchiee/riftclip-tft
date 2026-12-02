//! Packages, pivots and feeders.
//!
//! - A **package** is 3 or 4 units that synergise on their own: within the
//!   group, every unit is in a trait the group activates, and together they
//!   reach at least two trait breakpoints (their "trait width"). Packages are
//!   found inside the comps' boards and unit lists, so each one is used by at
//!   least one real line.
//! - Comps that share a package are easy to **pivot** between.
//! - A **feeder** is an early board (5-6 cheap units) that is strong for tempo
//!   and plays into real lines: tftflow's own openers, and cheap packages
//!   extended with the cheap units that add the most trait breakpoints.
//!
//! All of it is generated, then the player's edits are applied on top: hide
//! or rename any generated entry, or add their own. Edits are kept by entry
//! id (its units, sorted), so they survive a refresh of the comps.

use crate::model::{Comp, Dataset, Trait};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Found from trait synergy in the comps.
    Auto,
    /// One of tftflow's openers.
    Opener,
    /// Added by the player.
    User,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Package {
    pub id: String,
    pub name: String,
    pub units: Vec<String>,
    /// Traits the package activates on its own: (trait API name, units in it).
    pub traits: Vec<(String, u32)>,
    /// Trait breakpoints reached within the package.
    pub width: u32,
    /// Comps (ids) whose units include the whole package.
    pub comps: Vec<u64>,
    pub source: Source,
    /// Renamed by the player.
    #[serde(default)]
    pub renamed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Feeder {
    pub id: String,
    pub name: String,
    pub units: Vec<String>,
    pub traits: Vec<(String, u32)>,
    pub width: u32,
    /// Comps it plays into.
    pub leads_to: Vec<u64>,
    /// Packages it contains.
    pub packages: Vec<String>,
    pub source: Source,
    #[serde(default)]
    pub renamed: bool,
}

/// Comps that share packages with another comp.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pivot {
    pub comp: u64,
    pub packages: Vec<String>,
}

/// The player's changes to one list (packages or feeders).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EditList {
    /// Generated entries (by id) the player removed.
    #[serde(default)]
    pub hidden: Vec<String>,
    /// New names for generated entries, by id.
    #[serde(default)]
    pub renamed: BTreeMap<String, String>,
    /// Entries the player added.
    #[serde(default)]
    pub added: Vec<UserEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UserEntry {
    pub name: String,
    pub units: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Edits {
    #[serde(default)]
    pub packages: EditList,
    #[serde(default)]
    pub feeders: EditList,
    /// Unit categories the player changed, by unit API name.
    #[serde(default)]
    pub units: BTreeMap<String, crate::units::UnitEdit>,
    /// Trait tags the player changed, by trait API name.
    #[serde(default)]
    pub traits: BTreeMap<String, crate::traits::TraitEdit>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Analysis {
    pub packages: Vec<Package>,
    pub feeders: Vec<Feeder>,
    /// Package ids in each comp.
    pub comp_packages: BTreeMap<u64, Vec<String>>,
    /// Comps each comp can pivot to, most shared packages first.
    pub pivots: BTreeMap<u64, Vec<Pivot>>,
    /// Feeder ids leading into each comp.
    pub comp_feeders: BTreeMap<u64, Vec<String>>,
    /// Generated entries the player hid, so they can be brought back.
    pub hidden_packages: Vec<Package>,
    pub hidden_feeders: Vec<Feeder>,
}

/// An entry's id: its units, sorted, joined with "+".
pub fn entry_id(units: &[String]) -> String {
    let mut u: Vec<&str> = units.iter().map(String::as_str).collect();
    u.sort_unstable();
    u.dedup();
    u.join("+")
}

/// A package used by one comp only is kept only with at least this width.
const SOLO_MIN_WIDTH: u32 = 3;
/// At most this many single-comp packages per comp.
const SOLO_PER_COMP: usize = 2;

/// Most units a feeder grows to.
const FEEDER_SIZE: usize = 6;
/// Highest unit cost in a feeder.
const FEEDER_MAX_COST: u8 = 3;
/// Most generated feeders kept.
const MAX_FEEDERS: usize = 30;

/// Trait counts of a group of units and the breakpoints they reach. Traits
/// of a single unit (unique traits) do not count.
struct Synergy {
    traits: Vec<(String, u32)>,
    width: u32,
    /// Every unit is in an active trait.
    cohesive: bool,
}

fn synergy(data: &Dataset, units: &[String]) -> Synergy {
    let mut counts: BTreeMap<&str, u32> = BTreeMap::new();
    for u in units {
        if let Some(unit) = data.units.get(u) {
            for t in &unit.traits {
                if data.traits.get(t).is_some_and(|t| !t.is_unique()) {
                    *counts.entry(t.as_str()).or_default() += 1;
                }
            }
        }
    }
    let active: Vec<(&str, u32, &Trait)> = counts
        .iter()
        .filter_map(|(t, &n)| {
            let tr = data.traits.get(*t)?;
            (tr.reached(n) > 0).then_some((*t, n, tr))
        })
        .collect();
    let width = active.iter().map(|(_, n, tr)| tr.reached(*n) as u32).sum();
    let cohesive = units.iter().all(|u| data.units.get(u).is_some_and(|unit| unit.traits.iter().any(|t| active.iter().any(|(a, _, _)| a == t))));
    let mut traits: Vec<(String, u32)> = active.iter().map(|(t, n, _)| (t.to_string(), *n)).collect();
    traits.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    Synergy { traits, width, cohesive }
}

/// A name from the traits a group activates, e.g. "Trickshot + Rock".
fn trait_name(data: &Dataset, traits: &[(String, u32)]) -> String {
    let names: Vec<&str> = traits.iter().take(2).map(|(t, _)| data.traits.get(t).map_or(t.as_str(), |t| t.name.as_str())).collect();
    if names.is_empty() {
        "Package".into()
    } else {
        names.join(" + ")
    }
}

/// Every unit a comp uses: its final board and the units on the way.
fn comp_units(comp: &Comp) -> BTreeSet<String> {
    comp.board.iter().chain(comp.units.iter()).chain(comp.board_slots.iter().map(|s| &s.unit)).cloned().collect()
}

fn subsets(units: &[String], k: usize, out: &mut Vec<Vec<String>>) {
    fn go(units: &[String], k: usize, start: usize, cur: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
        if cur.len() == k {
            out.push(cur.clone());
            return;
        }
        for i in start..units.len() {
            cur.push(units[i].clone());
            go(units, k, i + 1, cur, out);
            cur.pop();
        }
    }
    go(units, k, 0, &mut Vec::new(), out);
}

fn is_package(s: &Synergy) -> bool {
    s.cohesive && s.width >= 2
}

/// Packages found in the comps, before the player's edits.
pub fn generate_packages(data: &Dataset) -> Vec<Package> {
    let pools: Vec<(u64, BTreeSet<String>)> = data.comps.iter().map(|c| (c.id, comp_units(c))).collect();
    // Candidates: groups of 3 and 4 from each comp's units.
    let mut seen: HashMap<String, Package> = HashMap::new();
    for (_, pool) in &pools {
        let units: Vec<String> = pool.iter().filter(|u| data.units.get(*u).is_some_and(|u| (1..=5).contains(&u.cost))).cloned().collect();
        for k in [3, 4] {
            let mut groups = Vec::new();
            subsets(&units, k, &mut groups);
            for g in groups {
                let id = entry_id(&g);
                if seen.contains_key(&id) {
                    continue;
                }
                let s = synergy(data, &g);
                if !is_package(&s) {
                    continue;
                }
                let comps = pools.iter().filter(|(_, p)| g.iter().all(|u| p.contains(u))).map(|(c, _)| *c).collect();
                seen.insert(id.clone(), Package { id, name: trait_name(data, &s.traits), units: g, traits: s.traits, width: s.width, comps, source: Source::Auto, renamed: false });
            }
        }
    }
    // Shared by two comps or more, or very wide on its own.
    let mut candidates: Vec<Package> = seen.into_values().filter(|p| p.comps.len() >= 2 || p.width >= SOLO_MIN_WIDTH).collect();
    // Widest first, then the most shared between comps, then the bigger.
    candidates.sort_by(|a, b| {
        b.width
            .cmp(&a.width)
            .then_with(|| b.comps.len().cmp(&a.comps.len()))
            .then_with(|| b.units.len().cmp(&a.units.len()))
            .then_with(|| a.id.cmp(&b.id))
    });
    // Keep a candidate unless a kept package already covers it: it shares
    // all but one unit with it and is used by no comp that one is not.
    let mut kept: Vec<Package> = Vec::new();
    let mut solo: HashMap<u64, usize> = HashMap::new();
    for c in candidates {
        let covered = kept.iter().any(|k| {
            let shared = c.units.iter().filter(|u| k.units.contains(u)).count();
            shared + 1 >= c.units.len() && c.comps.iter().all(|x| k.comps.contains(x))
        });
        if covered {
            continue;
        }
        if let [only] = c.comps[..] {
            let n = solo.entry(only).or_default();
            if *n >= SOLO_PER_COMP {
                continue;
            }
            *n += 1;
        }
        kept.push(c);
    }
    for p in &mut kept {
        sort_units(data, &mut p.units);
    }
    kept
}

/// Cheapest first, then by name.
fn sort_units(data: &Dataset, units: &mut [String]) {
    units.sort_by(|a, b| {
        let (ua, ub) = (data.units.get(a), data.units.get(b));
        ua.map(|u| u.cost).cmp(&ub.map(|u| u.cost)).then_with(|| data.unit_name(a).cmp(data.unit_name(b)))
    });
}

fn avg_cost(data: &Dataset, units: &[String]) -> f64 {
    let costs: Vec<f64> = units.iter().filter_map(|u| data.units.get(u)).map(|u| u.cost as f64).collect();
    if costs.is_empty() {
        0.0
    } else {
        costs.iter().sum::<f64>() / costs.len() as f64
    }
}

/// Comps a board plays into: they list it as an opener, or use at least
/// three of its units including a whole package of it.
fn leads_to(data: &Dataset, units: &[String], opener: Option<&str>, packages: &[Package]) -> Vec<u64> {
    data.comps
        .iter()
        .filter(|c| {
            if opener.is_some_and(|o| c.openers.iter().any(|x| x.name == o)) {
                return true;
            }
            let pool = comp_units(c);
            let overlap = units.iter().filter(|u| pool.contains(*u)).count();
            overlap >= 3 && packages.iter().any(|p| p.units.iter().all(|u| units.contains(u)) && p.units.iter().all(|u| pool.contains(u)))
        })
        .map(|c| c.id)
        .collect()
}

/// Feeders, before the player's edits: tftflow's openers, then cheap
/// packages grown with the cheap units that add the most breakpoints.
pub fn generate_feeders(data: &Dataset, packages: &[Package]) -> Vec<Feeder> {
    let mut out: Vec<Feeder> = Vec::new();
    let contained = |units: &[String]| -> Vec<String> { packages.iter().filter(|p| p.units.iter().all(|u| units.contains(u))).map(|p| p.id.clone()).collect() };

    // tftflow's openers, once each.
    for comp in &data.comps {
        for o in &comp.openers {
            let units: Vec<String> = if o.example.is_empty() { o.formula.iter().filter_map(|s| s.units.first().cloned()).collect() } else { o.example.clone() };
            if units.len() < 3 || out.iter().any(|f| f.name == o.name) {
                continue;
            }
            let s = synergy(data, &units);
            let mut units = units;
            sort_units(data, &mut units);
            out.push(Feeder {
                id: entry_id(&units),
                name: o.name.clone(),
                leads_to: leads_to(data, &units, Some(&o.name), packages),
                packages: contained(&units),
                traits: s.traits,
                width: s.width,
                units,
                source: Source::Opener,
                renamed: false,
            });
        }
    }

    // Cheap packages, grown greedily.
    let pool: Vec<String> = {
        let mut p: BTreeSet<String> = BTreeSet::new();
        for c in &data.comps {
            p.extend(comp_units(c));
        }
        p.into_iter().filter(|u| data.units.get(u).is_some_and(|u| (1..=FEEDER_MAX_COST).contains(&u.cost))).collect()
    };
    let mut grown: Vec<Feeder> = Vec::new();
    for pkg in packages.iter().filter(|p| p.units.iter().all(|u| data.units.get(u).is_some_and(|u| u.cost <= FEEDER_MAX_COST)) && avg_cost(data, &p.units) <= 2.5) {
        let mut units = pkg.units.clone();
        while units.len() < FEEDER_SIZE {
            let base = synergy(data, &units).width;
            // The unit adding the most breakpoints; ties go to the one the
            // package's comps use most, then the cheaper.
            let best = pool
                .iter()
                .filter(|u| !units.contains(u))
                .map(|u| {
                    let mut with = units.clone();
                    with.push(u.clone());
                    let gain = synergy(data, &with).width.saturating_sub(base);
                    let used = data.comps.iter().filter(|c| pkg.comps.contains(&c.id) && comp_units(c).contains(u)).count();
                    let cost = data.units.get(u).map_or(9, |u| u.cost);
                    (gain, used, std::cmp::Reverse(cost), u.clone())
                })
                .max();
            match best {
                Some((gain, used, _, u)) if gain > 0 || (units.len() < 5 && used > 0) => units.push(u),
                _ => break,
            }
        }
        if units.len() < 5 {
            continue;
        }
        sort_units(data, &mut units);
        let id = entry_id(&units);
        if grown.iter().any(|f| f.id == id) || out.iter().any(|f| units.iter().filter(|u| f.units.contains(u)).count() + 1 >= units.len()) {
            continue;
        }
        let lead = leads_to(data, &units, None, packages);
        if lead.is_empty() {
            continue;
        }
        let s = synergy(data, &units);
        grown.push(Feeder { id, name: trait_name(data, &s.traits), packages: contained(&units), traits: s.traits, width: s.width, leads_to: lead, units, source: Source::Auto, renamed: false });
    }
    grown.sort_by(|a, b| b.width.cmp(&a.width).then_with(|| b.leads_to.len().cmp(&a.leads_to.len())).then_with(|| a.id.cmp(&b.id)));
    // Near-duplicates (all but one unit shared) keep only the first.
    let mut kept: Vec<Feeder> = Vec::new();
    for f in grown {
        if !kept.iter().any(|k| f.units.iter().filter(|u| k.units.contains(u)).count() + 1 >= f.units.len()) {
            kept.push(f);
        }
        if kept.len() >= MAX_FEEDERS {
            break;
        }
    }
    out.extend(kept);
    out
}

/// Generate everything and apply the player's edits.
pub fn analyze(data: &Dataset, edits: &Edits) -> Analysis {
    let generated = generate_packages(data);
    let mut a = Analysis::default();
    for mut p in generated {
        if edits.packages.hidden.contains(&p.id) {
            a.hidden_packages.push(p);
            continue;
        }
        if let Some(name) = edits.packages.renamed.get(&p.id) {
            p.name = name.clone();
            p.renamed = true;
        }
        a.packages.push(p);
    }
    for e in &edits.packages.added {
        let mut units = e.units.clone();
        units.dedup();
        let id = entry_id(&units);
        if units.is_empty() || a.packages.iter().any(|p| p.id == id) {
            continue;
        }
        sort_units(data, &mut units);
        let s = synergy(data, &units);
        let comps = data.comps.iter().filter(|c| {
            let pool = comp_units(c);
            units.iter().all(|u| pool.contains(u))
        });
        a.packages.push(Package {
            id,
            name: if e.name.trim().is_empty() { trait_name(data, &s.traits) } else { e.name.clone() },
            comps: comps.map(|c| c.id).collect(),
            units,
            traits: s.traits,
            width: s.width,
            source: Source::User,
            renamed: false,
        });
    }

    for mut f in generate_feeders(data, &a.packages) {
        if edits.feeders.hidden.contains(&f.id) {
            a.hidden_feeders.push(f);
            continue;
        }
        if let Some(name) = edits.feeders.renamed.get(&f.id) {
            f.name = name.clone();
            f.renamed = true;
        }
        a.feeders.push(f);
    }
    for e in &edits.feeders.added {
        let mut units = e.units.clone();
        units.dedup();
        let id = entry_id(&units);
        if units.is_empty() || a.feeders.iter().any(|f| f.id == id) {
            continue;
        }
        sort_units(data, &mut units);
        let s = synergy(data, &units);
        let packages: Vec<String> = a.packages.iter().filter(|p| p.units.iter().all(|u| units.contains(u))).map(|p| p.id.clone()).collect();
        a.feeders.push(Feeder {
            id,
            name: if e.name.trim().is_empty() { trait_name(data, &s.traits) } else { e.name.clone() },
            leads_to: leads_to(data, &units, None, &a.packages),
            packages,
            units,
            traits: s.traits,
            width: s.width,
            source: Source::User,
            renamed: false,
        });
    }

    // Per comp: its packages, the comps sharing them, and its feeders.
    for c in &data.comps {
        let mine: Vec<String> = a.packages.iter().filter(|p| p.comps.contains(&c.id)).map(|p| p.id.clone()).collect();
        let mut pivots: Vec<Pivot> = data
            .comps
            .iter()
            .filter(|o| o.id != c.id)
            .map(|o| Pivot { comp: o.id, packages: a.packages.iter().filter(|p| p.comps.contains(&c.id) && p.comps.contains(&o.id)).map(|p| p.id.clone()).collect() })
            .filter(|p| !p.packages.is_empty())
            .collect();
        pivots.sort_by(|x, y| y.packages.len().cmp(&x.packages.len()).then_with(|| x.comp.cmp(&y.comp)));
        a.comp_packages.insert(c.id, mine);
        a.pivots.insert(c.id, pivots);
        a.comp_feeders.insert(c.id, a.feeders.iter().filter(|f| f.leads_to.contains(&c.id)).map(|f| f.id.clone()).collect());
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Comp, Opener, Tier, Trait, Unit};

    fn unit(api: &str, cost: u8, traits: &[&str]) -> (String, Unit) {
        (api.into(), Unit { api: api.into(), name: api.into(), cost, traits: traits.iter().map(|s| s.to_string()).collect(), ..Default::default() })
    }
    fn tr(api: &str, bps: &[u32]) -> (String, Trait) {
        (api.into(), Trait { api: api.into(), name: api.into(), icon: String::new(), breakpoints: bps.to_vec(), styles: vec![], ..Default::default() })
    }
    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    /// Two lines sharing a Bruiser + Gunner core, and an unrelated one.
    fn data() -> Dataset {
        let units = [
            unit("A", 1, &["Bruiser", "Gunner"]),
            unit("B", 1, &["Bruiser"]),
            unit("C", 2, &["Gunner", "Mage"]),
            unit("D", 2, &["Mage"]),
            unit("E", 3, &["Bruiser", "Mage"]),
            unit("F", 4, &["Gunner", "Unique"]),
            unit("G", 1, &["Ranger"]),
            unit("H", 2, &["Ranger"]),
            unit("X", 5, &["Loner"]),
        ]
        .into_iter()
        .collect();
        let traits = [tr("Bruiser", &[2, 4]), tr("Gunner", &[2, 4]), tr("Mage", &[2, 3]), tr("Ranger", &[2]), tr("Unique", &[1]), tr("Loner", &[1])].into_iter().collect();
        let comps = vec![
            Comp { id: 1, name: "Gunners".into(), tier: Tier::A, board: s(&["A", "B", "C", "F", "X"]), ..Default::default() },
            Comp { id: 2, name: "Mages".into(), tier: Tier::B, board: s(&["A", "B", "C", "D", "E"]), ..Default::default() },
            Comp {
                id: 3,
                name: "Rangers".into(),
                tier: Tier::B,
                board: s(&["G", "H", "X"]),
                openers: vec![Opener { name: "Ranger start".into(), formula: vec![], example: s(&["G", "H", "A", "B"]) }],
                ..Default::default()
            },
        ];
        Dataset { units, traits, comps, ..Default::default() }
    }

    #[test]
    fn synergy_counts_breakpoints_and_needs_every_unit() {
        let d = data();
        let syn = synergy(&d, &s(&["A", "B", "C"]));
        assert_eq!(syn.width, 2, "Bruiser 2 and Gunner 2");
        assert!(syn.cohesive);
        let syn = synergy(&d, &s(&["A", "B", "X"]));
        assert!(!syn.cohesive, "X is in no shared trait");
        // Unique traits do not count.
        assert_eq!(synergy(&d, &s(&["F", "X"])).width, 0);
    }

    #[test]
    fn packages_come_from_comps_and_show_pivots() {
        let d = data();
        let a = analyze(&d, &Edits::default());
        let abc = a.packages.iter().find(|p| p.id == "A+B+C").expect("the shared core is a package");
        assert_eq!(abc.comps, vec![1, 2]);
        assert_eq!(abc.width, 2);
        assert!(a.packages.iter().all(|p| p.units.len() >= 3 && p.units.len() <= 4 && p.width >= 2));
        assert!(a.packages.iter().all(|p| !p.comps.is_empty()));
        // Gunners and Mages share it: they pivot into each other.
        assert!(a.pivots[&1].iter().any(|p| p.comp == 2 && p.packages.contains(&"A+B+C".to_string())));
        assert!(a.comp_packages[&2].contains(&"A+B+C".to_string()));
        assert!(a.pivots[&3].is_empty());
    }

    #[test]
    fn feeders_from_openers_and_cheap_packages() {
        let d = data();
        let a = analyze(&d, &Edits::default());
        let opener = a.feeders.iter().find(|f| f.source == Source::Opener).unwrap();
        assert_eq!(opener.name, "Ranger start");
        assert!(opener.leads_to.contains(&3));
        let grown: Vec<&Feeder> = a.feeders.iter().filter(|f| f.source == Source::Auto).collect();
        assert!(!grown.is_empty());
        for f in grown {
            assert!(f.units.len() >= 5 && f.units.iter().all(|u| d.units[u].cost <= FEEDER_MAX_COST), "{f:?}");
            assert!(!f.leads_to.is_empty());
        }
    }

    #[test]
    fn edits_hide_rename_and_add() {
        let d = data();
        let mut e = Edits::default();
        e.packages.hidden.push("A+B+C".into());
        e.packages.added.push(UserEntry { name: "My rangers".into(), units: s(&["H", "G", "X"]) });
        let first = analyze(&d, &Edits::default()).packages.into_iter().find(|p| p.id != "A+B+C").unwrap();
        e.packages.renamed.insert(first.id.clone(), "Renamed".into());
        e.feeders.added.push(UserEntry { name: String::new(), units: s(&["A", "B", "C", "D", "G"]) });
        let a = analyze(&d, &e);
        assert!(a.packages.iter().all(|p| p.id != "A+B+C"));
        assert!(a.hidden_packages.iter().any(|p| p.id == "A+B+C"));
        let mine = a.packages.iter().find(|p| p.source == Source::User).unwrap();
        assert_eq!((mine.name.as_str(), mine.units.clone(), mine.comps.clone()), ("My rangers", s(&["G", "H", "X"]), vec![3]));
        let renamed = a.packages.iter().find(|p| p.id == first.id).unwrap();
        assert!(renamed.renamed && renamed.name == "Renamed");
        let f = a.feeders.iter().find(|f| f.source == Source::User).unwrap();
        assert!(!f.name.is_empty(), "named from its traits");
        assert_eq!(entry_id(&s(&["C", "A", "B"])), "A+B+C");
    }
}

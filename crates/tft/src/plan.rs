//! Stage 1: which units to hold on the bench, and how that changes with the
//! components that drop.
//!
//! The lines the player's components point toward are ranked (as the Lines
//! page does); each of the best of them votes for the cheap units it opens
//! with or uses early, most of all a unit that would hold an item the
//! components make for that line. Units that are strong for their cost
//! (the tier lists) get a little more. Then each component that could still
//! drop is tried, to show what it would change.

use crate::model::{Comp, Dataset};
use crate::rank::{rank, Inventory};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A unit worth holding, and why.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HoldUnit {
    pub unit: String,
    pub score: f64,
    /// Short reasons, strongest first, e.g. "opens Zeri Fast 9".
    pub reasons: Vec<String>,
    /// Lines (comp ids) it is held for.
    pub lines: Vec<u64>,
}

/// What one more component would change.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct IfComponent {
    pub component: String,
    /// Units that would come into the top list, or move up in it: (unit,
    /// places up; 0 when new to it).
    pub up: Vec<(String, i32)>,
    /// Units that would drop out of it.
    pub out: Vec<String>,
    /// The line it would put first.
    pub top_line: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HoldPlan {
    pub units: Vec<HoldUnit>,
    /// The lines the plan follows (comp ids, best first).
    pub lines: Vec<u64>,
    pub if_component: Vec<IfComponent>,
}

/// How many lines vote, and how many units are listed.
const LINES: usize = 10;
pub const TOP: usize = 6;

/// Units a stage-1 shop offers: 1- and 2-costs.
const MAX_COST: u8 = 2;

fn tier_bonus(data: &Dataset, unit: &str) -> f64 {
    match data.units.get(unit).and_then(|u| u.power.as_ref()).map(|p| p.tier.as_str()) {
        Some("S") => 0.35,
        Some("A") => 0.25,
        Some("B") => 0.12,
        _ => 0.0,
    }
}

/// Items the inventory's components make (any two of them), and the items
/// a lone component can go into.
fn reachable_items(data: &Dataset, inv: &Inventory) -> (Vec<String>, Vec<String>) {
    let comps = &inv.components;
    let mut made = inv.items.clone();
    let mut toward = Vec::new();
    for it in data.items.values().filter(|i| i.recipe.len() == 2) {
        let (a, b) = (&it.recipe[0], &it.recipe[1]);
        let has = |c: &String, n: usize| comps.iter().filter(|x| *x == c).count() >= n;
        if (a == b && has(a, 2)) || (a != b && has(a, 1) && has(b, 1)) {
            made.push(it.api.clone());
        } else if has(a, 1) || has(b, 1) {
            toward.push(it.api.clone());
        }
    }
    (made, toward)
}

/// The units of a comp that use an item: carries whose builds have it, and
/// board units holding it.
fn holders<'a>(comp: &'a Comp, item: &str) -> Vec<&'a str> {
    let mut out: Vec<&str> = comp.carries.iter().filter(|c| c.builds.iter().any(|b| b.slots.iter().any(|s| s.iter().any(|i| i == item)))).map(|c| c.unit.as_str()).collect();
    out.extend(comp.board_slots.iter().filter(|s| s.items.iter().any(|i| i == item)).map(|s| s.unit.as_str()));
    out.sort();
    out.dedup();
    out
}

/// A unit that holds an item early for a comp: a cheap unit sharing a trait
/// with the comp's holder of that item (the usual early holder), or the
/// holder itself when it is cheap.
fn early_holders(data: &Dataset, comp: &Comp, item: &str) -> Vec<String> {
    let mut out = Vec::new();
    for h in holders(comp, item) {
        let Some(hu) = data.units.get(h) else { continue };
        if hu.cost <= MAX_COST {
            out.push(h.to_string());
            continue;
        }
        // Cheap units of the comp's opener sharing a trait with the holder.
        for o in &comp.openers {
            for u in o.example.iter().chain(o.formula.iter().flat_map(|f| f.units.iter())) {
                if let Some(uu) = data.units.get(u) {
                    if uu.cost <= MAX_COST && uu.traits.iter().any(|t| hu.traits.contains(t)) && !out.contains(u) {
                        out.push(u.clone());
                    }
                }
            }
        }
    }
    out
}

fn item_name(data: &Dataset, api: &str) -> String {
    data.items.get(api).map_or(api.to_string(), |i| i.name.clone())
}

/// The units to hold in stage 1 for this inventory, without the "if a
/// component drops" part.
pub fn hold_units(data: &Dataset, inv: &Inventory) -> (Vec<HoldUnit>, Vec<u64>) {
    // Lines weighted by tier and by how well the components fit them (in
    // stage 1 the items are most of what is known).
    let ranked = rank(data, inv);
    let best_fit = ranked.iter().map(|l| l.item_points).fold(0.0, f64::max);
    let tier = |t: crate::model::Tier| {
        use crate::model::Tier::*;
        match t {
            Op | SPlus => 1.0,
            S => 0.9,
            A => 0.75,
            B => 0.55,
            C => 0.4,
            D => 0.25,
        }
    };
    let mut weighted: Vec<(f64, u64)> = ranked
        .iter()
        .filter(|l| l.playable)
        .map(|l| {
            let fit = if best_fit > 0.0 { l.item_points / best_fit } else { 0.0 };
            (tier(l.tier) * (0.35 + fit), l.comp_id)
        })
        .collect();
    weighted.sort_by(|a, b| b.0.total_cmp(&a.0));
    weighted.truncate(LINES);
    let lines: Vec<u64> = weighted.iter().map(|w| w.1).collect();
    let top_w = weighted.first().map_or(1.0, |w| w.0.max(1e-9));
    let (made, toward) = reachable_items(data, inv);
    let mut acc: BTreeMap<String, (f64, Vec<(f64, String)>, Vec<u64>)> = BTreeMap::new();
    let mut vote = |unit: &str, points: f64, why: String, line: u64| {
        let e = acc.entry(unit.to_string()).or_default();
        e.0 += points;
        e.1.push((points, why));
        if !e.2.contains(&line) {
            e.2.push(line);
        }
    };
    for (lw, id) in &weighted {
        let Some(comp) = data.comps.iter().find(|c| c.id == *id) else { continue };
        // Better lines count for more.
        let w = lw / top_w;
        let cheap = |u: &String| data.units.get(u).is_some_and(|x| x.cost <= MAX_COST);
        let mut seen: Vec<&String> = Vec::new();
        for o in &comp.openers {
            for u in o.example.iter().chain(o.formula.iter().filter_map(|f| f.units.first())) {
                if cheap(u) && !seen.contains(&u) {
                    seen.push(u);
                    vote(u, 1.0 * w, format!("opens {}", comp.name), *id);
                }
            }
        }
        for u in comp.units.iter().chain(comp.board.iter()) {
            if cheap(u) && !seen.contains(&u) {
                seen.push(u);
                vote(u, 0.5 * w, format!("used in {}", comp.name), *id);
            }
        }
        // Item holders: items made now count fully, items a component is
        // halfway to count for less.
        for (items, share, verb) in [(&made, 1.2, "holds"), (&toward, 0.45, "can hold")] {
            for item in items.iter() {
                let (value, _) = (if comp.core_items.contains(item) { 1.0 } else if comp.good_items.contains(item) || comp.items.contains(item) { 0.6 } else { 0.0 }, ());
                if value == 0.0 {
                    continue;
                }
                for h in early_holders(data, comp, item) {
                    vote(&h, share * value * w, format!("{verb} {} for {}", item_name(data, item), comp.name), *id);
                }
            }
        }
    }
    let mut units: Vec<HoldUnit> = acc
        .into_iter()
        .map(|(unit, (score, mut why, lines))| {
            let bonus = tier_bonus(data, &unit);
            why.sort_by(|a, b| b.0.total_cmp(&a.0));
            let mut reasons: Vec<String> = Vec::new();
            for (_, r) in why {
                if !reasons.contains(&r) && reasons.len() < 3 {
                    reasons.push(r);
                }
            }
            if bonus > 0.0 {
                let t = data.units.get(&unit).and_then(|u| u.power.as_ref()).map(|p| p.tier.clone()).unwrap_or_default();
                reasons.push(format!("{t} tier for its cost"));
            }
            HoldUnit { unit, score: score + bonus, reasons, lines }
        })
        .collect();
    units.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.unit.cmp(&b.unit)));
    (units, lines)
}

/// The base components, as listed in the data.
pub fn base_components(data: &Dataset) -> Vec<String> {
    let mut used: BTreeMap<&str, usize> = BTreeMap::new();
    for it in data.items.values() {
        for c in &it.recipe {
            *used.entry(c.as_str()).or_default() += 1;
        }
    }
    let mut v: Vec<String> = used.into_iter().filter(|(c, n)| data.items.get(*c).is_some_and(|i| i.recipe.is_empty() && (i.is_component() || *n >= 2))).map(|(c, _)| c.to_string()).collect();
    v.sort();
    v
}

/// The stage-1 plan: units to hold, and what each component that could drop
/// next would change.
pub fn hold_plan(data: &Dataset, inv: &Inventory) -> HoldPlan {
    let (units, lines) = hold_units(data, inv);
    let top: Vec<&str> = units.iter().take(TOP).map(|u| u.unit.as_str()).collect();
    let if_component = base_components(data)
        .into_iter()
        .map(|c| {
            let mut inv2 = inv.clone();
            inv2.components.push(c.clone());
            let (after, lines2) = hold_units(data, &inv2);
            let top2: Vec<&str> = after.iter().take(TOP).map(|u| u.unit.as_str()).collect();
            let mut up: Vec<(String, i32)> = top2
                .iter()
                .enumerate()
                .filter_map(|(i, u)| match top.iter().position(|x| x == u) {
                    None => Some((u.to_string(), 0)),
                    Some(j) if j > i => Some((u.to_string(), (j - i) as i32)),
                    _ => None,
                })
                .collect();
            up.sort_by_key(|(_, n)| if *n == 0 { 0 } else { -n });
            let out = top.iter().filter(|u| !top2.contains(u)).map(|u| u.to_string()).collect();
            IfComponent { component: c, up, out, top_line: lines2.first().copied() }
        })
        .collect();
    HoldPlan { units, lines, if_component }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;

    fn data() -> Dataset {
        let unit = |api: &str, cost: u8, traits: &[&str]| (api.to_string(), Unit { api: api.into(), name: api.into(), cost, traits: traits.iter().map(|s| s.to_string()).collect(), ..Default::default() });
        let item = |api: &str, recipe: &[&str]| (api.to_string(), Item { api: api.into(), name: api.into(), icon: String::new(), recipe: recipe.iter().map(|s| s.to_string()).collect() });
        let comp = |id: u64, name: &str, tier: Tier, opener: &[&str], carry: &str, core: &[&str]| Comp {
            id,
            name: name.into(),
            tier,
            max_tier: tier,
            board: vec![carry.to_string()],
            openers: vec![Opener { name: format!("{name} opener"), formula: vec![], example: opener.iter().map(|s| s.to_string()).collect() }],
            carries: vec![Carry { unit: carry.into(), primary: true, builds: vec![Build { label: "BIS".into(), slots: core.iter().map(|i| vec![i.to_string()]).collect() }] }],
            core_items: core.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        };
        Dataset {
            units: [unit("Ap1", 1, &["Mage"]), unit("Ap2", 2, &["Mage"]), unit("ApCarry", 4, &["Mage"]), unit("Ad1", 1, &["Gun"]), unit("Ad2", 2, &["Gun"]), unit("AdCarry", 4, &["Gun"]), unit("Tank1", 1, &["Guard"])].into_iter().collect(),
            items: [item("Rod", &[]), item("Bow", &[]), item("Sword", &[]), item("Tear", &[]), item("Jeweled", &["Rod", "Sword"]), item("Blue", &["Tear", "Tear"]), item("Rageblade", &["Bow", "Rod"]), item("IE", &["Sword", "Sword"]), item("Shiv", &["Bow", "Tear"]), item("Rfc", &["Bow", "Bow"])].into_iter().collect(),
            comps: vec![comp(1, "Mages", Tier::A, &["Ap1", "Ap2", "Tank1"], "ApCarry", &["Blue", "Jeweled"]), comp(2, "Guns", Tier::A, &["Ad1", "Ad2", "Tank1"], "AdCarry", &["IE", "Rfc"])],
            ..Default::default()
        }
    }

    #[test]
    fn components_point_to_the_units_to_hold() {
        let d = data();
        assert_eq!(base_components(&d), vec!["Bow", "Rod", "Sword", "Tear"]);
        // Two tears: Blue Buff for the mages, so their early holders lead.
        let inv = Inventory { components: vec!["Tear".into(), "Tear".into()], ..Default::default() };
        let plan = hold_plan(&d, &inv);
        let top: Vec<&str> = plan.units.iter().take(3).map(|u| u.unit.as_str()).collect();
        assert!(top[..2].contains(&"Ap1") && top[..2].contains(&"Ap2"), "{top:?}");
        assert!(plan.units.iter().all(|u| d.units[&u.unit].cost <= 2));
        let ap1 = plan.units.iter().find(|u| u.unit == "Ap1").unwrap();
        assert!(ap1.reasons.iter().any(|r| r.contains("holds Blue")), "{:?}", ap1.reasons);
        // Tank1 opens both lines.
        assert!(plan.units.iter().find(|u| u.unit == "Tank1").unwrap().lines.len() == 2);

        // Two swords: the gun line's units come up.
        let inv = Inventory { components: vec!["Sword".into(), "Sword".into()], ..Default::default() };
        let plan2 = hold_plan(&d, &inv);
        let pos = |p: &HoldPlan, u: &str| p.units.iter().position(|x| x.unit == u).unwrap();
        assert!(pos(&plan2, "Ad1") < pos(&plan2, "Ap1"));
        // From the tears, a sword would not move the guns past the mages,
        // but from nothing, swords decide it.
        let empty = hold_plan(&d, &Inventory::default());
        let sword = empty.if_component.iter().find(|c| c.component == "Sword").unwrap();
        assert_eq!(sword.top_line, Some(2));
    }
}

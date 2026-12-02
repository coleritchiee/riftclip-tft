//! Ranking lines against what the player says they have.
//!
//! Each comp gets points from three places, all shown as reasons:
//! - its tier, raised by the strong conditions (augments, items) the player
//!   has, the way tftflow's own filter does, up to its maximum tier;
//! - items: completed items it wants (core 3, good or a carry's build 2, used
//!   by the comp 1), and the components, paired up into the items worth the
//!   most to it (a component left over counts 0.4 of the best item it can
//!   still go into);
//! - units the player holds: 1 for each on its final board, 1 more for a
//!   carry (1.5 for the main carry), 0.4 for one it only uses on the way.
//!
//! A comp whose required augment the player does not have goes to the bottom.

use crate::model::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// What the player has, by API name. Components and items may repeat.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Inventory {
    #[serde(default)]
    pub components: Vec<String>,
    #[serde(default)]
    pub items: Vec<String>,
    #[serde(default)]
    pub units: Vec<String>,
    #[serde(default)]
    pub augments: Vec<String>,
}

impl Inventory {
    pub fn is_empty(&self) -> bool {
        self.components.is_empty()
            && self.items.is_empty()
            && self.units.is_empty()
            && self.augments.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Reason {
    /// A completed item held, or one made from two components held.
    Item {
        item: String,
        label: String,
        points: f64,
        from: Option<(String, String)>,
    },
    /// A component left over, and the best item it can still go into.
    Component {
        component: String,
        toward: Option<String>,
        points: f64,
    },
    Unit {
        unit: String,
        role: String,
        points: f64,
    },
    /// A strong condition met, raising the tier.
    Strong {
        api: String,
        kind: ConditionKind,
        modifier: i32,
    },
    /// Its required augment is missing.
    MissingRequired { api: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LineScore {
    pub comp_id: u64,
    pub name: String,
    pub score: f64,
    /// Tier with the strong conditions met.
    pub tier: Tier,
    pub base_tier: Tier,
    pub tier_points: f64,
    pub item_points: f64,
    pub unit_points: f64,
    pub playable: bool,
    pub reasons: Vec<Reason>,
}

/// How much a completed item is worth to a comp, and why.
fn item_value(comp: &Comp, item: &str) -> (f64, &'static str) {
    if comp.core_items.iter().any(|i| i == item) {
        (3.0, "core")
    } else if comp.good_items.iter().any(|i| i == item) {
        (2.0, "good")
    } else if comp.carries.iter().any(|c| {
        c.builds
            .iter()
            .any(|b| b.slots.iter().any(|s| s.iter().any(|i| i == item)))
    }) {
        (2.0, "carry build")
    } else if comp.items.iter().any(|i| i == item) {
        (1.0, "used")
    } else {
        (0.0, "")
    }
}

/// Share of an item's value a component toward it counts for. Below half,
/// so two components that make an item count for less than the item.
const LEFTOVER: f64 = 0.4;

/// A leftover component: a share of the value of the best item it can still go
/// into for this comp, and that item.
fn component_value(data: &Dataset, comp: &Comp, component: &str) -> (f64, Option<String>) {
    let candidates: Vec<String> = match comp.components.iter().find(|r| r.component == component) {
        Some(row) => row.results.iter().map(|(i, _)| i.clone()).collect(),
        None => data
            .items
            .values()
            .filter(|i| i.recipe.iter().any(|c| c == component))
            .map(|i| i.api.clone())
            .collect(),
    };
    let (best, toward) = candidates
        .into_iter()
        .map(|i| (item_value(comp, &i).0, i))
        .filter(|(v, _)| *v > 0.0)
        .fold(
            (0.0, None),
            |best, (v, i)| if v > best.0 { (v, Some(i)) } else { best },
        );
    (best * LEFTOVER, toward)
}

/// Best way to use these components for a comp: pairs to craft and the ones
/// left over, with the total value.
#[derive(Debug, Clone, Default)]
struct Plan {
    value: f64,
    pairs: Vec<(String, String, String)>,
    leftover: Vec<String>,
}

fn best_plan(
    data: &Dataset,
    comp: &Comp,
    comps: &[String],
    memo: &mut HashMap<Vec<String>, Plan>,
) -> Plan {
    if comps.is_empty() {
        return Plan::default();
    }
    if let Some(p) = memo.get(comps) {
        return p.clone();
    }
    let first = &comps[0];
    let rest = &comps[1..];
    // Leave the first one unpaired.
    let mut best = best_plan(data, comp, rest, memo);
    best.value += component_value(data, comp, first).0;
    best.leftover.insert(0, first.clone());
    // Or pair it with each different partner.
    let mut tried: Vec<&String> = Vec::new();
    for (j, partner) in rest.iter().enumerate() {
        if tried.contains(&partner) {
            continue;
        }
        tried.push(partner);
        let Some(item) = data.combine(first, partner) else {
            continue;
        };
        let v = item_value(comp, &item.api).0;
        if v <= 0.0 {
            continue;
        }
        let mut others: Vec<String> = rest.to_vec();
        others.remove(j);
        let mut p = best_plan(data, comp, &others, memo);
        p.value += v;
        if p.value > best.value + 1e-9 {
            p.pairs
                .insert(0, (first.clone(), partner.clone(), item.api.clone()));
            best = p;
        }
    }
    memo.insert(comps.to_vec(), best.clone());
    best
}

/// Score one comp.
pub fn score(data: &Dataset, comp: &Comp, inv: &Inventory) -> LineScore {
    let mut reasons = Vec::new();

    // Tier, raised by strong conditions met.
    let mut steps = 0;
    for c in &comp.strong {
        let held = match c.kind {
            ConditionKind::Augment => inv.augments.contains(&c.api),
            ConditionKind::Item => inv.items.contains(&c.api),
            ConditionKind::Custom => false,
        };
        if held
            && !reasons
                .iter()
                .any(|r| matches!(r, Reason::Strong { api, .. } if *api == c.api))
        {
            steps += c.modifier;
            reasons.push(Reason::Strong {
                api: c.api.clone(),
                kind: c.kind,
                modifier: c.modifier,
            });
        }
    }
    let tier = comp.tier.raised(steps, comp.max_tier);
    let tier_points = tier.rank() as f64;

    let mut playable = true;
    if let Some(req) = &comp.required {
        if req.kind == ConditionKind::Augment && !inv.augments.contains(&req.api) {
            playable = false;
            reasons.push(Reason::MissingRequired {
                api: req.api.clone(),
            });
        }
    }

    // Items held.
    let mut item_points = 0.0;
    for item in &inv.items {
        let (v, why) = item_value(comp, item);
        if v > 0.0 {
            item_points += v;
            reasons.push(Reason::Item {
                item: item.clone(),
                label: why.into(),
                points: v,
                from: None,
            });
        }
    }
    // Components, paired up as well as they can be.
    let mut comps = inv.components.clone();
    comps.sort();
    let plan = best_plan(data, comp, &comps, &mut HashMap::new());
    item_points += plan.value;
    for (a, b, item) in &plan.pairs {
        let (v, why) = item_value(comp, item);
        reasons.push(Reason::Item {
            item: item.clone(),
            label: why.into(),
            points: v,
            from: Some((a.clone(), b.clone())),
        });
    }
    for c in &plan.leftover {
        let (v, toward) = component_value(data, comp, c);
        reasons.push(Reason::Component {
            component: c.clone(),
            toward,
            points: v,
        });
    }

    // Units held.
    let mut unit_points = 0.0;
    let mut seen: Vec<&String> = Vec::new();
    for u in &inv.units {
        if seen.contains(&u) {
            continue;
        }
        seen.push(u);
        let carry = comp.carries.iter().find(|c| &c.unit == u);
        let (points, role) = if comp.board.contains(u) {
            match carry {
                Some(c) if c.primary => (2.5, "main carry"),
                Some(_) => (2.0, "carry"),
                None => (1.0, "final board"),
            }
        } else if comp.units.contains(u) {
            (0.4, "early or swap")
        } else {
            (0.0, "")
        };
        if points > 0.0 {
            unit_points += points;
            reasons.push(Reason::Unit {
                unit: u.clone(),
                role: role.into(),
                points,
            });
        }
    }

    let mut total = tier_points + item_points + unit_points;
    if !playable {
        total -= 100.0;
    }
    LineScore {
        comp_id: comp.id,
        name: comp.name.clone(),
        score: (total * 100.0).round() / 100.0,
        tier,
        base_tier: comp.tier,
        tier_points,
        item_points,
        unit_points,
        playable,
        reasons,
    }
}

/// Every comp, best line first.
pub fn rank(data: &Dataset, inv: &Inventory) -> Vec<LineScore> {
    let mut out: Vec<LineScore> = data.comps.iter().map(|c| score(data, c, inv)).collect();
    out.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| b.tier.cmp(&a.tier))
            .then_with(|| a.name.cmp(&b.name))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(api: &str, recipe: &[&str]) -> (String, Item) {
        (
            api.into(),
            Item {
                api: api.into(),
                name: api.into(),
                icon: String::new(),
                recipe: recipe.iter().map(|s| s.to_string()).collect(),
            },
        )
    }

    const SWORD: &str = "DA_Component_BFSword";
    const BOW: &str = "DA_Component_RecurveBow";
    const ROD: &str = "DA_Component_NeedlesslyLargeRod";
    const TEAR: &str = "DA_Component_TearOfTheGoddess";

    fn comp(id: u64, name: &str, tier: Tier) -> Comp {
        Comp {
            id,
            name: name.into(),
            url: String::new(),
            tier,
            max_tier: Tier::S,
            damage: String::new(),
            econ: String::new(),
            representative: String::new(),
            required: None,
            strong: Vec::new(),
            board: Vec::new(),
            units: Vec::new(),
            items: Vec::new(),
            augments: Vec::new(),
            description: String::new(),
            carries: Vec::new(),
            core_items: Vec::new(),
            good_items: Vec::new(),
            components: Vec::new(),
        }
    }

    fn data() -> Dataset {
        let items = [
            item(SWORD, &[]),
            item(BOW, &[]),
            item(ROD, &[]),
            item(TEAR, &[]),
            item("Guinsoo", &[BOW, ROD]),
            item("Deathblade", &[SWORD, SWORD]),
            item("Giantslayer", &[SWORD, BOW]),
            item("Shojin", &[SWORD, TEAR]),
            item("BlueBuff", &[TEAR, TEAR]),
            item("Archangel", &[TEAR, ROD]),
        ]
        .into_iter()
        .collect();
        // An AD bow line and an AP mana line.
        let mut ad = comp(1, "Bow line", Tier::B);
        ad.core_items = vec!["Guinsoo".into()];
        ad.good_items = vec!["Deathblade".into(), "Giantslayer".into()];
        ad.board = vec!["Vayne".into(), "Zac".into()];
        ad.units = vec!["Vayne".into(), "Zac".into(), "Gnar".into()];
        ad.carries = vec![Carry {
            unit: "Vayne".into(),
            primary: true,
            builds: vec![],
        }];
        ad.strong = vec![Condition {
            kind: ConditionKind::Augment,
            api: "Slammin".into(),
            modifier: 2,
        }];
        let mut ap = comp(2, "Mana line", Tier::A);
        ap.core_items = vec!["BlueBuff".into()];
        ap.good_items = vec!["Archangel".into(), "Shojin".into()];
        ap.board = vec!["Ahri".into(), "Zac".into()];
        ap.carries = vec![Carry {
            unit: "Ahri".into(),
            primary: true,
            builds: vec![],
        }];
        let mut hero = comp(3, "Hero line", Tier::S);
        hero.required = Some(Condition {
            kind: ConditionKind::Augment,
            api: "OlafHero".into(),
            modifier: 0,
        });
        Dataset {
            comps: vec![ad, ap, hero],
            items,
            ..Default::default()
        }
    }

    fn inv(components: &[&str], units: &[&str], augments: &[&str]) -> Inventory {
        Inventory {
            components: components.iter().map(|s| s.to_string()).collect(),
            units: units.iter().map(|s| s.to_string()).collect(),
            augments: augments.iter().map(|s| s.to_string()).collect(),
            items: vec![],
        }
    }

    #[test]
    fn nothing_held_ranks_by_tier_but_puts_hero_lines_last() {
        let r = rank(&data(), &Inventory::default());
        assert_eq!(
            r.iter().map(|s| s.comp_id).collect::<Vec<_>>(),
            vec![2, 1, 3]
        );
        assert!(!r[2].playable);
        assert!(matches!(&r[2].reasons[0], Reason::MissingRequired { api } if api == "OlafHero"));
    }

    #[test]
    fn components_pair_into_the_items_a_line_wants() {
        let d = data();
        // Bow + Rod make the bow line's core item; Tears make the mana line's.
        let r = rank(&d, &inv(&[BOW, ROD, SWORD], &[], &[]));
        assert_eq!(r[0].comp_id, 1);
        assert!(r[0]
            .reasons
            .iter()
            .any(|x| matches!(x, Reason::Item { item, from: Some(_), .. } if item == "Guinsoo")));
        // The sword left over counts 0.4 of Deathblade/Giant Slayer.
        assert!(r[0].reasons.iter().any(|x| matches!(x, Reason::Component { component, points, .. } if component == SWORD && (*points - 0.8).abs() < 1e-9)));
        assert!((r[0].item_points - 3.8).abs() < 1e-9);
        let r = rank(&d, &inv(&[TEAR, TEAR, SWORD], &[], &[]));
        assert_eq!(r[0].comp_id, 2);
    }

    #[test]
    fn pairing_finds_the_best_split_not_the_first() {
        let d = data();
        // Sword+Bow (Giant Slayer, good) and Rod+Bow... only one bow: Bow+Rod
        // (core 3) + Sword+Sword (good 2) beats Sword+Bow (2) + Sword left (1) + Rod left.
        let s = score(&d, &d.comps[0], &inv(&[SWORD, BOW, SWORD, ROD], &[], &[]));
        assert_eq!(s.item_points, 5.0);
    }

    #[test]
    fn units_and_strong_augments_count() {
        let d = data();
        let s = score(
            &d,
            &d.comps[0],
            &inv(&[], &["Vayne", "Zac", "Gnar", "Ahri"], &["Slammin"]),
        );
        assert_eq!(s.unit_points, 2.5 + 1.0 + 0.4);
        assert_eq!(
            (s.base_tier, s.tier),
            (Tier::B, Tier::S),
            "raised two tiers, up to its maximum"
        );
        // Same units held count for the mana line differently.
        let s = score(
            &d,
            &d.comps[1],
            &inv(&[], &["Vayne", "Zac", "Ahri", "Ahri"], &[]),
        );
        assert_eq!(s.unit_points, 1.0 + 2.5, "duplicates count once");
    }

    #[test]
    fn held_items_and_required_augment() {
        let d = data();
        let mut i = inv(&[], &[], &["OlafHero"]);
        i.items = vec!["Guinsoo".into()];
        let r = rank(&d, &i);
        assert!(r.iter().all(|s| s.playable));
        let bow = r.iter().find(|s| s.comp_id == 1).unwrap();
        assert_eq!(bow.item_points, 3.0);
    }
}

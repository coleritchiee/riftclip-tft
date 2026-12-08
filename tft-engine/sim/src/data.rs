//! Real set data into the simulator: the units and their pool from the `tft`
//! crate's dataset (tftflow), each unit's opening power from its tier-list
//! measure, and how much your components' lines want each unit (the line
//! ranking's stage 1 hold plan).

use crate::{Pool, Rules, UnitDef};
use tft::{Dataset, Inventory};

/// Opening power by cost, before the unit's own tier (a 1★ 1-cost = 1.0).
pub const COST_POWER: [f64; 5] = [1.0, 1.45, 2.0, 2.7, 3.5];

/// What the simulator needs from the set data.
pub struct SetData {
    pub pool: Pool,
    /// Per pool index.
    pub power: Vec<f64>,
    pub line: Vec<f64>,
    /// What a typical 2-1 board sums to: a 2★ 1-cost, a 1-cost and a 2-cost,
    /// plus one active trait level.
    pub typical: f64,
    /// Board scoring: power, the typical board, and traits with weights.
    pub eval: crate::stage1::Eval,
}

/// How much an active trait level is worth early, from the trait's tags:
/// teamwide flat effects most, then teamwide percent, then selfish; traits
/// that don't affect units (economy) little; one-unit traits a little.
pub fn trait_weight(t: &tft::model::Trait) -> f64 {
    use tft::traits::{Scope, Value};
    if t.breakpoints.first().is_none_or(|&b| b <= 1) {
        return 0.2;
    }
    match t.tags.as_ref().map(|g| (g.scope, g.value)) {
        Some((Scope::Teamwide, Some(Value::Flat))) => 1.5,
        Some((Scope::Teamwide, _)) => 1.2,
        Some((Scope::Selfish, _)) => 1.0,
        Some((Scope::Other, _)) => 0.3,
        None => 1.0,
    }
}

/// Strength within its cost from the tier lists (S to D).
pub fn tier_mult(tier: &str) -> f64 {
    match tier {
        "S" => 1.25,
        "A" => 1.12,
        "B" => 1.0,
        "C" => 0.9,
        "D" => 0.8,
        _ => 1.0,
    }
}

/// Build the pool and the per-unit values. `inv` is what you hold now (the
/// components decide which lines want which units).
pub fn from_dataset(rules: &Rules, data: &Dataset, inv: &Inventory) -> SetData {
    let mut units: Vec<&tft::model::Unit> = data.units.values().filter(|u| (1..=5).contains(&u.cost)).collect();
    units.sort_by(|a, b| a.cost.cmp(&b.cost).then_with(|| a.api.cmp(&b.api)));
    let defs: Vec<UnitDef> = units.iter().map(|u| UnitDef { name: u.api.clone(), cost: u.cost, unlocked: u.unlock.is_none() }).collect();
    let pool = Pool::new(rules, defs);
    let power: Vec<f64> = units.iter().map(|u| COST_POWER[(u.cost - 1) as usize] * u.power.as_ref().map_or(1.0, |p| tier_mult(&p.tier))).collect();
    // Line value: the hold plan's score, scaled so the most wanted unit is 1.5.
    let (holds, _) = tft::plan::hold_units(data, inv);
    let top = holds.iter().map(|h| h.score).fold(0.0, f64::max).max(1e-9);
    let line = units.iter().map(|u| holds.iter().find(|h| h.unit == u.api).map_or(0.0, |h| h.score / top * 1.5)).collect();
    // Traits: the ones units have, with their breakpoints and early weight.
    let mut trait_ids: Vec<&str> = units.iter().flat_map(|u| u.traits.iter().map(String::as_str)).filter(|t| data.traits.contains_key(*t)).collect();
    trait_ids.sort_unstable();
    trait_ids.dedup();
    let breaks: Vec<Vec<u32>> = trait_ids.iter().map(|t| data.traits[*t].breakpoints.clone()).collect();
    let weight: Vec<f64> = trait_ids.iter().map(|t| trait_weight(&data.traits[*t])).collect();
    let traits: Vec<Vec<usize>> = units.iter().map(|u| u.traits.iter().filter_map(|t| trait_ids.iter().position(|x| x == t)).collect()).collect();
    let typical = COST_POWER[0] * 1.8 + COST_POWER[0] + COST_POWER[1] + crate::stage1::TRAIT_LEVEL;
    let eval = crate::stage1::Eval { power: power.clone(), typical, traits, breaks, weight };
    SetData { pool, power, line, typical, eval }
}

/// What a component leans to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lean {
    Ad,
    Ap,
    Tank,
    Any,
    /// Spatula and Frying Pan: emblems.
    Emblem,
}

fn lean(component: &str) -> Lean {
    let c = component.to_ascii_lowercase();
    if c.contains("bfsword") || c.contains("recurvebow") || c.contains("sparringgloves") {
        Lean::Ad
    } else if c.contains("needlesslylargerod") || c.contains("tearofthegoddess") {
        Lean::Ap
    } else if c.contains("chainvest") || c.contains("negatroncloak") || c.contains("giantsbelt") {
        Lean::Tank
    } else if c.contains("spatula") || c.contains("fryingpan") {
        Lean::Emblem
    } else {
        Lean::Any
    }
}

/// Strength a well-placed item adds, as a share of its holder's power.
pub const ITEM_SHARE: f64 = 0.35;

/// The items the held components can make now, each on its best holder among
/// the fielded units, with the strength it adds (against a typical 2-1 board)
/// and whether the lines want it. `components`: held components' API names.
pub fn slam_options(data: &Dataset, set: &SetData, components: &[String], player: &crate::Player) -> Vec<crate::search::Slam> {
    // Fielded: the strongest units up to the level.
    let mut fielded: Vec<&crate::Owned> = player.units.iter().collect();
    fielded.sort_by(|a, b| (set.power[b.unit] * crate::stage1::STAR_MULT[b.stars as usize]).total_cmp(&(set.power[a.unit] * crate::stage1::STAR_MULT[a.stars as usize])));
    fielded.truncate(player.level as usize);
    // Items the lines want: the hold plan's top lines' core and good items.
    let inv = Inventory { components: components.to_vec(), ..Default::default() };
    let (_, lines) = tft::plan::hold_units(data, &inv);
    let wanted: Vec<&String> = data.comps.iter().filter(|c| lines.iter().take(5).any(|id| *id == c.id)).flat_map(|c| c.core_items.iter().chain(c.good_items.iter())).collect();
    let mut out = Vec::new();
    for i in 0..components.len() {
        for j in i + 1..components.len() {
            let (a, b) = (&components[i], &components[j]);
            let Some(item) = data.items.values().find(|it| it.recipe.len() == 2 && ((&it.recipe[0] == a && &it.recipe[1] == b) || (&it.recipe[0] == b && &it.recipe[1] == a))) else { continue };
            let leans = [lean(a), lean(b)];
            let emblem = leans.contains(&Lean::Emblem);
            let tanky = leans.iter().filter(|l| **l == Lean::Tank).count();
            // How well each fielded unit holds it.
            let fit = |o: &crate::Owned| -> f64 {
                let u = data.units.get(&set.pool.units[o.unit].name);
                let profile = u.and_then(|u| u.profile.as_ref());
                let is_tank = profile.is_some_and(|p| p.kind == tft::units::Kind::Tank);
                let dtype = profile.map_or("", |p| p.damage_type.as_str());
                if emblem {
                    return 0.4;
                }
                match (tanky, is_tank) {
                    (2, true) => 1.0,
                    (2, false) => 0.4,
                    (1, true) => 0.8,
                    (1, false) => 0.6,
                    (_, true) => 0.4,
                    (_, false) => {
                        let ad = leans.iter().filter(|l| **l == Lean::Ad).count();
                        let ap = leans.iter().filter(|l| **l == Lean::Ap).count();
                        match dtype {
                            "AD" if ad >= ap => 1.0,
                            "AP" if ap >= ad => 1.0,
                            _ => 0.7,
                        }
                    }
                }
            };
            let Some((holder, score)) = fielded.iter().map(|o| (o.unit, set.power[o.unit] * crate::stage1::STAR_MULT[o.stars as usize] * fit(o))).max_by(|x, y| x.1.total_cmp(&y.1)) else { continue };
            out.push(crate::search::Slam { item: item.api.clone(), parts: [i, j], holder, strength: score * ITEM_SHARE / set.typical, keeps_value: wanted.contains(&&item.api) });
        }
    }
    out
}

/// Scale each slam by how much its item moves placement on the ladder
/// (`effects`: item → change in average placement, negative better, e.g.
/// from tactics.tools' item stats or the ladder report). An item a full
/// placement better than average counts 50% more; one a placement worse, 50%
/// less. Items without data are left as they are.
pub fn weigh_slams(slams: &mut [crate::search::Slam], effects: &std::collections::BTreeMap<String, f64>) {
    for s in slams {
        if let Some(d) = effects.get(&s.item) {
            s.strength *= (1.0 - 0.5 * d).clamp(0.5, 1.5);
        }
    }
}

/// Item effects from a ladder report's item rows (tactics.tools'), by item.
pub fn item_effects(report: &tft::meta::Report) -> std::collections::BTreeMap<String, f64> {
    report.items.iter().map(|r| (r.key.clone(), r.delta)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tft::model::{Comp, Opener, Tier, Unit};

    #[test]
    fn items_go_on_the_right_holder() {
        use tft::model::{Carry, Item};
        use tft::units::{Kind, Profile};
        let unit = |api: &str, kind: Kind, dtype: &str| {
            let profile = Profile { kind, sustain: None, damage: None, targets: None, damage_type: dtype.into(), why: vec![], edited: false };
            (api.to_string(), Unit { api: api.into(), name: api.into(), cost: 1, traits: vec![], profile: Some(profile), ..Default::default() })
        };
        let item = |api: &str, a: &str, b: &str| (api.to_string(), Item { api: api.into(), name: api.into(), icon: String::new(), recipe: vec![a.into(), b.into()] });
        let data = Dataset {
            units: [unit("Gun", Kind::Carry, "AD"), unit("Wall", Kind::Tank, "")].into_iter().collect(),
            items: [item("IE", "C_BFSword", "C_BFSword"), item("Warmog", "C_GiantsBelt", "C_GiantsBelt")].into_iter().collect(),
            comps: vec![Comp { id: 1, name: "guns".into(), tier: Tier::S, max_tier: Tier::S, board: vec!["Gun".into()], core_items: vec!["IE".into()], carries: vec![Carry { unit: "Gun".into(), primary: true, builds: vec![] }], ..Default::default() }],
            ..Default::default()
        };
        let r = Rules::set19();
        let set = from_dataset(&r, &data, &Inventory::default());
        let mut p = crate::Player::new(&r);
        p.level = 2;
        let (gun, wall) = (set.pool.index("Gun").unwrap(), set.pool.index("Wall").unwrap());
        p.units = vec![crate::Owned { unit: gun, stars: 1 }, crate::Owned { unit: wall, stars: 1 }];
        let comps: Vec<String> = ["C_BFSword", "C_BFSword", "C_GiantsBelt", "C_GiantsBelt"].iter().map(|s| s.to_string()).collect();
        let slams = slam_options(&data, &set, &comps, &p);
        let ie = slams.iter().find(|s| s.item == "IE").unwrap();
        let wm = slams.iter().find(|s| s.item == "Warmog").unwrap();
        assert_eq!((ie.holder, wm.holder), (gun, wall));
        assert!(ie.keeps_value && !wm.keeps_value, "the gun line wants IE, not Warmog's");
        assert!(ie.strength > 0.0);
        // Both can be made at once (different components).
        assert!(crate::search::slam_sets(&slams).iter().any(|s| s.len() == 2));
        // Ladder effects separate items: IE half a placement better gains 25%.
        let mut weighed = slams.clone();
        weigh_slams(&mut weighed, &[("IE".to_string(), -0.5)].into_iter().collect());
        let ie2 = weighed.iter().find(|s| s.item == "IE").unwrap();
        assert!((ie2.strength - ie.strength * 1.25).abs() < 1e-9);
        assert_eq!(weighed.iter().find(|s| s.item == "Warmog").unwrap().strength, wm.strength);
    }

    #[test]
    fn dataset_becomes_pool_power_and_lines() {
        let unit = |api: &str, cost: u8, locked: bool| {
            (api.to_string(), Unit { api: api.into(), name: api.into(), cost, traits: vec!["T".into()], unlock: if locked { Some(Default::default()) } else { None }, ..Default::default() })
        };
        let data = Dataset {
            units: [unit("A", 1, false), unit("B", 1, false), unit("C", 2, false), unit("L", 1, true), unit("Big", 7, false)].into_iter().collect(),
            comps: vec![Comp { id: 1, name: "c".into(), tier: Tier::A, max_tier: Tier::A, board: vec!["C".into()], openers: vec![Opener { name: "o".into(), formula: vec![], example: vec!["A".into(), "C".into()] }], ..Default::default() }],
            ..Default::default()
        };
        let r = Rules::set19();
        let s = from_dataset(&r, &data, &Inventory::default());
        assert_eq!(s.pool.units.len(), 4, "7-costs aren't in shops");
        assert!(!s.pool.units[s.pool.index("L").unwrap()].unlocked);
        assert_eq!(s.pool.left[s.pool.index("A").unwrap()], 30);
        assert_eq!(s.power[s.pool.index("C").unwrap()], 1.45);
        // The opener's units are wanted; B isn't.
        assert!(s.line[s.pool.index("A").unwrap()] > 0.0);
        assert_eq!(s.line[s.pool.index("B").unwrap()], 0.0);
        assert!(s.typical > 4.0);
        // A and C share trait T (breakpoint unknown here: no trait entry).
        assert_eq!(s.eval.traits.len(), s.pool.units.len());
    }
}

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
    /// What a typical 2-1 board sums to: a 2★ 1-cost, a 1-cost and a 2-cost.
    pub typical: f64,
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
    SetData { pool, power, line, typical: COST_POWER[0] * 1.8 + COST_POWER[0] + COST_POWER[1] }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tft::model::{Comp, Opener, Tier, Unit};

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
    }
}

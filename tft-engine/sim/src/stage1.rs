//! Stage 1 (PLAN §1): from the 1-1 carousel through the 1-2 to 1-4 shops,
//! ending at the state the 2-1 decisions start from.
//!
//! The policy is a parameterised rule ("buy what's worth it, keep pairs, mind
//! interest") so the search can score moves now by playing later shops with
//! it, and its parameters can be tuned later (PLAN §3.3, phase 4).
//!
//! What a unit is worth comes from outside, per pool index:
//! - `power`: its strength at 1★ in the opening (from the `tft` crate's unit
//!   power, normalised so a typical 1-cost is 1.0);
//! - `line`: how much the lines your components point to want it (from the
//!   line ranking / stage-1 hold plan; 0 when no line uses it).

use crate::{Owned, Player, Pool, Rng, Rules};

/// Strength by stars, relative to 1★.
pub const STAR_MULT: [f64; 4] = [0.0, 1.0, 1.8, 3.2];

/// Gold and drops in stage 1 (orbs vary; these are averages to sample around). ❌
#[derive(Debug, Clone)]
pub struct Stage1Rules {
    /// Gold you start 1-2 with, and gold per stage 1 round (orbs included).
    pub start_gold: u32,
    pub gold_per_round: [u32; 3],
    /// Extra gold an orb gives sometimes (0..=extra, uniform).
    pub orb_extra: u32,
}

impl Default for Stage1Rules {
    fn default() -> Stage1Rules {
        Stage1Rules { start_gold: 2, gold_per_round: [2, 3, 3], orb_extra: 2 }
    }
}

/// The buy rule's knobs.
#[derive(Debug, Clone)]
pub struct Policy {
    /// Buy a unit when its value is at least this.
    pub buy_at: f64,
    /// Value of having one or two copies already (toward a 2★).
    pub pair: [f64; 2],
    /// Weight of line value against power.
    pub line_weight: f64,
    /// Try to enter 2-1 with at least this much gold (an interest step).
    pub keep: u32,
}

impl Default for Policy {
    fn default() -> Policy {
        Policy { buy_at: 1.2, pair: [0.6, 1.5], line_weight: 1.0, keep: 10 }
    }
}

/// What a unit is worth to the player now.
pub fn unit_value(p: &Player, unit: usize, power: &[f64], line: &[f64], policy: &Policy) -> f64 {
    let copies = p.units.iter().filter(|o| o.unit == unit && o.stars == 1).count();
    let pair = match copies {
        0 => 0.0,
        1 => policy.pair[0],
        _ => policy.pair[1],
    };
    power[unit] + line[unit] * policy.line_weight + pair
}

/// What scoring a board needs: each unit's power (a 1★ 1-cost = 1.0), what
/// a typical 2-1 board sums to, and the units' traits for synergy.
#[derive(Debug, Clone, Default)]
pub struct Eval {
    pub power: Vec<f64>,
    pub typical: f64,
    /// Per unit: indices into `breaks`/`weight`.
    pub traits: Vec<Vec<usize>>,
    /// Per trait: the unit counts that activate each level.
    pub breaks: Vec<Vec<u32>>,
    /// Per trait: how much an active level is worth early (teamwide flat
    /// effects most, selfish ones less, economy and other traits little).
    pub weight: Vec<f64>,
}

/// Strength one active trait level adds at weight 1.0 (a 1★ 1-cost = 1.0).
pub const TRAIT_LEVEL: f64 = 0.3;

impl Eval {
    /// Units only, no traits.
    pub fn plain(power: Vec<f64>, typical: f64) -> Eval {
        let n = power.len();
        Eval { power, typical, traits: vec![Vec::new(); n], ..Default::default() }
    }

    /// The trait strength of a set of fielded units (each unit counted once).
    pub fn synergy(&self, units: &[usize]) -> f64 {
        let mut seen: Vec<usize> = units.to_vec();
        seen.sort_unstable();
        seen.dedup();
        let mut count = vec![0u32; self.breaks.len()];
        for u in seen {
            for &t in self.traits.get(u).map(Vec::as_slice).unwrap_or(&[]) {
                count[t] += 1;
            }
        }
        count.iter().enumerate().map(|(t, &n)| self.breaks[t].iter().filter(|&&b| n >= b).count() as f64 * TRAIT_LEVEL * self.weight[t]).sum()
    }
}

/// The strongest board the player can field (up to the level), as one
/// number; a typical 2-1 board scores about 1.0 (the forecast's scale).
/// Units by power and stars, plus the traits they activate.
pub fn board_strength(p: &Player, ev: &Eval) -> f64 {
    let mut s: Vec<(f64, usize)> = p.units.iter().map(|o| (ev.power[o.unit] * STAR_MULT[o.stars as usize], o.unit)).collect();
    s.sort_by(|a, b| b.0.total_cmp(&a.0));
    let fielded: Vec<(f64, usize)> = s.into_iter().take(p.level as usize).collect();
    let units: Vec<usize> = fielded.iter().map(|x| x.1).collect();
    (fielded.iter().map(|x| x.0).sum::<f64>() + ev.synergy(&units)) / ev.typical.max(1e-9)
}

/// One stage 1 shop: buy what's worth it (best first), while it keeps the
/// gold target for 2-1 in reach.
pub fn shop_turn(rules: &Rules, pool: &mut Pool, p: &mut Player, shop: &[Option<usize>], power: &[f64], line: &[f64], policy: &Policy, rounds_left: u32, income_left: u32) -> Vec<usize> {
    let mut bought = Vec::new();
    let mut slots: Vec<(f64, usize)> = shop.iter().flatten().map(|&u| (unit_value(p, u, power, line, policy), u)).collect();
    slots.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, u) in slots {
        let v = unit_value(p, u, power, line, policy);
        let cost = pool.units[u].cost as u32;
        // Completing a 2★ is always worth it; otherwise mind the gold target.
        let completes = p.units.iter().filter(|o| o.unit == u && o.stars == 1).count() >= 2;
        let after = p.gold.saturating_sub(cost) + income_left;
        // Fill the board first: any reasonable unit while it isn't full.
        let filling = p.units.len() < p.level as usize;
        let bar = if filling { policy.buy_at * 0.5 } else { policy.buy_at };
        if v >= bar && (completes || filling || after >= policy.keep || rounds_left > 1) && p.buy(rules, pool, u).is_ok() {
            bought.push(u);
        }
    }
    bought
}

/// Sell the least valuable singles until the gold target is met (at the end
/// of stage 1), never breaking a pair or going below a full board.
pub fn sell_to_target(pool: &mut Pool, p: &mut Player, power: &[f64], line: &[f64], policy: &Policy) {
    while p.gold < policy.keep {
        let worst = p
            .units
            .iter()
            .enumerate()
            .filter(|(_, o)| o.stars == 1 && p.units.iter().filter(|x| x.unit == o.unit && x.stars == 1).count() == 1)
            .map(|(i, o)| (i, power[o.unit] + line[o.unit] * policy.line_weight))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        // Never below a full board for the level: a board is worth more than
        // one interest gold going into 2-1.
        match worst {
            Some((i, _)) if p.units.len() > p.level as usize => {
                p.sell(pool, i);
            }
            _ => break,
        }
    }
}

/// Stage 1 from the carousel to 2-1: the carousel unit, then three shops.
/// Natural XP: level 2 after 1-2, level 3 by 2-1 (❌, from the XP table and
/// 2 XP a round).
pub fn play_stage1(rules: &Rules, s1: &Stage1Rules, pool: &mut Pool, carousel: usize, power: &[f64], line: &[f64], policy: &Policy, rng: &mut Rng) -> Player {
    let mut p = Player::new(rules);
    if pool.take(carousel) {
        p.units.push(Owned { unit: carousel, stars: 1 });
    }
    p.gold = s1.start_gold;
    finish_stage1(rules, s1, pool, &mut p, 0, power, line, policy, rng);
    p
}

/// Play stage 1 on from shop round `from` (0 = 1-2's shop) with the policy,
/// then the end-of-stage XP and sell-down: the state the 2-1 decision starts from.
#[allow(clippy::too_many_arguments)]
pub fn finish_stage1(rules: &Rules, s1: &Stage1Rules, pool: &mut Pool, p: &mut Player, from: u32, power: &[f64], line: &[f64], policy: &Policy, rng: &mut Rng) {
    for r in from..3u32 {
        p.add_xp(rules, rules.xp_per_round);
        let shop = pool.shop(rules, p.level, rng);
        let income_left: u32 = s1.gold_per_round[(r as usize + 1).min(3)..].iter().sum();
        shop_turn(rules, pool, p, &shop, power, line, policy, 3 - r, income_left);
        p.gold += round_gold(s1, r, rng);
    }
    p.add_xp(rules, rules.xp_per_round);
    sell_to_target(pool, p, power, line, policy);
}

/// Gold a stage 1 round pays (orbs vary).
pub fn round_gold(s1: &Stage1Rules, round: u32, rng: &mut Rng) -> u32 {
    s1.gold_per_round[round as usize] + rng.below(s1.orb_extra as u64 + 1) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::UnitDef;

    fn setup() -> (Rules, Pool, Vec<f64>, Vec<f64>) {
        let r = Rules::set19();
        let mut units = Vec::new();
        for (cost, n) in [(1u8, 15), (2, 18), (3, 16), (4, 22), (5, 19)] {
            for i in 0..n {
                units.push(UnitDef { name: format!("c{cost}_{i}"), cost, unlocked: true });
            }
        }
        let pool = Pool::new(&r, units);
        // Power grows with cost; unit c1_0 and c2_0 are wanted by the lines.
        let power: Vec<f64> = pool.units.iter().map(|u| 0.8 + 0.3 * u.cost as f64).collect();
        let mut line = vec![0.0; pool.units.len()];
        line[pool.index("c1_0").unwrap()] = 1.0;
        line[pool.index("c2_0").unwrap()] = 1.0;
        (r, pool, power, line)
    }

    #[test]
    fn values_favour_pairs_and_lines() {
        let (r, pool, power, line) = setup();
        let pol = Policy::default();
        let mut p = Player::new(&r);
        let a = pool.index("c1_0").unwrap();
        let b = pool.index("c1_1").unwrap();
        assert!(unit_value(&p, a, &power, &line, &pol) > unit_value(&p, b, &power, &line, &pol));
        p.units.push(Owned { unit: b, stars: 1 });
        let one = unit_value(&p, b, &power, &line, &pol);
        p.units.push(Owned { unit: b, stars: 1 });
        assert!(unit_value(&p, b, &power, &line, &pol) > one);
    }

    #[test]
    fn board_strength_counts_the_best_units_up_to_the_level() {
        let (r, _pool, power, _) = setup();
        let mut p = Player::new(&r);
        p.level = 2;
        p.units = vec![Owned { unit: 0, stars: 2 }, Owned { unit: 1, stars: 1 }, Owned { unit: 2, stars: 1 }];
        let s = board_strength(&p, &Eval::plain(power.clone(), 1.0));
        assert!((s - (power[0] * 1.8 + power[1])).abs() < 1e-9);
        // Two units sharing a trait at breakpoint 2 add one trait level.
        let mut ev = Eval::plain(power.clone(), 1.0);
        ev.breaks = vec![vec![2, 4]];
        ev.weight = vec![1.5];
        ev.traits[0] = vec![0];
        ev.traits[1] = vec![0];
        assert!((board_strength(&p, &ev) - s - TRAIT_LEVEL * 1.5).abs() < 1e-9);
        // The same unit twice counts once for traits.
        assert_eq!(ev.synergy(&[0, 0]), 0.0);
    }

    #[test]
    fn stage1_plays_out_sensibly() {
        let (r, pool0, power, line) = setup();
        let pol = Policy::default();
        let carousel = pool0.index("c1_0").unwrap();
        let mut total_gold = 0;
        let mut kept_target = 0;
        let n = 300;
        for seed in 0..n {
            let mut pool = pool0.clone();
            let p = play_stage1(&r, &Stage1Rules::default(), &mut pool, carousel, &power, &line, &pol, &mut Rng::new(seed));
            // The pool lost exactly what the player holds.
            let held: u32 = p.units.iter().map(|o| 3u32.pow(o.stars as u32 - 1)).sum();
            let taken: u32 = pool0.left.iter().zip(&pool.left).map(|(a, b)| a - b).sum();
            assert_eq!(held, taken, "seed {seed}");
            assert!(p.level >= 2 && p.units.len() <= p.room(&r));
            // A full board (or as many units as bought) going into 2-1.
            assert!(p.units.len() >= (p.level as usize).min(3) || p.gold < pol.keep, "seed {seed}: {:?}", p.units);
            total_gold += p.gold;
            if p.gold >= pol.keep {
                kept_target += 1;
            }
        }
        // At least half the time it enters 2-1 at an interest step, after
        // filling the board (the board comes first).
        assert!(kept_target * 2 >= n, "{kept_target}/{n}");
        assert!((total_gold as f64 / n as f64) < 20.0);
    }

    #[test]
    fn a_stricter_policy_saves_more() {
        let (r, pool0, power, line) = setup();
        let carousel = pool0.index("c1_0").unwrap();
        let avg = |pol: &Policy| -> f64 {
            (0..200).map(|seed| play_stage1(&r, &Stage1Rules::default(), &mut pool0.clone(), carousel, &power, &line, pol, &mut Rng::new(seed)).gold as f64).sum::<f64>() / 200.0
        };
        let greedy = Policy { buy_at: 0.5, keep: 0, ..Policy::default() };
        let saver = Policy { buy_at: 3.0, keep: 20, ..Policy::default() };
        assert!(avg(&saver) > avg(&greedy) + 2.0);
    }
}

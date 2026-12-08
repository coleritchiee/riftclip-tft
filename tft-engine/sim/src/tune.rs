//! Tuning the stage 1 buying rule (PLAN §3.3, phase 4): play many openings
//! with each setting of the rule and keep the one whose 2-1 positions lead
//! to the best expected placement (each 2-1 position scored by its best
//! stage 2 plan), on the same sampled openings for every setting.

use crate::rollout::{evaluate, Model, Plan, Start};
use crate::stage1::{board_strength, play_stage1, Eval, Policy, Stage1Rules};
use crate::{Pool, Rng, Rules};

/// A setting's average expected placement over `openings` played openings.
#[allow(clippy::too_many_arguments)]
pub fn score_policy(rules: &Rules, s1: &Stage1Rules, model: &Model, pool: &Pool, carousels: &[usize], ev: &Eval, line: &[f64], policy: &Policy, components: u32, openings: u32, seed: u64) -> f64 {
    let mut total = 0.0;
    for i in 0..openings {
        let mut rng = Rng::new(seed.wrapping_add(i as u64 * 6_151));
        let carousel = carousels[i as usize % carousels.len()];
        let mut p = pool.clone();
        let player = play_stage1(rules, s1, &mut p, carousel, &ev.power, line, policy, &mut rng);
        let start = Start { gold: player.gold, hp: rules.start_hp, level: player.level, strength: board_strength(&player, ev), components };
        let fseed = seed.wrapping_add(i as u64 * 7_919 + 3);
        total += [Plan::WinStreak, Plan::LoseStreak, Plan::Flexible].iter().map(|&pl| evaluate(rules, model, start, pl, 8, fseed)).fold(f64::MAX, f64::min);
    }
    total / openings as f64
}

/// Grid search over the rule's main knobs; best (lowest placement) first.
#[allow(clippy::too_many_arguments)]
pub fn tune_policy(rules: &Rules, s1: &Stage1Rules, model: &Model, pool: &Pool, carousels: &[usize], ev: &Eval, line: &[f64], components: u32, openings: u32, seed: u64) -> Vec<(Policy, f64)> {
    let mut out = Vec::new();
    for buy_at in [0.8, 1.0, 1.2, 1.5, 1.8] {
        for keep in [0u32, 10, 20] {
            for line_weight in [0.5, 1.0, 2.0] {
                let policy = Policy { buy_at, keep, line_weight, ..Policy::default() };
                let v = score_policy(rules, s1, model, pool, carousels, ev, line, &policy, components, openings, seed);
                out.push((policy, v));
            }
        }
    }
    out.sort_by(|a, b| a.1.total_cmp(&b.1));
    out
}

/// Stage 1 played by the engine: each shop decided by `decide_shop` (the best
/// set of buys), the end-of-stage sell-down by the rule as usual.
pub fn play_stage1_engine(ctx: &crate::search::Stage1Ctx, pool: &mut Pool, carousel: usize, futures: u32, rng: &mut Rng) -> crate::Player {
    let rules = ctx.rules;
    let mut p = crate::Player::new(rules);
    if pool.take(carousel) {
        p.units.push(crate::Owned { unit: carousel, stars: 1 });
    }
    p.gold = ctx.s1.start_gold;
    for r in 0..3u32 {
        p.add_xp(rules, rules.xp_per_round);
        let shop = pool.shop(rules, p.level, rng);
        let seed = rng.next_u64();
        if let Some(best) = crate::search::decide_shop(ctx, pool, &p, &shop, r, futures, seed).first() {
            for &u in &best.buy {
                let _ = p.buy(rules, pool, u);
            }
        }
        p.gold += crate::stage1::round_gold(ctx.s1, r, rng);
    }
    p.add_xp(rules, rules.xp_per_round);
    crate::stage1::sell_to_target(pool, &mut p, &ctx.ev.power, ctx.line, ctx.policy);
    p
}

/// The value of a 2-1 position: its best stage 2 plan's expected placement.
pub fn value_at_21(rules: &Rules, model: &Model, ev: &Eval, p: &crate::Player, components: u32, seed: u64) -> f64 {
    let start = Start { gold: p.gold, hp: rules.start_hp, level: p.level, strength: board_strength(p, ev), components };
    [Plan::WinStreak, Plan::LoseStreak, Plan::Flexible].iter().map(|&pl| evaluate(rules, model, start, pl, 40, seed)).fold(f64::MAX, f64::min)
}

/// Engine against rule over the same `openings`: (rule's average, engine's).
pub fn bench_engine(ctx: &crate::search::Stage1Ctx, pool: &Pool, carousels: &[usize], openings: u32, futures: u32, seed: u64) -> (f64, f64) {
    let (mut rule, mut engine) = (0.0, 0.0);
    for i in 0..openings {
        let carousel = carousels[i as usize % carousels.len()];
        let s = seed.wrapping_add(i as u64 * 3_571);
        let p_rule = play_stage1(ctx.rules, ctx.s1, &mut pool.clone(), carousel, &ctx.ev.power, ctx.line, ctx.policy, &mut Rng::new(s));
        let p_engine = play_stage1_engine(ctx, &mut pool.clone(), carousel, futures, &mut Rng::new(s));
        rule += value_at_21(ctx.rules, ctx.model, ctx.ev, &p_rule, ctx.components, s ^ 0x55);
        engine += value_at_21(ctx.rules, ctx.model, ctx.ev, &p_engine, ctx.components, s ^ 0x55);
    }
    (rule / openings as f64, engine / openings as f64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::UnitDef;

    #[test]
    fn the_engine_does_no_worse_than_the_rule() {
        let r = Rules::set19();
        let units: Vec<UnitDef> = (0..15).map(|i| UnitDef { name: format!("u{i}"), cost: 1, unlocked: true }).chain((0..10).map(|i| UnitDef { name: format!("v{i}"), cost: 2, unlocked: true })).collect();
        let pool = Pool::new(&r, units);
        let power: Vec<f64> = pool.units.iter().enumerate().map(|(i, u)| if u.cost == 1 { 0.8 + (i % 5) as f64 * 0.1 } else { 1.45 }).collect();
        let ev = Eval::plain(power, 4.25);
        let line = vec![0.0; pool.units.len()];
        let m = Model::default().calibrated(&r);
        let s1 = Stage1Rules::default();
        let policy = Policy::default();
        let ctx = crate::search::Stage1Ctx { rules: &r, s1: &s1, model: &m, ev: &ev, line: &line, policy: &policy, components: 2 };
        let (rule, engine) = bench_engine(&ctx, &pool, &[0, 1, 2], 30, 12, 3);
        assert!(engine <= rule + 0.05, "engine {engine} vs rule {rule}");
    }

    #[test]
    fn tuning_ranks_settings_and_beats_a_bad_one() {
        let r = Rules::set19();
        let units: Vec<UnitDef> = (0..15).map(|i| UnitDef { name: format!("u{i}"), cost: 1, unlocked: true }).chain((0..10).map(|i| UnitDef { name: format!("v{i}"), cost: 2, unlocked: true })).collect();
        let pool = Pool::new(&r, units);
        let power: Vec<f64> = pool.units.iter().map(|u| if u.cost == 1 { 1.0 } else { 1.45 }).collect();
        let ev = Eval::plain(power, 4.25);
        let line = vec![0.0; pool.units.len()];
        let m = Model::default().calibrated(&r);
        let s1 = Stage1Rules::default();
        let ranked = tune_policy(&r, &s1, &m, &pool, &[0, 1, 2], &ev, &line, 2, 40, 1);
        assert_eq!(ranked.len(), 45);
        assert!(ranked.windows(2).all(|w| w[0].1 <= w[1].1));
        // Never buying anything is worse than the best setting.
        let never = Policy { buy_at: 99.0, keep: 50, ..Policy::default() };
        assert!(score_policy(&r, &s1, &m, &pool, &[0, 1, 2], &ev, &line, &never, 2, 40, 1) > ranked[0].1);
    }
}

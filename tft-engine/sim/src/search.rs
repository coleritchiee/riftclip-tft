//! The 2-1 decision (PLAN §1, §3.5): every combination of the stage 2 plan,
//! buying XP, slamming items or holding components, and selling down to an
//! interest step, each scored by its expected placement over the same
//! sampled futures (`rollout`). The best comes first, with how much worse
//! each alternative is.

use crate::rollout::{evaluate, Model, Plan, Start};
use crate::{Player, Pool, Rules};

/// What the player has at 2-1 besides units.
#[derive(Debug, Clone, Copy)]
pub struct Kit {
    pub hp: i32,
    /// Components held.
    pub components: u32,
    /// Strength one item slammed now adds (on the best holder available),
    /// against a typical 2-1 board, when `slams` is empty.
    pub slam_strength: f64,
}

/// One item that can be made now: from which two of the held components
/// (indices into them), on which unit, the strength it adds now, and
/// whether the lines want it (then it keeps its value later too).
#[derive(Debug, Clone, PartialEq)]
pub struct Slam {
    pub item: String,
    pub parts: [usize; 2],
    pub holder: usize,
    pub strength: f64,
    pub keeps_value: bool,
}

/// One option at 2-1.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub plan: Plan,
    pub buy_xp: bool,
    /// Items slammed now (each uses two components), and which (when known).
    pub slams: u32,
    pub items: Vec<String>,
    /// Units sold (pool indices): to reach the interest step, or the sack
    /// sell-down.
    pub sold: Vec<usize>,
    /// The sold units were the sack sell-down (lose streak).
    pub sack: bool,
    pub gold: u32,
    pub level: u8,
    pub strength: f64,
    /// Expected placement (lower is better) and how much worse than the best.
    pub placement: f64,
    pub behind: f64,
}

/// Score every option at 2-1 (boards scored by `ev`, as
/// `stage1::board_strength`).
#[allow(clippy::too_many_arguments)]
pub fn decide(rules: &Rules, model: &Model, pool: &Pool, player: &Player, kit: Kit, ev: &crate::stage1::Eval, futures: u32, seed: u64) -> Vec<Choice> {
    decide_with(rules, model, pool, player, kit, &[], ev, futures, seed)
}

/// Sets of items that can be made together (no component used twice), up to
/// two: nothing, each one, each disjoint pair.
pub fn slam_sets(slams: &[Slam]) -> Vec<Vec<usize>> {
    let mut sets = vec![Vec::new()];
    for i in 0..slams.len() {
        sets.push(vec![i]);
        for j in i + 1..slams.len() {
            let (a, b) = (slams[i].parts, slams[j].parts);
            if a.iter().all(|x| !b.contains(x)) {
                sets.push(vec![i, j]);
            }
        }
    }
    sets
}

/// As `decide`, with the specific items that can be made (`slams`); when
/// empty, slams are counted with `kit.slam_strength` each.
#[allow(clippy::too_many_arguments)]
pub fn decide_with(rules: &Rules, model: &Model, pool: &Pool, player: &Player, kit: Kit, slams: &[Slam], ev: &crate::stage1::Eval, futures: u32, seed: u64) -> Vec<Choice> {
    let power = &ev.power;
    let mut out = Vec::new();
    for plan in [Plan::WinStreak, Plan::LoseStreak, Plan::Flexible] {
        for buy_xp in [false, true] {
            let sets: Vec<Vec<usize>> = if slams.is_empty() { (0..=kit.components / 2).map(|n| vec![usize::MAX; n as usize]).collect() } else { slam_sets(slams) };
            for set in &sets {
                let n_slams = set.len() as u32;
                // 0: sell nothing; 1: sell the weakest singles up to the next
                // interest step; 2 (lose streak only): the sack sell-down,
                // every single that isn't half of a pair, so the gold banks now
                // and interest starts sooner.
                for sell_mode in 0..3u8 {
                    if sell_mode == 2 && plan != Plan::LoseStreak {
                        continue;
                    }
                    let mut p = player.clone();
                    let mut pool = pool.clone();
                    if buy_xp && p.buy_xp(rules).is_err() {
                        continue;
                    }
                    let mut sold = Vec::new();
                    let single = |p: &Player, i: usize| p.units[i].stars == 1 && p.units.iter().filter(|x| x.unit == p.units[i].unit && x.stars == 1).count() == 1;
                    match sell_mode {
                        1 => {
                            let target = (p.gold / rules.interest_step + 1) * rules.interest_step;
                            while p.gold < target && p.units.len() > 2 {
                                let Some((i, _)) = p.units.iter().enumerate().filter(|(_, o)| o.stars == 1).min_by(|a, b| power[a.1.unit].total_cmp(&power[b.1.unit])) else { break };
                                sold.push(p.units[i].unit);
                                p.sell(&mut pool, i);
                            }
                            if p.gold < target {
                                continue;
                            }
                        }
                        2 => {
                            while p.units.len() > 1 {
                                let Some(i) = (0..p.units.len()).filter(|&i| single(&p, i)).min_by(|&a, &b| power[p.units[a].unit].total_cmp(&power[p.units[b].unit])) else { break };
                                sold.push(p.units[i].unit);
                                p.sell(&mut pool, i);
                            }
                            if sold.is_empty() {
                                continue;
                            }
                        }
                        _ => {}
                    }
                    // Items: their strength now (on a holder still on the board);
                    // components spent on items the lines don't want lose their later value.
                    let (gain, lost) = if slams.is_empty() {
                        (n_slams as f64 * kit.slam_strength, n_slams * 2)
                    } else {
                        let on_board = |u: usize| p.units.iter().any(|o| o.unit == u);
                        let g: f64 = set.iter().map(|&i| if on_board(slams[i].holder) { slams[i].strength } else { slams[i].strength * 0.5 }).sum();
                        let l = set.iter().filter(|&&i| !slams[i].keeps_value).count() as u32 * 2;
                        (g, l)
                    };
                    let strength = crate::stage1::board_strength(&p, ev) + gain;
                    let start = Start { gold: p.gold, hp: kit.hp, level: p.level, strength, components: kit.components.saturating_sub(lost) };
                    let items: Vec<String> = if slams.is_empty() { Vec::new() } else { set.iter().map(|&i| slams[i].item.clone()).collect() };
                    let slams = n_slams;
                    out.push(Choice { plan, buy_xp, slams, items, sold, sack: sell_mode == 2, gold: p.gold, level: p.level, strength, placement: evaluate(rules, model, start, plan, futures, seed), behind: 0.0 });
                }
            }
        }
    }
    out.sort_by(|a, b| a.placement.total_cmp(&b.placement));
    let best = out.first().map_or(0.0, |c| c.placement);
    for c in &mut out {
        c.behind = c.placement - best;
    }
    out
}

// ---------------------------------------------------------------- stage 1 shops

/// One way to play a stage 1 shop.
#[derive(Debug, Clone, PartialEq)]
pub struct ShopChoice {
    /// Units bought (pool indices).
    pub buy: Vec<usize>,
    /// Expected placement, and how much worse than the best.
    pub placement: f64,
    pub behind: f64,
}

/// What a stage 1 shop decision needs besides the state.
pub struct Stage1Ctx<'a> {
    pub rules: &'a Rules,
    pub s1: &'a crate::stage1::Stage1Rules,
    pub model: &'a Model,
    pub ev: &'a crate::stage1::Eval,
    pub line: &'a [f64],
    pub policy: &'a crate::stage1::Policy,
    /// Components held (they become items later in every plan).
    pub components: u32,
}

/// Every set of buys from a stage 1 shop (`round`: 0 for 1-2's shop, 1 for
/// 1-3, 2 for 1-4), each scored by playing the rest of stage 1 with the
/// policy and then the best stage 2 plan, over the same `futures`.
pub fn decide_shop(ctx: &Stage1Ctx, pool: &Pool, player: &Player, shop: &[Option<usize>], round: u32, futures: u32, seed: u64) -> Vec<ShopChoice> {
    let slots: Vec<usize> = shop.iter().flatten().copied().collect();
    let mut seen: Vec<Vec<usize>> = Vec::new();
    let mut out = Vec::new();
    for mask in 0u32..(1 << slots.len()) {
        let mut buy: Vec<usize> = (0..slots.len()).filter(|i| mask & (1 << i) != 0).map(|i| slots[i]).collect();
        buy.sort_unstable();
        if seen.contains(&buy) {
            continue;
        }
        seen.push(buy.clone());
        let mut p = player.clone();
        let mut pl = pool.clone();
        if buy.iter().any(|&u| p.buy(ctx.rules, &mut pl, u).is_err()) {
            continue;
        }
        let mut total = 0.0;
        for f in 0..futures {
            let mut rng = Rng::new(seed.wrapping_add(f as u64 * 104_729));
            let (mut q, mut qpool) = (p.clone(), pl.clone());
            q.gold += crate::stage1::round_gold(ctx.s1, round, &mut rng);
            crate::stage1::finish_stage1(ctx.rules, ctx.s1, &mut qpool, &mut q, round + 1, &ctx.ev.power, ctx.line, ctx.policy, &mut rng);
            let start = Start { gold: q.gold, hp: ctx.rules.start_hp, level: q.level, strength: crate::stage1::board_strength(&q, ctx.ev), components: ctx.components };
            let fseed = seed.wrapping_add(f as u64 * 7_919 + 1);
            total += [Plan::WinStreak, Plan::LoseStreak, Plan::Flexible].iter().map(|&pl| evaluate(ctx.rules, ctx.model, start, pl, 6, fseed)).fold(f64::MAX, f64::min);
        }
        out.push(ShopChoice { buy, placement: total / futures as f64, behind: 0.0 });
    }
    out.sort_by(|a, b| a.placement.total_cmp(&b.placement));
    let best = out.first().map_or(0.0, |c| c.placement);
    for c in &mut out {
        c.behind = c.placement - best;
    }
    out
}

use crate::Rng;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Owned, UnitDef};

    fn setup() -> (Rules, Pool, Vec<f64>) {
        let r = Rules::set19();
        let units = (0..15).map(|i| UnitDef { name: format!("u{i}"), cost: 1, unlocked: true }).collect();
        let pool = Pool::new(&r, units);
        let power = vec![1.0; 15];
        (r, pool, power)
    }

    #[test]
    fn stage1_shop_prefers_pairs_and_strength() {
        let (r, pool, mut power) = setup();
        power[3] = 2.0; // a strong unit
        let m = Model::default().calibrated(&r);
        let ev = crate::stage1::Eval::plain(power.clone(), 3.0);
        let line = vec![0.0; power.len()];
        let ctx = Stage1Ctx { rules: &r, s1: &crate::stage1::Stage1Rules::default(), model: &m, ev: &ev, line: &line, policy: &crate::stage1::Policy::default(), components: 2 };
        let mut p = Player::new(&r);
        p.level = 2;
        p.gold = 3;
        p.units = vec![Owned { unit: 0, stars: 1 }, Owned { unit: 0, stars: 1 }];
        // The shop has the third copy (a 2-star), the strong unit and a filler.
        let shop = vec![Some(0), Some(3), Some(5), None, None];
        let c = decide_shop(&ctx, &pool, &p, &shop, 0, 40, 4);
        assert!(c.len() >= 4 && c.windows(2).all(|w| w[0].placement <= w[1].placement));
        assert!(c[0].buy.contains(&0), "completing the 2-star should be in the best buy: {:?}", c[0]);
        // Buying nothing is worse than the best.
        assert!(c.iter().find(|x| x.buy.is_empty()).unwrap().behind > 0.0);
    }

    #[test]
    fn options_are_ranked_and_consistent() {
        let (r, pool, power) = setup();
        let m = Model::default().calibrated(&r);
        let mut p = Player::new(&r);
        p.level = 3;
        p.xp = 2;
        p.gold = 9;
        p.units = vec![Owned { unit: 0, stars: 2 }, Owned { unit: 1, stars: 1 }, Owned { unit: 2, stars: 1 }];
        let kit = Kit { hp: 100, components: 2, slam_strength: 0.3 };
        let c = decide(&r, &m, &pool, &p, kit, &crate::stage1::Eval::plain(power.clone(), 3.0), 200, 1);
        assert!(!c.is_empty());
        assert_eq!(c[0].behind, 0.0);
        assert!(c.windows(2).all(|w| w[0].placement <= w[1].placement));
        // Selling reached the interest step (the sack may sell more).
        assert!(c.iter().filter(|x| !x.sold.is_empty() && !x.sack).all(|x| x.gold >= 10));
        // The sack sell-down exists only for the lose streak, and keeps the 2-star.
        assert!(c.iter().filter(|x| x.sack).all(|x| x.plan == Plan::LoseStreak && !x.sold.contains(&0)));
        assert!(c.iter().any(|x| x.sack && x.sold.len() == 2));
        // Buying XP took level 3 (2 XP) to 4.
        assert!(c.iter().filter(|x| x.buy_xp).all(|x| x.level == 4));
    }

    #[test]
    fn strong_openings_slam_and_streak_weak_ones_hold() {
        let (r, pool, power) = setup();
        let m = Model::default().calibrated(&r);
        // Strong: two 2-stars and a third unit, components in hand.
        let mut strong = Player::new(&r);
        strong.level = 3;
        strong.gold = 10;
        strong.units = vec![Owned { unit: 0, stars: 2 }, Owned { unit: 1, stars: 2 }, Owned { unit: 2, stars: 1 }];
        let kit = Kit { hp: 100, components: 2, slam_strength: 0.35 };
        let best = &decide(&r, &m, &pool, &strong, kit, &crate::stage1::Eval::plain(power.clone(), 3.0), 400, 2)[0];
        assert_eq!(best.plan, Plan::WinStreak, "{best:?}");
        // Slam or hold is a trade-off: with a big enough slam it slams.
        let big = Kit { slam_strength: 0.9, ..kit };
        let best_big = &decide(&r, &m, &pool, &strong, big, &crate::stage1::Eval::plain(power.clone(), 3.0), 400, 2)[0];
        assert_eq!(best_big.slams, 1, "{best_big:?}");
        // Whether sacking a weak opening pays depends on how much strength
        // banked gold buys later (to be fitted on VOD data). When later gold
        // is worth more, a weak opening sacks and a strong one still streaks.
        let mut weak = strong.clone();
        weak.units = vec![Owned { unit: 0, stars: 1 }, Owned { unit: 1, stars: 1 }];
        let rich = Model { per_gold: [0.02, 0.08, 0.09, 0.09], ..Model::default() }.calibrated(&r);
        // (With placeholder curves the sack is competitive for a weak
        // opening, not yet best: see PLAN §4.2.)
        let gap = |p: &Player, m: &Model| {
            let c = decide(&r, m, &pool, p, kit, &crate::stage1::Eval::plain(power.clone(), 3.0), 400, 2);
            c.iter().find(|x| x.plan == Plan::LoseStreak).unwrap().behind
        };
        assert!(gap(&weak, &rich) < 0.5, "{}", gap(&weak, &rich));
        assert!(gap(&strong, &rich) > gap(&weak, &rich) + 0.5);
        let best = &decide(&r, &rich, &pool, &strong, kit, &crate::stage1::Eval::plain(power.clone(), 3.0), 400, 2)[0];
        assert_eq!(best.plan, Plan::WinStreak, "{best:?}");
    }
}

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
    /// against a typical 2-1 board.
    pub slam_strength: f64,
}

/// One option at 2-1.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub plan: Plan,
    pub buy_xp: bool,
    /// Items slammed now (each uses two components).
    pub slams: u32,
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

/// Score every option at 2-1. `power` and `typical` are as for
/// `stage1::board_strength`.
#[allow(clippy::too_many_arguments)]
pub fn decide(rules: &Rules, model: &Model, pool: &Pool, player: &Player, kit: Kit, power: &[f64], typical: f64, futures: u32, seed: u64) -> Vec<Choice> {
    let mut out = Vec::new();
    for plan in [Plan::WinStreak, Plan::LoseStreak, Plan::Flexible] {
        for buy_xp in [false, true] {
            for slams in 0..=kit.components / 2 {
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
                    let strength = crate::stage1::board_strength(&p, power, typical) + slams as f64 * kit.slam_strength;
                    let start = Start { gold: p.gold, hp: kit.hp, level: p.level, strength, components: kit.components - slams * 2 };
                    out.push(Choice { plan, buy_xp, slams, sold, sack: sell_mode == 2, gold: p.gold, level: p.level, strength, placement: evaluate(rules, model, start, plan, futures, seed), behind: 0.0 });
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
    fn options_are_ranked_and_consistent() {
        let (r, pool, power) = setup();
        let m = Model::default().calibrated(&r);
        let mut p = Player::new(&r);
        p.level = 3;
        p.xp = 2;
        p.gold = 9;
        p.units = vec![Owned { unit: 0, stars: 2 }, Owned { unit: 1, stars: 1 }, Owned { unit: 2, stars: 1 }];
        let kit = Kit { hp: 100, components: 2, slam_strength: 0.3 };
        let c = decide(&r, &m, &pool, &p, kit, &power, 3.0, 200, 1);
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
        let best = &decide(&r, &m, &pool, &strong, kit, &power, 3.0, 400, 2)[0];
        assert_eq!(best.plan, Plan::WinStreak, "{best:?}");
        // Slam or hold is a trade-off: with a big enough slam it slams.
        let big = Kit { slam_strength: 0.9, ..kit };
        let best_big = &decide(&r, &m, &pool, &strong, big, &power, 3.0, 400, 2)[0];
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
            let c = decide(&r, m, &pool, p, kit, &power, 3.0, 400, 2);
            c.iter().find(|x| x.plan == Plan::LoseStreak).unwrap().behind
        };
        assert!(gap(&weak, &rich) < 0.5, "{}", gap(&weak, &rich));
        assert!(gap(&strong, &rich) > gap(&weak, &rich) + 0.5);
        let best = &decide(&r, &rich, &pool, &strong, kit, &power, 3.0, 400, 2)[0];
        assert_eq!(best.plan, Plan::WinStreak, "{best:?}");
    }
}

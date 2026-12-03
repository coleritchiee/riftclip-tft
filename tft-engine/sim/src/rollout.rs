//! The coarse forecast from 2-1 (PLAN §4, §4.1): a stage 2 plan is played
//! out round by round, then past 3-2 into stage 4, so what a plan costs in HP
//! shows up as early deaths and placements rather than only as gold at 3-2.
//!
//! Boards are a single "strength" number here (the engine's board scoring
//! feeds it). Two curves stand in for what will be fitted on VOD data:
//! - `Model::p_win`: the chance a board of some strength wins a round, against
//!   the lobby's typical strength then;
//! - `Model::strength_for_gold`: how much strength gold buys (rolling, levelling).
//!
//! Placement: a player knocked out places by how many of the other seven are
//! still alive then (the lobby's elimination curve); one alive at the end of
//! the forecast places by HP and strength.

use crate::{Outcome, Rng, Rules};

/// The plan for stage 2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plan {
    /// Play the strongest board; spend above interest to stay ahead.
    WinStreak,
    /// Field a minimal board through stage 2, bank gold, stabilise at 3-2.
    LoseStreak,
    /// Strong when it's cheap, otherwise save.
    Flexible,
    /// Never stabilise (a sanity test only: it must lose to every real plan).
    PermaSack,
}

/// Where a game stands at 2-1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Start {
    pub gold: u32,
    pub hp: i32,
    pub level: u8,
    /// Board strength at full effort, against a typical 2-1 board = 1.0.
    pub strength: f64,
    /// Components held (not slammed): each pair becomes an item that fits
    /// the final line when you stabilise.
    pub components: u32,
}

/// The curves to be fitted (PLAN §3.4); defaults are placeholders.
#[derive(Debug, Clone)]
pub struct Model {
    /// Typical lobby strength by stage (index 0 = stage 2).
    pub lobby: [f64; 4],
    /// How steeply strength over the lobby's turns into wins.
    pub steepness: f64,
    /// Strength bought per gold spent, by stage (index 0 = stage 2).
    pub per_gold: [f64; 4],
    /// Share of strength a deliberately weak (sack) board keeps.
    pub sack_share: f64,
    /// Chance another player is knocked out by each round index past 3-2 (the lobby's
    /// elimination curve), as expected players out so far, by round after 3-2.
    pub others_out: Vec<f64>,
    /// Strength an item made later (on the right carry, for the right line)
    /// adds when you stabilise, against a typical stage 3 board.
    pub item_later: f64,
    /// What a typical player has at the end of the forecast: HP, and strength
    /// bought on top of the lobby's natural growth. The end placement is
    /// measured against these, so a typical opening averages about 4.5.
    pub end_hp: f64,
    pub end_bought: f64,
    /// Share of the opening's edge left each stage later.
    pub carry: f64,
    /// Gold a win-streaker keeps back in stage 2 (the rest goes to staying ahead).
    pub streak_keep: u32,
    /// Strength from carousel priority, per stage 2 loss (picking earlier at 2-4).
    pub carousel: f64,
}

impl Default for Model {
    fn default() -> Model {
        Model {
            lobby: [1.0, 1.9, 3.0, 4.2],
            steepness: 3.0,
            per_gold: [0.02, 0.03, 0.035, 0.035],
            sack_share: 0.35,
            // Rounds after 3-2 up to 4-7: others out by then (a 7-player lobby).
            others_out: vec![0.0, 0.0, 0.1, 0.2, 0.4, 0.6, 0.9, 1.2, 1.6, 2.0, 2.4, 2.8, 3.2],
            item_later: 0.45,
            end_hp: 55.0,
            end_bought: 2.0,
            carry: 0.5,
            streak_keep: 10,
            carousel: 0.12,
        }
    }
}

impl Model {
    pub fn p_win(&self, strength: f64, stage: u8) -> f64 {
        let lobby = self.lobby[(stage.clamp(2, 5) - 2) as usize];
        1.0 / (1.0 + (-(strength / lobby - 1.0) * self.steepness * 2.0).exp())
    }

    pub fn strength_for_gold(&self, gold: u32, stage: u8) -> f64 {
        gold as f64 * self.per_gold[(stage.clamp(2, 5) - 2) as usize]
    }
}

/// The rounds forecast: stage 2's PvP rounds, then 3-1 to 4-6 (PvP only).
fn schedule() -> Vec<(u8, u8)> {
    let mut v = vec![(2, 1), (2, 2), (2, 3), (2, 5), (2, 6)];
    for s in 3..=4u8 {
        for r in 1..=6u8 {
            if r != 4 {
                v.push((s, r));
            }
        }
    }
    v
}

/// How a future ended: knocked out (with the placement), or still in with
/// HP and strength bought.
enum End {
    Out(f64),
    In { hp: i32, bought: f64 },
}

/// One played-out future: the placement it ends in (1-8).
pub fn play(rules: &Rules, model: &Model, start: Start, plan: Plan, rng: &mut Rng) -> f64 {
    match play_out(rules, model, start, plan, rng) {
        End::Out(place) => place,
        End::In { hp, bought } => {
            let natural = model.lobby[2] * (1.0 + (start.strength - 1.0) * model.carry.powi(2));
            let strength_edge = (natural + bought) / (model.lobby[2] + model.end_bought) - 1.0;
            // An S-curve onto 1..8 (not a hard limit), so better positions always rank better.
            let score = (hp as f64 - model.end_hp) / 20.0 + strength_edge * 2.0;
            1.0 + 7.0 / (1.0 + score.exp())
        }
    }
}

fn play_out(rules: &Rules, model: &Model, start: Start, plan: Plan, rng: &mut Rng) -> End {
    let (mut gold, mut hp, mut streak) = (start.gold, start.hp, 0i32);
    // Strength grows naturally (levels, units found) with the lobby; spending
    // adds on top.
    let mut bought = 0.0;
    let mut held = start.components;
    let mut losses2 = 0u32;
    let mut carousel_done = false;
    let rounds = schedule();
    for (i, &(stage, round)) in rounds.iter().enumerate() {
        // The opening's edge (or deficit) fades as boards get replaced: it
        // halves each stage (`carry`), and later strength comes from gold.
        let carry = model.carry.powi((stage - 2) as i32);
        let natural = model.lobby[(stage - 2) as usize] * (1.0 + (start.strength - 1.0) * carry);
        let in_stage2 = stage == 2;
        // How much to spend this round.
        let keep_interest = (gold / rules.interest_step).min(rules.interest_max) * rules.interest_step;
        let spend = match plan {
            Plan::WinStreak => {
                // Staying ahead costs: levelling and rolling, keeping only a
                // small interest step.
                if in_stage2 {
                    gold.saturating_sub(keep_interest.min(model.streak_keep))
                } else {
                    stabilise(gold, hp, keep_interest)
                }
            }
            Plan::LoseStreak => {
                if in_stage2 {
                    0
                } else {
                    stabilise(gold, hp, keep_interest)
                }
            }
            Plan::Flexible => {
                if in_stage2 {
                    gold.saturating_sub(keep_interest.max(10))
                } else {
                    stabilise(gold, hp, keep_interest)
                }
            }
            Plan::PermaSack => 0,
        };
        gold -= spend;
        bought += model.strength_for_gold(spend, stage);
        // Held components become items when you commit to a line (out of
        // stage 2), worth more than a slam then.
        if !in_stage2 && !carousel_done {
            // The 2-4 carousel: those who lost more pick first.
            bought += model.carousel * losses2 as f64;
            carousel_done = true;
        }
        if !in_stage2 && plan != Plan::PermaSack && held >= 2 {
            bought += (held / 2) as f64 * model.item_later;
            held %= 2;
        }
        let fielded = match plan {
            Plan::LoseStreak if in_stage2 => natural * model.sack_share,
            Plan::PermaSack => natural * model.sack_share,
            _ => natural + bought,
        };
        let won = rng.chance(model.p_win(fielded, stage));
        if in_stage2 && !won {
            losses2 += 1;
        }
        let outcome = if won { Outcome::Win } else { Outcome::Loss(1 + rng.below(4) as u32 + (stage as u32 - 2)) };
        // Income and damage through the rules.
        let mut p = crate::Player { gold, level: start.level, xp: 0, hp, streak, units: Vec::new() };
        p.end_round(rules, stage, outcome);
        gold = p.gold;
        hp = p.hp;
        streak = p.streak;
        if hp <= 0 {
            // Knocked out: placed by how many others are still in.
            let after = i.saturating_sub(5);
            let out = model.others_out.get(after).copied().unwrap_or(*model.others_out.last().unwrap());
            return End::Out((8.0 - out).max(1.0));
        }
        let _ = round;
    }
    End::In { hp, bought }
}

impl Model {
    /// The model with its end-of-forecast midpoint (HP and strength bought)
    /// taken from a typical opening (strength 1.0, 10 gold, full HP, two
    /// components, flexible), so a typical opening places mid-table.
    pub fn calibrated(mut self, rules: &Rules) -> Model {
        let typical = Start { gold: 10, hp: rules.start_hp, level: 3, strength: 1.0, components: 2 };
        let (mut hp, mut bought, mut n) = (0.0, 0.0, 0.0);
        for i in 0..2000u64 {
            if let End::In { hp: h, bought: b } = play_out(rules, &self, typical, Plan::Flexible, &mut Rng::new(i * 31 + 7)) {
                hp += h as f64;
                bought += b;
                n += 1.0;
            }
        }
        if n > 0.0 {
            self.end_hp = hp / n;
            self.end_bought = bought / n;
        }
        self
    }
}

/// Gold to spend after stage 2 to stop losing: more the lower HP is.
fn stabilise(gold: u32, hp: i32, keep_interest: u32) -> u32 {
    match hp {
        ..=30 => gold,
        31..=50 => gold.saturating_sub(10),
        _ => gold.saturating_sub(keep_interest.max(30)),
    }
}

/// A plan's expected placement over `n` sampled futures (common random
/// numbers: the same seeds for every plan).
pub fn evaluate(rules: &Rules, model: &Model, start: Start, plan: Plan, n: u32, seed: u64) -> f64 {
    (0..n).map(|i| play(rules, model, start, plan, &mut Rng::new(seed.wrapping_add(i as u64 * 7919)))).sum::<f64>() / n as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// PLAN §4.1: a permanent sack must place worse than every real plan in
    /// at least 95% of starting states.
    #[test]
    fn perma_sack_never_wins() {
        let r = Rules::set19();
        let m = Model::default().calibrated(&r);
        let mut rng = Rng::new(11);
        let mut fails = 0;
        let n = 200;
        for i in 0..n {
            let start = Start { gold: 4 + rng.below(16) as u32, hp: 70 + rng.below(31) as i32, level: 3 + rng.below(2) as u8, strength: 0.6 + (rng.below(80) as f64) / 100.0, components: rng.below(4) as u32 };
            let sack = evaluate(&r, &m, start, Plan::PermaSack, 150, i);
            let best = [Plan::WinStreak, Plan::LoseStreak, Plan::Flexible].iter().map(|&p| evaluate(&r, &m, start, p, 150, i)).fold(f64::MAX, f64::min);
            if sack <= best {
                fails += 1;
            }
        }
        assert!(fails * 100 <= n * 5, "perma sack won in {fails} of {n} starts");
    }

    #[test]
    fn strong_boards_streak_weak_boards_sack() {
        let r = Rules::set19();
        let m = Model::default().calibrated(&r);
        let ev = |s: Start, p| evaluate(&r, &m, s, p, 600, 3);
        // A strong opening: win-streaking beats sacking.
        let strong = Start { gold: 10, hp: 100, level: 4, strength: 1.5, components: 0 };
        assert!(ev(strong, Plan::WinStreak) < ev(strong, Plan::LoseStreak), "{} vs {}", ev(strong, Plan::WinStreak), ev(strong, Plan::LoseStreak));
        // A weak one at full HP: sacking stage 2 is at least competitive with forcing a win streak.
        let weak = Start { gold: 10, hp: 100, level: 3, strength: 0.6, components: 0 };
        assert!(ev(weak, Plan::LoseStreak) <= ev(weak, Plan::WinStreak) + 0.15, "{} vs {}", ev(weak, Plan::LoseStreak), ev(weak, Plan::WinStreak));
        // Sacking gets worse as HP at 2-1 drops (PLAN §4.1).
        let low = Start { hp: 55, ..weak };
        assert!(ev(low, Plan::LoseStreak) > ev(weak, Plan::LoseStreak) + 0.3);
    }

    #[test]
    fn a_typical_opening_places_mid_table() {
        let r = Rules::set19();
        let m = Model::default().calibrated(&r);
        let typical = Start { gold: 10, hp: 100, level: 3, strength: 1.0, components: 2 };
        let best = [Plan::WinStreak, Plan::LoseStreak, Plan::Flexible].iter().map(|&p| evaluate(&r, &m, typical, p, 800, 9)).fold(f64::MAX, f64::min);
        assert!((3.6..=5.2).contains(&best), "typical opening's best plan places {best}");
    }

    #[test]
    fn forecasts_are_reproducible_and_in_range() {
        let r = Rules::set19();
        let m = Model::default().calibrated(&r);
        let s = Start { gold: 8, hp: 100, level: 3, strength: 1.0, components: 0 };
        let a = evaluate(&r, &m, s, Plan::Flexible, 300, 5);
        assert_eq!(a, evaluate(&r, &m, s, Plan::Flexible, 300, 5));
        assert!((1.0..=8.0).contains(&a));
        assert!((m.p_win(1.0, 2) - 0.5).abs() < 1e-9);
    }
}

#[cfg(test)]
mod calibrate {
    use super::*;
    /// Prints plan values for a few openings (run with --nocapture).
    #[test]
    fn print_plan_values() {
        let r = Rules::set19();
        let m = Model::default().calibrated(&r);
        for (name, s) in [("typical", Start { gold: 10, hp: 100, level: 3, strength: 1.0, components: 2 }), ("strong", Start { gold: 10, hp: 100, level: 3, strength: 1.5, components: 2 }), ("weak", Start { gold: 10, hp: 100, level: 3, strength: 0.65, components: 2 })] {
            let v: Vec<String> = [Plan::WinStreak, Plan::LoseStreak, Plan::Flexible, Plan::PermaSack].iter().map(|&p| format!("{p:?} {:.2}", evaluate(&r, &m, s, p, 800, 9))).collect();
            println!("{name}: {}", v.join(" | "));
        }
    }
}

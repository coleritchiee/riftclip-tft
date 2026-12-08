//! Fitting the forecast's curves on VOD data (PLAN phase 4).
//!
//! From each read game: its stage 2 board (the opener's units, scored with
//! the same unit power as the simulator) and the stage 2 rounds it won and
//! lost (from the streak). A logistic fit of win against strength gives the
//! stage 2 win curve; its midpoint is the lobby's typical strength, its
//! slope the steepness. And games' real placements by early streak (win,
//! loss, mixed) check the plans' forecasts.

use crate::rollout::Model;

/// One stage 2 round: the board's strength (typical 2-1 board = 1.0) and
/// whether it won.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoundObs {
    pub strength: f64,
    pub won: bool,
}

/// A fitted logistic `p = 1 / (1 + exp(-slope * (strength - mid)))`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WinCurve {
    pub mid: f64,
    pub slope: f64,
    pub n: usize,
    /// Average log loss on the data (lower is better; 0.693 is a coin flip).
    pub log_loss: f64,
}

/// Fit the win curve by Newton's method (two parameters, a handful of steps).
pub fn fit_win_curve(obs: &[RoundObs]) -> Option<WinCurve> {
    if obs.len() < 20 || obs.iter().all(|o| o.won) || obs.iter().all(|o| !o.won) {
        return None;
    }
    // Parameters a + b x, from a = 0, b = 1 (x = strength).
    let (mut a, mut b) = (0.0f64, 1.0f64);
    for _ in 0..50 {
        let (mut ga, mut gb, mut haa, mut hab, mut hbb) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for o in obs {
            let p = 1.0 / (1.0 + (-(a + b * o.strength)).exp());
            let y = if o.won { 1.0 } else { 0.0 };
            let w = p * (1.0 - p);
            ga += y - p;
            gb += (y - p) * o.strength;
            haa += w;
            hab += w * o.strength;
            hbb += w * o.strength * o.strength;
        }
        // A little ridge for stability.
        haa += 1e-6;
        hbb += 1e-6;
        let det = haa * hbb - hab * hab;
        if det.abs() < 1e-12 {
            break;
        }
        let da = (hbb * ga - hab * gb) / det;
        let db = (haa * gb - hab * ga) / det;
        a += da;
        b += db;
        if da.abs() + db.abs() < 1e-9 {
            break;
        }
    }
    if b <= 0.0 {
        return None;
    }
    let log_loss = obs
        .iter()
        .map(|o| {
            let p = (1.0 / (1.0 + (-(a + b * o.strength)).exp())).clamp(1e-9, 1.0 - 1e-9);
            -(if o.won { p.ln() } else { (1.0 - p).ln() })
        })
        .sum::<f64>()
        / obs.len() as f64;
    Some(WinCurve { mid: -a / b, slope: b, n: obs.len(), log_loss })
}

impl WinCurve {
    /// Put the fitted stage 2 curve into the model. `Model::p_win` is
    /// sigmoid((s / lobby - 1) * steepness * 2), so lobby = mid and
    /// steepness = slope * mid / 2. Later stages keep their ratio to stage 2.
    pub fn apply(&self, mut m: Model) -> Model {
        let scale = self.mid / m.lobby[0];
        for l in &mut m.lobby {
            *l *= scale;
        }
        m.steepness = self.slope * self.mid / 2.0;
        m
    }
}

/// How much of the opening's edge is left in stage 3: the stage 2 board's
/// strength predicts its stage 3 rounds less steeply than its stage 2 ones.
/// The model's stage 3 win chance with an opening of strength s is
/// sigmoid(steepness · 2 · (s − 1) · carry), and stage 2's the same without
/// `carry`, so carry = stage 3 slope / stage 2 slope (both against the stage
/// 2 board). Clamped to 0..1.
pub fn fit_carry(stage2: &[RoundObs], stage3: &[RoundObs]) -> Option<f64> {
    // Both curves need enough rounds (and both results) to say anything.
    let (a, b) = (fit_win_curve(stage2)?, fit_win_curve(stage3)?);
    Some((b.slope / a.slope).clamp(0.0, 1.0))
}

/// Gold spent between the first and last gold readings of stages 2 and 3:
/// what income would have brought (base income, interest on the gold held,
/// streak gold and win gold, by the round results read) minus the change in
/// gold seen. None without two readings.
pub fn gold_spent(rules: &crate::Rules, gold: &[((u8, u8), u32)], rounds: &[(u8, u8, bool)]) -> Option<f64> {
    let readings: Vec<&((u8, u8), u32)> = gold.iter().filter(|(s, _)| (2..=3).contains(&s.0)).collect();
    let (first, last) = (readings.first()?, readings.last()?);
    if first.0 >= last.0 {
        return None;
    }
    // Income over the rounds in between, from the gold held at each reading.
    let mut income = 0.0;
    let mut streak = 0i32;
    for &&(at, g) in readings.iter().take(readings.len() - 1) {
        let r = rounds.iter().find(|r| (r.0, r.1) > at);
        if let Some(&(_, _, won)) = r {
            streak = if won { streak.max(0) + 1 } else { streak.min(0) - 1 };
            income += (rules.base_income + rules.interest(g) + rules.streak_bonus(streak) + if won { rules.win_gold } else { 0 }) as f64;
        } else {
            income += (rules.base_income + rules.interest(g)) as f64;
        }
    }
    Some((first.1 as f64 + income - last.1 as f64).max(0.0))
}

/// Strength gold buys in stage 3 (`Model::per_gold` for stages 3-4): over
/// games of (stage 2 board, stage 3 board, gold spent), the strength the
/// stage 3 board has beyond what the opening would have grown into on its
/// own (lobby growth with the opening's edge carried), against gold spent,
/// as a line through zero. Boards are scored at 1★ (stars aren't read), so
/// this comes out low until they are.
pub fn fit_per_gold(games: &[(f64, f64, f64)], lobby3: f64, carry: f64) -> Option<f64> {
    let (mut xy, mut xx) = (0.0, 0.0);
    let mut n = 0;
    for &(s2, s3, spent) in games {
        if spent <= 0.0 {
            continue;
        }
        let natural = lobby3 * (1.0 + (s2 - 1.0) * carry);
        xy += spent * (s3 - natural);
        xx += spent * spent;
        n += 1;
    }
    (n >= 20 && xx > 0.0).then(|| (xy / xx).max(0.0))
}

/// Real placements by early streak (from VOD games with a placement read).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StreakPlacements {
    /// (games, average placement) for win streaks, loss streaks, mixed.
    pub win: (u32, f64),
    pub loss: (u32, f64),
    pub mixed: (u32, f64),
}

pub fn placements_by_streak(games: &[(Option<&str>, u32)]) -> StreakPlacements {
    let avg = |k: &str| {
        let v: Vec<u32> = games.iter().filter(|(s, _)| *s == Some(k)).map(|(_, p)| *p).collect();
        (v.len() as u32, if v.is_empty() { 0.0 } else { v.iter().sum::<u32>() as f64 / v.len() as f64 })
    };
    StreakPlacements { win: avg("win"), loss: avg("loss"), mixed: avg("mixed") }
}

/// HP after the rounds read (stage, round, won), from the damage rules: each
/// loss costs the stage's base damage plus the enemy units typically left
/// alive then (two in stage 2, three later). An estimate until HP is read
/// from the screen.
pub fn estimate_hp(rules: &crate::Rules, rounds: &[(u8, u8, bool)]) -> i32 {
    let mut hp = rules.start_hp;
    for &(stage, _, won) in rounds {
        if !won {
            let left = if stage <= 2 { 2 } else { 3 };
            hp -= rules.loss_damage(stage, left) as i32;
        }
    }
    hp
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Rng;

    #[test]
    fn recovers_a_known_curve() {
        // True curve: mid 1.2, slope 4.
        let mut rng = Rng::new(5);
        let obs: Vec<RoundObs> = (0..4000)
            .map(|_| {
                let s = 0.4 + rng.below(1600) as f64 / 1000.0;
                let p = 1.0 / (1.0 + (-(4.0 * (s - 1.2))).exp());
                RoundObs { strength: s, won: rng.chance(p) }
            })
            .collect();
        let c = fit_win_curve(&obs).unwrap();
        assert!((c.mid - 1.2).abs() < 0.05 && (c.slope - 4.0).abs() < 0.4, "{c:?}");
        assert!(c.log_loss < 0.69);
        // Into the model: p_win at the midpoint is a coin flip.
        let m = c.apply(Model::default());
        assert!((m.p_win(c.mid, 2) - 0.5).abs() < 1e-9);
        assert!((m.p_win(1.6, 2) - 1.0 / (1.0 + (-(c.slope * (1.6 - c.mid))).exp())).abs() < 1e-9);
        // Too little or one-sided data: no fit.
        assert!(fit_win_curve(&obs[..10]).is_none());
        assert!(fit_win_curve(&[RoundObs { strength: 1.0, won: true }; 50]).is_none());
    }

    #[test]
    fn hp_from_round_results() {
        let r = crate::Rules::set19();
        // Five stage 2 losses (2 + 2 each), one stage 3 loss (6 + 3).
        let rounds = vec![(2, 1, false), (2, 2, false), (2, 3, false), (2, 5, false), (2, 6, false), (3, 1, false), (3, 2, true)];
        assert_eq!(estimate_hp(&r, &rounds), 100 - 5 * 4 - 9);
        assert_eq!(estimate_hp(&r, &[]), 100);
    }

    #[test]
    fn carry_from_two_stages() {
        // Stage 2: slope 4 around 1.0; stage 3: slope 1.6 (40% carried).
        let mut rng = Rng::new(9);
        let mut gen = |slope: f64| -> Vec<RoundObs> {
            (0..5000)
                .map(|_| {
                    let s = 0.4 + rng.below(1200) as f64 / 1000.0;
                    RoundObs { strength: s, won: rng.chance(1.0 / (1.0 + (-(slope * (s - 1.0))).exp())) }
                })
                .collect()
        };
        let (s2, s3) = (gen(4.0), gen(1.6));
        let c = fit_carry(&s2, &s3).unwrap();
        assert!((c - 0.4).abs() < 0.08, "{c}");
        // No stage 3 rounds: no answer (not "nothing carries").
        assert_eq!(fit_carry(&s2, &[]), None);
    }

    #[test]
    fn gold_spending_and_its_strength() {
        let r = crate::Rules::set19();
        // 10 gold at 2-1; won 2-2 (income 5 + 1 interest + 1 win); 3 gold at 2-2:
        // spent 10 + 7 - 3 = 14.
        let spent = gold_spent(&r, &[((2, 1), 10), ((2, 2), 3)], &[(2, 2, true)]).unwrap();
        assert_eq!(spent, 14.0);
        assert!(gold_spent(&r, &[((2, 1), 10)], &[]).is_none());
        // Strength bought is 0.03 per gold, on top of lobby growth.
        let mut rng = Rng::new(2);
        let games: Vec<(f64, f64, f64)> = (0..200)
            .map(|_| {
                let s2 = 0.6 + rng.below(800) as f64 / 1000.0;
                let spent = 10.0 + rng.below(40) as f64;
                let s3 = 1.9 * (1.0 + (s2 - 1.0) * 0.5) + 0.03 * spent + (rng.below(100) as f64 - 50.0) / 1000.0;
                (s2, s3, spent)
            })
            .collect();
        let pg = fit_per_gold(&games, 1.9, 0.5).unwrap();
        assert!((pg - 0.03).abs() < 0.004, "{pg}");
        assert!(fit_per_gold(&games[..5], 1.9, 0.5).is_none());
    }

    #[test]
    fn placements_split_by_streak() {
        let g = [(Some("win"), 2), (Some("win"), 4), (Some("loss"), 5), (None, 1), (Some("mixed"), 6)];
        let p = placements_by_streak(&g);
        assert_eq!((p.win, p.loss.0, p.mixed.0), ((2, 3.0), 1, 1));
    }
}

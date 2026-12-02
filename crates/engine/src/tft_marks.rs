//! Timeline marks in Teamfight Tactics from the player's own key presses,
//! since nothing is read from the game: D (reroll the shop) pressed several
//! times in a row is a roll-down, F (buy experience) pressed more than once in
//! a row is a level push. Clicking the shop's buttons is not seen.

/// TFT's default keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TftKey {
    /// D: reroll the shop.
    Reroll,
    /// F: buy experience.
    BuyXp,
}

/// Presses at most this far apart belong to the same burst.
const GAP_SECS: f64 = 4.0;
/// Rerolls in one burst that make a roll-down.
const MIN_REROLLS: usize = 3;
/// XP buys in one burst worth marking.
const MIN_XP_BUYS: usize = 2;

#[derive(Debug, Default)]
pub struct KeyMarks {
    rerolls: Vec<f64>,
    xp: Vec<f64>,
}

impl KeyMarks {
    /// A key went down at `at` seconds into the recording.
    pub fn press(&mut self, key: TftKey, at: f64) {
        match key {
            TftKey::Reroll => self.rerolls.push(at),
            TftKey::BuyXp => self.xp.push(at),
        }
    }

    /// Bursts that ended by `now` (or all of them with `now` = infinity), as
    /// (recording time of the first press, detail).
    pub fn take_finished(&mut self, now: f64) -> Vec<(f64, String)> {
        let mut out = Vec::new();
        for (presses, min, label) in [(&mut self.rerolls, MIN_REROLLS, "Roll down"), (&mut self.xp, MIN_XP_BUYS, "Bought XP")] {
            let Some(&last) = presses.last() else { continue };
            if now - last <= GAP_SECS {
                continue; // still going
            }
            let mut start = 0;
            for i in 1..=presses.len() {
                if i == presses.len() || presses[i] - presses[i - 1] > GAP_SECS {
                    let n = i - start;
                    if n >= min {
                        let what = if label == "Roll down" { "rerolls" } else { "times" };
                        out.push((presses[start], format!("{label} ({n} {what})")));
                    }
                    start = i;
                }
            }
            presses.clear();
        }
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bursts_of_rerolls_are_roll_downs() {
        let mut k = KeyMarks::default();
        for t in [100.0, 100.5, 101.0, 102.2, 103.0] {
            k.press(TftKey::Reroll, t);
        }
        assert!(k.take_finished(105.0).is_empty(), "less than 4 s since the last press");
        assert_eq!(k.take_finished(108.0), vec![(100.0, "Roll down (5 rerolls)".to_string())]);
        assert!(k.take_finished(200.0).is_empty(), "reported once");
    }

    #[test]
    fn single_presses_are_not_marked() {
        let mut k = KeyMarks::default();
        k.press(TftKey::Reroll, 10.0);
        k.press(TftKey::Reroll, 30.0);
        k.press(TftKey::BuyXp, 50.0);
        assert!(k.take_finished(100.0).is_empty());
    }

    #[test]
    fn separate_bursts_and_xp() {
        let mut k = KeyMarks::default();
        for t in [10.0, 11.0, 12.0, 40.0, 40.5, 41.0, 41.5] {
            k.press(TftKey::Reroll, t);
        }
        k.press(TftKey::BuyXp, 38.0);
        k.press(TftKey::BuyXp, 38.4);
        assert_eq!(
            k.take_finished(f64::INFINITY),
            vec![(10.0, "Roll down (3 rerolls)".into()), (38.0, "Bought XP (2 times)".into()), (40.0, "Roll down (4 rerolls)".into())]
        );
    }
}

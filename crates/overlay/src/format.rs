//! Text and colour helpers for the panels.

use eframe::egui::Color32;

// The library window's Frost Glass palette.
pub const GOOD: Color32 = Color32::from_rgb(111, 214, 166);
pub const BAD: Color32 = Color32::from_rgb(242, 128, 140);
pub const NEUTRAL: Color32 = Color32::from_rgb(201, 210, 218);
pub const DIM: Color32 = Color32::from_rgb(154, 168, 181);
/// Primary text.
pub const INK: Color32 = Color32::from_rgb(238, 243, 247);
/// The one accent: marks you.
pub const FROST: Color32 = Color32::from_rgb(158, 223, 251);

/// "+1.2k", "-350", "0".
/// "M7 · 245k" for a champion mastery; empty when unknown.
pub fn mastery(level: i64, points: i64) -> String {
    if level <= 0 && points <= 0 {
        return String::new();
    }
    let pts = if points >= 1_000_000 {
        format!("{:.1}M", points as f64 / 1e6)
    } else if points >= 1000 {
        format!("{}k", points / 1000)
    } else {
        points.to_string()
    };
    format!("M{level} · {pts}")
}

pub fn gold_diff(diff: i64) -> String {
    let sign = match diff {
        d if d > 0 => "+",
        d if d < 0 => "-",
        _ => "",
    };
    let abs = diff.unsigned_abs();
    if abs >= 1000 {
        format!("{sign}{}.{}k", abs / 1000, abs % 1000 / 100)
    } else {
        format!("{sign}{abs}")
    }
}

pub fn diff_color(diff: i64) -> Color32 {
    match diff {
        d if d > 0 => GOOD,
        d if d < 0 => BAD,
        _ => NEUTRAL,
    }
}

pub fn tier_color(tier: &str) -> Color32 {
    match tier {
        "IRON" => Color32::from_rgb(130, 120, 118),
        "BRONZE" => Color32::from_rgb(176, 124, 92),
        "SILVER" => Color32::from_rgb(170, 182, 192),
        "GOLD" => Color32::from_rgb(226, 184, 92),
        "PLATINUM" => Color32::from_rgb(92, 196, 190),
        "EMERALD" => Color32::from_rgb(70, 200, 120),
        "DIAMOND" => Color32::from_rgb(130, 160, 250),
        "MASTER" => Color32::from_rgb(190, 120, 230),
        "GRANDMASTER" => Color32::from_rgb(236, 96, 96),
        "CHALLENGER" => Color32::from_rgb(120, 220, 250),
        _ => DIM,
    }
}

/// "60% (50)" when the win rate is known, "393 wins" when only wins are,
/// and "" for a player with no ranked games.
pub fn win_rate(rate: Option<f32>, games: u32, wins: u32) -> String {
    match rate {
        Some(r) if games > 0 => format!("{r:.0}% ({games})"),
        _ if wins > 0 => format!("{wins} wins"),
        _ => String::new(),
    }
}

pub fn win_rate_color(rate: Option<f32>) -> Color32 {
    match rate {
        Some(r) if r >= 55.0 => GOOD,
        Some(r) if r < 45.0 => BAD,
        _ => NEUTRAL,
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn mastery_text() {
        assert_eq!(mastery(7, 245_123), "M7 · 245k");
        assert_eq!(mastery(10, 1_340_000), "M10 · 1.3M");
        assert_eq!(mastery(2, 900), "M2 · 900");
        assert_eq!(mastery(0, 0), "");
    }

    use super::*;

    #[test]
    fn gold_text() {
        assert_eq!(gold_diff(0), "0");
        assert_eq!(gold_diff(333), "+333");
        assert_eq!(gold_diff(-350), "-350");
        assert_eq!(gold_diff(1250), "+1.2k");
        assert_eq!(gold_diff(-12_980), "-12.9k");
        assert_eq!(gold_diff(1000), "+1.0k");
    }

    #[test]
    fn colours_and_labels() {
        assert_eq!(diff_color(5), GOOD);
        assert_eq!(diff_color(-5), BAD);
        assert_eq!(diff_color(0), NEUTRAL);
        assert_eq!(tier_color(""), DIM);
        assert_ne!(tier_color("GOLD"), DIM);
        assert_eq!(win_rate(Some(59.6), 50, 30), "60% (50)");
        assert_eq!(win_rate(None, 393, 393), "393 wins");
        assert_eq!(win_rate(None, 0, 0), "");
        assert_eq!(win_rate_color(Some(60.0)), GOOD);
        assert_eq!(win_rate_color(Some(40.0)), BAD);
        assert_eq!(win_rate_color(Some(50.0)), NEUTRAL);
    }
}

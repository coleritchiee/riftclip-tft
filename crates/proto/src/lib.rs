//! Messages the app sends to the overlay process, one JSON object per line on
//! the overlay's standard input.

use serde::{Deserialize, Serialize};

/// Raised whenever the messages change, so the app can tell when
/// `riftclip-overlay` was built from older code (`riftclip-overlay --protocol`
/// prints it).
pub const PROTOCOL: u32 = 9;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Message {
    /// Replace the rank panel's rows.
    Ranks { rows: Vec<RankRow> },
    /// Ranked emblem images: (tier as in `RankRow::tier`, PNG file path).
    Emblems { files: Vec<(String, String)> },
    /// Replace the gold panel's contents.
    Gold(Gold),
    /// Which panels are visible. With both off the overlay window is hidden.
    Show { ranks: bool, gold: bool },
    /// Everyone's live numbers from the game, for the in-game page.
    Live(Live),
    /// Open or close the in-game page (its hotkey was pressed).
    TogglePage,
    /// Panel placement: top-left corners as fractions of the screen, a size
    /// factor, and where the scoreboard's rows are for the gold numbers.
    Config {
        ranks_pos: (f32, f32),
        gold_pos: (f32, f32),
        scale: f32,
        #[serde(default)]
        scoreboard: Scoreboard,
    },
    /// TFT's shop: the five cards, which hold a tagged unit (framed), and
    /// whether to outline every card (to line the cards up in Settings).
    Shop {
        slots: Vec<ShopSlot>,
        #[serde(default)]
        outline: bool,
    },
}

/// One shop card, as fractions of the screen.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ShopSlot {
    /// x, y, width, height.
    pub rect: (f32, f32, f32, f32),
    pub tagged: bool,
    /// The unit read there, if any.
    pub name: String,
}

/// Where the gold numbers go on League's Tab scoreboard, as fractions of the
/// screen: the horizontal centre between the two teams, the vertical centre
/// of the first (top lane) row, the distance between rows, and where the
/// team total goes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Scoreboard {
    pub x: f32,
    pub first_row: f32,
    pub row_step: f32,
    pub total_y: f32,
}

impl Default for Scoreboard {
    fn default() -> Self {
        Scoreboard { x: 0.5, first_row: 0.315, row_step: 0.066, total_y: 0.26 }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RankRow {
    /// True for the local player's team.
    pub ally: bool,
    pub is_me: bool,
    pub name: String,
    /// May be empty on the loading screen.
    pub champion: String,
    /// Ready-to-show text such as "Gold II 45 LP" or "Unranked"; empty if unknown.
    pub rank: String,
    /// "IRON" … "CHALLENGER" or empty; used for colouring.
    pub tier: String,
    /// Ranked win rate in percent; `None` when losses are not known.
    pub win_rate: Option<f32>,
    /// Ranked games played; only meaningful together with `win_rate`.
    pub games: u32,
    /// Ranked wins, known for every ranked player.
    pub wins: u32,
    /// Mastery of the champion played (0 when unknown).
    pub mastery_level: i64,
    pub mastery_points: i64,
    /// The player's op.gg page; empty without a full Riot ID.
    pub opgg: String,
    /// Account (summoner) level; 0 when unknown.
    pub account_level: u32,
    /// Profile icon id (its image arrives as emblem "ICON:<id>"); 0 when unknown.
    pub profile_icon: u32,
}

/// The live game, as the in-game page shows it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Live {
    /// Seconds since the game started.
    pub game_time: f64,
    pub players: Vec<LivePlayer>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LivePlayer {
    /// True for the local player's team.
    pub ally: bool,
    pub is_me: bool,
    /// Riot ID game name, or the summoner name.
    pub name: String,
    pub champion: String,
    /// "TOP", "JUNGLE", "MIDDLE", "BOTTOM", "UTILITY" or empty.
    pub position: String,
    pub level: u32,
    pub kills: u32,
    pub deaths: u32,
    pub assists: u32,
    pub cs: u32,
    /// What their items cost.
    pub item_gold: u32,
    pub dead: bool,
    /// Item names, in inventory order.
    pub items: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Gold {
    pub lanes: Vec<GoldLane>,
    /// My team's item gold minus the enemy team's.
    pub team_diff: i64,
    /// My lane against par (Summoner Select), when known.
    #[serde(default)]
    pub par: Option<LanePar>,
}

/// Where my lane stands against my champion's par at this minute.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LanePar {
    /// Scoreboard row of my lane.
    pub row: u32,
    /// The lead my champion needs now to be a coin flip.
    pub par: i64,
    /// Win chance at my current lane lead, 0 to 100.
    pub win_pct: f32,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GoldLane {
    /// "TOP", "JUNGLE", "MIDDLE", "BOTTOM" or "UTILITY".
    pub position: String,
    pub ally_champion: String,
    pub enemy_champion: String,
    /// Ally minus enemy item gold.
    pub diff: i64,
    /// Scoreboard row, 0 (top lane) to 4 (support).
    pub row: u32,
}

impl Message {
    /// One line of JSON, without the trailing newline.
    pub fn to_line(&self) -> String {
        serde_json::to_string(self).expect("messages always serialize")
    }

    pub fn from_line(line: &str) -> Option<Self> {
        serde_json::from_str(line.trim()).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let messages = vec![
            Message::Ranks {
                rows: vec![RankRow {
                    ally: true,
                    is_me: true,
                    name: "Mid Me".into(),
                    champion: "Ahri".into(),
                    rank: "Gold II 45 LP".into(),
                    tier: "GOLD".into(),
                    win_rate: Some(60.0),
                    games: 50,
                    wins: 30,
                    mastery_level: 7,
                    mastery_points: 245_000,
                    opgg: "https://www.op.gg/summoners/na/Mid%20Me-NA1".into(),
                    account_level: 312,
                    profile_icon: 4568,
                }],
            },
            Message::Gold(Gold {
            par: None,
                lanes: vec![GoldLane { position: "MIDDLE".into(), ally_champion: "Ahri".into(), enemy_champion: "Zed".into(), diff: -350, row: 2 }],
                team_diff: 783,
            }),
            Message::Show { ranks: true, gold: false },
            Message::TogglePage,
            Message::Live(Live {
                game_time: 312.5,
                players: vec![LivePlayer {
                    ally: true,
                    is_me: true,
                    name: "Mid Me".into(),
                    champion: "Ahri".into(),
                    level: 9,
                    kills: 3,
                    cs: 88,
                    item_gold: 3100,
                    items: vec!["Luden's Companion".into()],
                    ..Default::default()
                }],
            }),
            Message::Config { ranks_pos: (0.3, 0.2), gold_pos: (0.01, 0.3), scale: 1.25, scoreboard: Scoreboard::default() },
        ];
        for m in messages {
            let line = m.to_line();
            assert!(!line.contains('\n'));
            assert_eq!(Message::from_line(&line), Some(m));
        }
    }

    #[test]
    fn wire_format_is_stable_and_lenient() {
        assert_eq!(Message::Show { ranks: true, gold: false }.to_line(), r#"{"type":"show","ranks":true,"gold":false}"#);
        // Missing row fields default; unknown fields are ignored.
        let m = Message::from_line(r#"{"type":"ranks","rows":[{"name":"X","future":1}]}"#).unwrap();
        assert_eq!(m, Message::Ranks { rows: vec![RankRow { name: "X".into(), ..Default::default() }] });
        assert_eq!(Message::from_line("not json"), None);
        assert_eq!(Message::from_line(r#"{"type":"unknown"}"#), None);
    }
}

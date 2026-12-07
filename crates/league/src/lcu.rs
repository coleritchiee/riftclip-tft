//! Pure parsing for the League client (LCU) API: connection details and the
//! response shapes this app reads. The endpoints are undocumented, so every
//! extractor is lenient and returns defaults for anything missing.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How to reach the local League client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credentials {
    pub port: u16,
    pub token: String,
}

impl Credentials {
    /// Parse the client's `lockfile`: `name:pid:port:password:protocol`.
    pub fn from_lockfile(contents: &str) -> Option<Self> {
        let parts: Vec<&str> = contents.trim().split(':').collect();
        if parts.len() < 5 {
            return None;
        }
        Some(Credentials { port: parts[2].parse().ok()?, token: parts[3].to_string() })
    }

    /// Parse the `LeagueClientUx.exe` command line (`--app-port=…`, `--remoting-auth-token=…`).
    pub fn from_cmdline<S: AsRef<str>>(args: &[S]) -> Option<Self> {
        let mut port = None;
        let mut token = None;
        for a in args {
            // Arguments may arrive as one string or split, with or without quotes.
            for piece in a.as_ref().split_whitespace() {
                let piece = piece.trim_matches('"');
                if let Some(v) = piece.strip_prefix("--app-port=") {
                    port = v.parse().ok();
                } else if let Some(v) = piece.strip_prefix("--remoting-auth-token=") {
                    token = Some(v.to_string());
                }
            }
        }
        Some(Credentials { port: port?, token: token? })
    }
}

/// One ranked queue entry for a player.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Rank {
    /// "IRON" … "CHALLENGER"; empty when unranked.
    pub tier: String,
    /// "I" … "IV"; empty for Master and above or unranked.
    pub division: String,
    pub lp: i64,
    pub wins: i64,
    pub losses: i64,
}

impl Rank {
    pub fn is_ranked(&self) -> bool {
        !self.tier.is_empty()
    }

    /// Win rate in percent, when it can be known. The League client reports
    /// zero losses for every player except the signed-in one, so a record
    /// without losses is treated as "unknown" rather than 100%.
    pub fn win_rate(&self) -> Option<f64> {
        let games = self.wins + self.losses;
        (self.losses > 0 && games > 0).then(|| self.wins as f64 * 100.0 / games as f64)
    }

    /// e.g. "Gold II 45 LP", "Master 312 LP", "Unranked".
    pub fn label(&self) -> String {
        if !self.is_ranked() {
            return "Unranked".to_string();
        }
        let mut tier = self.tier.to_lowercase();
        if let Some(first) = tier.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        if self.division.is_empty() {
            format!("{tier} {} LP", self.lp)
        } else {
            format!("{tier} {} {} LP", self.division, self.lp)
        }
    }
}

pub const QUEUE_SOLO: &str = "RANKED_SOLO_5x5";
pub const QUEUE_FLEX: &str = "RANKED_FLEX_SR";

/// Extract one queue from a `/lol-ranked/v1/ranked-stats/{puuid}` response.
pub fn rank_from_stats(stats: &Value, queue: &str) -> Rank {
    let q = match stats.pointer(&format!("/queueMap/{queue}")) {
        Some(q) => q,
        None => return Rank::default(),
    };
    let s = |k: &str| q.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let n = |k: &str| q.get(k).and_then(Value::as_i64).unwrap_or(0);
    let mut tier = s("tier");
    if tier.eq_ignore_ascii_case("NONE") || tier.eq_ignore_ascii_case("UNRANKED") {
        tier.clear();
    }
    let mut division = s("division");
    if division.eq_ignore_ascii_case("NA") || tier.is_empty() {
        division.clear();
    }
    Rank { tier, division, lp: n("leaguePoints"), wins: n("wins"), losses: n("losses") }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SessionPlayer {
    pub puuid: String,
    pub champion_id: i64,
    /// 1 = `teamOne` (blue / ORDER), 2 = `teamTwo` (red / CHAOS).
    pub team: u8,
}

/// The parts of `/lol-gameflow/v1/session` this app uses.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GameflowSession {
    pub phase: String,
    pub queue_id: i64,
    pub queue_description: String,
    /// The queue's game mode, e.g. "CLASSIC", "ARAM", "TFT".
    pub game_mode: String,
    pub game_id: i64,
    pub players: Vec<SessionPlayer>,
}

impl GameflowSession {
    /// Whether this is a Teamfight Tactics game.
    pub fn is_tft(&self) -> bool {
        is_tft(&self.game_mode, self.queue_id)
    }

    /// Whether the client has said which game this is.
    pub fn knows_game(&self) -> bool {
        !self.game_mode.is_empty() || self.queue_id != 0
    }
}

/// Teamfight Tactics queues (normal, ranked, Hyper Roll, Double Up).
const TFT_QUEUES: [i64; 4] = [1090, 1100, 1130, 1160];

/// Whether a game mode or queue is Teamfight Tactics.
pub fn is_tft(game_mode: &str, queue_id: i64) -> bool {
    game_mode.eq_ignore_ascii_case("TFT") || TFT_QUEUES.contains(&queue_id)
}

pub fn parse_gameflow_session(v: &Value) -> GameflowSession {
    let mut players = Vec::new();
    for (key, team) in [("teamOne", 1u8), ("teamTwo", 2u8)] {
        if let Some(list) = v.pointer(&format!("/gameData/{key}")).and_then(Value::as_array) {
            for p in list {
                let puuid = p.get("puuid").and_then(Value::as_str).unwrap_or("").to_string();
                if puuid.is_empty() {
                    continue; // bots have no puuid
                }
                players.push(SessionPlayer {
                    puuid,
                    champion_id: p.get("championId").and_then(Value::as_i64).unwrap_or(0),
                    team,
                });
            }
        }
    }
    // The client can leave the previous game's roster in one of the team
    // lists (seen in a solo Practice Tool game: the real list held one player,
    // the other still held the last match's five). A list is treated as left
    // over, and dropped whole, only when it shares a player with the other
    // list AND names players who did not pick a champion for this game. In a
    // normal game nobody is on both lists, so nothing is dropped there.
    let selected: Vec<&str> = v
        .pointer("/gameData/playerChampionSelections")
        .and_then(Value::as_array)
        .map(|l| l.iter().filter_map(|p| p.get("puuid").and_then(Value::as_str)).collect())
        .unwrap_or_default();
    let stale = |team: u8| {
        let other = if team == 1 { 2 } else { 1 };
        let mine = || players.iter().filter(move |p| p.team == team);
        let shares = mine().any(|p| players.iter().any(|o| o.team == other && o.puuid == p.puuid));
        let strangers = !selected.is_empty() && mine().any(|p| !selected.contains(&p.puuid.as_str()));
        shares && strangers
    };
    let (drop_one, drop_two) = (stale(1), stale(2));
    let mut unique: Vec<SessionPlayer> = Vec::new();
    for p in players {
        let dropped = (p.team == 1 && drop_one) || (p.team == 2 && drop_two);
        // Any duplicate that remains keeps its first listing.
        if !dropped && !unique.iter().any(|u| u.puuid == p.puuid) {
            unique.push(p);
        }
    }
    let players = unique;

    GameflowSession {
        phase: v.get("phase").and_then(Value::as_str).unwrap_or("").to_string(),
        queue_id: v.pointer("/gameData/queue/id").and_then(Value::as_i64).unwrap_or(0),
        queue_description: v
            .pointer("/gameData/queue/description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        game_mode: v.pointer("/gameData/queue/gameMode").and_then(Value::as_str).unwrap_or("").to_string(),
        game_id: v.pointer("/gameData/gameId").and_then(Value::as_i64).unwrap_or(0),
        players,
    }
}

/// One seat in champ select.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChampSelectSeat {
    pub cell_id: i64,
    /// Locked-in champion, or the one being hovered/intended; 0 if none.
    pub champion_id: i64,
    pub locked: bool,
    /// "top", "jungle", "middle", "bottom", "utility", or empty.
    pub position: String,
    pub puuid: String,
    pub game_name: String,
    pub tag_line: String,
    /// The client hides this player's identity (ranked champ select).
    pub hidden: bool,
}

/// The parts of `/lol-champ-select/v1/session` this app uses.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChampSelect {
    /// "PLANNING", "BAN_PICK", "FINALIZATION", …
    pub phase: String,
    pub local_cell: i64,
    pub my_team: Vec<ChampSelectSeat>,
    pub their_team: Vec<ChampSelectSeat>,
}

impl ChampSelect {
    pub fn me(&self) -> Option<&ChampSelectSeat> {
        self.my_team.iter().find(|s| s.cell_id == self.local_cell)
    }
}

fn seat(v: &Value) -> ChampSelectSeat {
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let n = |k: &str| v.get(k).and_then(Value::as_i64).unwrap_or(0);
    let champion = n("championId");
    let visibility = s("nameVisibilityType").to_ascii_uppercase();
    let puuid = s("puuid");
    let game_name = s("gameName");
    ChampSelectSeat {
        cell_id: n("cellId"),
        champion_id: if champion != 0 { champion } else { n("championPickIntent") },
        locked: champion != 0,
        position: s("assignedPosition").to_ascii_lowercase(),
        // Only identities the client itself shows are used; hidden ones are
        // never looked up.
        hidden: visibility == "HIDDEN" || (puuid.is_empty() && game_name.is_empty()),
        puuid,
        game_name,
        tag_line: s("tagLine"),
    }
}

pub fn parse_champ_select(v: &Value) -> ChampSelect {
    let team = |k: &str| v.get(k).and_then(Value::as_array).map(|l| l.iter().map(seat).collect()).unwrap_or_default();
    ChampSelect {
        phase: v.pointer("/timer/phase").and_then(Value::as_str).unwrap_or("").to_string(),
        local_cell: v.get("localPlayerCellId").and_then(Value::as_i64).unwrap_or(-1),
        my_team: team("myTeam"),
        their_team: team("theirTeam"),
    }
}

/// Riot ID from a `/lol-summoner/v2/summoners/puuid/{puuid}` response: `(gameName, tagLine)`.
pub fn riot_id_from_summoner(v: &Value) -> Option<(String, String)> {
    let name = v.get("gameName").and_then(Value::as_str)?;
    let tag = v.get("tagLine").and_then(Value::as_str).unwrap_or("");
    (!name.is_empty()).then(|| (name.to_string(), tag.to_string()))
}

/// The account level in a summoner record (0 when missing).
pub fn summoner_level(v: &Value) -> u32 {
    v.get("summonerLevel").and_then(Value::as_u64).unwrap_or(0) as u32
}

/// The profile icon id in a summoner record (0 when missing).
pub fn profile_icon(v: &Value) -> u32 {
    v.get("profileIconId").and_then(Value::as_u64).unwrap_or(0) as u32
}

/// A player's mastery of one champion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mastery {
    pub level: i64,
    pub points: i64,
}

/// Parse a champion mastery list from the League client: an array of
/// `{championId, championLevel, championPoints}` (or wrapped in an object),
/// by champion id.
pub fn parse_mastery(v: &Value) -> std::collections::HashMap<i64, Mastery> {
    let list = v.as_array().or_else(|| v.as_object().and_then(|o| o.values().find_map(Value::as_array))).cloned().unwrap_or_default();
    let int = |e: &Value, k: &str| e.get(k).and_then(|x| x.as_i64().or_else(|| x.as_f64().map(|f| f as i64)));
    list.iter()
        .filter_map(|e| Some((int(e, "championId")?, Mastery { level: int(e, "championLevel").unwrap_or(0), points: int(e, "championPoints").unwrap_or(0) })))
        .collect()
}

/// One of my games from the League client's match history.
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryGame {
    pub game_id: i64,
    /// When the game was created, Unix seconds.
    pub created: i64,
    pub duration: f64,
    pub queue_id: i64,
    pub champion_id: i64,
    pub win: Option<bool>,
    pub kills: i64,
    pub deaths: i64,
    pub assists: i64,
    pub cs: i64,
}

/// Parse `/lol-match-history/v1/products/lol/current-summoner/matches`:
/// `{"games": {"games": [...]}}`. My row is found by puuid among the
/// participant identities, or is the only participant listed.
pub fn parse_match_history(v: &Value, my_puuid: &str) -> Vec<HistoryGame> {
    let games = v.pointer("/games/games").and_then(Value::as_array).cloned().unwrap_or_default();
    let int = |v: &Value, p: &str| v.pointer(p).and_then(|x| x.as_i64().or_else(|| x.as_f64().map(|f| f as i64))).unwrap_or(0);
    games
        .iter()
        .filter_map(|g| {
            let parts = g.get("participants").and_then(Value::as_array)?;
            let mine = if parts.len() == 1 {
                parts.first()
            } else {
                let pid = g.get("participantIdentities").and_then(Value::as_array)?.iter().find_map(|i| {
                    (i.pointer("/player/puuid").and_then(Value::as_str) == Some(my_puuid)).then(|| int(i, "/participantId"))
                })?;
                parts.iter().find(|p| int(p, "/participantId") == pid)
            }?;
            let created_ms = int(g, "/gameCreation");
            (created_ms > 0).then(|| HistoryGame {
                game_id: int(g, "/gameId"),
                created: created_ms / 1000,
                duration: int(g, "/gameDuration") as f64,
                queue_id: int(g, "/queueId"),
                champion_id: int(mine, "/championId"),
                win: mine.pointer("/stats/win").and_then(Value::as_bool),
                kills: int(mine, "/stats/kills"),
                deaths: int(mine, "/stats/deaths"),
                assists: int(mine, "/stats/assists"),
                cs: int(mine, "/stats/totalMinionsKilled") + int(mine, "/stats/neutralMinionsKilled"),
            })
        })
        .collect()
}

/// What a player ended a game with, from the League client's record of it:
/// items, summoner spells, runes and the end-of-game numbers.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PlayerBuild {
    /// The seven item slots, the last being the trinket; 0 for an empty slot.
    pub items: Vec<i64>,
    /// The two summoner spells (Data Dragon summoner keys by number).
    pub spells: Vec<i64>,
    /// Keystone rune, then the primary and secondary rune trees.
    pub keystone: i64,
    pub primary: i64,
    pub secondary: i64,
    /// All six chosen runes, keystone first.
    pub perks: Vec<i64>,
    /// Damage dealt to champions and taken, gold earned.
    pub damage: i64,
    pub taken: i64,
    pub gold: i64,
    pub vision: i64,
    pub wards: i64,
    pub level: i64,
    /// Largest multikill (2 = double ... 5 = penta).
    pub multikill: i64,
}

/// One player of a game in the client's record.
#[derive(Debug, Clone, PartialEq)]
pub struct GamePlayer {
    /// "Name#TAG", or empty when the record has no Riot ID.
    pub riot_id: String,
    pub puuid: String,
    pub champion_id: i64,
    /// "ORDER" (blue) or "CHAOS" (red).
    pub team: String,
    pub build: PlayerBuild,
}

/// Parse `/lol-match-history/v1/games/{gameId}`: every player with their build.
pub fn parse_game(v: &Value) -> Vec<GamePlayer> {
    let int = |v: &Value, p: &str| v.pointer(p).and_then(|x| x.as_i64().or_else(|| x.as_f64().map(|f| f as i64))).unwrap_or(0);
    let text = |v: &Value, p: &str| v.pointer(p).and_then(Value::as_str).unwrap_or("").to_string();
    let idents = v.get("participantIdentities").and_then(Value::as_array).cloned().unwrap_or_default();
    let parts = v.get("participants").and_then(Value::as_array).cloned().unwrap_or_default();
    parts
        .iter()
        .map(|p| {
            let pid = int(p, "/participantId");
            let ident = idents.iter().find(|i| int(i, "/participantId") == pid);
            let (name, tag, puuid) = ident.map_or((String::new(), String::new(), String::new()), |i| {
                (text(i, "/player/gameName"), text(i, "/player/tagLine"), text(i, "/player/puuid"))
            });
            let s = |k: &str| int(p, &format!("/stats/{k}"));
            GamePlayer {
                riot_id: if name.is_empty() || tag.is_empty() { String::new() } else { format!("{name}#{tag}") },
                puuid,
                champion_id: int(p, "/championId"),
                team: match int(p, "/teamId") {
                    100 => "ORDER".into(),
                    200 => "CHAOS".into(),
                    _ => String::new(),
                },
                build: PlayerBuild {
                    items: (0..7).map(|i| s(&format!("item{i}"))).collect(),
                    spells: vec![int(p, "/spell1Id"), int(p, "/spell2Id")],
                    keystone: s("perk0"),
                    primary: s("perkPrimaryStyle"),
                    secondary: s("perkSubStyle"),
                    perks: (0..6).map(|i| s(&format!("perk{i}"))).collect(),
                    damage: s("totalDamageDealtToChampions"),
                    taken: s("totalDamageTaken"),
                    gold: s("goldEarned"),
                    vision: s("visionScore"),
                    wards: s("wardsPlaced"),
                    level: s("champLevel"),
                    multikill: s("largestMultiKill"),
                },
            }
        })
        .collect()
}

/// A short queue name for the library when the client gives no description.
pub fn queue_name(queue_id: i64) -> &'static str {
    match queue_id {
        400 => "Normal Draft",
        420 => "Ranked Solo/Duo",
        430 => "Normal Blind",
        440 => "Ranked Flex",
        450 => "ARAM",
        480 | 490 => "Quickplay",
        700 => "Clash",
        1700 => "Arena",
        1090 => "TFT Normal",
        1100 => "TFT Ranked",
        1130 => "TFT Hyper Roll",
        1160 => "TFT Double Up",
        0 => "Custom",
        _ => "Other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lockfile() {
        let c = Credentials::from_lockfile("LeagueClient:1234:54321:s3cretTok:https").unwrap();
        assert_eq!(c, Credentials { port: 54321, token: "s3cretTok".into() });
        assert!(Credentials::from_lockfile("garbage").is_none());
    }

    #[test]
    fn cmdline_split_and_joined() {
        let split = ["LeagueClientUx.exe", "\"--remoting-auth-token=abc\"", "--app-port=5000"];
        assert_eq!(Credentials::from_cmdline(&split), Some(Credentials { port: 5000, token: "abc".into() }));
        let joined = ["\"C:/x/LeagueClientUx.exe\" \"--app-port=6000\" \"--remoting-auth-token=zz\""];
        assert_eq!(Credentials::from_cmdline(&joined), Some(Credentials { port: 6000, token: "zz".into() }));
        assert_eq!(Credentials::from_cmdline(&["--app-port=1"]), None);
    }

    #[test]
    fn ranks() {
        let stats = json!({"queueMap": {
            "RANKED_SOLO_5x5": {"tier": "GOLD", "division": "II", "leaguePoints": 45, "wins": 30, "losses": 20},
            "RANKED_FLEX_SR": {"tier": "MASTER", "division": "NA", "leaguePoints": 312, "wins": 1, "losses": 0},
            "RANKED_TFT": {"tier": "NONE", "division": "NA", "leaguePoints": 0, "wins": 0, "losses": 0}
        }});
        let solo = rank_from_stats(&stats, QUEUE_SOLO);
        assert_eq!(solo.label(), "Gold II 45 LP");
        assert_eq!(solo.win_rate(), Some(60.0));
        assert_eq!(rank_from_stats(&stats, QUEUE_FLEX).label(), "Master 312 LP");
        let none = rank_from_stats(&stats, "RANKED_TFT");
        assert_eq!(none.label(), "Unranked");
        assert_eq!(none.win_rate(), None);
        assert_eq!(rank_from_stats(&json!({}), QUEUE_SOLO), Rank::default());
    }

    #[test]
    fn gameflow() {
        let v = json!({"phase": "InProgress", "gameData": {
            "gameId": 77, "queue": {"id": 420, "description": "Ranked Solo/Duo"},
            "teamOne": [{"puuid": "a", "championId": 103}, {"puuid": "", "championId": 1}],
            "teamTwo": [{"puuid": "b", "championId": 238}]
        }});
        let s = parse_gameflow_session(&v);
        assert_eq!(s.phase, "InProgress");
        assert_eq!((s.queue_id, s.game_id), (420, 77));
        assert!(!s.is_tft());
        assert_eq!(s.players.len(), 2);
        assert_eq!(s.players[1], SessionPlayer { puuid: "b".into(), champion_id: 238, team: 2 });
        assert_eq!(parse_gameflow_session(&json!({})), GameflowSession::default());
        assert!(!GameflowSession::default().knows_game());
    }

    #[test]
    fn tft_games() {
        let v = json!({"phase": "InProgress", "gameData": {"queue": {"id": 1100, "gameMode": "TFT", "description": "Ranked Teamfight Tactics"}}});
        let s = parse_gameflow_session(&v);
        assert!(s.is_tft() && s.knows_game());
        assert_eq!(s.game_mode, "TFT");
        // A new TFT queue is still known by its game mode, and a known queue without one.
        assert!(is_tft("TFT", 6110));
        assert!(is_tft("", 1160));
        assert!(!is_tft("CLASSIC", 420));
        assert_eq!(queue_name(1100), "TFT Ranked");
    }

    #[test]
    fn gameflow_drops_the_previous_games_roster() {
        // Seen in a solo Practice Tool game: teamOne is real (just me),
        // teamTwo still holds my last match's team, me included.
        let v = json!({"gameData": {
            "playerChampionSelections": [{"puuid": "me", "championId": 114}],
            "teamOne": [{"puuid": "me", "championId": 114}],
            "teamTwo": [{"puuid": "a", "championId": 40}, {"puuid": "me", "championId": 114},
                        {"puuid": "b", "championId": 517}, {"puuid": "c", "championId": 245}, {"puuid": "d", "championId": 21}]
        }});
        assert_eq!(parse_gameflow_session(&v).players, vec![SessionPlayer { puuid: "me".into(), champion_id: 114, team: 1 }]);

        // The same left-over list on the other side is dropped just the same.
        let mirrored = json!({"gameData": {
            "playerChampionSelections": [{"puuid": "me"}],
            "teamOne": [{"puuid": "a"}, {"puuid": "me"}],
            "teamTwo": [{"puuid": "me"}]
        }});
        assert_eq!(parse_gameflow_session(&mirrored).players, vec![SessionPlayer { puuid: "me".into(), champion_id: 0, team: 2 }]);
    }

    #[test]
    fn gameflow_keeps_everyone_in_a_normal_game() {
        let team = |ids: [&str; 5]| ids.iter().map(|p| json!({"puuid": p})).collect::<Vec<_>>();
        let one = team(["a1", "a2", "a3", "a4", "a5"]);
        let two = team(["b1", "b2", "b3", "b4", "b5"]);
        // Whether the selections cover all ten, only my team, or are missing,
        // nobody is dropped because no player is on both lists.
        for selections in [json!([]), json!(one.clone()), json!([one.clone(), two.clone()].concat())] {
            let v = json!({"gameData": {"playerChampionSelections": selections, "teamOne": one, "teamTwo": two}});
            let s = parse_gameflow_session(&v);
            assert_eq!(s.players.len(), 10);
            assert_eq!(s.players.iter().filter(|p| p.team == 2).count(), 5);
        }
        // A duplicate with no evidence either way keeps its first listing.
        let tie = json!({"gameData": {"teamOne": [{"puuid": "x"}], "teamTwo": [{"puuid": "x"}]}});
        assert_eq!(parse_gameflow_session(&tie).players, vec![SessionPlayer { puuid: "x".into(), champion_id: 0, team: 1 }]);
    }

    #[test]
    fn champ_select_session() {
        let v = json!({
            "localPlayerCellId": 2,
            "timer": {"phase": "BAN_PICK"},
            "myTeam": [
                {"cellId": 0, "championId": 0, "championPickIntent": 64, "assignedPosition": "jungle", "puuid": "", "gameName": "", "nameVisibilityType": "HIDDEN"},
                {"cellId": 2, "championId": 103, "assignedPosition": "middle", "puuid": "me", "gameName": "Mid Me", "tagLine": "EUW", "nameVisibilityType": "VISIBLE"}
            ],
            "theirTeam": [
                {"cellId": 5, "championId": 238, "assignedPosition": "", "puuid": "", "gameName": ""},
                {"cellId": 6, "championId": 0, "puuid": "foe", "gameName": "Shown", "tagLine": "NA1"}
            ]
        });
        let cs = parse_champ_select(&v);
        assert_eq!(cs.phase, "BAN_PICK");
        let me = cs.me().unwrap();
        assert_eq!((me.champion_id, me.locked, me.position.as_str(), me.hidden), (103, true, "middle", false));
        assert_eq!((cs.my_team[0].champion_id, cs.my_team[0].locked, cs.my_team[0].hidden), (64, false, true));
        assert!(cs.their_team[0].hidden && cs.their_team[0].locked);
        assert_eq!((cs.their_team[1].hidden, cs.their_team[1].game_name.as_str()), (false, "Shown"));
        assert_eq!(parse_champ_select(&json!({})), ChampSelect { local_cell: -1, ..Default::default() });
    }

    #[test]
    fn win_rate_is_unknown_without_losses() {
        // Other players come back as e.g. 393 wins, 0 losses.
        let other = Rank { tier: "PLATINUM".into(), division: "II".into(), lp: 83, wins: 393, losses: 0 };
        assert_eq!(other.win_rate(), None);
        let me = Rank { wins: 105, losses: 101, ..other };
        assert!((me.win_rate().unwrap() - 50.97).abs() < 0.01);
    }
}

#[cfg(test)]
mod history_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn my_games_from_match_history() {
        let v = json!({"games": {"games": [
            {"gameId": 11, "gameCreation": 1767734400123i64, "gameDuration": 1834, "queueId": 420,
             "participants": [{"participantId": 1, "championId": 103, "stats": {"win": true, "kills": 7, "deaths": 2, "assists": 9, "totalMinionsKilled": 180, "neutralMinionsKilled": 12}}]},
            {"gameId": 12, "gameCreation": 1767738000000i64, "gameDuration": 1500, "queueId": 450,
             "participantIdentities": [{"participantId": 1, "player": {"puuid": "other"}}, {"participantId": 2, "player": {"puuid": "me"}}],
             "participants": [{"participantId": 1, "championId": 1}, {"participantId": 2, "championId": 238, "stats": {"win": false}}]},
            {"gameId": 13, "participants": []}
        ]}});
        let g = parse_match_history(&v, "me");
        assert_eq!(g.len(), 2);
        assert_eq!((g[0].created, g[0].champion_id, g[0].win, g[0].kills, g[0].cs), (1_767_734_400, 103, Some(true), 7, 192));
        assert_eq!((g[1].champion_id, g[1].win, g[1].queue_id), (238, Some(false), 450));
    }
}

#[cfg(test)]
mod mastery_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn mastery_lists() {
        let plain = json!([{"championId": 103, "championLevel": 7, "championPoints": 245123, "puuid": "x"}, {"championId": 238, "championLevel": 2, "championPoints": 4100}]);
        let m = parse_mastery(&plain);
        assert_eq!(m[&103], Mastery { level: 7, points: 245_123 });
        assert_eq!(m.len(), 2);
        let wrapped = json!({"masteries": [{"championId": 1, "championLevel": 3, "championPoints": 9000}]});
        assert_eq!(parse_mastery(&wrapped)[&1].level, 3);
        assert!(parse_mastery(&json!({"errorCode": "x"})).is_empty());
    }
}

#[cfg(test)]
mod game_tests {
    use super::*;

    #[test]
    fn reads_every_players_build() {
        let v = serde_json::json!({
            "gameId": 77,
            "participantIdentities": [
                {"participantId": 1, "player": {"gameName": "Me", "tagLine": "NA1", "puuid": "p1"}},
                {"participantId": 2, "player": {"gameName": "Foe", "tagLine": "EUW", "puuid": "p2"}}
            ],
            "participants": [
                {"participantId": 1, "teamId": 100, "championId": 103, "spell1Id": 4, "spell2Id": 14,
                 "stats": {"item0": 3089, "item1": 3020, "item2": 0, "item3": 0, "item4": 0, "item5": 0, "item6": 3340,
                           "perk0": 8112, "perk1": 8139, "perk2": 8138, "perk3": 8135, "perk4": 8226, "perk5": 8210,
                           "perkPrimaryStyle": 8100, "perkSubStyle": 8200, "totalDamageDealtToChampions": 21450,
                           "totalDamageTaken": 15000, "goldEarned": 11800, "visionScore": 21, "wardsPlaced": 9, "champLevel": 15, "largestMultiKill": 3}},
                {"participantId": 2, "teamId": 200, "championId": 238, "spell1Id": 4, "spell2Id": 12, "stats": {}}
            ]
        });
        let g = parse_game(&v);
        assert_eq!(g.len(), 2);
        assert_eq!((g[0].riot_id.as_str(), g[0].team.as_str(), g[0].champion_id), ("Me#NA1", "ORDER", 103));
        assert_eq!(g[0].build.items, vec![3089, 3020, 0, 0, 0, 0, 3340]);
        assert_eq!(g[0].build.spells, vec![4, 14]);
        assert_eq!((g[0].build.keystone, g[0].build.primary, g[0].build.secondary), (8112, 8100, 8200));
        assert_eq!((g[0].build.damage, g[0].build.level, g[0].build.multikill), (21450, 15, 3));
        assert_eq!((g[1].team.as_str(), g[1].build.damage, g[1].build.items.len()), ("CHAOS", 0, 7));
    }
}

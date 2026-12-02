//! TFT match history, like tactics.tools: the player's games from Riot's TFT
//! match API (see `riot`), each matched to the tftflow comp it was closest
//! to, and stats over them. Nothing here reads the game while it runs.

use crate::model::Dataset;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GameUnit {
    /// As Riot's match data names it, e.g. `TFT19_Vayne`.
    pub id: String,
    /// The tftflow unit it is, when known.
    #[serde(default)]
    pub api: Option<String>,
    pub stars: u8,
    pub items: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GameTrait {
    pub id: String,
    #[serde(default)]
    pub api: Option<String>,
    pub units: u32,
    /// 0 inactive, 1 bronze, 2 silver, 3 unique or gold, 4 prismatic (Riot's numbering).
    pub style: u32,
}

/// One TFT game of the player.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TftGame {
    /// Riot's match id (e.g. "NA1_5123") or the game id.
    pub id: String,
    /// When it started, unix seconds.
    pub started_at: i64,
    /// Seconds.
    pub length: f64,
    pub queue_id: i64,
    pub set: i64,
    /// Game patch, e.g. "16.3", from the match's game version.
    #[serde(default)]
    pub patch: String,
    pub placement: u32,
    pub level: u32,
    pub last_round: u32,
    pub damage: u32,
    pub eliminated: u32,
    pub gold_left: u32,
    pub augments: Vec<String>,
    pub traits: Vec<GameTrait>,
    pub units: Vec<GameUnit>,
}

fn int(v: &Value, key: &str) -> i64 {
    match v.get(key) {
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).unwrap_or(0),
        Some(Value::String(s)) => s.parse().unwrap_or(0),
        _ => 0,
    }
}

fn string(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// The games in match data, for the player `puuid`. Accepts Riot's API form
/// (`{"info": {...}, "metadata": {...}}`), the League client's form
/// (`{"games": [{"json": {...}, "metadata": {...}}]}`) or a list of either.
pub fn parse_history(v: &Value, puuid: &str) -> Vec<TftGame> {
    let entries: Vec<&Value> = if let Some(g) = v.get("games").and_then(Value::as_array) {
        g.iter().collect()
    } else if let Some(a) = v.as_array() {
        a.iter().collect()
    } else {
        vec![v]
    };
    entries.into_iter().filter_map(|e| parse_game(e, puuid)).collect()
}

fn parse_game(e: &Value, puuid: &str) -> Option<TftGame> {
    let info = e.get("json").or_else(|| e.get("info")).unwrap_or(e);
    let me = info.get("participants")?.as_array()?.iter().find(|p| p.get("puuid").and_then(Value::as_str) == Some(puuid))?;
    let meta_id = e.pointer("/metadata/match_id").and_then(Value::as_str).map(String::from);
    let id = meta_id.or_else(|| Some(string(info, "game_id")).filter(|s| !s.is_empty() && s != "0")).unwrap_or_else(|| int(info, "game_datetime").to_string());
    let ms = int(info, "game_datetime");
    let units = me
        .get("units")
        .and_then(Value::as_array)
        .map(|l| {
            l.iter()
                .map(|u| GameUnit {
                    id: string(u, "character_id"),
                    api: None,
                    stars: int(u, "tier").clamp(0, 4) as u8,
                    items: u.get("itemNames").and_then(Value::as_array).map(|i| i.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default(),
                })
                .filter(|u| !u.id.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let traits = me
        .get("traits")
        .and_then(Value::as_array)
        .map(|l| l.iter().map(|t| GameTrait { id: string(t, "name"), api: None, units: int(t, "num_units") as u32, style: int(t, "style") as u32 }).filter(|t| !t.id.is_empty()).collect())
        .unwrap_or_default();
    Some(TftGame {
        id,
        started_at: if ms > 10_000_000_000 { ms / 1000 } else { ms },
        length: info.get("game_length").and_then(Value::as_f64).unwrap_or(0.0),
        queue_id: int(info, "queue_id"),
        set: int(info, "tft_set_number"),
        patch: patch_of(&string(info, "game_version")),
        placement: int(me, "placement") as u32,
        level: int(me, "level") as u32,
        last_round: int(me, "last_round") as u32,
        damage: int(me, "total_damage_to_players") as u32,
        eliminated: int(me, "players_eliminated") as u32,
        gold_left: int(me, "gold_left") as u32,
        augments: me.get("augments").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default(),
        traits,
        units,
    })
}

/// "16.3" from a game version such as "Version 16.3.712.1234 (Mar 01 2026/12:00:00) [PUBLIC] <Releases/16.3>".
pub fn patch_of(version: &str) -> String {
    let v = version.trim_start_matches(|c: char| !c.is_ascii_digit());
    let mut parts = v.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty());
    match (parts.next(), parts.next()) {
        (Some(a), Some(b)) => format!("{a}.{b}"),
        _ => String::new(),
    }
}

/// Every player's board in match data (one game per participant), for the
/// Explorer.
pub fn parse_all(v: &Value) -> Vec<TftGame> {
    let entries: Vec<&Value> = if let Some(g) = v.get("games").and_then(Value::as_array) { g.iter().collect() } else if let Some(a) = v.as_array() { a.iter().collect() } else { vec![v] };
    let mut out = Vec::new();
    for e in entries {
        let info = e.get("json").or_else(|| e.get("info")).unwrap_or(e);
        let Some(ps) = info.get("participants").and_then(Value::as_array) else { continue };
        for p in ps {
            if let Some(puuid) = p.get("puuid").and_then(Value::as_str) {
                out.extend(parse_game(e, puuid));
            }
        }
    }
    out
}

/// Lower case letters only, without set prefixes and numbers: `TFT19_Vayne`,
/// `DA_Vayne19` and `Vayne` all become `vayne`; `TFT_Item_InfinityEdge` and
/// `DA_InfinityEdge` become `infinityedge`.
pub fn normalize(id: &str) -> String {
    let mut s = id.to_ascii_lowercase();
    for prefix in ["tft_item_", "da_"] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest.to_string();
        }
    }
    if s.starts_with("tft") {
        if let Some(i) = s.find('_') {
            s = s[i + 1..].to_string();
            if let Some(rest) = s.strip_prefix("item_") {
                s = rest.to_string();
            }
        }
    }
    s.chars().filter(|c| c.is_ascii_alphabetic()).collect()
}

/// Fill in which tftflow units, items and traits a game's ones are.
pub fn resolve(game: &mut TftGame, data: &Dataset) {
    let mut units: BTreeMap<String, String> = BTreeMap::new();
    for u in data.units.values() {
        units.entry(normalize(&u.api)).or_insert_with(|| u.api.clone());
        units.entry(normalize(&u.name)).or_insert_with(|| u.api.clone());
    }
    let mut items: BTreeMap<String, String> = BTreeMap::new();
    for i in data.items.values() {
        items.entry(normalize(&i.api)).or_insert_with(|| i.api.clone());
        items.entry(normalize(&i.name)).or_insert_with(|| i.api.clone());
    }
    let mut traits: BTreeMap<String, String> = BTreeMap::new();
    for t in data.traits.values() {
        traits.entry(normalize(&t.api)).or_insert_with(|| t.api.clone());
        traits.entry(normalize(&t.name)).or_insert_with(|| t.api.clone());
    }
    for u in &mut game.units {
        u.api = data.units.get(&u.id).map(|x| x.api.clone()).or_else(|| units.get(&normalize(&u.id)).cloned());
        for i in &mut u.items {
            if !data.items.contains_key(i) {
                if let Some(a) = items.get(&normalize(i)) {
                    *i = a.clone();
                }
            }
        }
    }
    for t in &mut game.traits {
        t.api = data.traits.get(&t.id).map(|x| x.api.clone()).or_else(|| traits.get(&normalize(&t.id)).cloned());
    }
}

/// The tftflow comp a game was closest to: the most of its final board on
/// the player's board, at least 4 units and at least half of that board.
pub fn closest_comp(game: &TftGame, data: &Dataset) -> Option<u64> {
    let mine: Vec<&str> = game.units.iter().filter_map(|u| u.api.as_deref()).collect();
    data.comps
        .iter()
        .map(|c| {
            let board: Vec<&String> = if c.board_slots.is_empty() { c.board.iter().collect() } else { c.board_slots.iter().map(|s| &s.unit).collect() };
            let hit = board.iter().filter(|u| mine.contains(&u.as_str())).count();
            (hit, board.len(), c.id)
        })
        .filter(|(hit, len, _)| *hit >= 4 && *hit * 2 >= *len)
        .max_by_key(|(hit, len, _)| (*hit * 100 / (*len).max(1), *hit))
        .map(|(_, _, id)| id)
}

/// Add games not already kept (by id). Returns how many were new. Newest first.
pub fn merge(kept: &mut Vec<TftGame>, new: Vec<TftGame>) -> usize {
    let mut added = 0;
    for g in new {
        if !kept.iter().any(|k| k.id == g.id) {
            kept.push(g);
            added += 1;
        }
    }
    kept.sort_by(|a, b| b.started_at.cmp(&a.started_at));
    added
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    pub games: u32,
    pub avg_placement: f64,
    /// Share of games in the top 4 (0..1).
    pub top4: f64,
    pub wins: u32,
}

impl Summary {
    pub fn of<'a>(games: impl Iterator<Item = &'a TftGame>) -> Summary {
        let places: Vec<u32> = games.filter(|g| g.placement > 0).map(|g| g.placement).collect();
        let n = places.len() as f64;
        if places.is_empty() {
            return Summary::default();
        }
        Summary {
            games: places.len() as u32,
            avg_placement: places.iter().sum::<u32>() as f64 / n,
            top4: places.iter().filter(|&&p| p <= 4).count() as f64 / n,
            wins: places.iter().filter(|&&p| p == 1).count() as u32,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Stats {
    pub overall: Summary,
    /// By the tftflow comp each game was closest to; `None` for the rest.
    pub by_comp: Vec<(Option<u64>, Summary)>,
    /// Comp of each game, by game id.
    pub comp_of: BTreeMap<String, u64>,
}

/// Stats over the games, overall and by comp (most played first).
pub fn stats(games: &[TftGame], data: &Dataset) -> Stats {
    let comp_of: BTreeMap<String, u64> = games.iter().filter_map(|g| closest_comp(g, data).map(|c| (g.id.clone(), c))).collect();
    let mut groups: BTreeMap<Option<u64>, Vec<&TftGame>> = BTreeMap::new();
    for g in games {
        groups.entry(comp_of.get(&g.id).copied()).or_default().push(g);
    }
    let mut by_comp: Vec<(Option<u64>, Summary)> = groups.into_iter().map(|(c, gs)| (c, Summary::of(gs.into_iter()))).collect();
    by_comp.sort_by(|a, b| b.1.games.cmp(&a.1.games).then_with(|| a.1.avg_placement.total_cmp(&b.1.avg_placement)));
    Stats { overall: Summary::of(games.iter()), by_comp, comp_of }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Comp, Item, Trait, Unit};

    fn sample() -> Value {
        serde_json::json!({
            "active_puuid": "me",
            "games": [
                {"metadata": {"match_id": "NA1_2"}, "json": {"game_datetime": 1_794_500_000_000i64, "game_length": 2100.5, "queue_id": 1100, "tft_set_number": 19,
                  "participants": [
                    {"puuid": "other", "placement": 1},
                    {"puuid": "me", "placement": 3, "level": 8, "last_round": 33, "total_damage_to_players": 120, "players_eliminated": 1, "gold_left": 4,
                     "augments": ["TFT19_Augment_Slammin"],
                     "traits": [{"name": "TFT19_Trickshot", "num_units": 4, "style": 3}],
                     "units": [
                        {"character_id": "TFT19_Vayne", "tier": 2, "itemNames": ["TFT_Item_GuinsoosRageblade", "TFT_Item_InfinityEdge"]},
                        {"character_id": "TFT19_Zac", "tier": 2, "itemNames": []},
                        {"character_id": "TFT19_Gnar", "tier": 3},
                        {"character_id": "TFT19_Draven", "tier": 1},
                        {"character_id": "TFT19_Unknown", "tier": 1}]}]}},
                {"metadata": {"match_id": "NA1_1"}, "json": {"game_datetime": 1_794_400_000_000i64, "participants": [{"puuid": "me", "placement": 6}]}},
                {"metadata": {"match_id": "NA1_0"}, "json": {"participants": [{"puuid": "someone else", "placement": 2}]}}
            ]
        })
    }

    fn data() -> Dataset {
        let unit = |api: &str, name: &str| (api.to_string(), Unit { api: api.into(), name: name.into(), cost: 2, ..Default::default() });
        let item = |api: &str, name: &str| (api.to_string(), Item { api: api.into(), name: name.into(), icon: String::new(), recipe: vec![] });
        Dataset {
            units: [unit("DA_Vayne19", "Vayne"), unit("DA_Zac19", "Zac"), unit("DA_Gnar19", "Gnar"), unit("DA_Draven19", "Draven"), unit("DA_Olaf19", "Olaf")].into_iter().collect(),
            items: [item("DA_GuinsoosRageblade", "Guinsoo's Rageblade"), item("DA_InfinityEdge", "Infinity Edge")].into_iter().collect(),
            traits: [("DA_Trickshot19".to_string(), Trait { api: "DA_Trickshot19".into(), name: "Trickshot".into(), icon: String::new(), breakpoints: vec![2, 3, 4], styles: vec![], ..Default::default() })].into_iter().collect(),
            comps: vec![
                Comp { id: 7, name: "Trickshots".into(), board: ["DA_Vayne19", "DA_Zac19", "DA_Gnar19", "DA_Draven19", "DA_Olaf19"].map(String::from).to_vec(), ..Default::default() },
                Comp { id: 8, name: "Other".into(), board: ["DA_Olaf19", "DA_Zac19"].map(String::from).to_vec(), ..Default::default() },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn reads_the_clients_history_for_the_player() {
        let games = parse_history(&sample(), "me");
        assert_eq!(games.len(), 2, "the game without the player is skipped");
        let g = &games[0];
        assert_eq!((g.id.as_str(), g.started_at, g.placement, g.level, g.queue_id, g.set), ("NA1_2", 1_794_500_000, 3, 8, 1100, 19));
        assert_eq!(g.units.len(), 5);
        assert_eq!((g.units[0].stars, g.units[0].items.len()), (2, 2));
        assert_eq!(g.traits[0].units, 4);
        assert_eq!(g.augments, vec!["TFT19_Augment_Slammin"]);
        // Riot's API shape works too.
        let api = serde_json::json!({"metadata": {"match_id": "EUW1_9"}, "info": {"game_datetime": 5, "participants": [{"puuid": "me", "placement": 1}]}});
        assert_eq!(parse_history(&api, "me")[0].id, "EUW1_9");
    }

    #[test]
    fn every_player_and_the_patch() {
        let mut m = sample()["games"][0].clone();
        m["json"]["game_version"] = "Version 16.3.712.1234 (Mar 01 2026/12:00:00) [PUBLIC] <Releases/16.3>".into();
        let all = parse_all(&m);
        assert_eq!(all.len(), 2);
        assert_eq!((all[0].placement, all[1].placement), (1, 3));
        assert_eq!(all[1].patch, "16.3");
        assert_eq!(patch_of(""), "");
    }

    #[test]
    fn names_are_matched_across_naming_schemes() {
        assert_eq!(normalize("TFT19_Vayne"), "vayne");
        assert_eq!(normalize("DA_Vayne19"), "vayne");
        assert_eq!(normalize("TFT_Item_InfinityEdge"), "infinityedge");
        assert_eq!(normalize("TFT19_Item_Foo"), "foo");
        assert_eq!(normalize("Guinsoo's Rageblade"), "guinsoosrageblade");
        let d = data();
        let mut g = parse_history(&sample(), "me").remove(0);
        resolve(&mut g, &d);
        assert_eq!(g.units[0].api.as_deref(), Some("DA_Vayne19"));
        assert_eq!(g.units[0].items, vec!["DA_GuinsoosRageblade", "DA_InfinityEdge"]);
        assert_eq!(g.units[4].api, None);
        assert_eq!(g.traits[0].api.as_deref(), Some("DA_Trickshot19"));
        assert_eq!(closest_comp(&g, &d), Some(7), "4 of its 5 board units");
    }

    #[test]
    fn merging_and_stats() {
        let d = data();
        let mut kept = Vec::new();
        let mut games = parse_history(&sample(), "me");
        games.iter_mut().for_each(|g| resolve(g, &d));
        assert_eq!(merge(&mut kept, games.clone()), 2);
        assert_eq!(merge(&mut kept, games), 0, "already kept");
        assert_eq!(kept[0].id, "NA1_2", "newest first");
        let s = stats(&kept, &d);
        assert_eq!((s.overall.games, s.overall.avg_placement, s.overall.top4, s.overall.wins), (2, 4.5, 0.5, 0));
        assert_eq!(s.comp_of.get("NA1_2"), Some(&7));
        assert!(s.by_comp.iter().any(|(c, sum)| *c == Some(7) && sum.games == 1 && sum.avg_placement == 3.0));
        assert!(s.by_comp.iter().any(|(c, _)| c.is_none()));
    }
}

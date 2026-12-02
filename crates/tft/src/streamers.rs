//! Data from top players: their games (Riot's API gives the final boards) and,
//! from their stream VODs, the early boards they open with and what they
//! turn them into.
//!
//! A VOD is read as a series of observations: every few seconds, the stage
//! ("2-1") and the trait panel (the active traits and their unit counts),
//! as text recognised from the video. These are split into games, and each
//! game is summarised: its opener (the fullest board seen in stage 2), what
//! it was in stage 3, and what it ended as, matched to tftflow's openers,
//! packages and comps.

use crate::model::{Comp, Dataset};
use crate::packages::Analysis;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A player whose games are collected.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Tracked {
    /// "Name#TAG".
    pub riot_id: String,
    /// Server, e.g. "NA1".
    #[serde(default)]
    pub platform: String,
    /// Twitch channel name, if they stream there.
    #[serde(default)]
    pub twitch: String,
}

/// Everything kept about tracked players (`tftflow/streamers.json`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    pub tracked: Vec<Tracked>,
    /// Each tracked player's games from Riot's API, by Riot ID.
    #[serde(default)]
    pub games: BTreeMap<String, Vec<crate::history::TftGame>>,
    #[serde(default)]
    pub vods: Vec<VodRecord>,
    /// When every tracked player's games were last fetched (unix seconds).
    #[serde(default)]
    pub synced_at: Option<i64>,
}

/// Top TFT streamers to start tracking with, by the name they play under
/// (the tag is looked up on the ladder) and their Twitch channel. Edit or
/// remove them like any other tracked player.
pub const TOP_STREAMERS: &[(&str, &str, &str)] = &[
    ("Dishsoap", "NA1", "dishsoap"),
    ("k3soju", "NA1", "k3soju"),
    ("Wasianiverson", "NA1", "wasianiverson"),
    ("Robinsongz", "NA1", "robinsongz"),
    ("Setsuko", "NA1", "setsuko"),
    ("Kurumx", "NA1", "kurumx"),
    ("Milk", "EUW1", "milk"),
];

/// What was on screen at one moment of a VOD.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Observation {
    /// Seconds into the video.
    pub t: f64,
    /// (stage, round), e.g. (2, 1).
    pub stage: Option<(u8, u8)>,
    /// Traits on the board: (trait API name, units in it).
    pub traits: Vec<(String, u32)>,
}

/// One game in a VOD, summarised.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VodGame {
    /// Seconds into the video where it starts and ends.
    pub start: f64,
    pub end: f64,
    /// Traits by stage: the fullest board seen in each stage.
    pub stages: Vec<((u8, u8), Vec<(String, u32)>)>,
    /// The fullest stage-2 board's traits.
    pub opener_traits: Vec<(String, u32)>,
    /// The tftflow opener it is closest to, if any.
    pub opener: Option<String>,
    /// Packages whose traits the opener has.
    pub opener_packages: Vec<String>,
    /// The last board's traits.
    pub final_traits: Vec<(String, u32)>,
    /// The tftflow comp it ended closest to.
    pub final_comp: Option<u64>,
    /// From the player's Riot match, when it could be found.
    #[serde(default)]
    pub placement: Option<u32>,
    #[serde(default)]
    pub match_id: Option<String>,
}

/// One analysed video.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VodRecord {
    /// Whose games (Riot ID), if known.
    pub player: String,
    /// File path or link it came from.
    pub source: String,
    /// When the video starts, unix seconds, if known (to find the Riot matches).
    #[serde(default)]
    pub started_at: Option<i64>,
    pub analyzed_at: i64,
    pub games: Vec<VodGame>,
}

// ---------------------------------------------------------------- reading text

/// The stage in recognised text: "Stage 2-1", "2-1", "2 - 1".
pub fn parse_stage(text: &str) -> Option<(u8, u8)> {
    let chars: Vec<char> = text.chars().collect();
    for i in 0..chars.len() {
        if !chars[i].is_ascii_digit() || (i > 0 && chars[i - 1].is_ascii_digit()) {
            continue;
        }
        let mut j = i + 1;
        while j < chars.len() && chars[j] == ' ' {
            j += 1;
        }
        if j >= chars.len() || !matches!(chars[j], '-' | '–' | '—') {
            continue;
        }
        j += 1;
        while j < chars.len() && chars[j] == ' ' {
            j += 1;
        }
        if j < chars.len() && chars[j].is_ascii_digit() && (j + 1 >= chars.len() || !chars[j + 1].is_ascii_digit()) {
            let stage = chars[i].to_digit(10)? as u8;
            let round = chars[j].to_digit(10)? as u8;
            if (1..=8).contains(&stage) && (1..=7).contains(&round) {
                return Some((stage, round));
            }
        }
    }
    None
}

fn letters(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric() || *c == '/').flat_map(char::to_lowercase).filter(|c| c.is_alphabetic() || *c == '/').collect()
}

/// The traits in recognised trait-panel text: each line naming a trait,
/// with the first number on the line (the panel shows the unit count before
/// the name, then the breakpoints). Only traits the count activates are kept.
pub fn parse_traits(text: &str, data: &Dataset) -> Vec<(String, u32)> {
    let names: Vec<(String, &str)> = data.traits.values().map(|t| (letters(&t.name), t.api.as_str())).filter(|(n, _)| n.len() >= 3).collect();
    let mut out: BTreeMap<String, u32> = BTreeMap::new();
    for line in text.lines() {
        let l = letters(line);
        // The longest trait name in the line ("K/DA" before "DA").
        let Some((_, api)) = names.iter().filter(|(n, _)| l.contains(n.as_str())).max_by_key(|(n, _)| n.len()) else { continue };
        let count = line.split(|c: char| !c.is_ascii_digit()).find(|p| !p.is_empty()).and_then(|p| p.parse::<u32>().ok());
        let Some(n) = count.filter(|n| (1..=15).contains(n)) else { continue };
        let active = data.traits.get(*api).is_some_and(|t| t.reached(n) > 0);
        if active {
            let e = out.entry(api.to_string()).or_default();
            *e = (*e).max(n);
        }
    }
    let mut v: Vec<(String, u32)> = out.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v
}

// ---------------------------------------------------------------- games

/// Split a VOD's observations into games: a new game starts when the stage
/// goes back (e.g. from 5-3 to 1-2) or after a long stretch with no stage.
pub fn split_games(obs: &[Observation]) -> Vec<Vec<Observation>> {
    const GAP_SECS: f64 = 600.0;
    let mut games: Vec<Vec<Observation>> = Vec::new();
    let mut last: Option<((u8, u8), f64)> = None;
    for o in obs {
        let Some(stage) = o.stage else { continue };
        let new = match last {
            None => true,
            Some((prev, at)) => stage < prev && !(stage.0 == prev.0 && prev.1 - stage.1 <= 1) || o.t - at > GAP_SECS,
        };
        if new {
            games.push(Vec::new());
        }
        games.last_mut().unwrap().push(o.clone());
        last = Some((stage, o.t));
    }
    // A game needs to reach stage 2 to say anything.
    games.retain(|g| g.iter().any(|o| o.stage.is_some_and(|s| s.0 >= 2)));
    games
}

fn units_in(traits: &[(String, u32)]) -> u32 {
    traits.iter().map(|t| t.1).sum()
}

/// How alike two trait lists are (0..1): shared units over all units.
pub fn trait_similarity(a: &[(String, u32)], b: &[(String, u32)]) -> f64 {
    let map = |v: &[(String, u32)]| v.iter().map(|(t, n)| (t.clone(), *n)).collect::<BTreeMap<_, _>>();
    let (ma, mb) = (map(a), map(b));
    let keys: std::collections::BTreeSet<&String> = ma.keys().chain(mb.keys()).collect();
    let (mut shared, mut total) = (0u32, 0u32);
    for k in keys {
        let (x, y) = (ma.get(k).copied().unwrap_or(0), mb.get(k).copied().unwrap_or(0));
        shared += x.min(y);
        total += x.max(y);
    }
    if total == 0 {
        0.0
    } else {
        shared as f64 / total as f64
    }
}

/// The active traits a set of units makes.
pub fn traits_of(units: &[String], data: &Dataset) -> Vec<(String, u32)> {
    let mut counts: BTreeMap<String, u32> = BTreeMap::new();
    for u in units {
        if let Some(unit) = data.units.get(u) {
            for t in &unit.traits {
                *counts.entry(t.clone()).or_default() += 1;
            }
        }
    }
    let mut v: Vec<(String, u32)> = counts.into_iter().filter(|(t, n)| data.traits.get(t).is_some_and(|x| x.reached(*n) > 0 && !x.is_unique())).collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v
}

fn comp_traits(c: &Comp, data: &Dataset) -> Vec<(String, u32)> {
    if !c.traits.is_empty() {
        return c.traits.iter().filter(|(t, _)| data.traits.get(t).is_none_or(|x| !x.is_unique())).cloned().collect();
    }
    let units: Vec<String> = if c.board_slots.is_empty() { c.board.clone() } else { c.board_slots.iter().map(|s| s.unit.clone()).collect() };
    traits_of(&units, data)
}

/// Summarise one game's observations.
pub fn summarize(game: &[Observation], data: &Dataset, analysis: Option<&Analysis>) -> VodGame {
    // The fullest board seen in each stage-round.
    let mut by_stage: BTreeMap<(u8, u8), Vec<(String, u32)>> = BTreeMap::new();
    for o in game {
        let Some(s) = o.stage else { continue };
        let e = by_stage.entry(s).or_default();
        if units_in(&o.traits) > units_in(e) {
            *e = o.traits.clone();
        }
    }
    let fullest = |pred: &dyn Fn(&(u8, u8)) -> bool| by_stage.iter().filter(|(s, _)| pred(s)).map(|(_, t)| t.clone()).max_by_key(|t| units_in(t)).unwrap_or_default();
    let opener_traits = fullest(&|s| s.0 == 2);
    let final_traits = game.iter().rev().find(|o| !o.traits.is_empty()).map(|o| o.traits.clone()).unwrap_or_default();

    // tftflow's openers: their example boards' traits.
    let mut opener = None;
    let mut best = 0.34;
    for c in &data.comps {
        for o in &c.openers {
            let units: Vec<String> = if o.example.is_empty() { o.formula.iter().filter_map(|s| s.units.first().cloned()).collect() } else { o.example.clone() };
            let sim = trait_similarity(&opener_traits, &traits_of(&units, data));
            if sim > best {
                best = sim;
                opener = Some(o.name.clone());
            }
        }
    }
    let opener_packages = analysis
        .map(|a| {
            a.packages
                .iter()
                .filter(|p| !p.traits.is_empty() && p.traits.iter().all(|(t, n)| opener_traits.iter().any(|(ot, on)| ot == t && on >= n)))
                .map(|p| p.id.clone())
                .collect()
        })
        .unwrap_or_default();
    let final_comp = data
        .comps
        .iter()
        .map(|c| (trait_similarity(&final_traits, &comp_traits(c, data)), c.id))
        .filter(|(s, _)| *s >= 0.4)
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, id)| id);
    VodGame {
        start: game.first().map_or(0.0, |o| o.t),
        end: game.last().map_or(0.0, |o| o.t),
        stages: by_stage.into_iter().filter(|(_, t)| !t.is_empty()).collect(),
        opener_traits,
        opener,
        opener_packages,
        final_traits,
        final_comp,
        placement: None,
        match_id: None,
    }
}

/// The Riot match ids whose early game has already been read from a VOD.
pub fn watched(store: &Store) -> std::collections::BTreeSet<String> {
    store.vods.iter().flat_map(|r| r.games.iter().filter_map(|g| g.match_id.clone())).collect()
}

/// Fill in each VOD game's Riot match: the player's game that started within
/// a few minutes of where the VOD shows it starting. Its placement is kept,
/// and its real final board decides the comp.
pub fn link_matches(record: &mut VodRecord, matches: &[crate::history::TftGame], data: &Dataset) {
    let Some(start) = record.started_at else { return };
    for g in &mut record.games {
        let at = start + g.start as i64;
        let best = matches.iter().filter(|m| (m.started_at - at).abs() <= 300).min_by_key(|m| (m.started_at - at).abs());
        if let Some(m) = best {
            g.placement = Some(m.placement).filter(|p| *p > 0);
            g.match_id = Some(m.id.clone());
            if let Some(c) = crate::history::closest_comp(m, data) {
                g.final_comp = Some(c);
            }
        }
    }
}

// ---------------------------------------------------------------- what openers turn into

/// An opener (tftflow's name, or its main traits when it matched none) and
/// what it was played into.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OpenerRow {
    pub opener: String,
    /// The opener's traits as seen most often.
    pub traits: Vec<(String, u32)>,
    pub games: u32,
    /// Players who opened it.
    pub players: Vec<String>,
    /// Comps it ended as: (comp id, games, average placement where known).
    pub into: Vec<(Option<u64>, u32, Option<f64>)>,
    pub avg_placement: Option<f64>,
}

fn opener_key(g: &VodGame, data: &Dataset) -> String {
    if let Some(o) = &g.opener {
        return o.clone();
    }
    let names: Vec<String> = g.opener_traits.iter().take(2).map(|(t, n)| format!("{n} {}", data.traits.get(t).map_or(t.as_str(), |x| x.name.as_str()))).collect();
    if names.is_empty() {
        "Unknown".into()
    } else {
        names.join(" + ")
    }
}

fn avg(v: &[u32]) -> Option<f64> {
    (!v.is_empty()).then(|| v.iter().sum::<u32>() as f64 / v.len() as f64)
}

/// Every opener seen in the VODs, most played first.
pub fn opener_stats(records: &[VodRecord], data: &Dataset) -> Vec<OpenerRow> {
    let mut rows: BTreeMap<String, (OpenerRow, BTreeMap<Option<u64>, Vec<u32>>, BTreeMap<Option<u64>, u32>, Vec<u32>)> = BTreeMap::new();
    for r in records {
        for g in &r.games {
            // A game whose early boards could not be read.
            if g.opener.is_none() && g.opener_traits.is_empty() {
                continue;
            }
            let key = opener_key(g, data);
            let e = rows.entry(key.clone()).or_insert_with(|| (OpenerRow { opener: key, traits: g.opener_traits.clone(), ..Default::default() }, BTreeMap::new(), BTreeMap::new(), Vec::new()));
            e.0.games += 1;
            if !r.player.is_empty() && !e.0.players.contains(&r.player) {
                e.0.players.push(r.player.clone());
            }
            *e.2.entry(g.final_comp).or_default() += 1;
            if let Some(p) = g.placement {
                e.1.entry(g.final_comp).or_default().push(p);
                e.3.push(p);
            }
        }
    }
    let mut out: Vec<OpenerRow> = rows
        .into_values()
        .map(|(mut row, places, counts, all)| {
            let mut into: Vec<(Option<u64>, u32, Option<f64>)> = counts.into_iter().map(|(c, n)| (c, n, places.get(&c).and_then(|p| avg(p)))).collect();
            into.sort_by(|a, b| b.1.cmp(&a.1));
            row.into = into;
            row.avg_placement = avg(&all);
            row
        })
        .collect();
    out.sort_by(|a, b| b.games.cmp(&a.games).then_with(|| a.opener.cmp(&b.opener)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Opener, Trait, Unit};

    fn data() -> Dataset {
        let tr = |api: &str, name: &str, bps: &[u32]| (api.to_string(), Trait { api: api.into(), name: name.into(), icon: String::new(), breakpoints: bps.to_vec(), styles: vec![], ..Default::default() });
        let unit = |api: &str, traits: &[&str]| (api.to_string(), Unit { api: api.into(), name: api.into(), cost: 1, traits: traits.iter().map(|s| s.to_string()).collect(), ..Default::default() });
        Dataset {
            traits: [tr("Penta", "Pentakill", &[2, 4, 6]), tr("Jugg", "Juggernaut", &[2, 4, 6]), tr("KDA", "K/DA", &[3, 5, 7]), tr("Trick", "Trickshot", &[2, 3, 4]), tr("Uniq", "Record Mogul", &[1])].into_iter().collect(),
            units: [unit("Gnar", &["Penta", "Trick"]), unit("Olaf", &["Penta", "Jugg"]), unit("Gragas", &["Jugg", "KDA"]), unit("Kaisa", &["KDA", "Trick"]), unit("Karthus", &["Penta"])].into_iter().collect(),
            comps: vec![Comp {
                id: 1,
                name: "Pentakill".into(),
                board: ["Gnar", "Olaf", "Karthus", "Gragas"].map(String::from).to_vec(),
                openers: vec![Opener { name: "Pentakill K/DA".into(), formula: vec![], example: ["Gnar", "Olaf", "Gragas", "Kaisa"].map(String::from).to_vec() }],
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn stages_from_text() {
        assert_eq!(parse_stage("Stage 2-1"), Some((2, 1)));
        assert_eq!(parse_stage("3 - 5 PvP"), Some((3, 5)));
        assert_eq!(parse_stage("4–2"), Some((4, 2)));
        assert_eq!(parse_stage("10-1"), None);
        assert_eq!(parse_stage("12:30"), None);
        assert_eq!(parse_stage(""), None);
    }

    #[test]
    fn traits_from_panel_text() {
        let d = data();
        let text = "3 Pentakill 2 > 4 > 6\n2 Juggernaut 2 / 4 / 6\n1 K/DA 3 5 7\nRecord Mogul\n2 Trickshot";
        assert_eq!(parse_traits(text, &d), vec![("Penta".to_string(), 3), ("Jugg".into(), 2), ("Trick".into(), 2)]);
        assert!(parse_traits("garbage", &d).is_empty());
    }

    fn obs(t: f64, stage: (u8, u8), traits: &[(&str, u32)]) -> Observation {
        Observation { t, stage: Some(stage), traits: traits.iter().map(|(a, n)| (a.to_string(), *n)).collect() }
    }

    #[test]
    fn games_are_split_and_summarised() {
        let d = data();
        let o = vec![
            obs(0.0, (1, 2), &[]),
            obs(60.0, (2, 1), &[("Penta", 2)]),
            obs(120.0, (2, 5), &[("Penta", 2), ("Jugg", 2), ("Trick", 2)]),
            obs(130.0, (2, 4), &[("Penta", 2)]), // misread round going back by one: same game
            obs(400.0, (3, 2), &[("Penta", 3), ("Jugg", 2)]),
            obs(900.0, (5, 1), &[("Penta", 4), ("Jugg", 2)]),
            // next game
            obs(1000.0, (1, 3), &[]),
            obs(1100.0, (2, 2), &[("KDA", 3)]),
            Observation { t: 1150.0, stage: None, traits: vec![] },
            // a game that never reached stage 2 is dropped
            obs(5000.0, (1, 1), &[]),
        ];
        let games = split_games(&o);
        assert_eq!(games.len(), 2);
        let g = summarize(&games[0], &d, None);
        assert_eq!(g.opener_traits.len(), 3, "the fullest stage-2 board");
        assert_eq!(g.opener.as_deref(), Some("Pentakill K/DA"));
        assert_eq!(g.final_traits[0], ("Penta".to_string(), 4));
        assert_eq!(g.final_comp, Some(1));
        assert_eq!((g.start, g.end), (0.0, 900.0));
        assert!(g.stages.iter().any(|(s, _)| *s == (3, 2)));
        let g2 = summarize(&games[1], &d, None);
        assert_eq!(g2.opener, None, "K/DA alone matches no opener");
    }

    #[test]
    fn similarity() {
        let a = vec![("A".to_string(), 2), ("B".to_string(), 2)];
        assert_eq!(trait_similarity(&a, &a), 1.0);
        assert_eq!(trait_similarity(&a, &[]), 0.0);
        assert!((trait_similarity(&a, &[("A".to_string(), 4)]) - 2.0 / 6.0).abs() < 1e-9);
        assert_eq!(traits_of(&["Gnar".into(), "Olaf".into()], &data()), vec![("Penta".to_string(), 2)]);
    }

    #[test]
    fn vod_games_find_their_riot_match() {
        let d = data();
        let mut r = VodRecord { started_at: Some(10_000), games: vec![VodGame { start: 600.0, ..Default::default() }, VodGame { start: 5000.0, ..Default::default() }], ..Default::default() };
        let m = |id: &str, at: i64, place: u32| crate::history::TftGame { id: id.into(), started_at: at, placement: place, ..Default::default() };
        link_matches(&mut r, &[m("x", 10_640, 2), m("y", 20_000, 7)], &d);
        assert_eq!((r.games[0].placement, r.games[0].match_id.as_deref()), (Some(2), Some("x")));
        assert_eq!(r.games[1].placement, None, "no match near 15 000");
    }

    #[test]
    fn openers_and_what_they_became() {
        let d = data();
        let g = |opener: Option<&str>, comp: Option<u64>, place: Option<u32>| VodGame { opener: opener.map(String::from), opener_traits: vec![("KDA".into(), 3)], final_comp: comp, placement: place, ..Default::default() };
        let records = vec![
            VodRecord { player: "A#1".into(), games: vec![g(Some("Pentakill K/DA"), Some(1), Some(2)), g(Some("Pentakill K/DA"), Some(1), Some(4)), g(None, None, Some(8))], ..Default::default() },
            VodRecord { player: "B#2".into(), games: vec![g(Some("Pentakill K/DA"), None, None)], ..Default::default() },
        ];
        let rows = opener_stats(&records, &d);
        assert_eq!(rows[0].opener, "Pentakill K/DA");
        assert_eq!((rows[0].games, rows[0].players.len(), rows[0].avg_placement), (3, 2, Some(3.0)));
        assert_eq!(rows[0].into[0], (Some(1), 2, Some(3.0)));
        assert_eq!(rows[1].opener, "3 K/DA", "named by its traits");
    }
}

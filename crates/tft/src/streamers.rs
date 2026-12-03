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
    /// Active traits on the board: (trait API name, units in it).
    pub traits: Vec<(String, u32)>,
    /// The player's level, as shown above the shop.
    #[serde(default)]
    pub level: Option<u8>,
    /// Every trait in the panel, active or not (to work out the units).
    #[serde(default)]
    pub all_traits: Vec<(String, u32)>,
    /// The streak shown by the gold: positive a win streak, negative a loss
    /// streak.
    #[serde(default)]
    pub streak: Option<i32>,
    /// Gold shown by the shop.
    #[serde(default)]
    pub gold: Option<u32>,
}

impl Observation {
    /// The stage, or when it could not be read, about where a player of that
    /// level is.
    pub fn when(&self) -> Option<(u8, u8)> {
        self.stage.or(self.level.map(stage_for_level))
    }
}

/// About where in the game a player of a level is, levelling as most do:
/// 3 at 2-1, 5 by 2-5, 6 at 3-2, 7 at 3-5, 8 at 4-2.
pub fn stage_for_level(level: u8) -> (u8, u8) {
    match level {
        0..=2 => (1, 3),
        3 => (2, 1),
        4 => (2, 3),
        5 => (2, 5),
        6 => (3, 2),
        7 => (3, 5),
        8 => (4, 2),
        9 => (5, 1),
        _ => (5, 5),
    }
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
    /// The units of that board, worked out from every trait in the panel
    /// (active and not); `opener_units_exact` when they explain every count.
    #[serde(default)]
    pub opener_units: Vec<String>,
    #[serde(default)]
    pub opener_units_exact: bool,
    /// Same for the fullest stage-3 board.
    #[serde(default)]
    pub stage3_units: Vec<String>,
    /// Stages were partly worked out from the player's level.
    #[serde(default)]
    pub from_level: bool,
    /// When each level was first seen: (level, stage-round).
    #[serde(default)]
    pub levels: Vec<(u8, (u8, u8))>,
    /// How the early game went, from the streak shown in stage 2 up to 3-2:
    /// "win" (a win streak of 5 or more), "loss" (5 or more losses) or
    /// "mixed"; none when no streak was read.
    #[serde(default)]
    pub streak: Option<String>,
    /// The longest win and loss streaks seen then.
    #[serde(default)]
    pub max_win: u32,
    #[serde(default)]
    pub max_loss: u32,
    /// Stage 2 and 3 rounds won or lost, from how the streak changed: (stage,
    /// round, won). For fitting the opening engine (tft-engine).
    #[serde(default)]
    pub rounds: Vec<(u8, u8, bool)>,
    /// Gold seen at each stage-round (the first reading).
    #[serde(default)]
    pub gold: Vec<((u8, u8), u32)>,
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
    /// Read from start to end without Riot's data (games found on screen,
    /// placements read from the end-of-game banner).
    #[serde(default)]
    pub scanned: bool,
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

/// The player's level in recognised text: "Lvl. 5", "Lv 5", "Level 5", or
/// a lone number 1-10 that is not the XP ("4/10").
pub fn parse_level(text: &str) -> Option<u8> {
    let lower = text.to_lowercase();
    let ok = |n: u32| (1..=10).contains(&n).then_some(n as u8);
    for key in ["level", "lvl", "lv"] {
        if let Some(i) = lower.find(key) {
            let rest = &lower[i + key.len()..];
            let digits: String = rest.chars().skip_while(|c| !c.is_ascii_digit()).take_while(|c| c.is_ascii_digit()).collect();
            let gap = rest.chars().take_while(|c| !c.is_ascii_digit()).count();
            if gap <= 3 {
                if let Some(n) = digits.parse().ok().and_then(ok) {
                    return Some(n);
                }
            }
        }
    }
    // Numbers not next to a slash.
    let chars: Vec<char> = lower.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let j = (i..chars.len()).find(|&k| !chars[k].is_ascii_digit()).unwrap_or(chars.len());
            let near_slash = |k: Option<usize>| k.and_then(|k| chars.get(k)).is_some_and(|c| *c == '/');
            if !near_slash(i.checked_sub(1)) && !near_slash(Some(j)) {
                let n: String = chars[i..j].iter().collect();
                if let Some(n) = n.parse().ok().and_then(ok) {
                    return Some(n);
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }
    None
}

/// Every trait in recognised trait-panel text, active or not: each line
/// naming a trait, with the first number on the line (the unit count; a
/// unique trait shows none and counts one).
pub fn parse_panel(text: &str, data: &Dataset) -> Vec<(String, u32)> {
    let names: Vec<(String, &str)> = data.traits.values().map(|t| (letters(&t.name), t.api.as_str())).filter(|(n, _)| n.len() >= 3).collect();
    let mut out: BTreeMap<String, u32> = BTreeMap::new();
    for line in text.lines() {
        let l = letters(line);
        // The longest trait name in the line ("K/DA" before "DA").
        let Some((_, api)) = names.iter().filter(|(n, _)| l.contains(n.as_str())).max_by_key(|(n, _)| n.len()) else { continue };
        let count = line.split(|c: char| !c.is_ascii_digit()).find(|p| !p.is_empty()).and_then(|p| p.parse::<u32>().ok());
        let unique = data.traits.get(*api).is_some_and(|t| t.is_unique());
        let n = match count.filter(|n| (1..=15).contains(n)) {
            Some(n) => n,
            None if unique => 1,
            None => continue,
        };
        let e = out.entry(api.to_string()).or_default();
        *e = (*e).max(n);
    }
    let mut v: Vec<(String, u32)> = out.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v
}

/// The traits in recognised trait-panel text: each line naming a trait,
/// with the first number on the line (the panel shows the unit count before
/// the name, then the breakpoints). Only traits the count activates are kept.
pub fn parse_traits(text: &str, data: &Dataset) -> Vec<(String, u32)> {
    active(&parse_panel(text, data), data)
}

/// The traits of a panel that their count activates.
pub fn active(all: &[(String, u32)], data: &Dataset) -> Vec<(String, u32)> {
    all.iter().filter(|(t, n)| data.traits.get(t).is_some_and(|x| x.reached(*n) > 0 && !x.is_unique())).cloned().collect()
}

// ---------------------------------------------------------------- units from traits

/// The units on a board, worked out from the trait panel (every trait with
/// its unit count, active or not): the set of different units whose traits
/// add up to those counts. Of the sets that fit, the likeliest at that
/// point of the game: cheap units early, units tftflow's openers use, and
/// not units that still need unlocking. Where nothing fits exactly (an
/// emblem, a trait from an augment, a misread), the set explaining the most
/// is taken and `exact` is false. A panel too long to show every trait
/// (`truncated`) lets units have traits it does not list.
pub fn units_from_traits(all: &[(String, u32)], data: &Dataset, max_units: usize, stage: u8, truncated: bool) -> Option<(Vec<String>, bool)> {
    if all.is_empty() {
        return None;
    }
    let idx: BTreeMap<&str, usize> = all.iter().enumerate().map(|(i, (t, _))| (t.as_str(), i)).collect();
    let need: Vec<u32> = all.iter().map(|t| t.1).collect();
    let in_openers: std::collections::BTreeSet<&str> = data.comps.iter().flat_map(|c| c.openers.iter().flat_map(|o| o.example.iter().map(String::as_str).chain(o.formula.iter().flat_map(|f| f.units.iter().map(String::as_str))))).collect();
    // (unit, the panel traits it adds to, how unlikely it is)
    let mut cands: Vec<(&str, Vec<usize>, f64)> = data
        .units
        .values()
        .filter(|u| !u.traits.is_empty())
        .filter_map(|u| {
            let hits: Vec<usize> = u.traits.iter().filter_map(|t| idx.get(t.as_str()).copied()).collect();
            let fits = if truncated { !hits.is_empty() } else { hits.len() == u.traits.len() };
            if !fits {
                return None;
            }
            let cost = match (stage <= 2, u.cost) {
                (true, 0..=1) => 0.0,
                (true, 2) => 0.3,
                (true, 3) => 1.0,
                (true, 4) => 3.0,
                (true, _) => 6.0,
                (false, 0..=2) => 0.1,
                (false, 3) => 0.3,
                (false, 4) => 1.5,
                (false, _) => 4.0,
            };
            let unlock = if u.unlock.is_some() { 2.0 } else { 0.0 };
            let known = if in_openers.contains(u.api.as_str()) { -0.4 } else { 0.0 };
            // A trait the panel does not list (allowed only when it is cut off).
            let hidden = (u.traits.len() - hits.len()) as f64 * 0.5;
            Some((u.api.as_str(), hits, cost + unlock + known + hidden))
        })
        .collect();
    // Units in more traits first: they settle more of the counts.
    cands.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(b.0)));

    struct Search<'a> {
        cands: &'a [(&'a str, Vec<usize>, f64)],
        max: usize,
        nodes: usize,
        best: Option<(u32, f64, Vec<usize>)>,
    }
    fn go(s: &mut Search, i: usize, left: &mut Vec<u32>, picked: &mut Vec<usize>, weight: f64) {
        s.nodes += 1;
        if s.nodes > 400_000 {
            return;
        }
        let missing: u32 = left.iter().sum();
        let better = match &s.best {
            None => true,
            Some((m, w, _)) => missing < *m || (missing == *m && weight < *w - 1e-9),
        };
        if better {
            s.best = Some((missing, weight, picked.clone()));
        }
        if missing == 0 || picked.len() >= s.max || i >= s.cands.len() {
            return;
        }
        // Nothing left that could still fill a count.
        if !s.cands[i..].iter().any(|c| c.1.iter().any(|&t| left[t] > 0)) {
            return;
        }
        let (_, hits, w) = &s.cands[i];
        if hits.iter().all(|&t| left[t] > 0) {
            hits.iter().for_each(|&t| left[t] -= 1);
            picked.push(i);
            go(s, i + 1, left, picked, weight + w);
            picked.pop();
            hits.iter().for_each(|&t| left[t] += 1);
        }
        go(s, i + 1, left, picked, weight);
    }
    let mut search = Search { cands: &cands, max: max_units.max(1), nodes: 0, best: None };
    go(&mut search, 0, &mut need.clone(), &mut Vec::new(), 0.0);
    let (missing, _, picked) = search.best?;
    if picked.is_empty() {
        return None;
    }
    let mut units: Vec<String> = picked.iter().map(|&i| cands[i].0.to_string()).collect();
    units.sort_by(|a, b| {
        let cost = |u: &String| data.units.get(u).map_or(0, |x| x.cost);
        cost(a).cmp(&cost(b)).then_with(|| a.cmp(b))
    });
    Some((units, missing == 0))
}

/// A panel listing this many traits may be cut off (it scrolls).
pub const PANEL_ROWS: usize = 9;

// ---------------------------------------------------------------- games

/// Split a VOD's observations into games: a new game starts when the stage
/// goes back (e.g. from 5-3 to 1-2) or after a long stretch with no stage.
pub fn split_games(obs: &[Observation]) -> Vec<Vec<Observation>> {
    const GAP_SECS: f64 = 600.0;
    let mut games: Vec<Vec<Observation>> = Vec::new();
    let mut last: Option<((u8, u8), f64)> = None;
    for o in obs {
        let Some(stage) = o.when() else { continue };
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
    games.retain(|g| g.iter().any(|o| o.when().is_some_and(|s| s.0 >= 2)));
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
    // The fullest board seen in each stage-round (counting every trait in
    // the panel when it was read, else the active ones).
    let size = |o: &Observation| if o.all_traits.is_empty() { units_in(&o.traits) } else { units_in(&o.all_traits) };
    let mut by_stage: BTreeMap<(u8, u8), &Observation> = BTreeMap::new();
    for o in game {
        let Some(s) = o.when() else { continue };
        if by_stage.get(&s).is_none_or(|e| size(o) > size(e)) {
            by_stage.insert(s, o);
        }
    }
    let fullest = |stage: u8| by_stage.iter().filter(|(s, _)| s.0 == stage).map(|(_, o)| *o).max_by_key(|o| size(o));
    let opener_obs = fullest(2);
    let opener_traits = opener_obs.map(|o| o.traits.clone()).unwrap_or_default();
    let final_traits = game.iter().rev().find(|o| !o.traits.is_empty()).map(|o| o.traits.clone()).unwrap_or_default();
    let solve = |o: Option<&Observation>, stage: u8| {
        let o = o.filter(|o| !o.all_traits.is_empty())?;
        let max = o.level.map_or(10, |l| l as usize + 1);
        units_from_traits(&o.all_traits, data, max, stage, o.all_traits.len() >= PANEL_ROWS)
    };
    let (opener_units, opener_units_exact) = solve(opener_obs, 2).unwrap_or_default();
    let stage3_units = solve(fullest(3), 3).map(|(u, _)| u).unwrap_or_default();

    // tftflow's openers: their example boards, by units when they are known
    // (else by traits).
    let mut opener = None;
    let mut best = 0.34;
    for c in &data.comps {
        for o in &c.openers {
            let units: Vec<String> = if o.example.is_empty() { o.formula.iter().filter_map(|s| s.units.first().cloned()).collect() } else { o.example.clone() };
            let by_traits = trait_similarity(&opener_traits, &traits_of(&units, data));
            let by_units = if opener_units.is_empty() || units.is_empty() {
                0.0
            } else {
                let shared = units.iter().filter(|u| opener_units.contains(u)).count() as f64;
                shared / (units.len() + opener_units.len()) as f64 * 2.0
            };
            let sim = by_traits.max(by_units);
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
        stages: by_stage.iter().filter(|(_, o)| !o.traits.is_empty()).map(|(s, o)| (*s, o.traits.clone())).collect(),
        from_level: game.iter().any(|o| o.stage.is_none() && o.level.is_some()),
        levels: level_ups(game),
        streak: streak_kind(game).map(|(k, _, _)| k.to_string()),
        max_win: streak_kind(game).map_or(0, |(_, w, _)| w),
        max_loss: streak_kind(game).map_or(0, |(_, _, l)| l),
        rounds: round_results(game),
        gold: gold_by_round(game),
        opener_traits,
        opener_units,
        opener_units_exact,
        stage3_units,
        opener,
        opener_packages,
        final_traits,
        final_comp,
        placement: None,
        match_id: None,
    }
}

/// Streaks of this length or longer make an early game a win or a loss streak.
pub const STREAK: u32 = 5;

/// How a game's early stage went, from the streaks read in stage 2 up to
/// 3-2: ("win" | "loss" | "mixed", longest win streak, longest loss streak).
pub fn streak_kind(game: &[Observation]) -> Option<(&'static str, u32, u32)> {
    let early: Vec<i32> = game.iter().filter(|o| o.when().is_some_and(|s| s.0 == 2 || s <= (3, 2)) && o.when().is_some_and(|s| s.0 >= 2)).filter_map(|o| o.streak).collect();
    if early.is_empty() {
        return None;
    }
    let w = early.iter().filter(|s| **s > 0).max().copied().unwrap_or(0) as u32;
    let l = early.iter().filter(|s| **s < 0).map(|s| -s).max().unwrap_or(0) as u32;
    let kind = if w >= STREAK && w >= l {
        "win"
    } else if l >= STREAK {
        "loss"
    } else {
        "mixed"
    };
    Some((kind, w, l))
}

/// Rounds won and lost, from the streak between consecutive stage-rounds
/// (stages 2 and 3): a win streak growing (or a loss streak turning into a
/// win streak of 1) is a win; the reverse a loss. Rounds where the streak
/// wasn't read on both sides are left out.
pub fn round_results(game: &[Observation]) -> Vec<(u8, u8, bool)> {
    // The last streak seen in each stage-round.
    let mut by: Vec<((u8, u8), i32)> = Vec::new();
    for o in game {
        let (Some(s), Some(k)) = (o.stage, o.streak) else { continue };
        if !(2..=3).contains(&s.0) {
            continue;
        }
        match by.last_mut() {
            Some((ls, lk)) if *ls == s => *lk = k,
            _ => by.push((s, k)),
        }
    }
    let mut out = Vec::new();
    for w in by.windows(2) {
        let ((_, a), (s, b)) = (w[0], w[1]);
        let won = if b > 0 && (b == a + 1 || (a < 0 && b == 1)) {
            Some(true)
        } else if b < 0 && (b == a - 1 || (a > 0 && b == -1)) {
            Some(false)
        } else {
            None
        };
        // The result belongs to the round before the new reading.
        if let Some(won) = won {
            out.push((s.0, s.1, won));
        }
    }
    out
}

/// The gold read at each stage-round (the first reading of it).
pub fn gold_by_round(game: &[Observation]) -> Vec<((u8, u8), u32)> {
    let mut out: Vec<((u8, u8), u32)> = Vec::new();
    for o in game {
        if let (Some(s), Some(g)) = (o.stage, o.gold) {
            if !out.iter().any(|(x, _)| *x == s) {
                out.push((s, g));
            }
        }
    }
    out
}

/// The gold in recognised text: the first whole number 0-999.
pub fn parse_gold(text: &str) -> Option<u32> {
    text.split(|c: char| !c.is_ascii_digit()).find(|p| !p.is_empty() && p.len() <= 3)?.parse().ok()
}

/// When each level was first seen, from frames where both the stage and
/// the level were read. A level lower than one already seen is a misread.
pub fn level_ups(game: &[Observation]) -> Vec<(u8, (u8, u8))> {
    let mut out: Vec<(u8, (u8, u8))> = Vec::new();
    let mut top = 0;
    for o in game {
        let (Some(stage), Some(level)) = (o.stage, o.level) else { continue };
        // A jump of more than two levels between frames is a misread too.
        if level > top && (top == 0 || level <= top + 2) {
            out.push((level, stage));
            top = level;
        }
    }
    out
}

/// A stage-round as a count of rounds from the start (1-1 is 1, 2-1 is 5:
/// stage 1 has four rounds, the rest seven), to average.
pub fn round_index(s: (u8, u8)) -> f64 {
    if s.0 <= 1 {
        s.1 as f64
    } else {
        4.0 + (s.0 as f64 - 2.0) * 7.0 + s.1 as f64
    }
}

/// The stage-round nearest a round index.
pub fn round_at(i: f64) -> (u8, u8) {
    let i = i.round().max(1.0) as i64;
    if i <= 4 {
        (1, i as u8)
    } else {
        let k = i - 5;
        ((2 + k / 7) as u8, (1 + k % 7) as u8)
    }
}

// ---------------------------------------------------------------- the overview

/// When players reach a level.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LevelRow {
    pub level: u8,
    pub games: u32,
    /// Average round reached (as a stage-round) and as a round index.
    pub avg: (u8, u8),
    pub avg_index: f64,
    /// The same over games that ended top 4, and over the rest.
    pub top4: Option<(u8, u8)>,
    pub bottom4: Option<(u8, u8)>,
    pub earliest: (u8, u8),
    pub latest: (u8, u8),
}

/// An augment as tracked players pick it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AugmentRow {
    pub api: String,
    pub picks: u32,
    pub avg_placement: f64,
    pub top4: f64,
    /// Picked first (2-1), second (3-2) or third (4-2).
    pub by_slot: [u32; 3],
}

/// Stats over tracked players: all of them together, or one.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Overview {
    pub players: Vec<String>,
    pub summary: crate::history::Summary,
    pub by_comp: Vec<(Option<u64>, crate::history::Summary)>,
    pub openers: Vec<OpenerRow>,
    pub levels: Vec<LevelRow>,
    /// VOD games the level-ups were read from.
    pub level_games: u32,
    pub augments: Vec<AugmentRow>,
    /// Augments by when they were picked (2-1, 3-2, 4-2), most picked first.
    pub augments_by_slot: [Vec<(String, u32, f64)>; 3],
}

fn avg_f(v: &[f64]) -> Option<f64> {
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
}

/// The overview of `players` (every tracked player when `None`).
pub fn overview(store: &Store, players: Option<&[String]>, data: &Dataset) -> Overview {
    overview_on(store, players, None, data)
}

/// The patches tracked players' games were on, newest first.
pub fn patches(store: &Store) -> Vec<String> {
    let mut last: BTreeMap<&str, i64> = BTreeMap::new();
    for g in store.games.values().flatten().filter(|g| !g.patch.is_empty()) {
        let e = last.entry(g.patch.as_str()).or_insert(g.started_at);
        *e = (*e).max(g.started_at);
    }
    let mut v: Vec<(&str, i64)> = last.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    v.into_iter().map(|(p, _)| p.to_string()).collect()
}

/// The overview of `players` (every tracked player when `None`), on one
/// patch (all when `None`). VOD games count on the patch of their Riot match.
pub fn overview_on(store: &Store, players: Option<&[String]>, patch: Option<&str>, data: &Dataset) -> Overview {
    let tracked: Vec<String> = store.tracked.iter().map(|t| t.riot_id.clone()).collect();
    // Without a list: the tracked players (not the player's own games).
    let keep = |p: &str| match players {
        Some(ps) => ps.iter().any(|x| x == p),
        None => tracked.is_empty() || tracked.iter().any(|x| x == p),
    };
    let on_patch = |g: &crate::history::TftGame| patch.is_none_or(|p| g.patch == p);
    let names: Vec<String> = tracked.iter().filter(|p| keep(p)).cloned().collect();
    let mut games: Vec<crate::history::TftGame> = store.games.iter().filter(|(p, _)| keep(p)).flat_map(|(_, g)| g.iter().filter(|g| on_patch(g)).cloned()).collect();
    games.iter_mut().for_each(|g| crate::history::resolve(g, data));
    let mut st = crate::history::stats(&games, data);
    let patch_of: BTreeMap<&str, &str> = store.games.values().flatten().map(|g| (g.id.as_str(), g.patch.as_str())).collect();
    let vods: Vec<VodRecord> = store
        .vods
        .iter()
        .filter(|r| keep(&r.player))
        .map(|r| {
            let mut r = r.clone();
            if let Some(p) = patch {
                r.games.retain(|g| g.match_id.as_deref().and_then(|m| patch_of.get(m)).is_some_and(|gp| *gp == p));
            }
            r
        })
        .collect();

    // Without Riot's games, the placements read from the VODs.
    if st.overall.games == 0 {
        let read: Vec<crate::history::TftGame> = vods.iter().flat_map(|r| r.games.iter()).filter_map(|g| g.placement).map(|p| crate::history::TftGame { placement: p, ..Default::default() }).collect();
        st.overall = crate::history::Summary::of(read.iter());
        let mut by: BTreeMap<Option<u64>, Vec<crate::history::TftGame>> = BTreeMap::new();
        for g in vods.iter().flat_map(|r| r.games.iter()).filter(|g| g.placement.is_some()) {
            by.entry(g.final_comp).or_default().push(crate::history::TftGame { placement: g.placement.unwrap_or(0), ..Default::default() });
        }
        st.by_comp = by.into_iter().map(|(c, gs)| (c, crate::history::Summary::of(gs.iter()))).collect();
        st.by_comp.sort_by(|a, b| b.1.games.cmp(&a.1.games));
    }

    // Levels.
    let mut by_level: BTreeMap<u8, (Vec<f64>, Vec<f64>, Vec<f64>)> = BTreeMap::new();
    let mut level_games = 0;
    for g in vods.iter().flat_map(|r| &r.games) {
        if g.levels.is_empty() {
            continue;
        }
        level_games += 1;
        for (lvl, s) in &g.levels {
            // Level 2 and 3 come on their own; the choice starts at 4.
            if *lvl < 4 {
                continue;
            }
            let e = by_level.entry(*lvl).or_default();
            let i = round_index(*s);
            e.0.push(i);
            match g.placement {
                Some(p) if p <= 4 => e.1.push(i),
                Some(_) => e.2.push(i),
                None => {}
            }
        }
    }
    let levels = by_level
        .into_iter()
        .map(|(level, (all, top, bottom))| {
            let a = avg_f(&all).unwrap_or(0.0);
            LevelRow {
                level,
                games: all.len() as u32,
                avg: round_at(a),
                avg_index: a,
                top4: avg_f(&top).map(round_at),
                bottom4: avg_f(&bottom).map(round_at),
                earliest: round_at(all.iter().copied().fold(f64::MAX, f64::min)),
                latest: round_at(all.iter().copied().fold(0.0, f64::max)),
            }
        })
        .collect();

    // Augments, from Riot's match data (in the order they were picked).
    let mut augs: BTreeMap<String, (Vec<u32>, [u32; 3])> = BTreeMap::new();
    for g in games.iter().filter(|g| g.placement > 0) {
        for (i, a) in g.augments.iter().enumerate() {
            let e = augs.entry(a.clone()).or_default();
            e.0.push(g.placement);
            if i < 3 {
                e.1[i] += 1;
            }
        }
    }
    let mut augments: Vec<AugmentRow> = augs
        .iter()
        .map(|(api, (places, slots))| AugmentRow {
            api: api.clone(),
            picks: places.len() as u32,
            avg_placement: places.iter().sum::<u32>() as f64 / places.len() as f64,
            top4: places.iter().filter(|p| **p <= 4).count() as f64 / places.len() as f64,
            by_slot: *slots,
        })
        .collect();
    augments.sort_by(|a, b| b.picks.cmp(&a.picks).then_with(|| a.avg_placement.total_cmp(&b.avg_placement)));
    let augments_by_slot = [0, 1, 2].map(|i| {
        let mut v: Vec<(String, u32, f64)> = augments.iter().filter(|a| a.by_slot[i] > 0).map(|a| (a.api.clone(), a.by_slot[i], a.avg_placement)).collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.2.total_cmp(&b.2)));
        v.truncate(12);
        v
    });

    Overview { players: names, summary: st.overall, by_comp: st.by_comp, openers: opener_stats(&vods, data), levels, level_games, augments, augments_by_slot }
}

// ---------------------------------------------------------------- advice while playing

/// A tracked player's game whose opener looked like the player's board.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProGame {
    pub player: String,
    pub opener_units: Vec<String>,
    pub opener_traits: Vec<(String, u32)>,
    pub final_comp: Option<u64>,
    pub placement: Option<u32>,
    /// The VOD and seconds into it, to watch the game.
    pub source: String,
    pub at: f64,
    pub similarity: f64,
}

/// What tracked players did from boards like the player's.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProAdvice {
    pub games: u32,
    pub avg_placement: Option<f64>,
    /// Comps they went into: (comp id, games, average placement).
    pub into: Vec<(Option<u64>, u32, Option<f64>)>,
    /// When they reached each level in those games.
    pub levels: Vec<LevelRow>,
    /// The closest games, closest first.
    pub examples: Vec<ProGame>,
    /// How those early games went: win streaks, loss streaks, mixed.
    #[serde(default)]
    pub streaks: [u32; 3],
}

/// How much a tracked player's opener looks like the player's units (0..1):
/// the share of the player's units in it, else of their traits.
fn board_similarity(mine: &[String], my_traits: &[(String, u32)], g: &VodGame) -> f64 {
    if !g.opener_units.is_empty() {
        let shared = mine.iter().filter(|u| g.opener_units.contains(u)).count();
        if shared < 2.min(mine.len()) {
            return 0.0;
        }
        return shared as f64 / mine.len().max(1) as f64;
    }
    trait_similarity(my_traits, &g.opener_traits)
}

/// Tracked players' games from boards like `units` (the player's units
/// now): what they went into, how it went and when they levelled.
pub fn pro_advice(store: &Store, units: &[String], data: &Dataset) -> ProAdvice {
    if units.len() < 2 {
        return ProAdvice::default();
    }
    let my_traits = traits_of(units, data);
    let mut similar: Vec<(f64, &VodRecord, &VodGame)> = store
        .vods
        .iter()
        .flat_map(|r| r.games.iter().map(move |g| (r, g)))
        .filter(|(r, g)| !r.player.is_empty() && (!g.opener_units.is_empty() || !g.opener_traits.is_empty()))
        .map(|(r, g)| (board_similarity(units, &my_traits, g), r, g))
        .filter(|(s, _, _)| *s >= 0.5)
        .collect();
    similar.sort_by(|a, b| b.0.total_cmp(&a.0));
    let places: Vec<u32> = similar.iter().filter_map(|(_, _, g)| g.placement).collect();
    let mut into: BTreeMap<Option<u64>, (u32, Vec<u32>)> = BTreeMap::new();
    for (_, _, g) in &similar {
        let e = into.entry(g.final_comp).or_default();
        e.0 += 1;
        e.1.extend(g.placement);
    }
    let mut into: Vec<(Option<u64>, u32, Option<f64>)> = into.into_iter().map(|(c, (n, p))| (c, n, avg(&p))).collect();
    into.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.2.unwrap_or(9.0).total_cmp(&b.2.unwrap_or(9.0))));
    // Level-ups in those games, as the overview counts them.
    let sub = Store { vods: similar.iter().map(|(_, r, g)| VodRecord { player: r.player.clone(), games: vec![(*g).clone()], ..Default::default() }).collect(), ..Default::default() };
    let levels = overview(&sub, None, data).levels;
    let mut streaks = [0u32; 3];
    for (_, _, g) in &similar {
        match g.streak.as_deref() {
            Some("win") => streaks[0] += 1,
            Some("loss") => streaks[1] += 1,
            Some(_) => streaks[2] += 1,
            None => {}
        }
    }
    ProAdvice {
        streaks,
        games: similar.len() as u32,
        avg_placement: avg(&places),
        into,
        levels,
        examples: similar
            .iter()
            .take(6)
            .map(|(s, r, g)| ProGame {
                player: r.player.clone(),
                opener_units: g.opener_units.clone(),
                opener_traits: g.opener_traits.clone(),
                final_comp: g.final_comp,
                placement: g.placement,
                source: r.source.clone(),
                at: g.start,
                similarity: *s,
            })
            .collect(),
    }
}

// ---------------------------------------------------------------- trends

/// How something's play and results moved between two patches.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TrendRow {
    /// Comp id (as text), opener name or augment API name.
    pub key: String,
    /// Share of games (0..1) now and before.
    pub share: f64,
    pub share_before: f64,
    pub avg: Option<f64>,
    pub avg_before: Option<f64>,
    pub games: u32,
}

/// What changed between `before` and `now` (patches) among tracked players.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Trends {
    pub now: String,
    pub before: String,
    pub games: u32,
    pub games_before: u32,
    /// Each sorted by how much more it is played now (most risen first).
    pub comps: Vec<TrendRow>,
    pub openers: Vec<TrendRow>,
    pub augments: Vec<TrendRow>,
}

fn trend_rows(now: Vec<(String, u32, Option<f64>)>, before: Vec<(String, u32, Option<f64>)>, total: f64, total_before: f64) -> Vec<TrendRow> {
    let mut map: BTreeMap<String, TrendRow> = BTreeMap::new();
    for (k, n, a) in now {
        let e = map.entry(k.clone()).or_insert_with(|| TrendRow { key: k, ..Default::default() });
        e.share = n as f64 / total.max(1.0);
        e.avg = a;
        e.games = n;
    }
    for (k, n, a) in before {
        let e = map.entry(k.clone()).or_insert_with(|| TrendRow { key: k, ..Default::default() });
        e.share_before = n as f64 / total_before.max(1.0);
        e.avg_before = a;
    }
    let mut v: Vec<TrendRow> = map.into_values().collect();
    v.sort_by(|a, b| (b.share - b.share_before).total_cmp(&(a.share - a.share_before)));
    v
}

/// Tracked players' comps, openers and augments on the newest patch against
/// the one before (or `None` when there is only one patch).
pub fn trends(store: &Store, data: &Dataset) -> Option<Trends> {
    let ps = patches(store);
    let (now, before) = (ps.first()?, ps.get(1)?);
    let a = overview_on(store, None, Some(now), data);
    let b = overview_on(store, None, Some(before), data);
    let comps = |o: &Overview| o.by_comp.iter().filter_map(|(c, s)| c.map(|c| (c.to_string(), s.games, Some(s.avg_placement)))).collect::<Vec<_>>();
    let openers = |o: &Overview| o.openers.iter().map(|r| (r.opener.clone(), r.games, r.avg_placement)).collect::<Vec<_>>();
    let augs = |o: &Overview| o.augments.iter().map(|r| (r.api.clone(), r.picks, Some(r.avg_placement))).collect::<Vec<_>>();
    let vod_games = |o: &Overview| o.openers.iter().map(|r| r.games).sum::<u32>() as f64;
    Some(Trends {
        now: now.clone(),
        before: before.clone(),
        games: a.summary.games,
        games_before: b.summary.games,
        comps: trend_rows(comps(&a), comps(&b), a.summary.games as f64, b.summary.games as f64),
        openers: trend_rows(openers(&a), openers(&b), vod_games(&a), vod_games(&b)),
        augments: trend_rows(augs(&a), augs(&b), a.summary.games as f64, b.summary.games as f64),
    })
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
    /// Its units as worked out from the trait panel (the most seen board).
    #[serde(default)]
    pub units: Vec<String>,
    pub games: u32,
    /// Players who opened it.
    pub players: Vec<String>,
    /// Comps it ended as: (comp id, games, average placement where known).
    pub into: Vec<(Option<u64>, u32, Option<f64>)>,
    pub avg_placement: Option<f64>,
    /// Games where the early streak was read: win streaks, loss streaks, mixed.
    #[serde(default)]
    pub streaks: [u32; 3],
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
    let mut boards: BTreeMap<String, BTreeMap<Vec<String>, u32>> = BTreeMap::new();
    for r in records {
        for g in &r.games {
            // A game whose early boards could not be read.
            if g.opener.is_none() && g.opener_traits.is_empty() {
                continue;
            }
            let key = opener_key(g, data);
            if !g.opener_units.is_empty() {
                // Boards that explain every trait count weigh more.
                *boards.entry(key.clone()).or_default().entry(g.opener_units.clone()).or_default() += if g.opener_units_exact { 2 } else { 1 };
            }
            let e = rows.entry(key.clone()).or_insert_with(|| (OpenerRow { opener: key, traits: g.opener_traits.clone(), ..Default::default() }, BTreeMap::new(), BTreeMap::new(), Vec::new()));
            e.0.games += 1;
            match g.streak.as_deref() {
                Some("win") => e.0.streaks[0] += 1,
                Some("loss") => e.0.streaks[1] += 1,
                Some(_) => e.0.streaks[2] += 1,
                None => {}
            }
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
            row.units = boards.get(&row.opener).and_then(|b| b.iter().max_by_key(|(_, n)| **n)).map(|(u, _)| u.clone()).unwrap_or_default();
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
    fn rounds_and_gold_from_readings() {
        let o = |stage: (u8, u8), streak: i32, gold: u32| Observation { stage: Some(stage), streak: Some(streak), gold: Some(gold), ..Default::default() };
        // W, W, L, L, then a win.
        let g = vec![o((2, 1), 1, 4), o((2, 2), 2, 9), o((2, 2), 2, 10), o((2, 3), 3, 14), o((2, 5), -1, 20), o((2, 6), -2, 26), o((3, 1), 1, 33)];
        assert_eq!(round_results(&g), vec![(2, 2, true), (2, 3, true), (2, 5, false), (2, 6, false), (3, 1, true)]);
        assert_eq!(gold_by_round(&g)[1], ((2, 2), 9));
        assert_eq!(parse_gold("💰 23"), Some(23));
        assert_eq!(parse_gold("gold"), None);
        // A misread jump isn't a result.
        let bad = vec![o((2, 1), 1, 0), o((2, 2), 4, 0)];
        assert!(round_results(&bad).is_empty());
    }

    #[test]
    fn early_streaks() {
        let o = |stage: (u8, u8), streak: Option<i32>| Observation { stage: Some(stage), streak, ..Default::default() };
        let win = vec![o((1, 4), Some(3)), o((2, 1), Some(4)), o((2, 3), Some(6)), o((3, 2), Some(7)), o((4, 1), Some(-2))];
        assert_eq!(streak_kind(&win), Some(("win", 7, 0)), "stage 4 doesn't count");
        let loss = vec![o((2, 1), Some(-2)), o((2, 5), Some(-5)), o((3, 1), Some(-6))];
        assert_eq!(streak_kind(&loss), Some(("loss", 0, 6)));
        let mixed = vec![o((2, 1), Some(2)), o((2, 3), Some(-1)), o((2, 5), Some(3))];
        assert_eq!(streak_kind(&mixed), Some(("mixed", 3, 1)));
        assert_eq!(streak_kind(&[o((2, 1), None)]), None);
        let g = summarize(&loss, &data(), None);
        assert_eq!((g.streak.as_deref(), g.max_loss), (Some("loss"), 6));
    }

    #[test]
    fn levels_from_text() {
        assert_eq!(parse_level("Lvl. 5"), Some(5));
        assert_eq!(parse_level("Lv 10  0/84"), Some(10));
        assert_eq!(parse_level("Level: 7"), Some(7));
        assert_eq!(parse_level("4/10\n6"), Some(6));
        assert_eq!(parse_level("2/6"), None);
        assert_eq!(parse_level(""), None);
        assert_eq!(stage_for_level(3), (2, 1));
        assert_eq!(stage_for_level(8), (4, 2));
    }

    #[test]
    fn rounds_count_and_back() {
        for s in [(1, 1), (1, 4), (2, 1), (2, 7), (3, 2), (4, 5), (6, 1)] {
            assert_eq!(round_at(round_index(s)), s);
        }
        assert_eq!(round_index((2, 1)), 5.0);
        assert_eq!(round_at((round_index((3, 2)) + round_index((3, 4))) / 2.0), (3, 3));
    }

    #[test]
    fn units_come_from_every_trait_in_the_panel() {
        let d = data();
        // Gnar (Penta, Trick), Olaf (Penta, Jugg), Gragas (Jugg, KDA):
        // Penta 2, Jugg 2, Trick 1, KDA 1 fits exactly.
        let all = [("Penta", 2), ("Jugg", 2), ("Trick", 1), ("KDA", 1)].map(|(t, n)| (t.to_string(), n)).to_vec();
        let (units, exact) = units_from_traits(&all, &d, 10, 2, false).unwrap();
        assert!(exact);
        assert_eq!(units, vec!["Gnar", "Gragas", "Olaf"]);
        // Penta 3 needs Karthus too.
        let all = [("Penta", 3), ("Jugg", 2), ("Trick", 1), ("KDA", 1)].map(|(t, n)| (t.to_string(), n)).to_vec();
        let (units, exact) = units_from_traits(&all, &d, 10, 2, false).unwrap();
        assert!(exact);
        assert_eq!(units.len(), 4);
        assert!(units.contains(&"Karthus".to_string()));
        // An emblem's extra count: the best fit, not exact.
        let all = [("Penta", 2), ("Jugg", 3)].map(|(t, n)| (t.to_string(), n)).to_vec();
        let (units, exact) = units_from_traits(&all, &d, 10, 2, false).unwrap();
        assert!(!exact);
        assert!(units.contains(&"Olaf".to_string()));
        // At most as many units as the level allows.
        let all = [("Penta", 3), ("Jugg", 2), ("Trick", 1), ("KDA", 1)].map(|(t, n)| (t.to_string(), n)).to_vec();
        assert!(units_from_traits(&all, &d, 3, 2, false).unwrap().0.len() <= 3);
        assert!(units_from_traits(&[], &d, 10, 2, false).is_none());
    }

    #[test]
    fn level_ups_and_the_overview() {
        let d = data();
        let o = |t: f64, stage: (u8, u8), level: u8| Observation { t, stage: Some(stage), level: Some(level), ..Default::default() };
        let game = vec![o(0.0, (1, 4), 2), o(20.0, (2, 1), 3), o(40.0, (2, 2), 9), o(60.0, (2, 3), 4), o(80.0, (2, 5), 5), o(100.0, (3, 2), 6), o(120.0, (3, 2), 5)];
        assert_eq!(level_ups(&game), vec![(2, (1, 4)), (3, (2, 1)), (4, (2, 3)), (5, (2, 5)), (6, (3, 2))]);

        let g = |id: &str, place: u32, augs: &[&str]| crate::history::TftGame { id: id.into(), placement: place, augments: augs.iter().map(|s| s.to_string()).collect(), ..Default::default() };
        let mut store = Store::default();
        store.tracked = vec![Tracked { riot_id: "A#1".into(), ..Default::default() }, Tracked { riot_id: "B#1".into(), ..Default::default() }];
        store.games.insert("A#1".into(), vec![g("m1", 1, &["Aug1", "Aug2"]), g("m2", 5, &["Aug1"])]);
        store.games.insert("B#1".into(), vec![g("m3", 3, &["Aug3", "Aug1"])]);
        let vg = |place: u32, l4: (u8, u8)| VodGame { placement: Some(place), levels: vec![(4, l4), (5, (2, 5))], ..Default::default() };
        store.vods = vec![VodRecord { player: "A#1".into(), games: vec![vg(1, (2, 1)), vg(6, (2, 5))], ..Default::default() }, VodRecord { player: "B#1".into(), games: vec![vg(2, (2, 3))], ..Default::default() }];

        let all = overview(&store, None, &d);
        assert_eq!(all.players.len(), 2);
        assert_eq!(all.summary.games, 3);
        assert_eq!(all.level_games, 3);
        let l4 = all.levels.iter().find(|l| l.level == 4).unwrap();
        assert_eq!((l4.games, l4.avg, l4.earliest, l4.latest), (3, (2, 3), (2, 1), (2, 5)));
        assert_eq!((l4.top4, l4.bottom4), (Some((2, 2)), Some((2, 5))));
        let a1 = &all.augments[0];
        assert_eq!((a1.api.as_str(), a1.picks, a1.by_slot), ("Aug1", 3, [2, 1, 0]));
        assert!((a1.avg_placement - 3.0).abs() < 1e-9);
        assert_eq!(all.augments_by_slot[0][0].0, "Aug1");

        let one = overview(&store, Some(&["B#1".to_string()]), &d);
        assert_eq!((one.players.clone(), one.summary.games, one.level_games), (vec!["B#1".to_string()], 1, 1));
        assert_eq!(one.levels[0].avg, (2, 3));
    }

    #[test]
    fn advice_from_boards_like_mine() {
        let d = data();
        let vg = |units: &[&str], comp: u64, place: u32| VodGame { opener_units: units.iter().map(|s| s.to_string()).collect(), final_comp: Some(comp), placement: Some(place), levels: vec![(4, (2, 1))], ..Default::default() };
        let store = Store {
            vods: vec![
                VodRecord { player: "A#1".into(), source: "https://twitch.tv/videos/1".into(), games: vec![vg(&["Gnar", "Olaf", "Gragas"], 1, 2), vg(&["Kaisa", "Karthus"], 9, 7)], ..Default::default() },
                VodRecord { player: "B#1".into(), games: vec![vg(&["Gnar", "Olaf", "Kaisa", "Gragas"], 1, 4)], ..Default::default() },
            ],
            ..Default::default()
        };
        let mine = ["Gnar".to_string(), "Olaf".to_string()];
        let a = pro_advice(&store, &mine, &d);
        assert_eq!(a.games, 2);
        assert_eq!(a.into, vec![(Some(1), 2, Some(3.0))]);
        assert_eq!(a.avg_placement, Some(3.0));
        assert_eq!(a.levels[0].avg, (2, 1));
        assert_eq!(a.examples[0].similarity, 1.0);
        assert!(pro_advice(&store, &mine[..1], &d).games == 0);
    }

    #[test]
    fn placements_from_vods_without_riot_games() {
        let d = data();
        let vg = |p: u32, c: u64| VodGame { placement: Some(p), final_comp: Some(c), opener: Some("X".into()), ..Default::default() };
        let store = Store { tracked: vec![Tracked { riot_id: "dishsoap".into(), twitch: "dishsoap".into(), ..Default::default() }], vods: vec![VodRecord { player: "dishsoap".into(), games: vec![vg(1, 1), vg(3, 1), vg(8, 2)], scanned: true, ..Default::default() }], ..Default::default() };
        let o = overview(&store, None, &d);
        assert_eq!(o.summary.games, 3);
        assert!((o.summary.avg_placement - 4.0).abs() < 1e-9);
        assert_eq!(o.by_comp[0], (Some(1), crate::history::Summary { games: 2, avg_placement: 2.0, top4: 1.0, wins: 1 }));
    }

    #[test]
    fn patches_and_trends() {
        let d = data();
        let g = |id: &str, patch: &str, at: i64, place: u32, augs: &[&str]| crate::history::TftGame { id: id.into(), patch: patch.into(), started_at: at, placement: place, augments: augs.iter().map(|s| s.to_string()).collect(), ..Default::default() };
        let mut store = Store::default();
        store.tracked = vec![Tracked { riot_id: "A#1".into(), ..Default::default() }];
        store.games.insert("A#1".into(), vec![g("m1", "16.2", 100, 2, &["Old"]), g("m2", "16.2", 110, 6, &["Old"]), g("m3", "16.3", 200, 1, &["New"]), g("m4", "16.3", 210, 3, &["New", "Old"])]);
        // The player's own VOD game is not a tracked player's.
        store.vods = vec![VodRecord { player: "Me#1".into(), games: vec![VodGame { opener: Some("Mine".into()), match_id: Some("x".into()), ..Default::default() }], ..Default::default() }];
        assert_eq!(patches(&store), vec!["16.3", "16.2"]);
        assert_eq!(overview_on(&store, None, Some("16.3"), &d).summary.games, 2);
        assert!(overview(&store, None, &d).openers.is_empty());
        let t = trends(&store, &d).unwrap();
        assert_eq!((t.now.as_str(), t.before.as_str(), t.games, t.games_before), ("16.3", "16.2", 2, 2));
        assert_eq!(t.augments[0].key, "New");
        assert_eq!((t.augments[0].share, t.augments[0].share_before), (1.0, 0.0));
        assert_eq!(t.augments.last().unwrap().key, "Old");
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
        Observation { t, stage: Some(stage), traits: traits.iter().map(|(a, n)| (a.to_string(), *n)).collect(), ..Default::default() }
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
            Observation { t: 1150.0, stage: None, ..Default::default() },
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

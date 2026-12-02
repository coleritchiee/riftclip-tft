//! The state of the game from ladder boards (the Explorer's pool: every
//! board of top players' matches, from Riot's API): how each comp actually
//! does, against tftflow's tier for it; what wins inside a comp (items on
//! its carries, augments, level, 3-stars, flex units); and augments overall.
//!
//! Placements are noisy (a board's placement has a spread of about 2.3), so
//! every average here comes with how sure it is: averages are pulled toward
//! what is expected without the evidence (4.5 for a board, the comp's own
//! average for something inside a comp) by as many "virtual games" as
//! `PRIOR_GAMES`, and an interval of about 90% is given. Small samples then
//! cannot top a list by luck.

use crate::history::TftGame;
use crate::model::{Comp, Dataset, Tier};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The spread of a single placement (1..8, uniform): sqrt(63/12).
pub const PLACEMENT_SD: f64 = 2.291;
/// How many games of evidence the expected value counts for.
pub const PRIOR_GAMES: f64 = 20.0;
/// Fewer boards than this and a row is not shown.
pub const MIN_GAMES: u32 = 8;

/// A placement average with how sure it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Est {
    pub n: u32,
    /// Plain average placement.
    pub avg: f64,
    /// Average pulled toward the prior by `PRIOR_GAMES` games: what to rank by.
    pub shrunk: f64,
    /// About 90% interval of the true average.
    pub lo: f64,
    pub hi: f64,
    pub top4: f64,
    pub win: f64,
}

impl Est {
    pub fn of(places: &[u32], prior: f64) -> Est {
        let n = places.len();
        if n == 0 {
            return Est { shrunk: prior, lo: 1.0, hi: 8.0, ..Default::default() };
        }
        let sum: f64 = places.iter().map(|&p| p as f64).sum();
        let nf = n as f64;
        let avg = sum / nf;
        let shrunk = (sum + prior * PRIOR_GAMES) / (nf + PRIOR_GAMES);
        let se = PLACEMENT_SD / (nf + PRIOR_GAMES).sqrt();
        Est {
            n: n as u32,
            avg,
            shrunk,
            lo: (shrunk - 1.645 * se).max(1.0),
            hi: (shrunk + 1.645 * se).min(8.0),
            top4: places.iter().filter(|&&p| p <= 4).count() as f64 / nf,
            win: places.iter().filter(|&&p| p == 1).count() as f64 / nf,
        }
    }

    /// From a count and an average (as a stats site gives them), with the
    /// same pull toward the prior. `top4` and `win` are shares.
    pub fn from_summary(n: u32, avg: f64, top4: f64, win: f64, prior: f64) -> Est {
        if n == 0 {
            return Est { shrunk: prior, lo: 1.0, hi: 8.0, ..Default::default() };
        }
        let nf = n as f64;
        let shrunk = (avg * nf + prior * PRIOR_GAMES) / (nf + PRIOR_GAMES);
        let se = PLACEMENT_SD / (nf + PRIOR_GAMES).sqrt();
        Est { n, avg, shrunk, lo: (shrunk - 1.645 * se).max(1.0), hi: (shrunk + 1.645 * se).min(8.0), top4, win }
    }

    /// "low", "ok" or "high": how much to trust it.
    pub fn confidence(&self) -> &'static str {
        match self.n {
            0..=24 => "low",
            25..=99 => "ok",
            _ => "high",
        }
    }
}

/// Something measured against a baseline (inside a comp, or all boards).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub key: String,
    pub est: Est,
    /// Share of the baseline's boards that have it.
    pub freq: f64,
    /// Its shrunk average minus the baseline's (negative is better).
    pub delta: f64,
    /// The delta in standard errors: beyond about 1.6 it is unlikely to be luck.
    pub z: f64,
    /// For augments overall: the effect inside the comps it was played in
    /// (each board against its own comp's average), so an augment is not
    /// credited for the comps it tends to go with. Shrunk toward 0.
    #[serde(default)]
    pub adj: Option<f64>,
    #[serde(default)]
    pub adj_z: Option<f64>,
}

fn row(key: String, places: &[u32], base: &Est, base_n: usize) -> Row {
    let e = Est::of(places, base.avg);
    let delta = e.shrunk - base.avg;
    let se = PLACEMENT_SD / (e.n as f64 + PRIOR_GAMES).sqrt();
    Row { key, est: e, freq: places.len() as f64 / base_n.max(1) as f64, delta, z: delta / se, adj: None, adj_z: None }
}

fn rows(groups: BTreeMap<String, Vec<u32>>, base: &Est, base_n: usize, min: u32) -> Vec<Row> {
    let mut v: Vec<Row> = groups.into_iter().filter(|(_, p)| p.len() as u32 >= min).map(|(k, p)| row(k, &p, base, base_n)).collect();
    v.sort_by(|a, b| a.delta.total_cmp(&b.delta));
    v
}

fn unit_key(u: &crate::history::GameUnit) -> String {
    u.api.clone().unwrap_or_else(|| u.id.clone())
}

/// A tier from a shrunk average placement among top players' boards (all
/// boards average 4.5).
pub fn tier_of(shrunk: f64) -> Tier {
    match shrunk {
        x if x <= 3.7 => Tier::SPlus,
        x if x <= 3.95 => Tier::S,
        x if x <= 4.2 => Tier::A,
        x if x <= 4.45 => Tier::B,
        x if x <= 4.7 => Tier::C,
        _ => Tier::D,
    }
}

/// Tier steps from `b` to `a` (positive: `a` is higher).
pub fn tier_gap(a: Tier, b: Tier) -> i32 {
    tier_rank(a) - tier_rank(b)
}

fn tier_rank(t: Tier) -> i32 {
    match t {
        Tier::D => 0,
        Tier::C => 1,
        Tier::B => 2,
        Tier::A => 3,
        Tier::S => 4,
        Tier::SPlus => 5,
        Tier::Op => 6,
    }
}

fn tier_from_rank(r: i32) -> Tier {
    match r.clamp(0, 6) {
        0 => Tier::D,
        1 => Tier::C,
        2 => Tier::B,
        3 => Tier::A,
        4 => Tier::S,
        5 => Tier::SPlus,
        _ => Tier::Op,
    }
}

/// How a comp does on the ladder, against tftflow's tier.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CompMeta {
    pub comp: u64,
    pub est: Est,
    /// Share of boards that are this comp.
    pub play_rate: f64,
    pub data_tier: Tier,
    pub flow_tier: Tier,
    /// Data tier (against the matched boards' baseline) minus tftflow's, in tier steps (positive: better than tftflow says).
    pub gap: i32,
    /// The tier to plan with: the data's where there is enough of it,
    /// tftflow's where there is not, in between otherwise.
    pub blended: Tier,
    pub confidence: String,
    /// Against the patch before: change in shrunk average and in play rate.
    pub trend: Option<(f64, f64)>,
    /// Its boards with no other player in the lobby on the same comp, and
    /// with at least one (the boards of a match share its id).
    #[serde(default)]
    pub alone: Option<Est>,
    #[serde(default)]
    pub contested: Option<Est>,
    /// Share of its boards that had company.
    #[serde(default)]
    pub contest_rate: f64,
}

/// Comps, augments and units on the ladder.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub patch: Option<String>,
    pub previous: Option<String>,
    pub boards: u32,
    /// Share of boards matched to a tftflow comp.
    pub matched: f64,
    /// Average placement of the matched boards. Boards knocked out early
    /// have fewer units and match no comp as often, so matched boards do
    /// better than 4.5; comps are tiered against this, not 4.5.
    pub baseline: f64,
    pub comps: Vec<CompMeta>,
    /// Augments against all boards.
    pub augments: Vec<Row>,
    /// Units against all boards (fielded at all), and when 3-starred against
    /// fielded.
    pub units: Vec<Row>,
    pub three_stars: Vec<Row>,
    /// By comp: augments, and items on any of its units, against the comp's
    /// own average.
    #[serde(default)]
    pub comp_augments: BTreeMap<u64, Vec<Row>>,
    #[serde(default)]
    pub comp_items: BTreeMap<u64, Vec<Row>>,
    /// Items on any unit, against all boards (from tactics.tools; empty for
    /// the player's own collection).
    #[serde(default)]
    pub items: Vec<Row>,
    /// Trait levels reached ("Trait:style"), against all boards (tactics.tools).
    #[serde(default)]
    pub traits: Vec<Row>,
    /// Where the boards come from: "ladder" (collected with the player's
    /// key) or "tactics.tools".
    #[serde(default)]
    pub source: String,
}

/// The tier to plan with, from tftflow's and the data's.
pub fn blend(flow: Tier, data: Tier, est: &Est) -> Tier {
    let (f, d) = (tier_rank(flow), tier_rank(data));
    match est.n {
        0..=14 => flow,
        15..=59 => tier_from_rank((f + d + if d > f { 1 } else { 0 }) / 2),
        _ => data,
    }
}

/// Boards of a patch (all when `None`), each with the comp it is closest to.
fn tagged<'a>(pool: &'a [TftGame], patch: Option<&str>, data: &Dataset) -> Vec<(&'a TftGame, Option<u64>)> {
    pool.iter().filter(|g| g.placement > 0 && patch.is_none_or(|p| g.patch == p)).map(|g| (g, crate::history::closest_comp(g, data))).collect()
}

fn comp_ests(boards: &[(&TftGame, Option<u64>)]) -> BTreeMap<u64, Vec<u32>> {
    let mut m: BTreeMap<u64, Vec<u32>> = BTreeMap::new();
    for (g, c) in boards {
        if let Some(c) = c {
            m.entry(*c).or_default().push(g.placement);
        }
    }
    m
}

/// The patches in the pool, newest first (by the latest game on each).
pub fn patches(pool: &[TftGame]) -> Vec<String> {
    let mut last: BTreeMap<&str, i64> = BTreeMap::new();
    for g in pool.iter().filter(|g| !g.patch.is_empty()) {
        let e = last.entry(&g.patch).or_insert(g.started_at);
        *e = (*e).max(g.started_at);
    }
    let mut v: Vec<(&str, i64)> = last.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    v.into_iter().map(|(p, _)| p.to_string()).collect()
}

/// The ladder report for a patch (the newest when `None`; all patches when
/// `Some("all")`).
pub fn report(pool: &[TftGame], data: &Dataset, patch: Option<&str>) -> Report {
    let ps = patches(pool);
    let patch: Option<String> = match patch {
        Some("all") => None,
        Some(p) => Some(p.to_string()),
        None => ps.first().cloned(),
    };
    let previous = patch.as_ref().and_then(|p| ps.iter().position(|x| x == p)).and_then(|i| ps.get(i + 1)).cloned();
    let boards = tagged(pool, patch.as_deref(), data);
    let n = boards.len();
    let all: Vec<u32> = boards.iter().map(|(g, _)| g.placement).collect();
    let base = Est::of(&all, 4.5);
    let by_comp = comp_ests(&boards);
    let matched_places: Vec<u32> = by_comp.values().flatten().copied().collect();
    let baseline = if matched_places.is_empty() { 4.5 } else { matched_places.iter().sum::<u32>() as f64 / matched_places.len() as f64 };
    let offset = baseline - 4.5;
    let before = previous.as_deref().map(|p| {
        let b = tagged(pool, Some(p), data);
        let total = b.len().max(1) as f64;
        let bm: Vec<u32> = comp_ests(&b).values().flatten().copied().collect();
        let bb = if bm.is_empty() { 4.5 } else { bm.iter().sum::<u32>() as f64 / bm.len() as f64 };
        comp_ests(&b).into_iter().map(|(c, pl)| (c, (Est::of(&pl, bb), pl.len() as f64 / total, bb))).collect::<BTreeMap<_, _>>()
    });
    // Lobbies: how many boards of each comp each match had.
    let mut lobby: BTreeMap<(&str, u64), u32> = BTreeMap::new();
    for (g, c) in &boards {
        if let Some(c) = c {
            *lobby.entry((g.id.as_str(), *c)).or_default() += 1;
        }
    }
    let mut split: BTreeMap<u64, (Vec<u32>, Vec<u32>)> = BTreeMap::new();
    for (g, c) in &boards {
        if let Some(c) = c {
            let e = split.entry(*c).or_default();
            if lobby[&(g.id.as_str(), *c)] > 1 {
                e.1.push(g.placement);
            } else {
                e.0.push(g.placement);
            }
        }
    }
    let mut comps: Vec<CompMeta> = data
        .comps
        .iter()
        .map(|c| {
            let places = by_comp.get(&c.id).cloned().unwrap_or_default();
            let est = Est::of(&places, baseline);
            let data_tier = tier_of(est.shrunk - offset);
            let play_rate = places.len() as f64 / n.max(1) as f64;
            CompMeta {
                comp: c.id,
                est,
                play_rate,
                data_tier,
                flow_tier: c.tier,
                gap: tier_rank(data_tier) - tier_rank(c.tier),
                blended: blend(c.tier, data_tier, &est),
                confidence: est.confidence().into(),
                // Each patch against its own baseline.
                alone: split.get(&c.id).filter(|s| s.0.len() as u32 >= MIN_GAMES).map(|s| Est::of(&s.0, baseline)),
                contested: split.get(&c.id).filter(|s| s.1.len() as u32 >= MIN_GAMES).map(|s| Est::of(&s.1, baseline)),
                contest_rate: split.get(&c.id).map_or(0.0, |s| s.1.len() as f64 / (s.0.len() + s.1.len()).max(1) as f64),
                trend: before.as_ref().and_then(|b| b.get(&c.id)).filter(|(e, _, _)| e.n >= MIN_GAMES && est.n >= MIN_GAMES).map(|(e, r, bb)| ((est.shrunk - baseline) - (e.shrunk - bb), play_rate - r)),
            }
        })
        .collect();
    comps.sort_by(|a, b| a.est.shrunk.total_cmp(&b.est.shrunk));

    let mut augs: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    let mut units: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    let mut threes: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    for (g, _) in &boards {
        for a in &g.augments {
            augs.entry(a.clone()).or_default().push(g.placement);
        }
        let mut seen = BTreeSet::new();
        for u in &g.units {
            let k = unit_key(u);
            if seen.insert(k.clone()) {
                units.entry(k.clone()).or_default().push(g.placement);
            }
            if u.stars >= 3 {
                threes.entry(k).or_default().push(g.placement);
            }
        }
    }
    // A 3-star against the unit fielded at all.
    let mut three_stars: Vec<Row> = threes
        .into_iter()
        .filter(|(_, p)| p.len() as u32 >= MIN_GAMES)
        .filter_map(|(k, p)| {
            let fielded = units.get(&k)?;
            let b = Est::of(fielded, 4.5);
            Some(row(k, &p, &Est { avg: b.avg, ..b }, fielded.len()))
        })
        .collect();
    three_stars.sort_by(|a, b| a.delta.total_cmp(&b.delta));

    // Augments and items inside each comp.
    let mut in_comp: BTreeMap<u64, (Vec<u32>, BTreeMap<String, Vec<u32>>, BTreeMap<String, Vec<u32>>)> = BTreeMap::new();
    for (g, c) in &boards {
        let Some(c) = c else { continue };
        let e = in_comp.entry(*c).or_default();
        e.0.push(g.placement);
        for a in &g.augments {
            e.1.entry(a.clone()).or_default().push(g.placement);
        }
        let items: BTreeSet<&String> = g.units.iter().flat_map(|u| u.items.iter()).filter(|i| !is_component(data, i)).collect();
        for i in items {
            e.2.entry(i.clone()).or_default().push(g.placement);
        }
    }
    // Each board's placement against its comp's average, for augments.
    let comp_avg: BTreeMap<u64, f64> = in_comp.iter().map(|(c, (p, _, _))| (*c, p.iter().sum::<u32>() as f64 / p.len().max(1) as f64)).collect();
    let mut resid: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
    for (g, c) in &boards {
        let Some(avg) = c.and_then(|c| comp_avg.get(&c)) else { continue };
        for a in &g.augments {
            resid.entry(a.as_str()).or_default().push(g.placement as f64 - avg);
        }
    }
    let mut augments = rows(augs, &base, n, MIN_GAMES);
    for r in &mut augments {
        if let Some(v) = resid.get(r.key.as_str()).filter(|v| v.len() as u32 >= MIN_GAMES) {
            let k = v.len() as f64 + PRIOR_GAMES;
            let adj = v.iter().sum::<f64>() / k;
            r.adj = Some(adj);
            r.adj_z = Some(adj / (PLACEMENT_SD / k.sqrt()));
        }
    }
    augments.sort_by(|a, b| a.adj.unwrap_or(a.delta).total_cmp(&b.adj.unwrap_or(b.delta)));
    let mut comp_augments = BTreeMap::new();
    let mut comp_items = BTreeMap::new();
    for (c, (places, augs, items)) in in_comp {
        let b = Est::of(&places, baseline);
        let b = Est { avg: b.avg, ..b };
        comp_augments.insert(c, rows(augs, &b, places.len(), 5));
        comp_items.insert(c, rows(items, &b, places.len(), 5));
    }
    Report {
        patch,
        previous,
        boards: n as u32,
        matched: boards.iter().filter(|(_, c)| c.is_some()).count() as f64 / n.max(1) as f64,
        baseline,
        comps,
        augments,
        units: rows(units, &base, n, MIN_GAMES),
        three_stars,
        comp_augments,
        comp_items,
        items: Vec::new(),
        traits: Vec::new(),
        source: "ladder".into(),
    }
}

// ---------------------------------------------------------------- inside a comp

/// What a carry holds and how it goes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CarryData {
    pub unit: String,
    /// Boards of the comp with the unit holding at least one item.
    pub boards: u32,
    /// Each item on it, against the unit with items at all.
    pub items: Vec<Row>,
    /// Full three-item builds (keys "a+b+c", sorted).
    pub builds: Vec<Row>,
}

/// What wins inside a comp, from its ladder boards.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CompData {
    pub comp: u64,
    pub est: Est,
    pub carries: Vec<CarryData>,
    pub augments: Vec<Row>,
    /// Final level ("8", "9", ...).
    pub levels: Vec<Row>,
    /// Each unit 3-starred, against the comp.
    pub three_stars: Vec<Row>,
    /// Units beyond the comp's board: how often they are played and how it goes.
    pub flex: Vec<Row>,
    /// Trait breakpoints reached ("trait:units").
    pub traits: Vec<Row>,
}

fn is_component(data: &Dataset, item: &str) -> bool {
    data.items.get(item).is_some_and(|i| i.is_component()) || item.contains("_Component_")
}

/// The units of a comp that carry items: its listed carries, then units
/// holding items on most of its boards.
fn carries_of(comp: &Comp, boards: &[&TftGame]) -> Vec<String> {
    let mut out: Vec<String> = comp.carries.iter().map(|c| c.unit.clone()).collect();
    let mut holders: BTreeMap<String, usize> = BTreeMap::new();
    for g in boards {
        for u in g.units.iter().filter(|u| u.items.len() >= 2) {
            *holders.entry(unit_key(u)).or_default() += 1;
        }
    }
    let mut extra: Vec<(String, usize)> = holders.into_iter().filter(|(u, n)| *n * 3 >= boards.len() && !out.contains(u)).collect();
    extra.sort_by(|a, b| b.1.cmp(&a.1));
    out.extend(extra.into_iter().take(3).map(|(u, _)| u));
    out
}

pub fn comp_data(pool: &[TftGame], data: &Dataset, comp_id: u64, patch: Option<&str>) -> Option<CompData> {
    let comp = data.comps.iter().find(|c| c.id == comp_id)?;
    let ps = patches(pool);
    let patch = match patch {
        Some("all") => None,
        Some(p) => Some(p.to_string()),
        None => ps.first().cloned(),
    };
    let boards: Vec<&TftGame> = tagged(pool, patch.as_deref(), data).into_iter().filter(|(_, c)| *c == Some(comp_id)).map(|(g, _)| g).collect();
    let n = boards.len();
    let places: Vec<u32> = boards.iter().map(|g| g.placement).collect();
    let base = Est::of(&places, 4.5);
    // Inside the comp, things are measured against the comp's own average.
    let inner = Est { avg: base.avg, ..base };
    let min = (MIN_GAMES / 2).max(4);

    let carries = carries_of(comp, &boards)
        .into_iter()
        .map(|unit| {
            let with: Vec<(&TftGame, Vec<String>)> = boards
                .iter()
                .filter_map(|g| g.units.iter().find(|u| unit_key(u) == unit && !u.items.is_empty()).map(|u| (*g, u.items.iter().filter(|i| !is_component(data, i)).cloned().collect())))
                .collect();
            let held: Vec<u32> = with.iter().map(|(g, _)| g.placement).collect();
            let hb = Est::of(&held, base.avg);
            let hb = Est { avg: hb.avg, ..hb };
            let mut items: BTreeMap<String, Vec<u32>> = BTreeMap::new();
            let mut builds: BTreeMap<String, Vec<u32>> = BTreeMap::new();
            for (g, its) in &with {
                let mut seen = BTreeSet::new();
                for i in its {
                    if seen.insert(i.clone()) {
                        items.entry(i.clone()).or_default().push(g.placement);
                    }
                }
                if its.len() == 3 {
                    let mut b = its.clone();
                    b.sort();
                    builds.entry(b.join("+")).or_default().push(g.placement);
                }
            }
            CarryData { unit, boards: with.len() as u32, items: rows(items, &hb, with.len(), min), builds: rows(builds, &hb, with.len(), min) }
        })
        .filter(|c| c.boards > 0)
        .collect();

    let mut augs: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    let mut levels: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    let mut threes: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    let mut flex: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    let mut traits: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    let core: BTreeSet<&str> = comp.board.iter().map(String::as_str).chain(comp.board_slots.iter().map(|s| s.unit.as_str())).collect();
    for g in &boards {
        for a in &g.augments {
            augs.entry(a.clone()).or_default().push(g.placement);
        }
        if g.level > 0 {
            levels.entry(g.level.to_string()).or_default().push(g.placement);
        }
        let mut seen = BTreeSet::new();
        for u in &g.units {
            let k = unit_key(u);
            if !seen.insert(k.clone()) {
                continue;
            }
            if u.stars >= 3 {
                threes.entry(k.clone()).or_default().push(g.placement);
            }
            if !core.contains(k.as_str()) {
                flex.entry(k).or_default().push(g.placement);
            }
        }
        for t in g.traits.iter().filter(|t| t.style > 0) {
            traits.entry(format!("{}:{}", t.api.clone().unwrap_or_else(|| t.id.clone()), t.units)).or_default().push(g.placement);
        }
    }
    let mut levels = rows(levels, &inner, n, min);
    levels.sort_by(|a, b| a.key.cmp(&b.key));
    Some(CompData {
        comp: comp_id,
        est: base,
        carries,
        augments: rows(augs, &inner, n, min),
        levels,
        three_stars: rows(threes, &inner, n, min),
        flex: rows(flex, &inner, n, min),
        traits: rows(traits, &inner, n, min),
    })
}

/// Add to each line how the player's augments and items do in that comp on
/// the ladder, and move its fit by it (only for differences unlikely to be
/// luck), then sort the lines again.
pub fn add_ladder_evidence(lines: &mut [crate::rank::LineScore], r: &Report, inv: &crate::rank::Inventory) {
    for l in lines.iter_mut() {
        let mut add = |kind: &str, list: Option<&Vec<Row>>, have: &[String]| {
            for api in have {
                if let Some(x) = list.and_then(|v| v.iter().find(|x| &x.key == api)) {
                    if x.z.abs() >= 1.0 {
                        l.reasons.push(crate::rank::Reason::Ladder { kind: kind.into(), api: api.clone(), delta: x.delta, n: x.est.n });
                        // Half a placement better is worth about a core item.
                        l.item_points -= x.delta * 4.0;
                    }
                }
            }
        };
        add("augment", r.comp_augments.get(&l.comp_id), &inv.augments);
        add("item", r.comp_items.get(&l.comp_id), &inv.items);
        // Someone else in the lobby is on it: what that costs on the ladder
        // (a placement when not known).
        if inv.contested.contains(&l.comp_id) {
            let m = r.comps.iter().find(|m| m.comp == l.comp_id);
            let (cost, n) = match m.and_then(|m| Some((m.alone?, m.contested?))) {
                Some((a, c)) => ((c.shrunk - a.shrunk).max(0.0), c.n),
                None => (1.0, 0),
            };
            l.reasons.push(crate::rank::Reason::Ladder { kind: "contested".into(), api: String::new(), delta: cost, n });
            l.item_points -= cost * 4.0;
        }
    }
    crate::rank::sort_lines(lines);
}

/// The comps' tiers to plan with (see `blend`), by comp id, from a report.
pub fn planning_tiers(r: &Report) -> BTreeMap<u64, Tier> {
    r.comps.iter().map(|c| (c.comp, c.blended)).collect()
}

/// A copy of the data with each comp's tier (and the most it can reach)
/// moved by how its planning tier differs from tftflow's.
pub fn with_planning_tiers(data: &Dataset, tiers: &BTreeMap<u64, Tier>) -> Dataset {
    let mut d = data.clone();
    for c in &mut d.comps {
        if let Some(t) = tiers.get(&c.id) {
            let shift = tier_rank(*t) - tier_rank(c.tier);
            c.tier = *t;
            c.max_tier = tier_from_rank(tier_rank(c.max_tier) + shift);
        }
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::{GameTrait, GameUnit};
    use crate::model::{Build, Carry};

    #[test]
    fn estimates_are_honest_about_small_samples() {
        let one = Est::of(&[1], 4.5);
        assert_eq!(one.avg, 1.0);
        assert!((one.shrunk - (1.0 + 90.0) / 21.0).abs() < 1e-9);
        assert!(one.shrunk > 4.0, "a single first place is not an S comp");
        let many = Est::of(&vec![2; 200], 4.5);
        assert!(many.shrunk < 2.3 && many.hi - many.lo < 0.6);
        assert_eq!(many.confidence(), "high");
        assert_eq!(Est::of(&[], 4.5).shrunk, 4.5);
        assert_eq!(tier_of(3.8), Tier::S);
        assert_eq!(tier_of(4.6), Tier::C);
        // Few games: tftflow's tier; many: the data's; some: in between.
        let e = |n: u32| Est { n, ..Default::default() };
        assert_eq!(blend(Tier::S, Tier::B, &e(5)), Tier::S);
        assert_eq!(blend(Tier::S, Tier::B, &e(30)), Tier::A);
        assert_eq!(blend(Tier::B, Tier::S, &e(30)), Tier::A);
        assert_eq!(blend(Tier::S, Tier::B, &e(80)), Tier::B);
    }

    fn unit(api: &str, stars: u8, items: &[&str]) -> GameUnit {
        GameUnit { id: api.into(), api: Some(api.into()), stars, items: items.iter().map(|s| s.to_string()).collect() }
    }

    fn data() -> Dataset {
        let comp = |id: u64, name: &str, tier: Tier, board: &[&str], carry: &str| Comp {
            id,
            name: name.into(),
            tier,
            max_tier: tier,
            board: board.iter().map(|s| s.to_string()).collect(),
            carries: vec![Carry { unit: carry.into(), primary: true, builds: vec![Build { label: "BIS".into(), slots: vec![] }] }],
            ..Default::default()
        };
        Dataset { comps: vec![comp(1, "Guns", Tier::B, &["A", "B", "C", "D"], "A"), comp(2, "Mages", Tier::S, &["E", "F", "G", "H"], "E")], ..Default::default() }
    }

    /// Guns win when A holds IE (placements 1-3), lose otherwise; mages lose.
    fn pool() -> Vec<TftGame> {
        let mut v = Vec::new();
        for i in 0..120u32 {
            let gun = i % 2 == 0;
            let ie = i % 4 == 0;
            let place = if gun { if ie { 1 + (i / 4) % 3 } else { 4 + (i / 4) % 3 } } else { 5 + i % 4 };
            let units = if gun {
                vec![unit("A", if ie { 3 } else { 2 }, if ie { &["IE", "Bow", "Shiv"] } else { &["Bow", "Shiv", "Deathblade"] }), unit("B", 2, &[]), unit("C", 2, &[]), unit("D", 2, &[]), unit("X", 1, &[])]
            } else {
                vec![unit("E", 2, &["Blue"]), unit("F", 2, &[]), unit("G", 2, &[]), unit("H", 2, &[])]
            };
            v.push(TftGame {
                id: format!("m{i}"),
                patch: if i < 100 { "16.4".into() } else { "16.3".into() },
                started_at: if i < 100 { 1000 + i as i64 } else { i as i64 },
                placement: place,
                level: if ie { 9 } else { 8 },
                augments: vec![if ie { "Good".into() } else { "Meh".into() }],
                units,
                traits: vec![GameTrait { id: "T".into(), api: Some("T".into()), units: 4, style: 2 }],
                ..Default::default()
            });
        }
        v
    }

    #[test]
    fn comps_on_the_ladder_against_tftflow() {
        let d = data();
        let r = report(&pool(), &d, None);
        assert_eq!((r.patch.as_deref(), r.previous.as_deref(), r.boards), (Some("16.4"), Some("16.3"), 100));
        assert!((r.matched - 1.0).abs() < 1e-9);
        assert_eq!(r.comps[0].comp, 1, "guns do better");
        let guns = &r.comps[0];
        let mages = &r.comps[1];
        assert!(guns.est.shrunk < 4.0 && mages.est.shrunk > 5.0);
        assert!(guns.gap > 0 && mages.gap < 0, "{} {}", guns.gap, mages.gap);
        assert_eq!(mages.blended, Tier::B, "50 games: halfway from S to D");
        assert!((guns.play_rate - 0.5).abs() < 1e-9);
        assert!(guns.trend.is_some());
        // Planning with it moves the tiers.
        let planned = with_planning_tiers(&d, &planning_tiers(&r));
        assert!(planned.comps[0].tier > d.comps[0].tier && planned.comps[1].tier < d.comps[1].tier);
        // Augments and 3-stars against all boards.
        assert_eq!(r.augments[0].key, "Good");
        assert!(r.augments[0].delta < -1.0 && r.augments[0].z < -1.6);
        // Inside the guns, Good still helps; "Meh" goes with both comps.
        assert!(r.augments[0].adj.unwrap() < -0.5, "{:?}", r.augments[0]);
        assert_eq!(r.three_stars[0].key, "A");
        // Inside each comp: Good does better with the guns.
        let good = r.comp_augments[&1].iter().find(|x| x.key == "Good").unwrap();
        assert!(good.delta < 0.0);
        assert_eq!(r.comp_items[&1][0].key, "IE");
        let inv = crate::rank::Inventory { augments: vec!["Good".into()], items: vec!["IE".into()], ..Default::default() };
        let mut lines = crate::rank::rank(&d, &inv);
        let before = lines.iter().find(|l| l.comp_id == 1).unwrap().item_points;
        add_ladder_evidence(&mut lines, &r, &inv);
        let guns = lines.iter().find(|l| l.comp_id == 1).unwrap();
        assert!(guns.item_points > before);
        assert_eq!(guns.reasons.iter().filter(|x| matches!(x, crate::rank::Reason::Ladder { .. })).count(), 2);
        // All patches together.
        assert_eq!(report(&pool(), &d, Some("all")).boards, 120);
        // Boards knocked out early match no comp; they must not lift every
        // comp's tier.
        let mut p = pool();
        for i in 0..100 {
            p.push(TftGame { id: format!("x{i}"), patch: "16.4".into(), started_at: 2000, placement: 8, units: vec![unit("Z", 1, &[])], ..Default::default() });
        }
        let r2 = report(&p, &d, None);
        assert!((r2.baseline - r.baseline).abs() < 1e-9 && r2.matched < 0.6);
        assert_eq!(r2.comps.iter().map(|c| c.data_tier).collect::<Vec<_>>(), r.comps.iter().map(|c| c.data_tier).collect::<Vec<_>>());
    }

    #[test]
    fn comps_do_worse_when_contested() {
        // Lobbies of 8: guns alone place 2; two guns in a lobby place 5 and 6.
        let d = data();
        let mut p = Vec::new();
        for m in 0..40u32 {
            let contested = m % 2 == 0;
            for k in 0..8u32 {
                let gun = k == 0 || (contested && k == 1);
                let place = if gun { if contested { 5 + k } else { 2 } } else { [1, 3, 4, 5, 6, 7, 8, 7][k as usize] };
                let units = if gun { vec![unit("A", 2, &[]), unit("B", 2, &[]), unit("C", 2, &[]), unit("D", 2, &[])] } else { vec![unit("Z", 2, &[])] };
                p.push(TftGame { id: format!("NA1_{m}"), patch: "16.4".into(), placement: place, units, ..Default::default() });
            }
        }
        let r = report(&p, &d, None);
        let g = r.comps.iter().find(|c| c.comp == 1).unwrap();
        let (alone, contested) = (g.alone.unwrap(), g.contested.unwrap());
        assert_eq!((alone.n, contested.n), (20, 40));
        // Scouted as contested: the line drops.
        let inv = crate::rank::Inventory { contested: vec![1], ..Default::default() };
        let mut lines = crate::rank::rank(&d, &inv);
        let before = lines.iter().find(|l| l.comp_id == 1).unwrap().item_points;
        add_ladder_evidence(&mut lines, &r, &inv);
        let guns = lines.iter().find(|l| l.comp_id == 1).unwrap();
        assert!(guns.item_points < before - 5.0);
        assert!(contested.shrunk - alone.shrunk > 1.5, "{alone:?} {contested:?}");
        assert!((g.contest_rate - 40.0 / 60.0).abs() < 1e-9);
    }

    #[test]
    fn augments_are_not_credited_for_their_comp() {
        // "Rider" is only ever taken in the strong comp and changes nothing
        // there; "Real" helps inside both comps.
        let d = data();
        let mut p = Vec::new();
        for i in 0..400u32 {
            let gun = i % 2 == 0;
            let real = i % 4 < 2;
            let base = if gun { 3 } else { 6 };
            let place = (base + (i / 4) % 2 - if real { 1 } else { 0 }).clamp(1, 8);
            let units = if gun { vec![unit("A", 2, &[]), unit("B", 2, &[]), unit("C", 2, &[]), unit("D", 2, &[])] } else { vec![unit("E", 2, &[]), unit("F", 2, &[]), unit("G", 2, &[]), unit("H", 2, &[])] };
            let mut augments = vec![];
            if gun && (i / 8) % 2 == 0 {
                augments.push("Rider".to_string());
            }
            if real {
                augments.push("Real".to_string());
            }
            p.push(TftGame { id: format!("r{i}"), patch: "16.4".into(), placement: place, units, augments, ..Default::default() });
        }
        let r = report(&p, &d, None);
        let get = |k: &str| r.augments.iter().find(|x| x.key == k).unwrap().clone();
        let (rider, real) = (get("Rider"), get("Real"));
        assert!(rider.delta < -1.0, "raw: looks great {rider:?}");
        assert!(rider.adj.unwrap().abs() < 0.2, "adjusted: does nothing {rider:?}");
        assert!(real.adj.unwrap() < -0.4 && real.adj_z.unwrap() < -1.6, "{real:?}");
        assert_eq!(r.augments[0].key, "Real", "sorted by the adjusted effect");
    }

    #[test]
    fn what_wins_inside_a_comp() {
        let d = data();
        let c = comp_data(&pool(), &d, 1, Some("all")).unwrap();
        assert_eq!(c.est.n, 60);
        let a = &c.carries[0];
        assert_eq!(a.unit, "A");
        let ie = a.items.iter().find(|r| r.key == "IE").unwrap();
        assert!(ie.delta < -0.5 && ie.z < -1.6 && (ie.freq - 0.5).abs() < 1e-9, "{ie:?}");
        assert_eq!(a.items[0].key, "IE");
        assert_eq!(a.builds[0].key, "Bow+IE+Shiv");
        assert_eq!(c.levels.iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), vec!["8", "9"]);
        assert!(c.levels[1].delta < 0.0);
        assert_eq!(c.three_stars[0].key, "A");
        assert_eq!(c.flex[0].key, "X");
        assert_eq!(c.augments[0].key, "Good");
        assert!(comp_data(&pool(), &d, 99, None).is_none());
    }
}

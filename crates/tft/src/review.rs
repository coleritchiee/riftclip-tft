//! The player's own games next to tracked players': each game reviewed
//! (levels, opener, augments, comp against how top players do them), and
//! across games, where the player loses placements. Plus LP and sessions.

use crate::history::TftGame;
use crate::model::Dataset;
use crate::streamers::{overview_on, pro_advice, round_index, Overview, Store, VodGame};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One level reached, against tracked players.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LevelCheck {
    pub level: u8,
    pub mine: (u8, u8),
    /// Tracked players' average in their top-4 games (else all games).
    pub pros: (u8, u8),
    /// Rounds later than them (negative: earlier).
    pub late: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GameReview {
    pub game: TftGame,
    /// The early game read from the recording, if it was.
    pub vod: Option<VodGame>,
    pub levels: Vec<LevelCheck>,
    /// What tracked players did from this opener: games, average placement,
    /// and their most common comp from it with its average.
    pub opener_pros: Option<(u32, Option<f64>, Option<u64>, Option<f64>)>,
    /// Each augment taken: (api, tracked players' picks, their average).
    pub augments: Vec<(String, u32, Option<f64>)>,
    /// The tftflow comp the game ended closest to.
    pub comp: Option<u64>,
    /// Tracked players with the same final comp: (games, average).
    pub comp_pros: Option<(u32, f64)>,
}

/// Something across the player's games, worth looking at.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Insight {
    /// "levels", "comp", "augment", "opener", "overall".
    pub kind: String,
    pub text: String,
    /// How much it matters; higher first.
    pub weight: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Review {
    pub games: Vec<GameReview>,
    pub insights: Vec<Insight>,
    /// The player's own leveling, as the overview counts it.
    pub my_levels: Vec<crate::streamers::LevelRow>,
    pub pro_levels: Vec<crate::streamers::LevelRow>,
}

fn sr(s: (u8, u8)) -> String {
    format!("{}-{}", s.0, s.1)
}

fn comp_name(data: &Dataset, id: u64) -> String {
    data.comps.iter().find(|c| c.id == id).map_or_else(|| format!("comp {id}"), |c| c.name.clone())
}

fn aug_name(data: &Dataset, api: &str) -> String {
    data.augments.get(api).map_or(api.to_string(), |a| a.name.clone())
}

/// Review the player's games (`mine`, from Riot's API) against tracked
/// players, on `patch` (all when `None`). `me` is the player's Riot ID, whose
/// recordings' VOD games are in `store.vods` under it.
/// How many standard errors apart two averages of placements are.
fn gap_z(gap: f64, n1: usize, n2: u32) -> f64 {
    gap / (crate::meta::PLACEMENT_SD * (1.0 / n1.max(1) as f64 + 1.0 / n2.max(1) as f64).sqrt())
}

/// `ladder`: the ladder report, the benchmark for comps and augments where
/// it has enough boards (it has far more than tracked players).
pub fn review(store: &Store, me: &str, mine: &[TftGame], patch: Option<&str>, data: &Dataset, ladder: Option<&crate::meta::Report>) -> Review {
    let pros: Overview = overview_on(store, None, patch, data);
    let mut my_games: Vec<TftGame> = mine.iter().filter(|g| patch.is_none_or(|p| g.patch == p)).cloned().collect();
    my_games.iter_mut().for_each(|g| crate::history::resolve(g, data));
    my_games.sort_by(|a, b| b.started_at.cmp(&a.started_at));
    let my_vods: BTreeMap<&str, &VodGame> = store.vods.iter().filter(|r| r.player == me).flat_map(|r| r.games.iter()).filter_map(|g| g.match_id.as_deref().map(|m| (m, g))).collect();
    let pro_level = |l: u8| pros.levels.iter().find(|r| r.level == l).map(|r| r.top4.unwrap_or(r.avg));
    let aug_row = |a: &str| pros.augments.iter().find(|r| r.api == a);
    // The benchmark for a comp: the ladder with enough boards, else tracked players.
    let ladder_comp = |c: u64| ladder.and_then(|r| r.comps.iter().find(|m| m.comp == c)).filter(|m| m.est.n >= 20).map(|m| (m.est.n, m.est.avg, "the ladder"));
    let pro_comp = |c: u64| ladder_comp(c).or_else(|| pros.by_comp.iter().find(|(id, _)| *id == Some(c)).map(|(_, s)| (s.games, s.avg_placement, "tracked players")));

    let mut reviews = Vec::new();
    for g in &my_games {
        let vod = my_vods.get(g.id.as_str()).map(|v| (*v).clone());
        let levels = vod
            .as_ref()
            .map(|v| {
                v.levels
                    .iter()
                    .filter(|(l, _)| *l >= 4)
                    .filter_map(|(l, s)| pro_level(*l).map(|p| LevelCheck { level: *l, mine: *s, pros: p, late: round_index(*s) - round_index(p) }))
                    .collect()
            })
            .unwrap_or_default();
        let opener_pros = vod.as_ref().filter(|v| !v.opener_units.is_empty()).map(|v| {
            let a = pro_advice(store, &v.opener_units, data);
            let best = a.into.iter().find(|(c, _, _)| c.is_some());
            (a.games, a.avg_placement, best.and_then(|b| b.0), best.and_then(|b| b.2))
        });
        let augments = g.augments.iter().map(|a| (a.clone(), aug_row(a).map_or(0, |r| r.picks), aug_row(a).map(|r| r.avg_placement))).collect();
        let comp = crate::history::closest_comp(g, data);
        reviews.push(GameReview { game: g.clone(), vod, levels, opener_pros, augments, comp, comp_pros: comp.and_then(pro_comp).map(|(n, a, _)| (n, a)) });
    }

    // ---- across games
    let mut insights = Vec::new();
    let placed: Vec<&TftGame> = my_games.iter().filter(|g| g.placement > 0).collect();
    if !placed.is_empty() && pros.summary.games > 0 {
        let my_avg = placed.iter().map(|g| g.placement as f64).sum::<f64>() / placed.len() as f64;
        let gap = my_avg - pros.summary.avg_placement;
        insights.push(Insight {
            kind: "overall".into(),
            text: format!("You average {my_avg:.2} over {} games; tracked players {:.2} over {}.", placed.len(), pros.summary.avg_placement, pros.summary.games),
            weight: gap.max(0.0) * 0.5,
        });
    }
    // Levels: average lateness per level over games with level-ups read.
    let mut late: BTreeMap<u8, Vec<(f64, (u8, u8))>> = BTreeMap::new();
    for r in &reviews {
        for l in &r.levels {
            late.entry(l.level).or_default().push((l.late, l.mine));
        }
    }
    for (level, v) in &late {
        if v.len() < 3 {
            continue;
        }
        let avg = v.iter().map(|x| x.0).sum::<f64>() / v.len() as f64;
        if avg.abs() >= 0.7 {
            let p = pro_level(*level).unwrap_or((0, 0));
            let mine = crate::streamers::round_at(round_index(p) + avg);
            let (word, w) = if avg > 0.0 { ("later", avg) } else { ("earlier", avg.abs() * 0.5) };
            insights.push(Insight {
                kind: "levels".into(),
                text: format!("You reach level {level} about {:.1} rounds {word} than top players do in top-4 games ({} against {}, {} games).", avg.abs(), sr(mine), sr(p), v.len()),
                weight: w,
            });
        }
    }
    // Comps: where the player does worse than tracked players with it.
    let mut by_comp: BTreeMap<u64, Vec<u32>> = BTreeMap::new();
    for g in &placed {
        if let Some(c) = crate::history::closest_comp(g, data) {
            by_comp.entry(c).or_default().push(g.placement);
        }
    }
    for (c, places) in &by_comp {
        let (Some((n, pro_avg, who)), true) = (pro_comp(*c), places.len() >= 3) else { continue };
        let my_avg = places.iter().sum::<u32>() as f64 / places.len() as f64;
        let gap = my_avg - pro_avg;
        // Only gaps unlikely to be luck.
        let z = gap_z(gap, places.len(), n);
        if gap.abs() >= 0.5 && z.abs() >= 1.3 {
            let (txt, w) = if gap > 0.0 {
                (format!("{}: you average {my_avg:.1} over {} games; {who} {pro_avg:.1} over {n}.", comp_name(data, *c), places.len()), gap * z.min(3.0) * 0.35)
            } else {
                (format!("{}: you average {my_avg:.1} over {} games, better than {who} ({pro_avg:.1}). Keep it.", comp_name(data, *c), places.len()), 0.2)
            };
            insights.push(Insight { kind: "comp".into(), text: txt, weight: w });
        }
    }
    // Comps the player plays a lot that do badly on the ladder overall.
    if let Some(r) = ladder {
        for (c, places) in &by_comp {
            let Some(m) = r.comps.iter().find(|m| m.comp == *c && m.est.n >= 40) else { continue };
            if places.len() >= 4 && places.len() * 6 >= placed.len() && m.est.hi < r.baseline {
                continue;
            }
            if places.len() >= 4 && places.len() * 6 >= placed.len() && m.est.lo > r.baseline + 0.2 {
                insights.push(Insight {
                    kind: "comp".into(),
                    text: format!("You play {} in {} of your {} games, but it averages {:.2} on the ladder ({} boards, tier {:?}). Something else may serve you better this patch.", comp_name(data, *c), places.len(), placed.len(), m.est.shrunk, m.est.n, m.data_tier),
                    weight: (m.est.shrunk - r.baseline) * 1.5,
                });
            }
        }
    }
    // Augments the player takes often that do worse for them, or that top
    // players seldom take.
    let mut by_aug: BTreeMap<&str, Vec<u32>> = BTreeMap::new();
    for g in &placed {
        for a in &g.augments {
            by_aug.entry(a.as_str()).or_default().push(g.placement);
        }
    }
    let pro_picks: u32 = pros.augments.iter().map(|a| a.picks).sum();
    let ladder_aug = |a: &str| ladder.and_then(|r| r.augments.iter().find(|x| x.key == a)).cloned();
    for (a, places) in &by_aug {
        if places.len() < 3 {
            continue;
        }
        let my_avg = places.iter().sum::<u32>() as f64 / places.len() as f64;
        // An augment that costs placements on the ladder, inside the comps
        // it is played in.
        if let Some(x) = ladder_aug(a).filter(|x| x.adj.unwrap_or(0.0) >= 0.15 && x.adj_z.unwrap_or(0.0) >= 1.6) {
            insights.push(Insight {
                kind: "augment".into(),
                text: format!("{}: you took it {} times; on the ladder it costs about {:.2} placements in the comps it goes in ({} boards).", aug_name(data, a), places.len(), x.adj.unwrap_or(0.0), x.est.n),
                weight: x.adj.unwrap_or(0.0) * places.len() as f64 * 0.3,
            });
            continue;
        }
        match aug_row(a) {
            Some(r) if my_avg - r.avg_placement >= 1.0 && gap_z(my_avg - r.avg_placement, places.len(), r.picks) >= 1.3 => insights.push(Insight {
                kind: "augment".into(),
                text: format!("{}: {my_avg:.1} for you over {} picks; {:.1} for tracked players over {}.", aug_name(data, a), places.len(), r.avg_placement, r.picks),
                weight: (my_avg - r.avg_placement) * 0.4,
            }),
            None if pro_picks >= 50 && my_avg > 4.5 => insights.push(Insight {
                kind: "augment".into(),
                text: format!("{}: you took it {} times (average {my_avg:.1}); tracked players haven't taken it once.", aug_name(data, a), places.len()),
                weight: 0.5,
            }),
            _ => {}
        }
    }
    // Openers: the player's openers against what top players get from them.
    let mut by_opener: BTreeMap<String, (Vec<u32>, Vec<String>)> = BTreeMap::new();
    for r in &reviews {
        if let (Some(v), p) = (&r.vod, r.game.placement) {
            if let (Some(o), true) = (&v.opener, p > 0) {
                let e = by_opener.entry(o.clone()).or_default();
                e.0.push(p);
                e.1 = v.opener_units.clone();
            }
        }
    }
    for (o, (places, units)) in &by_opener {
        if places.len() < 3 {
            continue;
        }
        let my_avg = places.iter().sum::<u32>() as f64 / places.len() as f64;
        let a = pro_advice(store, units, data);
        if let (Some(pa), true) = (a.avg_placement, a.games >= 3) {
            if my_avg - pa >= 1.0 {
                let into = a.into.iter().find_map(|(c, _, _)| *c).map(|c| format!(" They mostly play it into {}.", comp_name(data, c))).unwrap_or_default();
                insights.push(Insight { kind: "opener".into(), text: format!("Opening {o}: {my_avg:.1} for you over {} games; {pa:.1} for tracked players over {}.{into}", places.len(), a.games), weight: (my_avg - pa) * 0.5 });
            }
        }
    }
    insights.sort_by(|a, b| b.weight.total_cmp(&a.weight));

    // The player's own leveling, counted as the overview does.
    let own = Store { tracked: vec![crate::streamers::Tracked { riot_id: me.into(), ..Default::default() }], vods: store.vods.iter().filter(|r| r.player == me).cloned().collect(), ..Default::default() };
    let my_levels = overview_on(&own, None, None, data).levels;
    Review { games: reviews, insights, my_levels, pro_levels: pros.levels }
}

// ---------------------------------------------------------------- LP and sessions

/// The player's rank at a moment.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LpSnapshot {
    pub at: i64,
    /// "GOLD", "MASTER", ...
    pub tier: String,
    /// "I" to "IV" (empty for Master and above).
    pub division: String,
    pub lp: i32,
}

/// A rank as one number: 400 a tier, 100 a division; Master and above
/// continue from Diamond I by their LP.
pub fn lp_value(tier: &str, division: &str, lp: i32) -> i32 {
    const TIERS: [&str; 7] = ["IRON", "BRONZE", "SILVER", "GOLD", "PLATINUM", "EMERALD", "DIAMOND"];
    let t = tier.to_ascii_uppercase();
    if let Some(i) = TIERS.iter().position(|x| *x == t) {
        let d = match division {
            "IV" => 0,
            "III" => 1,
            "II" => 2,
            _ => 3,
        };
        i as i32 * 400 + d * 100 + lp
    } else if ["MASTER", "GRANDMASTER", "CHALLENGER"].contains(&t.as_str()) {
        2800 + lp
    } else {
        lp
    }
}

impl LpSnapshot {
    pub fn value(&self) -> i32 {
        lp_value(&self.tier, &self.division, self.lp)
    }
}

/// A stretch of games played close together.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub start: i64,
    pub end: i64,
    /// (game id, placement), in order played.
    pub games: Vec<(String, u32)>,
    pub avg_placement: f64,
    pub top4: u32,
    /// Rank before and after, where snapshots were taken.
    pub lp_before: Option<LpSnapshot>,
    pub lp_after: Option<LpSnapshot>,
    pub lp_change: Option<i32>,
}

/// Games with less than this between them are one session.
pub const SESSION_GAP: i64 = 2 * 3600;

/// The player's sessions, newest first.
pub fn sessions(games: &[TftGame], snaps: &[LpSnapshot]) -> Vec<Session> {
    let mut g: Vec<&TftGame> = games.iter().filter(|g| g.placement > 0).collect();
    g.sort_by_key(|g| g.started_at);
    let mut out: Vec<Session> = Vec::new();
    for game in g {
        let end = game.started_at + game.length as i64;
        match out.last_mut() {
            Some(s) if game.started_at - s.end <= SESSION_GAP => {
                s.games.push((game.id.clone(), game.placement));
                s.end = s.end.max(end);
            }
            _ => out.push(Session { start: game.started_at, end, games: vec![(game.id.clone(), game.placement)], ..Default::default() }),
        }
    }
    for s in &mut out {
        let n = s.games.len() as f64;
        s.avg_placement = s.games.iter().map(|g| g.1 as f64).sum::<f64>() / n;
        s.top4 = s.games.iter().filter(|g| g.1 <= 4).count() as u32;
        // The last snapshot before the session, the first after it.
        s.lp_before = snaps.iter().filter(|x| x.at <= s.start).max_by_key(|x| x.at).cloned();
        s.lp_after = snaps.iter().filter(|x| x.at >= s.end).min_by_key(|x| x.at).cloned();
        s.lp_change = match (&s.lp_before, &s.lp_after) {
            (Some(a), Some(b)) => Some(b.value() - a.value()),
            _ => None,
        };
    }
    out.reverse();
    out
}

/// A nudge to stop when the current session (games within the gap of `now`)
/// has its last `n` games all bottom four.
pub fn tilt(sessions: &[Session], now: i64, n: usize) -> Option<String> {
    let s = sessions.first().filter(|s| now - s.end <= SESSION_GAP)?;
    let last: Vec<u32> = s.games.iter().rev().take(n).map(|g| g.1).collect();
    (last.len() == n && last.iter().all(|p| *p > 4)).then(|| {
        let lp = s.lp_change.map(|c| format!(" ({c:+} LP this session)")).unwrap_or_default();
        format!("{n} bottom-four games in a row{lp}. A break before the next queue?")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::streamers::{Tracked, VodRecord};

    fn g(id: &str, at: i64, place: u32, augs: &[&str]) -> TftGame {
        TftGame { id: id.into(), started_at: at, length: 1800.0, placement: place, patch: "16.3".into(), augments: augs.iter().map(|s| s.to_string()).collect(), ..Default::default() }
    }

    #[test]
    fn my_games_against_tracked_players() {
        let data = Dataset::default();
        let vg = |m: &str, l6: (u8, u8), place: u32| VodGame { match_id: Some(m.into()), placement: Some(place), levels: vec![(4, (2, 1)), (6, l6)], ..Default::default() };
        let mut store = Store { tracked: vec![Tracked { riot_id: "Pro#1".into(), ..Default::default() }], ..Default::default() };
        store.games.insert("Pro#1".into(), vec![g("p1", 0, 1, &["Good"]), g("p2", 0, 2, &["Good"]), g("p3", 0, 3, &["Bad"])]);
        store.vods = vec![
            VodRecord { player: "Pro#1".into(), games: vec![vg("p1", (3, 2), 1), vg("p2", (3, 2), 2), vg("p3", (3, 2), 3)], ..Default::default() },
            VodRecord { player: "Me#1".into(), games: vec![vg("m1", (3, 5), 6), vg("m2", (3, 4), 5), vg("m3", (3, 6), 7)], ..Default::default() },
        ];
        let mine = vec![g("m1", 0, 6, &["Bad"]), g("m2", 10, 5, &["Bad"]), g("m3", 20, 7, &["Bad"])];
        let r = review(&store, "Me#1", &mine, None, &data, None);
        assert_eq!(r.games.len(), 3);
        assert_eq!(r.games[0].game.id, "m3");
        let l6 = r.games[0].levels.iter().find(|l| l.level == 6).unwrap();
        assert_eq!((l6.mine, l6.pros, l6.late), ((3, 6), (3, 2), 4.0));
        assert_eq!(r.games[0].augments, vec![("Bad".to_string(), 1, Some(3.0))]);
        let texts: Vec<&str> = r.insights.iter().map(|i| i.text.as_str()).collect();
        assert!(texts.iter().any(|t| t.starts_with("You reach level 6 about 3.0 rounds later")), "{texts:?}");
        // Three picks against one is too little to call.
        assert!(!texts.iter().any(|t| t.starts_with("Bad:")), "{texts:?}");
        assert!(texts.iter().any(|t| t.starts_with("You average 6.00 over 3 games")));
        assert_eq!(r.my_levels.iter().find(|l| l.level == 6).unwrap().avg, (3, 5));
        // On another patch there is nothing.
        assert!(review(&store, "Me#1", &mine, Some("16.1"), &data, None).games.is_empty());
    }

    #[test]
    fn lp_and_sessions() {
        assert_eq!(lp_value("GOLD", "IV", 50), 1250);
        assert_eq!(lp_value("DIAMOND", "I", 99), 2799);
        assert_eq!(lp_value("MASTER", "", 120), 2920);
        let games = vec![g("a", 0, 2, &[]), g("b", 2400, 6, &[]), g("c", 4800, 7, &[]), g("d", 7200, 8, &[]), g("e", 40_000, 1, &[])];
        let snaps = vec![LpSnapshot { at: -10, tier: "GOLD".into(), division: "II".into(), lp: 40 }, LpSnapshot { at: 9500, tier: "GOLD".into(), division: "III".into(), lp: 80 }];
        let s = sessions(&games, &snaps);
        assert_eq!(s.len(), 2);
        assert_eq!(s[1].games.len(), 4);
        assert_eq!(s[1].top4, 1);
        assert_eq!(s[1].lp_change, Some(-60));
        assert!(tilt(&s[1..], 9100, 3).unwrap().starts_with("3 bottom-four games in a row (-60 LP"));
        assert!(tilt(&s, 41_000, 3).is_none());
        assert!(tilt(&s[1..], 50_000, 3).is_none());
    }
}

//! A few facts per match for the analytics pages (matchups, teammates,
//! trends, rank). Kept small, with short names: the website loads them for
//! every match at once. The analysis itself happens in the window
//! (`insights.js`), so the website and the desktop agree and times of day
//! are in the viewer's own time zone.

use crate::db::{MatchSummary, PlayerRow};
use crate::{Library, Result};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Facts {
    /// My position ("TOP", "JUNGLE", "MIDDLE", "BOTTOM", "UTILITY"); empty
    /// when unknown or not Summoner's Rift.
    pub pos: String,
    /// The enemy champion in my position.
    pub opp: String,
    pub cs: i64,
    /// My ranked tier, division and LP at the time ("" when unranked).
    pub rk: (String, String, i64),
    /// Teammates and opponents: (Riot ID or name, champion).
    pub al: Vec<(String, String)>,
    pub en: Vec<(String, String)>,
    /// My lane's gold lead and my team's at 10 and 15 minutes, and the
    /// team's at the end (when recorded).
    pub l10: Option<i64>,
    pub l15: Option<i64>,
    pub g10: Option<i64>,
    pub g15: Option<i64>,
    pub ge: Option<i64>,
}

/// The value at `minute`: the last sample at or before it, if one is close
/// enough (the game may have ended, or samples may be missing).
fn at_minute(samples: &[(f64, i64)], minute: f64) -> Option<i64> {
    let t = minute * 60.0;
    samples.iter().rev().find(|(time, _)| *time <= t).filter(|(time, _)| t - time <= 45.0).map(|(_, v)| *v)
}

pub fn facts(lib: &Library, summary: &MatchSummary, players: &[PlayerRow]) -> Result<Facts> {
    let id = summary.row.id;
    let mut f = Facts::default();
    let who = |p: &PlayerRow| if p.riot_id.is_empty() { p.name.clone() } else { p.riot_id.clone() };
    if let Some(me) = players.iter().find(|p| p.is_me) {
        f.pos = me.position.clone();
        f.cs = me.cs;
        f.rk = (me.rank_tier.clone(), me.rank_division.clone(), me.rank_lp);
        for p in players.iter().filter(|p| !p.is_me) {
            let entry = (who(p), p.champion.clone());
            if p.team == me.team {
                f.al.push(entry);
            } else {
                if !me.position.is_empty() && p.position == me.position {
                    f.opp = p.champion.clone();
                }
                f.en.push(entry);
            }
        }
    }
    let lane = lib.lane_samples(id)?;
    let team: Vec<(f64, i64)> = lib.gold_samples(id)?.into_iter().map(|(_, game_time, diff)| (game_time, diff)).collect();
    f.l10 = at_minute(&lane, 10.0);
    f.l15 = at_minute(&lane, 15.0);
    f.g10 = at_minute(&team, 10.0);
    f.g15 = at_minute(&team, 15.0);
    f.ge = team.last().map(|(_, v)| *v);
    Ok(f)
}

/// A match as the analytics pages read it: the list's fields plus its facts.
/// The names match what the website loads, so one script reads both.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InsightMatch {
    pub id: i64,
    pub started_at: i64,
    pub c: String,
    pub q: String,
    pub gm: String,
    pub r: String,
    pub k: i64,
    pub d: i64,
    pub a: i64,
    pub dur: f64,
    pub acct: String,
    pub f: Facts,
}

/// Every match with its facts, newest first.
pub fn all(lib: &Library) -> Result<Vec<InsightMatch>> {
    let summaries = lib.list_matches()?;
    let mut out = Vec::with_capacity(summaries.len());
    for s in summaries {
        let players = lib.players(s.row.id)?;
        let f = facts(lib, &s, &players)?;
        out.push(InsightMatch {
            id: s.row.id,
            started_at: s.row.started_at,
            c: s.row.champion,
            q: s.row.queue,
            gm: s.row.game_mode,
            r: s.row.result,
            k: s.kills,
            d: s.deaths,
            a: s.assists,
            dur: s.row.duration,
            acct: s.account,
            f,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::NewMatch;

    #[test]
    fn values_at_a_minute() {
        let s = [(0.0, 0), (300.0, 100), (595.0, 400), (620.0, 500), (900.0, -200)];
        assert_eq!(at_minute(&s, 10.0), Some(400));
        assert_eq!(at_minute(&s, 15.0), Some(-200));
        assert_eq!(at_minute(&s, 20.0), None, "the game had ended");
        assert_eq!(at_minute(&[], 10.0), None);
    }

    #[test]
    fn facts_of_a_match() {
        let mut lib = Library::open_in_memory().unwrap();
        let id = lib.insert_match(&NewMatch { started_at: 1, champion: "Ahri".into(), game_mode: "CLASSIC".into(), recording_path: None }).unwrap();
        let p = |team: &str, me: bool, riot: &str, champ: &str, pos: &str| PlayerRow {
            team: team.into(), is_me: me, riot_id: riot.into(), name: riot.split('#').next().unwrap().into(), champion: champ.into(), position: pos.into(),
            rank_tier: if me { "GOLD".into() } else { String::new() }, rank_division: if me { "II".into() } else { String::new() }, rank_lp: 40, cs: if me { 180 } else { 0 },
            ..Default::default()
        };
        lib.set_players(id, &[
            p("ORDER", true, "Me#EUW", "Ahri", "MIDDLE"),
            p("ORDER", false, "Duo#EUW", "Lee Sin", "JUNGLE"),
            p("CHAOS", false, "Them#EUW", "Zed", "MIDDLE"),
            p("CHAOS", false, "", "Vi", "JUNGLE"),
        ]).unwrap();
        for (t, diff, lane) in [(300.0, 100, Some(50)), (598.0, 900, Some(300)), (899.0, 1500, Some(-100)), (1500.0, 4000, None)] {
            lib.insert_gold_sample_with_lane(id, t, t, diff, lane).unwrap();
        }
        let m = all(&lib).unwrap().remove(0);
        assert_eq!((m.c.as_str(), m.f.pos.as_str(), m.f.opp.as_str(), m.f.cs), ("Ahri", "MIDDLE", "Zed", 180));
        assert_eq!(m.f.rk, ("GOLD".into(), "II".into(), 40));
        assert_eq!(m.f.al, [("Duo#EUW".to_string(), "Lee Sin".to_string())]);
        assert_eq!(m.f.en.len(), 2);
        assert_eq!(m.f.en[1].0, "", "a hidden name stays empty");
        assert_eq!((m.f.l10, m.f.l15, m.f.g10, m.f.g15, m.f.ge), (Some(300), Some(-100), Some(900), Some(1500), Some(4000)));
    }
}

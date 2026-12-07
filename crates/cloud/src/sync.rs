//! Bring the online history in line with the library: upload new and changed
//! matches, delete the ones deleted here.

use crate::api::{Client, Error, Session};
use library::db::{MatchSummary, PlayerRow};
use library::Library;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

/// Matches sent per request. Details (events, gold) are the large part.
const BATCH: usize = 50;
/// Keep a point of the gold lead about this often (seconds); the rest is not
/// needed for a chart and would make the upload many times larger.
const GOLD_STEP: f64 = 15.0;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    pub uploaded: usize,
    pub deleted: usize,
    /// Matches already online and unchanged.
    pub unchanged: usize,
}

impl Report {
    pub fn describe(&self) -> String {
        match (self.uploaded, self.deleted) {
            (0, 0) => "Up to date".into(),
            (u, 0) => format!("Uploaded {u} match{}", if u == 1 { "" } else { "es" }),
            (0, d) => format!("Removed {d} deleted match{}", if d == 1 { "" } else { "es" }),
            (u, d) => format!("Uploaded {u}, removed {d}"),
        }
    }
}

/// The two rows sent for a match: its line in `matches`, and its
/// `match_details`.
pub fn payload(lib: &Library, user_id: &str, summary: &MatchSummary, players: &[PlayerRow]) -> Result<(Value, Value), Error> {
    let mut summary = summary.clone();
    // File paths on this PC mean nothing online and name the Windows user.
    summary.row.recording_path = None;
    summary.row.thumbnail_path = None;
    let id = summary.row.id;
    let e = |e: library::Error| Error::Other(e.to_string());
    // The analytics' facts ride along in the summary, so the website can load
    // them for every match without fetching each match's details.
    let mut summary_json = serde_json::to_value(&summary).map_err(|x| Error::Other(x.to_string()))?;
    summary_json["facts"] = serde_json::to_value(library::insights::facts(lib, &summary, players).map_err(e)?).map_err(|x| Error::Other(x.to_string()))?;
    let row = json!({
        "user_id": user_id,
        "id": id,
        "started_at": summary.row.started_at,
        "summary": summary_json,
        "players": players,
    });

    let events = lib.events(id).map_err(e)?;
    let mut stats = library::stats::for_match(lib, id).map_err(e)?;
    stats.gold = thin_gold(&stats.gold);
    let region = &summary.row.region;
    let my_team = players.iter().find(|p| p.is_me).map(|p| p.team.as_str()).unwrap_or("");
    let team = |mine: bool| -> Vec<&str> { players.iter().filter(|p| (p.team == my_team) == mine).map(|p| p.riot_id.as_str()).collect() };
    let details = json!({
        "user_id": user_id,
        "id": id,
        "details": {
            "match": summary.row,
            "players": players,
            "events": events,
            "clips": [],
            "stats": stats,
            "opgg": {
                "players": players.iter().map(|p| league::opgg::profile_url(region, &p.riot_id)).collect::<Vec<_>>(),
                "allies": league::opgg::multisearch_url(region, &team(true)),
                "enemies": league::opgg::multisearch_url(region, &team(false)),
            },
        },
    });
    Ok((row, details))
}

fn thin_gold(points: &[library::stats::GoldPoint]) -> Vec<library::stats::GoldPoint> {
    let mut out: Vec<library::stats::GoldPoint> = Vec::new();
    for (i, p) in points.iter().enumerate() {
        let last = i + 1 == points.len();
        if out.last().is_none_or(|k| p.t - k.t >= GOLD_STEP) || last {
            out.push(*p);
        }
    }
    out
}

/// A stable hash of what is sent, to tell which matches changed since the
/// last upload (FNV-1a; the standard library's hasher may change between
/// Rust versions).
fn hash(row: &Value, details: &Value) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in row.to_string().bytes().chain(details.to_string().bytes()) {
        h ^= byte as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// Upload what changed and delete what was deleted. `full` uploads every
/// match again. Refreshes the sign-in as needed and stores it at once (the
/// old refresh token stops working). `progress(done, total)` is called after
/// each batch; `stop` is checked between batches.
pub fn sync(
    lib: &mut Library,
    client: &Client,
    session: &mut Session,
    full: bool,
    now: &dyn Fn() -> i64,
    progress: &mut dyn FnMut(usize, usize),
    stop: &dyn Fn() -> bool,
) -> Result<Report, Error> {
    let e = |e: library::Error| Error::Other(e.to_string());
    let summaries = lib.list_matches().map_err(e)?;
    let ids: Vec<i64> = summaries.iter().map(|s| s.row.id).collect();
    let mut players: HashMap<i64, Vec<PlayerRow>> = lib.players_for(&ids).map_err(e)?.into_iter().collect();
    let synced = lib.cloud_synced().map_err(e)?;

    let local: HashSet<i64> = ids.iter().copied().collect();
    let mut gone: Vec<i64> = synced.keys().filter(|id| !local.contains(id)).copied().collect();
    gone.sort_unstable();

    // Work out what to send. Payloads are built in batches as they are sent,
    // but hashes need them all up front; building is local and quick.
    let mut todo: Vec<(i64, Value, Value, String)> = Vec::new();
    let mut report = Report::default();
    for s in &summaries {
        let p = players.remove(&s.row.id).unwrap_or_default();
        let (row, details) = payload(lib, &session.user_id, s, &p)?;
        let h = hash(&row, &details);
        if !full && synced.get(&s.row.id) == Some(&h) {
            report.unchanged += 1;
        } else {
            todo.push((s.row.id, row, details, h));
        }
    }

    let total = todo.len() + gone.len();
    let mut done = 0;
    progress(done, total);
    let fresh = |lib: &Library, session: &mut Session| -> Result<(), Error> {
        if session.expiring(now()) {
            *session = client.refresh(session)?;
            crate::save_session(lib, session)?;
        }
        Ok(())
    };

    for chunk in gone.chunks(200) {
        if stop() {
            return Ok(report);
        }
        fresh(lib, session)?;
        client.delete_matches(session, chunk)?;
        lib.remove_cloud_synced(chunk).map_err(e)?;
        report.deleted += chunk.len();
        done += chunk.len();
        progress(done, total);
    }

    for chunk in todo.chunks(BATCH) {
        if stop() {
            return Ok(report);
        }
        fresh(lib, session)?;
        let rows: Vec<Value> = chunk.iter().map(|c| c.1.clone()).collect();
        let details: Vec<Value> = chunk.iter().map(|c| c.2.clone()).collect();
        client.upsert(session, "matches", &rows)?;
        client.upsert(session, "match_details", &details)?;
        let hashes: Vec<(i64, String)> = chunk.iter().map(|c| (c.0, c.3.clone())).collect();
        lib.set_cloud_synced(&hashes).map_err(e)?;
        report.uploaded += chunk.len();
        done += chunk.len();
        progress(done, total);
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use library::stats::GoldPoint;

    #[test]
    fn gold_is_thinned_but_keeps_the_end() {
        let points: Vec<GoldPoint> = (0..100).map(|i| GoldPoint { t: i as f64, diff: i }).collect();
        let thin = thin_gold(&points);
        assert_eq!(thin.first().unwrap().t, 0.0);
        assert_eq!(thin.last().unwrap().t, 99.0);
        assert_eq!(thin.len(), 8); // 0, 15, …, 90, 99
        assert!(thin_gold(&[]).is_empty());
    }
}

//! Filling in matches that were recorded without the game's details
//! (imported from Outplayed) from the League client's match history.

use league::ddragon::ChampionNames;
use league::lcu::{parse_game, queue_name, GamePlayer, HistoryGame, PlayerBuild};
use library::{Library, PlayerRow};

/// A history game counts as the same game when it was created within this
/// long of the match's start.
const WINDOW_SECS: i64 = 8 * 60;

/// Matches with no champion get the champion, result, queue and my score of
/// the history game that started closest to them (each game used once).
/// Returns how many were filled in.
pub fn fill_from_history(lib: &mut Library, games: &[HistoryGame], champs: &ChampionNames) -> library::Result<usize> {
    let mut used = vec![false; games.len()];
    let mut filled = 0;
    let mut matches: Vec<_> = lib.list_matches()?.into_iter().map(|m| m.row).filter(|m| m.champion.is_empty()).collect();
    matches.sort_by_key(|m| m.started_at);
    for m in matches {
        let best = games
            .iter()
            .enumerate()
            .filter(|(i, g)| !used[*i] && (g.created - m.started_at).abs() <= WINDOW_SECS)
            .min_by_key(|(_, g)| (g.created - m.started_at).abs());
        let Some((i, g)) = best else { continue };
        let Some(champion) = champs.get(g.champion_id) else { continue };
        used[i] = true;
        lib.set_match_champion(m.id, champion)?;
        // Imported matches keep no result (not known reliably for them).
        let result = if m.game_mode == crate::import::MODE { None } else { g.win.map(|w| if w { "win" } else { "loss" }) };
        if let Some(r) = result {
            lib.set_match_result(m.id, r)?;
        }
        lib.set_match_queue(m.id, queue_name(g.queue_id))?;
        if g.duration > m.duration {
            lib.finish_match(m.id, g.duration, result.unwrap_or(&m.result))?;
        }
        if lib.players(m.id)?.is_empty() {
            let me = PlayerRow { is_me: true, champion: champion.to_string(), kills: g.kills, deaths: g.deaths, assists: g.assists, cs: g.cs, ..Default::default() };
            lib.set_players(m.id, &[me])?;
        }
        filled += 1;
    }
    Ok(filled)
}

/// Read my match history back to `oldest` (Unix seconds), a page at a time.
pub fn fetch_history(client: &league::client::LcuClient, puuid: &str, oldest: i64) -> Vec<HistoryGame> {
    const PAGE: usize = 20;
    let mut all: Vec<HistoryGame> = Vec::new();
    for page in 0..250 {
        let Ok(v) = client.match_history(page * PAGE, (page + 1) * PAGE) else { break };
        let games = league::lcu::parse_match_history(&v, puuid);
        let new: Vec<_> = games.into_iter().filter(|g| !all.iter().any(|a| a.game_id == g.game_id)).collect();
        if new.is_empty() {
            break;
        }
        let reached = new.iter().any(|g| g.created < oldest - 86_400);
        all.extend(new);
        if reached {
            break;
        }
    }
    all
}

/// Which of the game record's players each stored player is: by Riot ID,
/// else by team and champion. Players not found get `None`.
pub fn assign_builds(players: &[PlayerRow], game: &[GamePlayer], champs: &ChampionNames) -> Vec<Option<PlayerBuild>> {
    let mut used = vec![false; game.len()];
    let mut out = vec![None; players.len()];
    let by_id = |p: &PlayerRow, g: &GamePlayer| !p.riot_id.is_empty() && p.riot_id.eq_ignore_ascii_case(&g.riot_id);
    let by_champ = |p: &PlayerRow, g: &GamePlayer| {
        !p.champion.is_empty() && champs.get(g.champion_id).is_some_and(|c| c.eq_ignore_ascii_case(&p.champion)) && (p.team.is_empty() || p.team == g.team)
    };
    for pass in 0..2 {
        for (i, p) in players.iter().enumerate() {
            if out[i].is_some() {
                continue;
            }
            let hit = game.iter().enumerate().find(|(j, g)| !used[*j] && if pass == 0 { by_id(p, g) } else { by_champ(p, g) });
            if let Some((j, g)) = hit {
                used[j] = true;
                out[i] = Some(g.build.clone());
            }
        }
    }
    out
}

/// How far back builds are looked for: the client's history rarely keeps more.
const BUILD_DAYS: i64 = 60;
/// Matches looked at per run, newest first.
const BUILD_BATCH: usize = 40;
const NO_BUILD_KEY: &str = "builds_missing";

/// Fill in items, runes and damage for recent matches that have players but
/// no builds yet, from the League client's match history. A match whose game
/// the history passed over without having it (practice tool, custom games)
/// is noted and not looked for again. Returns how many matches were filled.
pub fn fill_builds(
    lib: &mut Library,
    history: impl FnOnce(i64) -> Vec<HistoryGame>,
    game: impl Fn(i64) -> Option<serde_json::Value>,
    champs: &ChampionNames,
    now: i64,
) -> library::Result<usize> {
    let mut skip: Vec<i64> = lib.value(NO_BUILD_KEY)?.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    let mut wanted = Vec::new();
    for m in lib.list_matches()? {
        let m = m.row;
        if now - m.started_at > BUILD_DAYS * 86_400 || skip.contains(&m.id) {
            continue;
        }
        let players = lib.players(m.id)?;
        if players.len() >= 2 && players.iter().all(|p| p.build.is_none()) {
            wanted.push((m, players));
        }
        if wanted.len() >= BUILD_BATCH {
            break;
        }
    }
    let Some(oldest) = wanted.iter().map(|(m, _)| m.started_at).min() else { return Ok(0) };
    let games = history(oldest);
    let newest = games.iter().map(|g| g.created).max().unwrap_or(0);
    let mut filled = 0;
    for (m, players) in wanted {
        let best = games.iter().filter(|g| (g.created - m.started_at).abs() <= WINDOW_SECS).min_by_key(|g| (g.created - m.started_at).abs());
        match best {
            Some(g) => {
                let Some(v) = game(g.game_id) else { continue };
                let builds = assign_builds(&players, &parse_game(&v), champs);
                if builds.iter().any(Option::is_some) {
                    lib.set_player_builds(m.id, &builds)?;
                    filled += 1;
                }
            }
            // The history has games from after this one but not this one.
            None if newest > m.started_at + 3600 => skip.push(m.id),
            None => {}
        }
    }
    skip.sort_unstable();
    skip.dedup();
    lib.set_value(NO_BUILD_KEY, Some(&serde_json::to_string(&skip).unwrap_or_default()))?;
    Ok(filled)
}

#[cfg(test)]
mod tests {
    use super::*;
    use library::NewMatch;

    fn champs() -> ChampionNames {
        ChampionNames::from_json(r#"{"data":{"Ahri":{"id":"Ahri","key":"103","name":"Ahri"},"Zed":{"id":"Zed","key":"238","name":"Zed"}}}"#).unwrap()
    }

    fn game(id: i64, created: i64, champion_id: i64, win: bool) -> HistoryGame {
        HistoryGame { game_id: id, created, duration: 1800.0, queue_id: 420, champion_id, win: Some(win), kills: 5, deaths: 3, assists: 7, cs: 160 }
    }

    #[test]
    fn imported_matches_get_their_champion() {
        let mut lib = Library::open_in_memory().unwrap();
        let add = |lib: &Library, at: i64, champion: &str| {
            let id = lib.insert_match(&NewMatch { started_at: at, champion: champion.into(), game_mode: "OUTPLAYED".into(), recording_path: None }).unwrap();
            lib.finish_match(id, 1500.0, "").unwrap();
            id
        };
        let a = add(&lib, 10_000, "");
        let b = add(&lib, 20_000, "");
        let far = add(&lib, 90_000, "");
        let known = add(&lib, 30_000, "Garen");
        let games = [game(1, 10_090, 103, true), game(2, 19_950, 238, false), game(3, 30_010, 103, true), game(4, 50_000, 103, true)];
        assert_eq!(fill_from_history(&mut lib, &games, &champs()).unwrap(), 2);

        let ma = lib.get_match(a).unwrap();
        assert_eq!((ma.champion.as_str(), ma.result.as_str(), ma.queue.as_str(), ma.duration), ("Ahri", "", "Ranked Solo/Duo", 1800.0), "imported: no result");
        assert_eq!(lib.get_match(b).unwrap().champion, "Zed");
        assert_eq!(lib.get_match(far).unwrap().champion, "", "no game near it");
        assert_eq!(lib.get_match(known).unwrap().champion, "Garen", "matches that have one are left alone");
        let me = &lib.players(a).unwrap()[0];
        assert!(me.is_me && (me.kills, me.deaths, me.assists) == (5, 3, 7));
        let listed = lib.list_matches().unwrap().into_iter().find(|m| m.row.id == a).unwrap();
        assert_eq!((listed.kills, listed.deaths, listed.assists), (5, 3, 7), "the list shows the score");
        // Running again changes nothing.
        assert_eq!(fill_from_history(&mut lib, &games, &champs()).unwrap(), 0);
    }

    #[test]
    fn builds_come_from_the_history_game() {
        let mut lib = Library::open_in_memory().unwrap();
        let now = 1_000_000;
        let add = |lib: &mut Library, at: i64| {
            let id = lib.insert_match(&NewMatch { started_at: at, champion: "Ahri".into(), game_mode: "CLASSIC".into(), recording_path: None }).unwrap();
            lib.finish_match(id, 1500.0, "win").unwrap();
            lib.set_players(id, &[
                PlayerRow { team: "ORDER".into(), riot_id: "Me#NA1".into(), is_me: true, champion: "Ahri".into(), ..Default::default() },
                PlayerRow { team: "CHAOS".into(), riot_id: String::new(), champion: "Zed".into(), ..Default::default() },
            ]).unwrap();
            id
        };
        let found = add(&mut lib, now - 5000);
        let practice = add(&mut lib, now - 20_000);
        let record = serde_json::json!({
            "participantIdentities": [{"participantId": 1, "player": {"gameName": "me", "tagLine": "na1"}}, {"participantId": 2, "player": {"gameName": "Other", "tagLine": "X"}}],
            "participants": [
                {"participantId": 2, "teamId": 200, "championId": 238, "stats": {"totalDamageDealtToChampions": 9000}},
                {"participantId": 1, "teamId": 100, "championId": 103, "stats": {"totalDamageDealtToChampions": 21000, "item0": 3089}}
            ]
        });
        let history = |_| vec![game(9, now - 4950, 103, true)];
        let n = fill_builds(&mut lib, history, |id| (id == 9).then(|| record.clone()), &champs(), now).unwrap();
        assert_eq!(n, 1);
        let p = lib.players(found).unwrap();
        assert_eq!(p[0].build.as_ref().unwrap().damage, 21000, "me, by Riot ID ignoring case");
        assert_eq!(p[0].build.as_ref().unwrap().items[0], 3089);
        assert_eq!(p[1].build.as_ref().unwrap().damage, 9000, "the other, by team and champion");
        assert!(lib.players(practice).unwrap().iter().all(|p| p.build.is_none()));
        // The practice game is not in a history that reaches past it: not asked for again.
        let n = fill_builds(&mut lib, |_| panic!("nothing left to look for"), |_| None, &champs(), now).unwrap();
        assert_eq!(n, 0);
    }
}

//! Reading the live game cheaply.
//!
//! `allgamedata` carries every event since the game began, so it grows all
//! game long, and the game itself builds it on every request. Polled twice a
//! second, that costs the game more and more frames as the match goes on.
//! Instead: one full read when the game starts, then only what changes —
//! new events (`eventdata?eventID=N` answers with events from N on), the
//! clock (`gamestats`), and the player list every couple of seconds. All of
//! those stay small for the whole game.

use crate::live::{AllGameData, EventList, GameData, Player};

/// How often the player list (items, scores, deaths) is read again.
pub const PLAYERS_EVERY_SECS: f64 = 2.0;

/// Why a poll failed, and the answer that could not be read (to keep for diagnosis).
#[derive(Debug)]
pub struct PollError {
    pub message: String,
    pub raw: Option<String>,
}

#[derive(Default)]
pub struct LivePoller {
    /// The game as last seen, events included; `None` until the first full read.
    state: Option<AllGameData>,
    /// The ID of the next event to ask for.
    next_event: u32,
    /// When the player list was last read.
    players_at: f64,
}

fn parse<T: serde::de::DeserializeOwned>(what: &str, text: String) -> Result<T, PollError> {
    serde_json::from_str(&text).map_err(|e| PollError { message: format!("unreadable {what} ({e})"), raw: Some(text) })
}

impl LivePoller {
    pub fn new() -> Self {
        Self::default()
    }

    /// Start again with a full read (a new game, or after an error).
    pub fn reset(&mut self) {
        self.state = None;
    }

    /// The game now. `now` is any clock in seconds; `get` fetches a path under
    /// `/liveclientdata/` and returns the body. Any failure resets the poller,
    /// so the next call reads everything again.
    pub fn poll(&mut self, now: f64, get: &mut dyn FnMut(&str) -> Result<String, String>) -> Result<AllGameData, PollError> {
        let result = self.poll_inner(now, get);
        if result.is_err() {
            self.state = None;
        }
        result
    }

    fn poll_inner(&mut self, now: f64, get: &mut dyn FnMut(&str) -> Result<String, String>) -> Result<AllGameData, PollError> {
        let fail = |message: String| PollError { message, raw: None };
        if let Some(state) = self.state.as_mut() {
            let clock: GameData = parse("game stats", get("gamestats").map_err(fail)?)?;
            // The clock going back means another game (or a replay) started.
            if clock.game_time + 5.0 >= state.game_data.game_time {
                let events: EventList = parse("events", get(&format!("eventdata?eventID={}", self.next_event)).map_err(fail)?)?;
                for e in events.events {
                    // Older events are skipped, in case the game ignores the ID asked for.
                    if e.event_id >= self.next_event {
                        self.next_event = e.event_id + 1;
                        state.events.events.push(e);
                    }
                }
                if now - self.players_at >= PLAYERS_EVERY_SECS {
                    let players: Vec<Player> = parse("player list", get("playerlist").map_err(fail)?)?;
                    if !players.is_empty() {
                        state.all_players = players;
                    }
                    self.players_at = now;
                }
                state.game_data = clock;
                return Ok(state.clone());
            }
        }
        let full: AllGameData = parse("game data", get("allgamedata").map_err(fail)?)?;
        self.next_event = full.events.events.iter().map(|e| e.event_id + 1).max().unwrap_or(0);
        self.players_at = now;
        self.state = Some(full.clone());
        Ok(full)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashMap;

    /// A fake game: answers each path from a table and records what was asked.
    struct Game {
        answers: HashMap<String, String>,
        asked: Vec<String>,
    }
    impl Game {
        fn get(&mut self, path: &str) -> Result<String, String> {
            self.asked.push(path.to_string());
            self.answers.get(path).cloned().ok_or_else(|| format!("404 {path}"))
        }
    }

    fn event(id: u32, t: f64) -> serde_json::Value {
        json!({ "EventID": id, "EventName": "ChampionKill", "EventTime": t, "KillerName": "A", "VictimName": "B", "Assisters": [] })
    }

    fn full(time: f64, events: Vec<serde_json::Value>) -> String {
        json!({
            "activePlayer": { "summonerName": "Me", "riotId": "Me#EUW", "riotIdGameName": "Me" },
            "allPlayers": [{ "championName": "Ahri", "summonerName": "Me", "riotId": "Me#EUW", "riotIdGameName": "Me", "team": "ORDER", "scores": { "kills": 0 } }],
            "events": { "Events": events },
            "gameData": { "gameMode": "CLASSIC", "gameTime": time },
        })
        .to_string()
    }

    #[test]
    fn reads_everything_once_then_only_changes() {
        let mut game = Game { answers: HashMap::new(), asked: Vec::new() };
        game.answers.insert("allgamedata".into(), full(100.0, vec![event(0, 10.0), event(1, 50.0)]));
        let mut p = LivePoller::new();

        let d = p.poll(0.0, &mut |path| game.get(path)).unwrap();
        assert_eq!(d.events.events.len(), 2);
        assert_eq!(game.asked, ["allgamedata"]);

        // Half a second later: the clock and new events only.
        game.answers.insert("gamestats".into(), json!({ "gameMode": "CLASSIC", "gameTime": 100.5 }).to_string());
        game.answers.insert("eventdata?eventID=2".into(), json!({ "Events": [event(2, 100.2)] }).to_string());
        game.asked.clear();
        let d = p.poll(0.5, &mut |path| game.get(path)).unwrap();
        assert_eq!(game.asked, ["gamestats", "eventdata?eventID=2"]);
        assert_eq!(d.events.events.iter().map(|e| e.event_id).collect::<Vec<_>>(), [0, 1, 2]);
        assert_eq!(d.game_data.game_time, 100.5);
        assert_eq!(d.all_players.len(), 1, "players kept from the full read");

        // The game ignoring the ID (answering with everything) adds nothing twice;
        // two seconds on, the player list is read again.
        game.answers.insert("gamestats".into(), json!({ "gameMode": "CLASSIC", "gameTime": 102.0 }).to_string());
        game.answers.insert("eventdata?eventID=3".into(), json!({ "Events": [event(0, 10.0), event(1, 50.0), event(2, 100.2), event(3, 101.0)] }).to_string());
        game.answers.insert("playerlist".into(), json!([{ "championName": "Ahri", "summonerName": "Me", "scores": { "kills": 1 } }, { "championName": "Zed", "summonerName": "Them" }]).to_string());
        game.asked.clear();
        let d = p.poll(2.0, &mut |path| game.get(path)).unwrap();
        assert_eq!(game.asked, ["gamestats", "eventdata?eventID=3", "playerlist"]);
        assert_eq!(d.events.events.len(), 4);
        assert_eq!(d.all_players.len(), 2);
        assert_eq!(d.active_player.riot_id, "Me#EUW", "my names kept from the full read");
    }

    #[test]
    fn errors_and_new_games_start_over() {
        let mut game = Game { answers: HashMap::new(), asked: Vec::new() };
        game.answers.insert("allgamedata".into(), full(600.0, vec![event(0, 10.0)]));
        let mut p = LivePoller::new();
        p.poll(0.0, &mut |path| game.get(path)).unwrap();

        // A failed read: the next poll reads everything again.
        game.asked.clear();
        assert!(p.poll(0.5, &mut |path| game.get(path)).is_err());
        assert_eq!(game.asked, ["gamestats"]);
        game.asked.clear();
        p.poll(1.0, &mut |path| game.get(path)).unwrap();
        assert_eq!(game.asked, ["allgamedata"]);

        // The clock went back (a new game): read everything again.
        game.answers.insert("gamestats".into(), json!({ "gameMode": "CLASSIC", "gameTime": 3.0 }).to_string());
        game.answers.insert("allgamedata".into(), full(3.0, vec![]));
        game.asked.clear();
        let d = p.poll(1.5, &mut |path| game.get(path)).unwrap();
        assert_eq!(game.asked, ["gamestats", "allgamedata"]);
        assert!(d.events.events.is_empty());

        // An unreadable answer is handed back for diagnosis.
        game.answers.insert("allgamedata".into(), "{ not json".into());
        p.reset();
        let e = p.poll(2.0, &mut |path| game.get(path)).unwrap_err();
        assert_eq!(e.raw.as_deref(), Some("{ not json"));
    }
}

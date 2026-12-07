//! Blocking HTTP clients for the two local Riot APIs.
//!
//! Both APIs serve HTTPS on 127.0.0.1 with a certificate signed by Riot's own
//! root, which is not in any system trust store. These clients skip certificate
//! verification and, to keep that safe, refuse to talk to anything but loopback.

use crate::lcu::{self, Credentials, GameflowSession, Rank};
use crate::live::{AllGameData, EventList};
use base64::Engine;
use serde_json::Value;
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("http: {0}")]
    Http(#[from] reqwest::Error),
    #[error("unexpected status {0} for {1}")]
    Status(u16, String),
}

type Result<T> = std::result::Result<T, ClientError>;

fn loopback_client(timeout: Duration) -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .danger_accept_invalid_certs(true)
        .no_proxy()
        .timeout(timeout)
        .build()
        .expect("building a local HTTP client cannot fail")
}

/// In-game API; only reachable while a match is running.
pub struct LiveClient {
    http: reqwest::blocking::Client,
}

impl Default for LiveClient {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveClient {
    const BASE: &'static str = "https://127.0.0.1:2999/liveclientdata";

    pub fn new() -> Self {
        LiveClient { http: loopback_client(Duration::from_millis(1500)) }
    }

    /// The body of `/liveclientdata/<path>`.
    pub fn get_text(&self, path: &str) -> Result<String> {
        let url = format!("{}/{path}", Self::BASE);
        let resp = self.http.get(&url).send()?;
        if !resp.status().is_success() {
            return Err(ClientError::Status(resp.status().as_u16(), url));
        }
        Ok(resp.text()?)
    }

    /// Raw `allgamedata` JSON, e.g. for saving a test fixture.
    pub fn all_game_data_raw(&self) -> Result<String> {
        self.get_text("allgamedata")
    }

    pub fn all_game_data(&self) -> Result<AllGameData> {
        let url = format!("{}/allgamedata", Self::BASE);
        let resp = self.http.get(&url).send()?;
        if !resp.status().is_success() {
            // The API answers 404 during the loading screen.
            return Err(ClientError::Status(resp.status().as_u16(), url));
        }
        Ok(resp.json()?)
    }

    pub fn events(&self) -> Result<EventList> {
        let url = format!("{}/eventdata", Self::BASE);
        Ok(self.http.get(&url).send()?.error_for_status()?.json()?)
    }
}

/// What the League client says about one player.
#[derive(Debug, Clone, Default)]
pub struct Summoner {
    /// (game name, tag line), when the client reveals it.
    pub riot_id: Option<(String, String)>,
    pub level: u32,
    /// Profile icon id; 0 when unknown.
    pub icon: u32,
}

/// League client (lobby) API.
pub struct LcuClient {
    http: reqwest::blocking::Client,
    base: String,
    auth: String,
}

impl LcuClient {
    pub fn new(creds: &Credentials) -> Self {
        let raw = format!("riot:{}", creds.token);
        LcuClient {
            http: loopback_client(Duration::from_secs(4)),
            base: format!("https://127.0.0.1:{}", creds.port),
            auth: format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(raw)),
        }
    }

    /// GET any LCU path (starting with `/`) as JSON.
    pub fn get(&self, path: &str) -> Result<Value> {
        let url = format!("{}{path}", self.base);
        let resp = self.http.get(&url).header("Authorization", &self.auth).send()?;
        if !resp.status().is_success() {
            return Err(ClientError::Status(resp.status().as_u16(), url));
        }
        Ok(resp.json()?)
    }

    /// e.g. "None", "Lobby", "ChampSelect", "InProgress", "EndOfGame".
    pub fn gameflow_phase(&self) -> Result<String> {
        Ok(self.get("/lol-gameflow/v1/gameflow-phase")?.as_str().unwrap_or("").to_string())
    }

    pub fn gameflow_session(&self) -> Result<GameflowSession> {
        Ok(lcu::parse_gameflow_session(&self.get("/lol-gameflow/v1/session")?))
    }

    /// Solo/duo rank for a player.
    pub fn solo_rank(&self, puuid: &str) -> Result<Rank> {
        let stats = self.get(&format!("/lol-ranked/v1/ranked-stats/{puuid}"))?;
        Ok(lcu::rank_from_stats(&stats, lcu::QUEUE_SOLO))
    }

    /// `(gameName, tagLine)` for a player, if the client will reveal it.
    pub fn riot_id(&self, puuid: &str) -> Result<Option<(String, String)>> {
        Ok(self.summoner(puuid)?.riot_id)
    }

    /// A player's Riot ID (if the client reveals it), account level and profile icon id.
    pub fn summoner(&self, puuid: &str) -> Result<Summoner> {
        let v = self.get(&format!("/lol-summoner/v2/summoners/puuid/{puuid}"))?;
        Ok(Summoner { riot_id: lcu::riot_id_from_summoner(&v), level: lcu::summoner_level(&v), icon: lcu::profile_icon(&v) })
    }

    /// The signed-in player's puuid.
    pub fn my_puuid(&self) -> Result<String> {
        let v = self.get("/lol-summoner/v1/current-summoner")?;
        Ok(v.get("puuid").and_then(Value::as_str).unwrap_or("").to_string())
    }

    /// A player's champion mastery, by champion id. The client's endpoints for
    /// this are undocumented; the known forms are tried in turn, and nothing
    /// is returned if none answers.
    pub fn mastery(&self, puuid: &str, mine: bool) -> std::collections::HashMap<i64, lcu::Mastery> {
        let mut paths = vec![format!("/lol-champion-mastery/v1/{puuid}/champion-mastery")];
        if mine {
            paths.push("/lol-champion-mastery/v1/local-player/champion-mastery".into());
        }
        paths.iter().filter_map(|p| self.get(p).ok()).map(|v| lcu::parse_mastery(&v)).find(|m| !m.is_empty()).unwrap_or_default()
    }

    /// Everything the rank viewer needs: the players of the current game with
    /// their Riot IDs and solo ranks, plus the queue. Players whose details
    /// cannot be read are still listed, with empty fields.
    pub fn game_players(&self) -> Result<(GameflowSession, Vec<crate::ranks::ClientPlayer>)> {
        let session = self.gameflow_session()?;
        let me = self.my_puuid().unwrap_or_default();
        let players = session
            .players
            .iter()
            .map(|p| {
                let Summoner { riot_id, level, icon } = self.summoner(&p.puuid).unwrap_or_default();
                let (game_name, tag_line) = riot_id.unwrap_or_default();
                crate::ranks::ClientPlayer {
                    puuid: p.puuid.clone(),
                    team: p.team,
                    champion_id: p.champion_id,
                    game_name,
                    tag_line,
                    level,
                    icon,
                    rank: self.solo_rank(&p.puuid).unwrap_or_default(),
                    mastery: if p.puuid.is_empty() { Default::default() } else { self.mastery(&p.puuid, p.puuid == me) },
                }
            })
            .collect();
        Ok((session, players))
    }

    /// The client's region, e.g. "NA" (for op.gg links).
    pub fn region(&self) -> Result<String> {
        let v = self.get("/riotclient/region-locale")?;
        let pick = |k: &str| v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
        Ok(pick("webRegion").or_else(|| pick("region")).unwrap_or_default())
    }

    /// The current champ select, if the client is in one.
    pub fn champ_select(&self) -> Result<lcu::ChampSelect> {
        Ok(lcu::parse_champ_select(&self.get("/lol-champ-select/v1/session")?))
    }

    /// My games from the client's match history, newest first, from index
    /// `beg` up to `end` (exclusive).
    pub fn match_history(&self, beg: usize, end: usize) -> Result<Value> {
        self.get(&format!("/lol-match-history/v1/products/lol/current-summoner/matches?begIndex={beg}&endIndex={end}"))
    }

    /// One game from the client's match history, with every player's items,
    /// runes and end-of-game numbers.
    pub fn game(&self, game_id: i64) -> Result<Value> {
        self.get(&format!("/lol-match-history/v1/games/{game_id}"))
    }

    pub fn end_of_game_stats(&self) -> Result<Value> {
        self.get("/lol-end-of-game/v1/eog-stats-block")
    }
}

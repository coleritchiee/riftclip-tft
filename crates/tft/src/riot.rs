//! Riot's TFT match API (the source sites like tactics.tools use), with the
//! player's own API key from developer.riotgames.com. Match data is in the
//! same shape the League client gives, so `history::parse_history` reads it.

use crate::history::{parse_history, TftGame};
use serde_json::Value;
use std::time::Duration;

/// The regional host TFT match and account data are served from, for a
/// platform (server) such as "NA1", "EUW1" or "KR".
pub fn regional_host(platform: &str) -> &'static str {
    match platform.trim().to_ascii_uppercase().as_str() {
        "EUW1" | "EUW" | "EUN1" | "EUNE" | "TR1" | "TR" | "RU" | "RU1" | "ME1" | "ME" => "europe",
        "KR" | "KR1" | "JP1" | "JP" => "asia",
        "OC1" | "OCE" | "OC" | "PH2" | "PH" | "SG2" | "SG" | "TH2" | "TH" | "TW2" | "TW" | "VN2" | "VN" => "sea",
        _ => "americas",
    }
}

/// Account data (Riot IDs) is not served from the SEA host.
fn account_host(platform: &str) -> &'static str {
    match regional_host(platform) {
        "sea" => "asia",
        r => r,
    }
}

pub struct RiotApi {
    http: reqwest::blocking::Client,
    key: String,
}

impl RiotApi {
    pub fn new(key: &str) -> Result<Self, String> {
        let key = key.trim();
        if key.is_empty() {
            return Err("No Riot API key is set.".into());
        }
        let http = reqwest::blocking::Client::builder().timeout(Duration::from_secs(20)).user_agent("riftclip (personal TFT tracker)").build().map_err(|e| e.to_string())?;
        Ok(RiotApi { http, key: key.to_string() })
    }

    /// GET a JSON answer, waiting and trying again (a few times) when Riot
    /// says the key's rate limit is reached.
    fn get(&self, url: &str) -> Result<Value, String> {
        for _ in 0..4 {
            let r = self.http.get(url).header("X-Riot-Token", &self.key).send().map_err(|e| format!("Riot API: {e}"))?;
            let status = r.status().as_u16();
            if status == 429 {
                let wait = r.headers().get("Retry-After").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok()).unwrap_or(5);
                std::thread::sleep(Duration::from_secs(wait.min(60)));
                continue;
            }
            return match status {
                200 => r.text().map_err(|e| format!("Riot API: {e}")).and_then(|t| serde_json::from_str(&t).map_err(|e| format!("Riot API: {e}"))),
                401 | 403 => Err("Riot API: the key was refused (development keys expire after 24 hours; get a new one at developer.riotgames.com)".into()),
                404 => Err("Riot API: not found".into()),
                s => Err(format!("Riot API: HTTP {s}")),
            };
        }
        Err("Riot API: rate limited, try again in a minute".into())
    }

    /// The puuid of a Riot ID ("Name#TAG").
    pub fn puuid_for(&self, riot_id: &str, platform: &str) -> Result<String, String> {
        let (name, tag) = riot_id.rsplit_once('#').ok_or("A Riot ID looks like Name#TAG.")?;
        let enc = |s: &str| s.trim().bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
        let v = self.get(&format!("https://{}.api.riotgames.com/riot/account/v1/accounts/by-riot-id/{}/{}", account_host(platform), enc(name), enc(tag)))?;
        v.get("puuid").and_then(Value::as_str).map(String::from).ok_or_else(|| "Riot API: no puuid in the answer".into())
    }

    /// The players of a ranked TFT ladder ("challenger", "grandmaster" or
    /// "master") on a server, by their puuids, highest LP first.
    pub fn ladder(&self, tier: &str, platform: &str) -> Result<Vec<String>, String> {
        let tier = match tier {
            "challenger" | "grandmaster" | "master" => tier,
            _ => return Err(format!("unknown ladder {tier}")),
        };
        let host = platform.trim().to_ascii_lowercase();
        if host.is_empty() || !host.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err("choose your server in Settings".into());
        }
        let v = self.get(&format!("https://{host}.api.riotgames.com/tft/league/v1/{tier}?queue=RANKED_TFT"))?;
        let mut entries: Vec<(i64, String)> = v
            .get("entries")
            .and_then(Value::as_array)
            .map(|e| e.iter().filter_map(|x| Some((x.get("leaguePoints").and_then(Value::as_i64).unwrap_or(0), x.get("puuid")?.as_str()?.to_string()))).collect())
            .unwrap_or_default();
        entries.sort_by(|a, b| b.0.cmp(&a.0));
        Ok(entries.into_iter().map(|e| e.1).collect())
    }

    /// A player's most recent match ids.
    pub fn match_ids(&self, puuid: &str, platform: &str, count: u32) -> Result<Vec<String>, String> {
        let ids = self.get(&format!("https://{}.api.riotgames.com/tft/match/v1/matches/by-puuid/{puuid}/ids?start=0&count={}", regional_host(platform), count.clamp(1, 100)))?;
        Ok(ids.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default())
    }

    /// One match's data, as Riot gives it.
    pub fn match_data(&self, id: &str, platform: &str) -> Result<Value, String> {
        self.get(&format!("https://{}.api.riotgames.com/tft/match/v1/matches/{id}", regional_host(platform)))
    }

    /// The player's most recent TFT games (up to `count`), skipping match ids
    /// in `known` so they are not downloaded again.
    pub fn games(&self, puuid: &str, platform: &str, count: u32, known: &[String]) -> Result<Vec<TftGame>, String> {
        let host = regional_host(platform);
        let ids = self.get(&format!("https://{host}.api.riotgames.com/tft/match/v1/matches/by-puuid/{puuid}/ids?start=0&count={}", count.clamp(1, 100)))?;
        let ids: Vec<String> = ids.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        let mut out = Vec::new();
        for id in ids.into_iter().filter(|id| !known.contains(id)) {
            std::thread::sleep(Duration::from_millis(60));
            let m = self.get(&format!("https://{host}.api.riotgames.com/tft/match/v1/matches/{id}"))?;
            out.extend(parse_history(&m, puuid));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platforms_route_to_their_region() {
        assert_eq!(regional_host("NA1"), "americas");
        assert_eq!(regional_host("euw1"), "europe");
        assert_eq!(regional_host("KR"), "asia");
        assert_eq!(regional_host("OC1"), "sea");
        assert_eq!(account_host("OC1"), "asia");
        assert_eq!(regional_host(""), "americas");
        assert_eq!(regional_host("eune"), "europe");
        assert_eq!(regional_host("VN2"), "sea");
        assert!(RiotApi::new("  ").is_err());
    }
}

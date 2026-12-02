//! Finding streamers' VODs with Twitch's official API (Helix), with the
//! player's own Twitch application (client id and secret from
//! dev.twitch.tv). Twitch's API lists videos; it does not hand out the video
//! itself, so the VODs found here are opened in the browser at the right
//! moment, and analysed from a file the player provides.

use crate::history::TftGame;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

/// A past broadcast.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Vod {
    pub id: String,
    pub title: String,
    pub url: String,
    /// When the broadcast started, unix seconds.
    pub started_at: i64,
    /// Seconds.
    pub duration: f64,
    /// The player's games inside it: (game id, seconds into the VOD).
    #[serde(default)]
    pub games: Vec<(String, f64)>,
}

/// Seconds from Twitch's duration text, e.g. "3h2m15s".
pub fn parse_duration(s: &str) -> f64 {
    let mut total = 0.0;
    let mut num = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() || c == '.' {
            num.push(c);
        } else {
            let n: f64 = num.parse().unwrap_or(0.0);
            num.clear();
            total += n * match c {
                'h' => 3600.0,
                'm' => 60.0,
                's' => 1.0,
                _ => 0.0,
            };
        }
    }
    total
}

/// Unix seconds from an RFC 3339 time in UTC, e.g. "2026-11-30T18:04:12Z".
pub fn parse_time(s: &str) -> Option<i64> {
    let s = s.trim().trim_end_matches('Z');
    let (date, time) = s.split_once('T')?;
    let d: Vec<i64> = date.split('-').filter_map(|x| x.parse().ok()).collect();
    let t: Vec<i64> = time.split(':').filter_map(|x| x.split('.').next()?.parse().ok()).collect();
    if d.len() != 3 || t.len() < 2 {
        return None;
    }
    // Days since 1970 (civil from days, inverted).
    let (y, m, day) = (d[0] - i64::from(d[1] <= 2), d[1], d[2]);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + t[0] * 3600 + t[1] * 60 + t.get(2).copied().unwrap_or(0))
}

/// A link that opens a VOD at a moment.
pub fn link_at(vod_url: &str, seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    format!("{vod_url}?t={}h{}m{}s", s / 3600, s / 60 % 60, s % 60)
}

/// Mark which of the player's games each VOD contains.
pub fn place_games(vods: &mut [Vod], games: &[TftGame]) {
    for v in vods {
        v.games = games
            .iter()
            .filter(|g| g.started_at >= v.started_at && (g.started_at as f64) < v.started_at as f64 + v.duration)
            .map(|g| (g.id.clone(), (g.started_at - v.started_at) as f64))
            .collect();
    }
}

/// A channel's past broadcasts listed by yt-dlp (no Twitch application
/// needed): `yt-dlp --flat-playlist -J <channel videos page>`.
pub fn vods_with_tool(tool: &std::path::Path, channel: &str) -> Result<Vec<Vod>, String> {
    let login: String = channel.trim().to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
    if login.is_empty() {
        return Err("No Twitch channel.".into());
    }
    let name = tool.file_stem().map(|s| s.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if name.contains("streamlink") {
        return Err("Listing a channel's VODs without a Twitch application needs yt-dlp (streamlink can't list them).".into());
    }
    let out = std::process::Command::new(tool)
        .args(["--flat-playlist", "-J", "--playlist-end", "20"])
        .arg(format!("https://www.twitch.tv/{login}/videos?filter=archives&sort=time"))
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("could not run {}: {e}", tool.display()))?;
    if !out.status.success() {
        return Err(format!("yt-dlp could not list {login}'s videos: {}", String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("")));
    }
    parse_playlist(&String::from_utf8_lossy(&out.stdout))
}

/// VODs from yt-dlp's JSON for a channel's videos page.
pub fn parse_playlist(json: &str) -> Result<Vec<Vod>, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("yt-dlp's list: {e}"))?;
    Ok(v.get("entries")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|e| {
                    let id = e.get("id").and_then(Value::as_str)?.trim_start_matches('v').to_string();
                    let url = e.get("url").and_then(Value::as_str).filter(|u| u.starts_with("http")).map(String::from).unwrap_or_else(|| format!("https://www.twitch.tv/videos/{id}"));
                    Some(Vod {
                        title: e.get("title").and_then(Value::as_str).unwrap_or_default().to_string(),
                        url,
                        started_at: e.get("timestamp").and_then(Value::as_i64).unwrap_or(0),
                        duration: e.get("duration").and_then(Value::as_f64).unwrap_or(0.0),
                        games: Vec::new(),
                        id,
                    })
                })
                .collect()
        })
        .unwrap_or_default())
}

pub struct Twitch {
    http: reqwest::blocking::Client,
    client_id: String,
    token: String,
}

impl Twitch {
    /// Sign in as the player's Twitch application.
    pub fn new(client_id: &str, secret: &str) -> Result<Self, String> {
        if client_id.trim().is_empty() || secret.trim().is_empty() {
            return Err("Set your Twitch client id and secret in Settings first.".into());
        }
        let http = reqwest::blocking::Client::builder().timeout(Duration::from_secs(20)).user_agent("riftclip (personal TFT tracker)").build().map_err(|e| e.to_string())?;
        let r = http
            .post("https://id.twitch.tv/oauth2/token")
            .form(&[("client_id", client_id.trim()), ("client_secret", secret.trim()), ("grant_type", "client_credentials")])
            .send()
            .map_err(|e| format!("Twitch: {e}"))?;
        if !r.status().is_success() {
            return Err("Twitch refused the client id and secret.".into());
        }
        let v: Value = serde_json::from_str(&r.text().map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let token = v.get("access_token").and_then(Value::as_str).ok_or("Twitch gave no token")?.to_string();
        Ok(Twitch { http, client_id: client_id.trim().to_string(), token })
    }

    fn get(&self, url: &str) -> Result<Value, String> {
        let r = self.http.get(url).header("Client-Id", &self.client_id).bearer_auth(&self.token).send().map_err(|e| format!("Twitch: {e}"))?;
        if !r.status().is_success() {
            return Err(format!("Twitch: HTTP {}", r.status()));
        }
        serde_json::from_str(&r.text().map_err(|e| e.to_string())?).map_err(|e| e.to_string())
    }

    /// A channel's recent past broadcasts, newest first.
    pub fn vods(&self, channel: &str) -> Result<Vec<Vod>, String> {
        let login: String = channel.trim().to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        if login.is_empty() {
            return Err("No Twitch channel.".into());
        }
        let users = self.get(&format!("https://api.twitch.tv/helix/users?login={login}"))?;
        let id = users.pointer("/data/0/id").and_then(Value::as_str).ok_or_else(|| format!("Twitch has no channel {login}"))?;
        let videos = self.get(&format!("https://api.twitch.tv/helix/videos?user_id={id}&type=archive&first=50"))?;
        Ok(videos
            .get("data")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .map(|v| Vod {
                        id: v.get("id").and_then(Value::as_str).unwrap_or_default().to_string(),
                        title: v.get("title").and_then(Value::as_str).unwrap_or_default().to_string(),
                        url: v.get("url").and_then(Value::as_str).unwrap_or_default().to_string(),
                        started_at: v.get("created_at").and_then(Value::as_str).and_then(parse_time).unwrap_or(0),
                        duration: v.get("duration").and_then(Value::as_str).map(parse_duration).unwrap_or(0.0),
                        games: Vec::new(),
                    })
                    .collect()
            })
            .unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yt_dlp_lists_vods() {
        let j = r#"{"_type":"playlist","entries":[{"id":"v2345","url":"https://www.twitch.tv/videos/2345","title":"Ranked","duration":14400.0,"timestamp":1764000000},{"id":"v99","title":"Old"}]}"#;
        let v = parse_playlist(j).unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].id.as_str(), v[0].url.as_str(), v[0].duration, v[0].started_at), ("2345", "https://www.twitch.tv/videos/2345", 14400.0, 1764000000));
        assert_eq!(v[1].url, "https://www.twitch.tv/videos/99");
        assert!(parse_playlist("nope").is_err());
        assert!(vods_with_tool(std::path::Path::new("streamlink"), "x").is_err());
    }

    #[test]
    fn durations_times_and_links() {
        assert_eq!(parse_duration("3h2m15s"), 10935.0);
        assert_eq!(parse_duration("45m"), 2700.0);
        assert_eq!(parse_duration(""), 0.0);
        assert_eq!(parse_time("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_time("2026-11-11T18:30:05Z"), Some(1_794_421_805));
        assert_eq!(parse_time("2024-02-29T12:00:00.123Z"), Some(1_709_208_000));
        assert_eq!(parse_time("nonsense"), None);
        assert_eq!(link_at("https://www.twitch.tv/videos/1", 3725.0), "https://www.twitch.tv/videos/1?t=1h2m5s");
    }

    #[test]
    fn games_are_placed_in_their_vod() {
        let mut vods = vec![Vod { started_at: 1000, duration: 3600.0, ..Default::default() }, Vod { started_at: 10_000, duration: 600.0, ..Default::default() }];
        let g = |id: &str, at: i64| TftGame { id: id.into(), started_at: at, ..Default::default() };
        place_games(&mut vods, &[g("a", 1500), g("b", 4700), g("c", 10_100), g("d", 900)]);
        assert_eq!(vods[0].games, vec![("a".to_string(), 500.0)]);
        assert_eq!(vods[1].games, vec![("c".to_string(), 100.0)]);
    }
}

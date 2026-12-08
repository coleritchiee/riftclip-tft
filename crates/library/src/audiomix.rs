//! Choosing a clip's sound from a recording's audio tracks.
//!
//! A match recorded with more than one sound source has the default mix on
//! its first audio track ("mix:game,discord") and then each source on its
//! own ("game", "discord", "mic", "system"). A clip's sound is a preset; it is
//! made from the source tracks when it differs from the default mix.

use crate::settings::AudioSettings;

/// The choices, in order: key, label.
pub const PRESETS: [(&str, &str); 4] = [
    ("game", "Game"),
    ("game_discord", "Game + Discord"),
    ("game_discord_mic", "Game + Discord + my voice"),
    ("everything", "Everything"),
];

/// The sources a preset is made of, with the sources a match has.
pub fn preset_sources(key: &str, sources: &[&str]) -> Vec<&'static str> {
    let has = |s: &str| sources.contains(&s);
    let want: &[&'static str] = match key {
        "game_discord" => &["game", "discord"],
        "game_discord_mic" => &["game", "discord", "mic"],
        "everything" if has("system") => &["system", "mic"],
        "everything" => &["game", "discord", "mic"],
        _ => &["game"],
    };
    want.iter().copied().filter(|s| has(s)).collect()
}

/// The source tracks of a recording (not the mix), by name.
pub fn sources(tracks: &[String]) -> Vec<&str> {
    tracks.iter().map(String::as_str).filter(|t| !t.starts_with("mix:")).collect()
}

/// The presets a match can offer: those adding something over the one
/// before (so with only Discord recorded there is no "+ my voice").
pub fn available(tracks: &[String]) -> Vec<&'static str> {
    let src = sources(tracks);
    if src.len() < 2 {
        return Vec::new();
    }
    let mut seen: Vec<Vec<&str>> = Vec::new();
    let mut out = Vec::new();
    for (key, _) in PRESETS {
        let set = preset_sources(key, &src);
        if !set.is_empty() && !seen.contains(&set) {
            seen.push(set);
            out.push(key);
        }
    }
    out
}

/// The preset the recording's own first track already is, if any.
pub fn default_preset(tracks: &[String]) -> Option<&'static str> {
    let mix: Vec<&str> = tracks.first()?.strip_prefix("mix:")?.split(',').collect();
    let src = sources(tracks);
    PRESETS.iter().map(|(k, _)| *k).find(|k| {
        let mut a = preset_sources(k, &src);
        let mut b = mix.clone();
        a.sort_unstable();
        b.sort_unstable();
        a == b
    })
}

/// How to make a clip's sound with `preset`: `None` to copy the first track
/// (one source, no preset, or the preset the mix already is), else the
/// tracks to mix with their volumes.
pub fn plan(tracks: &[String], preset: &str, volumes: &AudioSettings) -> Option<Vec<(usize, f32)>> {
    if preset.is_empty() || tracks.len() < 2 || default_preset(tracks) == Some(preset) {
        return None;
    }
    let src = sources(tracks);
    let want = preset_sources(preset, &src);
    if want.is_empty() {
        return None;
    }
    let volume = |s: &str| {
        (match s {
            "discord" => volumes.discord_volume,
            "mic" => volumes.mic_volume,
            "system" => volumes.system_volume,
            _ => volumes.game_volume,
        })
        .min(200) as f32
            / 100.0
    };
    Some(want.iter().filter_map(|s| tracks.iter().position(|t| t == s).map(|i| (i, volume(s)))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracks(t: &[&str]) -> Vec<String> {
        t.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn one_track_offers_nothing() {
        let t = tracks(&["game"]);
        assert!(available(&t).is_empty());
        assert_eq!(plan(&t, "game_discord", &AudioSettings::default()), None);
    }

    #[test]
    fn presets_follow_what_was_recorded() {
        let t = tracks(&["mix:game,discord", "game", "discord"]);
        assert_eq!(available(&t), vec!["game", "game_discord"], "no mic, no system: nothing more to add");
        let t = tracks(&["mix:game", "game", "discord", "mic", "system"]);
        assert_eq!(available(&t), vec!["game", "game_discord", "game_discord_mic", "everything"]);
        assert_eq!(default_preset(&t), Some("game"));
    }

    #[test]
    fn the_default_mix_is_copied_others_are_mixed() {
        let t = tracks(&["mix:game,discord", "game", "discord", "mic"]);
        let v = AudioSettings { discord_volume: 60, ..AudioSettings::default() };
        assert_eq!(plan(&t, "game_discord", &v), None, "that is the first track already");
        assert_eq!(plan(&t, "game", &v), Some(vec![(1, 1.0)]));
        assert_eq!(plan(&t, "game_discord_mic", &v), Some(vec![(1, 1.0), (2, 0.6), (3, 1.0)]));
        assert_eq!(plan(&t, "everything", &v), Some(vec![(1, 1.0), (2, 0.6), (3, 1.0)]), "without the whole computer: all sources");
        let t = tracks(&["mix:game", "game", "mic", "system"]);
        assert_eq!(plan(&t, "everything", &v), Some(vec![(3, 1.0), (2, 1.0)]));
    }
}

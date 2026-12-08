//! User settings, stored as one JSON document in the database.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Which events become clips automatically, and how much footage surrounds them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoClipRules {
    pub enabled: bool,
    /// My kills (multikills are merged into one clip by the padding).
    pub kills: bool,
    pub deaths: bool,
    pub assists: bool,
    /// Dragons, Baron, Herald, turrets and inhibitors my team takes.
    pub objectives: bool,
    /// Seconds of footage before the event.
    pub pad_before: f64,
    /// Seconds of footage after the event.
    pub pad_after: f64,
}

impl Default for AutoClipRules {
    fn default() -> Self {
        AutoClipRules {
            enabled: true,
            kills: true,
            deaths: true,
            assists: true,
            objectives: true,
            pad_before: 12.0,
            pad_after: 6.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OverlaySettings {
    pub ranks_enabled: bool,
    pub gold_enabled: bool,
    /// Top-left corner of each panel as a fraction of the screen (0.0–1.0).
    pub ranks_pos: (f32, f32),
    pub gold_pos: (f32, f32),
    pub scale: f32,
    /// How the overlay makes its background see-through: "colorkey",
    /// "alpha" or "none". Only worth changing if the panels show on black.
    pub transparency: String,
    /// Where the gold numbers sit on the Tab scoreboard.
    pub scoreboard: ScoreboardLayout,
    /// The full in-game page (ranks, mastery, live scores), opened and closed
    /// with its hotkey.
    pub page_enabled: bool,
}

/// Fractions of the screen; see `proto::Scoreboard`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScoreboardLayout {
    pub x: f32,
    pub first_row: f32,
    pub row_step: f32,
    pub total_y: f32,
}

impl Default for ScoreboardLayout {
    fn default() -> Self {
        ScoreboardLayout { x: 0.5, first_row: 0.315, row_step: 0.066, total_y: 0.26 }
    }
}

impl Default for OverlaySettings {
    fn default() -> Self {
        OverlaySettings {
            ranks_enabled: true,
            gold_enabled: true,
            ranks_pos: (0.35, 0.2),
            gold_pos: (0.01, 0.3),
            scale: 1.0,
            transparency: "colorkey".into(),
            scoreboard: ScoreboardLayout::default(),
            page_enabled: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hotkeys {
    pub mark: String,
    pub show_ranks: String,
    pub toggle_gold: String,
    /// Switch a showing replay between corner and full screen.
    pub replay_fullscreen: String,
    /// Close a showing replay.
    pub replay_close: String,
    /// Open and close the in-game page. Only listened for during a match.
    pub toggle_page: String,
    /// In Teamfight Tactics: mark a fight.
    pub tft_fight: String,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Hotkeys {
            mark: "F9".into(),
            show_ranks: "F7".into(),
            toggle_gold: "F8".into(),
            replay_fullscreen: "F10".into(),
            replay_close: "F11".into(),
            toggle_page: "Ctrl+X".into(),
            tft_fight: "F6".into(),
        }
    }
}

/// Instant replay of my deaths while the game is running.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReplaySettings {
    pub enabled: bool,
    /// Seconds of footage, ending shortly after the death.
    pub length_secs: f64,
    /// "top-left", "top-right", "bottom-left" or "bottom-right".
    pub corner: String,
    /// Width of the corner window as a percentage of the screen width.
    pub size_pct: u32,
}

impl Default for ReplaySettings {
    fn default() -> Self {
        // Top-left: the minimap (bottom-right) and scoreboard (top-right) stay visible.
        ReplaySettings { enabled: true, length_secs: 8.0, corner: "top-left".into(), size_pct: 30 }
    }
}

/// The online match history (a Supabase project the user set up). The
/// sign-in itself is stored apart from the settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CloudSettings {
    /// Project URL, e.g. `https://abcd.supabase.co`.
    pub url: String,
    /// The project's public (anon) key.
    pub anon_key: String,
    /// Upload new and changed matches by itself.
    pub auto_upload: bool,
    /// Put favorite clips online (as 720p60 web copies).
    pub clips_favorites: bool,
    /// Also put online every clip from this many recent days (0: none).
    pub clips_recent_days: u32,
    /// Space the clips' web copies may take online, in MB (0: no limit).
    /// The free plan has 1 GB of storage.
    pub clips_budget_mb: u32,
}

impl Default for CloudSettings {
    fn default() -> Self {
        CloudSettings { url: String::new(), anon_key: String::new(), auto_upload: true, clips_favorites: true, clips_recent_days: 7, clips_budget_mb: 900 }
    }
}

/// The sounds recorded with a match. The game is always recorded; each
/// source switched on here gets its own audio track too, so clips can be cut
/// with any of them (see `audiomix`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioSettings {
    /// Also record everything the computer plays.
    pub whole_computer: bool,
    /// Also record Discord voice chat (what Discord plays: the others' voices).
    pub discord: bool,
    /// Also record a microphone (your own voice).
    pub mic: bool,
    /// Which microphone: a Windows device id; empty for the default.
    pub mic_device: String,
    /// Volumes in percent (100 = as played), 0 to 200, used when mixing.
    pub game_volume: u32,
    pub discord_volume: u32,
    pub mic_volume: u32,
    pub system_volume: u32,
    /// The sound clips get unless chosen otherwise (an `audiomix` preset);
    /// also what the full recording plays.
    pub clip_default: String,
}

impl Default for AudioSettings {
    fn default() -> Self {
        AudioSettings {
            whole_computer: false,
            discord: false,
            mic: false,
            mic_device: String::new(),
            game_volume: 100,
            discord_volume: 100,
            mic_volume: 100,
            system_volume: 100,
            clip_default: "game_discord".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    /// Where recordings and clips are written. `None` means the default
    /// (`Videos/Riftclip`), resolved by the app.
    pub recordings_dir: Option<PathBuf>,
    /// Path to `ffmpeg.exe`. `None` means "next to the app, else on PATH".
    pub ffmpeg_path: Option<PathBuf>,
    /// Where imported clips (from Outplayed) are kept. `None` means the
    /// clips folder in the data folder.
    pub archive_dir: Option<PathBuf>,
    pub record_enabled: bool,
    /// Open the library on the champ select view when champ select starts.
    pub open_on_champ_select: bool,
    /// Start Riftclip (in the tray) when the user signs in to Windows.
    pub start_with_windows: bool,
    /// Font for headings in the library window ("inter" is the default;
    /// the others are bundled with the window).
    pub heading_font: String,
    /// The library window's look: "linen" (Linen & Ink), "frost" (Frost
    /// Glass) or "original".
    pub theme: String,
    pub bitrate_kbps: u32,
    pub fps: u32,
    /// Move the sound of new recordings this many ms earlier, to make up for
    /// the audio encoder's start-up delay (set from the library's audio sync).
    pub audio_shift_ms: f64,
    pub audio: AudioSettings,
    pub auto_clips: AutoClipRules,
    /// Delete full recordings older than this many days (0 = never).
    pub retention_days: u32,
    /// Keep full recordings of only this many most recent matches (0 = all).
    /// Clips are always kept.
    pub keep_recent_recordings: u32,
    /// Delete the oldest full recordings above this total size (0 = no cap).
    pub max_recordings_gb: u32,
    pub hotkeys: Hotkeys,
    pub overlay: OverlaySettings,
    pub replay: ReplaySettings,
    pub cloud: CloudSettings,
    /// In Teamfight Tactics, mark roll-downs (bursts of D presses) and XP
    /// buys (F pressed more than once in a row) on the timeline.
    pub tft_key_marks: bool,
    /// The player's Riot API key (developer.riotgames.com), for TFT match
    /// history. Empty: no history.
    pub riot_api_key: String,
    /// The player's Riot ID, "Name#TAG".
    pub riot_id: String,
    /// The player's server (platform), e.g. "NA1", "EUW1", "KR".
    pub riot_platform: String,
    /// Frame tagged units in TFT's shop (reads the shop's names off the
    /// screen while a TFT game runs). Off unless turned on.
    pub tft_shop_highlight: bool,
    /// Outline all five shop cards, to line them up.
    pub tft_shop_outline: bool,
    pub tft_shop: ShopLayout,
    /// The player's Twitch application (dev.twitch.tv), to find streamers' VODs.
    pub twitch_client_id: String,
    pub twitch_client_secret: String,
    /// Where a VOD shows the stage label and the trait panel, as fractions of
    /// the picture: x, y, width, height.
    pub tft_vod_stage: [f32; 4],
    pub tft_vod_traits: [f32; 4],
    /// Where a VOD shows the player's level ("Lvl. 5").
    pub tft_vod_level: [f32; 4],
    /// Where a VOD shows the placement when a game ends ("4th").
    pub tft_vod_placement: [f32; 4],
    /// Where a VOD shows the streak badge by the gold.
    pub tft_vod_streak: [f32; 4],
    /// Where a VOD shows the gold count by the shop.
    pub tft_vod_gold: [f32; 4],
    /// Fetch tracked players' new games every few hours while Riftclip runs.
    pub tft_streamers_autosync: bool,
    /// yt-dlp or streamlink (installed by the player), which gives ffmpeg
    /// the address of a Twitch VOD so moments of it can be read.
    pub tft_stream_tool: String,
    /// Rank lines with ladder results (where there are enough boards)
    /// blended into tftflow's tiers.
    pub tft_rank_by_ladder: bool,
    /// Collect top players' boards for the Explorer and the ladder report
    /// every few hours while Riftclip runs.
    pub tft_ladder_autocollect: bool,
    /// Without boards of your own, read tactics.tools' public stat pages
    /// (no key needed) every few hours.
    pub tft_tactics_source: bool,
}

/// Where TFT's shop is, as fractions of the screen: the first card's left
/// edge and top, the distance between cards and a card's size (16:9 defaults).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShopLayout {
    pub x: f32,
    pub y: f32,
    pub step: f32,
    pub width: f32,
    pub height: f32,
}

impl Default for ShopLayout {
    fn default() -> Self {
        ShopLayout { x: 0.2505, y: 0.858, step: 0.1051, width: 0.101, height: 0.134 }
    }
}

impl Default for AppSettings {
    fn default() -> Self {
        AppSettings {
            recordings_dir: None,
            ffmpeg_path: None,
            archive_dir: None,
            record_enabled: true,
            open_on_champ_select: true,
            start_with_windows: true,
            heading_font: "inter".into(),
            theme: "linen".into(),
            bitrate_kbps: 20_000,
            fps: 60,
            audio_shift_ms: 0.0,
            audio: AudioSettings::default(),
            auto_clips: AutoClipRules::default(),
            retention_days: 14,
            keep_recent_recordings: 3,
            max_recordings_gb: 100,
            hotkeys: Hotkeys::default(),
            overlay: OverlaySettings::default(),
            replay: ReplaySettings::default(),
            cloud: CloudSettings::default(),
            tft_key_marks: true,
            riot_api_key: String::new(),
            riot_id: String::new(),
            riot_platform: "NA1".into(),
            tft_shop_highlight: false,
            tft_shop_outline: false,
            tft_shop: ShopLayout::default(),
            twitch_client_id: String::new(),
            twitch_client_secret: String::new(),
            tft_vod_stage: [0.36, 0.0, 0.14, 0.045],
            tft_vod_traits: [0.0, 0.17, 0.15, 0.6],
            tft_vod_level: [0.15, 0.815, 0.1, 0.045],
            tft_vod_placement: [0.3, 0.2, 0.4, 0.45],
            tft_vod_streak: [0.5, 0.8, 0.06, 0.05],
            tft_vod_gold: [0.44, 0.805, 0.06, 0.045],
            tft_streamers_autosync: true,
            tft_stream_tool: String::new(),
            tft_rank_by_ladder: true,
            tft_ladder_autocollect: true,
            tft_tactics_source: true,
        }
    }
}

impl AppSettings {
    /// The rules for deleting old full recordings.
    pub fn retention_policy(&self) -> crate::retention::Policy {
        crate::retention::Policy {
            keep_recent: self.keep_recent_recordings,
            max_age_days: self.retention_days,
            max_total_bytes: self.max_recordings_gb as u64 * (1 << 30),
        }
    }

    /// Repair hotkey clashes left by older versions, where the overlay used
    /// F10/F11 before the instant replay took them.
    pub fn fix_hotkey_clashes(&mut self) {
        let defaults = Hotkeys::default();
        let h = &mut self.hotkeys;
        let replay = [h.replay_fullscreen.to_lowercase(), h.replay_close.to_lowercase()];
        if replay.contains(&h.show_ranks.to_lowercase()) || h.show_ranks.eq_ignore_ascii_case(&h.mark) {
            h.show_ranks = defaults.show_ranks;
        }
        // The gold key is no longer used (gold shows while Tab is held), so
        // it can never clash.
        let _ = defaults.toggle_gold;
    }

    /// The first hotkey used for two things, if any.
    pub fn duplicate_hotkey(&self) -> Option<String> {
        let h = &self.hotkeys;
        let keys = [&h.mark, &h.show_ranks, &h.replay_fullscreen, &h.replay_close, &h.tft_fight];
        for (i, a) in keys.iter().enumerate() {
            if keys[i + 1..].iter().any(|b| b.trim().eq_ignore_ascii_case(a.trim())) {
                return Some(a.to_string());
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_overlay_keys_move_off_the_replay_keys() {
        let mut s = AppSettings::default();
        assert_eq!(s.duplicate_hotkey(), None);
        s.hotkeys.show_ranks = "F10".into();
        assert_eq!(s.duplicate_hotkey(), Some("F10".into()));
        s.fix_hotkey_clashes();
        assert_eq!(s.hotkeys.show_ranks, "F7");
        assert_eq!(s.duplicate_hotkey(), None);
        // Keys the user chose that clash with nothing are left alone.
        s.hotkeys.show_ranks = "Alt+R".into();
        s.fix_hotkey_clashes();
        assert_eq!(s.hotkeys.show_ranks, "Alt+R");
    }
}

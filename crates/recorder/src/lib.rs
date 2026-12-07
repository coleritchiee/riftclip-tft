//! Records one window plus that process's audio to a fragmented MP4 using
//! Windows Graphics Capture, a hardware H.264 encoder and WASAPI process
//! loopback. Nothing is injected into the captured process.
//!
//! The crate builds on every platform so the workspace stays testable, but
//! `Recorder::start` only works on Windows.

use std::path::Path;
use std::time::Duration;

pub mod screen_text;
pub mod sync;
#[cfg(windows)]
mod win;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("no visible window found for {0}")]
    WindowNotFound(String),
    #[error("recording is only supported on Windows")]
    Unsupported,
    #[error("{0}")]
    Other(String),
    #[cfg(windows)]
    #[error("{context}: {source}")]
    Windows {
        context: &'static str,
        #[source]
        source: windows::core::Error,
    },
}

pub type Result<T> = std::result::Result<T, Error>;

/// What to record.
#[derive(Debug, Clone)]
pub enum Target {
    /// Executable file name, e.g. `League of Legends.exe` (case-insensitive).
    ProcessName(String),
    /// A specific process id.
    Pid(u32),
}

#[derive(Debug, Clone)]
pub struct Settings {
    /// Output frame rate; frames arriving faster than this are dropped.
    pub fps: u32,
    /// Video bitrate in kilobits per second.
    pub bitrate_kbps: u32,
    /// Seconds between keyframes. Clips are cut on keyframes, so keep this small.
    pub keyframe_interval_secs: u32,
    /// Capture audio. If audio capture cannot start the recording continues
    /// without it (see `Stats::audio`).
    pub audio: bool,
    /// Which audio goes in the recording.
    pub audio_source: AudioSource,
    pub capture_cursor: bool,
}

/// Which audio a recording takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioSource {
    /// Only the game's own sound (and its child processes).
    #[default]
    Game,
    /// The game and Discord (voice chat), mixed into one track. Without
    /// Discord running, just the game.
    GameAndDiscord,
    /// Everything the computer plays, except Riftclip itself.
    Everything,
}

/// Discord's top-level processes among (pid, parent pid, lowercase exe
/// name): the Discord, PTB or Canary processes whose parent isn't one.
/// Capturing those with their children includes voice chat.
pub fn discord_roots_in(procs: &[(u32, u32, String)]) -> Vec<u32> {
    let is_discord = |name: &str| matches!(name, "discord.exe" | "discordptb.exe" | "discordcanary.exe");
    let discord: std::collections::HashSet<u32> = procs.iter().filter(|p| is_discord(&p.2)).map(|p| p.0).collect();
    procs.iter().filter(|p| is_discord(&p.2) && !discord.contains(&p.1)).map(|p| p.0).collect()
}

#[cfg(test)]
mod audio_source_tests {
    use super::*;

    #[test]
    fn finds_discords_top_process_and_parses_settings() {
        let p = |pid, parent, name: &str| (pid, parent, name.to_string());
        let procs = vec![p(4, 1, "explorer.exe"), p(10, 4, "discord.exe"), p(11, 10, "discord.exe"), p(12, 10, "discord.exe"), p(20, 4, "league of legends.exe"), p(30, 4, "discordcanary.exe")];
        assert_eq!(discord_roots_in(&procs), vec![10, 30]);
        assert!(discord_roots_in(&procs[..1]).is_empty());
        assert_eq!(AudioSource::parse("game_and_discord"), AudioSource::GameAndDiscord);
        assert_eq!(AudioSource::parse("everything"), AudioSource::Everything);
        assert_eq!(AudioSource::parse("anything else"), AudioSource::Game);
    }
}

impl AudioSource {
    /// From a settings string ("game", "game_and_discord", "everything").
    pub fn parse(s: &str) -> AudioSource {
        match s {
            "game_and_discord" => AudioSource::GameAndDiscord,
            "everything" => AudioSource::Everything,
            _ => AudioSource::Game,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings { fps: 60, bitrate_kbps: 20_000, keyframe_interval_secs: 1, audio: true, audio_source: AudioSource::Game, capture_cursor: true }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stats {
    pub width: u32,
    pub height: u32,
    /// Frames handed to the encoder.
    pub frames_written: u64,
    /// Frames skipped because they arrived faster than the output frame rate.
    pub frames_paced_out: u64,
    /// Frames lost because the encoder could not keep up.
    pub frames_dropped: u64,
    /// Whether an audio track is being recorded.
    pub audio: bool,
    /// Why audio is off, when it was requested but could not start.
    pub audio_error: Option<String>,
    /// After stopping: how much the audio had to be realigned with the video.
    pub audio_sync: Option<String>,
    pub duration: Duration,
}

pub struct Recorder;

impl Recorder {
    /// Start recording `target` into `output` (an `.mp4` path). Recording runs
    /// on background threads until [`RecordingHandle::stop`] is called.
    pub fn start(target: &Target, output: &Path, settings: &Settings) -> Result<RecordingHandle> {
        #[cfg(windows)]
        {
            win::start(target, output, settings).map(|inner| RecordingHandle { inner })
        }
        #[cfg(not(windows))]
        {
            let _ = (target, output, settings);
            Err(Error::Unsupported)
        }
    }
}

pub struct RecordingHandle {
    #[cfg(windows)]
    inner: win::Recording,
}

impl RecordingHandle {
    /// Time since the first moment of the recording; matches video timestamps.
    pub fn elapsed(&self) -> Duration {
        #[cfg(windows)]
        {
            self.inner.elapsed()
        }
        #[cfg(not(windows))]
        {
            Duration::ZERO
        }
    }

    /// False once the captured window has closed.
    pub fn is_running(&self) -> bool {
        #[cfg(windows)]
        {
            self.inner.is_running()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    pub fn stats(&self) -> Stats {
        #[cfg(windows)]
        {
            self.inner.stats()
        }
        #[cfg(not(windows))]
        {
            Stats::default()
        }
    }

    /// Stop capturing and finish the file.
    pub fn stop(self) -> Result<Stats> {
        #[cfg(windows)]
        {
            self.inner.stop()
        }
        #[cfg(not(windows))]
        {
            Err(Error::Unsupported)
        }
    }
}

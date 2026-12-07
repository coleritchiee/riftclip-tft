//! Instant replay of the local player's death: which stretch of the live
//! recording to show, when it can be cut, and the cut itself. The recording
//! is a fragmented MP4 that is readable while it is being written; on the
//! target PC it trails real time by about 0.3 s.

use library::Ffmpeg;
use std::path::{Path, PathBuf};

/// Seconds the replay keeps going after the moment of death.
pub const AFTER_DEATH_SECS: f64 = 2.0;
/// Extra wait so the end of the replay is safely on disk before cutting.
const WRITE_MARGIN_SECS: f64 = 0.8;
pub const MIN_LENGTH_SECS: f64 = 3.0;
pub const MAX_LENGTH_SECS: f64 = 30.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReplayPlan {
    /// Seconds into the recording.
    pub start: f64,
    pub end: f64,
    /// Recording time from which `end` is on disk and the cut can start.
    pub ready_at: f64,
}

/// The replay for a death at `death` seconds into the recording.
pub fn plan(death: f64, length: f64) -> ReplayPlan {
    let length = if length.is_finite() { length.clamp(MIN_LENGTH_SECS, MAX_LENGTH_SECS) } else { 8.0 };
    let end = death.max(0.0) + AFTER_DEATH_SECS;
    ReplayPlan { start: (end - length).max(0.0), end, ready_at: end + WRITE_MARGIN_SECS }
}

/// Where the n-th replay of a session goes.
pub fn replay_path(base_dir: &Path, n: u32) -> PathBuf {
    base_dir.join("replays").join(format!("replay_{n:03}.mp4"))
}

/// Delete replay files, except `keep`. Files still open in a player are
/// skipped; a later call removes them.
pub fn clean(base_dir: &Path, keep: Option<&Path>) {
    let Ok(entries) = std::fs::read_dir(base_dir.join("replays")) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if Some(p.as_path()) != keep && p.extension().is_some_and(|x| x == "mp4") {
            let _ = std::fs::remove_file(&p);
        }
    }
}

/// Cut the planned stretch out of the recording that is still being written.
pub fn cut(ffmpeg: &Ffmpeg, recording: &Path, plan: &ReplayPlan, out: &Path) -> Result<(), String> {
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    ffmpeg.cut(recording, plan.start, plan.end, out).map(|_| ()).map_err(|e| e.to_string())
}

/// Notices the local player coming back to life, to close a replay that is
/// still showing. Fed with the game's "is dead" flag on every poll.
#[derive(Debug, Default)]
pub struct RespawnWatch {
    dead: bool,
}

impl RespawnWatch {
    /// Whether the player was dead at the last update.
    pub fn is_dead(&self) -> bool {
        self.dead
    }

    /// Returns true on the poll where the player is alive again after being dead.
    pub fn update(&mut self, dead: bool) -> bool {
        let respawned = self.dead && !dead;
        self.dead = dead;
        respawned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans() {
        assert_eq!(plan(100.0, 8.0), ReplayPlan { start: 94.0, end: 102.0, ready_at: 102.8 });
        // Early in the recording the replay starts at 0 and is shorter.
        assert_eq!(plan(3.0, 8.0), ReplayPlan { start: 0.0, end: 5.0, ready_at: 5.8 });
        // Length is kept within limits.
        assert_eq!(plan(100.0, 1.0).start, 99.0);
        assert_eq!(plan(100.0, 500.0).start, 72.0);
        assert_eq!(plan(100.0, f64::NAN).start, 94.0);
    }

    #[test]
    fn respawn() {
        let mut w = RespawnWatch::default();
        assert!(!w.update(false));
        assert!(!w.update(true));
        assert!(!w.update(true));
        assert!(w.update(false));
        assert!(!w.update(false));
    }

    #[test]
    fn paths_and_cleaning() {
        let dir = tempfile::tempdir().unwrap();
        let a = replay_path(dir.path(), 1);
        let b = replay_path(dir.path(), 2);
        assert!(a.ends_with("replays/replay_001.mp4"));
        std::fs::create_dir_all(a.parent().unwrap()).unwrap();
        for p in [&a, &b] {
            std::fs::write(p, b"x").unwrap();
        }
        std::fs::write(dir.path().join("replays").join("notes.txt"), b"x").unwrap();
        clean(dir.path(), Some(&b));
        assert!(!a.exists() && b.exists());
        clean(dir.path(), None);
        assert!(!b.exists());
        assert!(dir.path().join("replays").join("notes.txt").exists());
        clean(&dir.path().join("missing"), None); // no folder: nothing to do
    }
}

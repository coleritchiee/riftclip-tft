//! Library actions started by the user: cutting a clip by hand and deleting
//! clips, recordings and matches together with their files.

use crate::naming::{clips_dir, path_string, slug, timestamp};
use library::{AudioSettings, ClipRow, Ffmpeg, Library, NewClip};
use std::path::Path;

/// Shortest clip that can be saved, in seconds.
pub const MIN_CLIP_SECS: f64 = 1.0;

fn remove(path: &str) {
    let _ = std::fs::remove_file(path);
}

/// Cut `[start, end]` seconds out of a match's recording and add it to the
/// library. The range is clamped to the recording.
#[allow(clippy::too_many_arguments)] // one call site; a request struct would only rename the arguments
pub fn create_clip(
    lib: &Library,
    ffmpeg: &Ffmpeg,
    base_dir: &Path,
    match_id: i64,
    start: f64,
    end: f64,
    title: &str,
    audio: &str,
    volumes: &AudioSettings,
    now_unix: i64,
) -> Result<ClipRow, String> {
    let m = lib.get_match(match_id).map_err(|_| "That match no longer exists.".to_string())?;
    let recording = m.recording_path.filter(|p| Path::new(p).is_file()).ok_or("This match has no recording to cut from.")?;

    let too_short = || format!("A clip must be at least {MIN_CLIP_SECS:.0} second long.");
    if !(start.is_finite() && end.is_finite()) {
        return Err(too_short());
    }
    let start = start.max(0.0);
    let end = if m.duration > 0.0 { end.min(m.duration) } else { end };
    if end - start < MIN_CLIP_SECS {
        return Err(too_short());
    }

    let title = if title.trim().is_empty() { "Clip" } else { title.trim() };
    let stem = Path::new(&recording).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "match".into());
    let dir = clips_dir(base_dir, &stem);
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create the clips folder: {e}"))?;

    // Unique file name even when two clips are saved in the same second.
    let base = format!("{}_{}", timestamp(now_unix), slug(title));
    let mut name = base.clone();
    let mut n = 2;
    while dir.join(format!("{name}.mp4")).exists() {
        name = format!("{base}-{n}");
        n += 1;
    }
    let clip = dir.join(format!("{name}.mp4"));
    // The clip really starts on the keyframe at or before `start`.
    let mix = library::audiomix::plan(&m.audio_tracks, audio, volumes);
    let start = ffmpeg
        .cut_with_audio(Path::new(&recording), start, end, &clip, mix.as_deref())
        .map_err(|e| format!("Could not cut the clip: {e}"))?;
    let thumb = dir.join(format!("{name}.jpg"));
    let thumb_ok = ffmpeg.thumbnail(&clip, (end - start) * 0.5, &thumb).is_ok();

    let id = lib
        .insert_clip(&NewClip {
            match_id: Some(match_id),
            start,
            end,
            path: path_string(&clip),
            thumbnail_path: thumb_ok.then(|| path_string(&thumb)),
            title: title.to_string(),
            auto: false,
            created_at: now_unix,
        })
        .map_err(|e| e.to_string())?;
    if m.audio_tracks.len() > 1 && !audio.is_empty() {
        lib.set_clip_audio(id, audio).map_err(|e| e.to_string())?;
    }
    lib.get_clip(id).map_err(|e| e.to_string())
}

/// Cut a clip again from its match's recording with another sound (an
/// `audiomix` preset), replacing its file. Needs the full recording.
pub fn set_clip_audio(lib: &Library, ffmpeg: &Ffmpeg, clip_id: i64, audio: &str, volumes: &AudioSettings) -> Result<ClipRow, String> {
    let c = lib.get_clip(clip_id).map_err(|_| "That clip no longer exists.".to_string())?;
    let m = c.match_id.and_then(|id| lib.get_match(id).ok()).ok_or("This clip belongs to no match.")?;
    let recording = m
        .recording_path
        .clone()
        .filter(|p| Path::new(p).is_file() && !p.ends_with(".rec.mp4"))
        .ok_or("The full recording of this match is no longer kept, so its sound can't be changed.")?;
    if m.audio_tracks.len() < 2 {
        return Err("This match was recorded with one sound only.".into());
    }
    let path = Path::new(&c.path);
    let tmp = path.with_extension("audio.mp4");
    let mix = library::audiomix::plan(&m.audio_tracks, audio, volumes);
    let result = ffmpeg.cut_with_audio(Path::new(&recording), c.start, c.end, &tmp, mix.as_deref()).map_err(|e| e.to_string()).and_then(|_| {
        std::fs::rename(&tmp, path).map_err(|e| format!("could not replace the file (is it playing?): {e}"))
    });
    if let Err(e) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("Could not change the sound: {e}"));
    }
    lib.set_clip_audio(clip_id, audio).map_err(|e| e.to_string())?;
    lib.get_clip(clip_id).map_err(|e| e.to_string())
}

/// Remove a clip from the library and delete its files.
pub fn delete_clip(lib: &Library, clip_id: i64) -> Result<(), String> {
    let clip = lib.delete_clip(clip_id).map_err(|_| "That clip no longer exists.".to_string())?;
    remove(&clip.path);
    if let Some(t) = &clip.thumbnail_path {
        remove(t);
    }
    Ok(())
}

/// Delete a match's full recording to free space. The match, its timeline and
/// its clips stay.
pub fn delete_recording(lib: &Library, match_id: i64) -> Result<(), String> {
    let m = lib.get_match(match_id).map_err(|_| "That match no longer exists.".to_string())?;
    if let Some(p) = &m.recording_path {
        remove(p);
    }
    lib.set_recording(match_id, None, 0).map_err(|e| e.to_string())
}

/// Delete a match with its recording and timeline. Its clips are kept.
pub fn delete_match(lib: &Library, match_id: i64) -> Result<(), String> {
    let m = lib.get_match(match_id).map_err(|_| "That match no longer exists.".to_string())?;
    if let Some(p) = &m.recording_path {
        remove(p);
    }
    if let Some(p) = &m.thumbnail_path {
        remove(p);
    }
    lib.delete_match(match_id).map_err(|e| e.to_string())
}

/// Delete full recordings the policy no longer keeps. Matches keep their
/// timeline and clips. `protect` (the match being recorded or just finished)
/// is never touched. Returns how many recordings were deleted.
pub fn apply_retention(lib: &Library, policy: &library::retention::Policy, now_unix: i64, protect: Option<i64>) -> Result<usize, String> {
    let recordings = lib.recordings().map_err(|e| e.to_string())?;
    let mut deleted = 0;
    for id in library::retention::plan(&recordings, now_unix, policy) {
        if Some(id) == protect {
            continue;
        }
        delete_recording(lib, id)?;
        deleted += 1;
    }
    Ok(deleted)
}

/// What [`recut_clips`] did.
#[derive(Debug, Default, Clone, PartialEq, serde::Serialize)]
pub struct RecutReport {
    /// Clips cut again from their match's recording.
    pub recut: usize,
    /// Clips whose match recording is no longer kept (or that belong to no match).
    pub no_recording: usize,
    /// Clips that could not be cut again, with why.
    pub failed: Vec<String>,
}

/// Cut every clip again from its match's full recording, where that is still
/// kept, replacing the clip's file and thumbnail. Clips cut by older versions
/// could have their sound up to a second ahead of the picture (see
/// [`Ffmpeg::cut`]); cut again they are in step. `skip_match` (the match
/// being recorded) is left alone. `progress(done, total)` follows the work.
pub fn recut_clips(lib: &Library, ffmpeg: &Ffmpeg, skip_match: Option<i64>, volumes: &AudioSettings, progress: &mut dyn FnMut(usize, usize)) -> Result<RecutReport, String> {
    let clips = lib.clips(None).map_err(|e| e.to_string())?;
    let mut report = RecutReport::default();
    let mut work = Vec::new();
    for c in clips {
        let recording = c
            .match_id
            .filter(|id| Some(*id) != skip_match)
            .and_then(|id| lib.get_match(id).ok())
            // A finished match's recording (a match still being recorded has a .rec.mp4).
            .filter(|m| m.recording_path.as_deref().is_some_and(|p| Path::new(p).is_file() && !p.ends_with(".rec.mp4")));
        match recording {
            Some(m) => {
                let mix = library::audiomix::plan(&m.audio_tracks, &c.audio, volumes);
                work.push((c, m.recording_path.unwrap_or_default(), mix))
            }
            None => report.no_recording += 1,
        }
    }
    let total = work.len();
    progress(0, total);
    for (i, (c, recording, mix)) in work.into_iter().enumerate() {
        let path = Path::new(&c.path);
        // Cut beside the clip, then replace it, so a failure leaves the old one.
        let tmp = path.with_extension("recut.mp4");
        let result = ffmpeg.cut_with_audio(Path::new(&recording), c.start, c.end, &tmp, mix.as_deref()).map_err(|e| e.to_string()).and_then(|start| {
            std::fs::rename(&tmp, path).map_err(|e| format!("could not replace the file (is it playing?): {e}"))?;
            if let Some(thumb) = &c.thumbnail_path {
                let _ = ffmpeg.thumbnail(path, (c.end - start) * 0.5, Path::new(thumb));
            }
            lib.set_clip_start(c.id, start).map_err(|e| e.to_string())
        });
        match result {
            Ok(()) => report.recut += 1,
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                report.failed.push(format!("{}: {e}", if c.title.is_empty() { "Clip" } else { &c.title }));
            }
        }
        progress(i + 1, total);
    }
    Ok(report)
}

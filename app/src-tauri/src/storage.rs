//! The Storage page: what Riftclip keeps on this PC and what it has put
//! online, with ways to free space on either.

use crate::commands::now_unix;
use crate::AppState;
use engine::runner::db_path;
use library::Library;
use serde::Serialize;
use std::path::Path;
use tauri::State;

/// The free plan's storage, which the clips' web copies count against.
const ONLINE_QUOTA: i64 = 1 << 30;

#[derive(Serialize)]
pub struct RecordingItem {
    match_id: i64,
    champion: String,
    queue: String,
    result: String,
    started_at: i64,
    bytes: i64,
    clips: i64,
    /// Being recorded now: can't be deleted.
    live: bool,
}

#[derive(Serialize)]
pub struct OnlineClip {
    clip_id: i64,
    title: String,
    champion: String,
    created_at: i64,
    /// Web copy size; 0 for clips not online.
    bytes: i64,
    favorite: bool,
    /// The clip's own choice: 0 by the rules, 1 always, -1 never.
    web: i64,
}

#[derive(Serialize)]
pub struct Online {
    signed_in: bool,
    auto_upload: bool,
    /// The rules for clips: favorites, and every clip from this many days.
    favorites: bool,
    recent_days: u32,
    matches: usize,
    clips: Vec<OnlineClip>,
    clips_bytes: i64,
    quota_bytes: i64,
    /// The space limit for clips set in Settings (0: none).
    budget_bytes: i64,
    /// Clips kept off the website by hand.
    kept_off: Vec<OnlineClip>,
}

#[derive(Serialize)]
pub struct Storage {
    /// Full recordings, largest first.
    recordings: Vec<RecordingItem>,
    recordings_bytes: i64,
    clips: usize,
    clips_bytes: i64,
    /// Web copies left over from uploads.
    cache_bytes: i64,
    /// The library database and downloaded game data (icons, names).
    data_bytes: i64,
    /// Free and total space on the drive holding the recordings.
    drive_free: Option<i64>,
    drive_total: Option<i64>,
    /// Kept for the policy in Settings › Storage.
    keep_recent: u32,
    retention_days: u32,
    max_gb: u32,
    online: Online,
}

fn file_len(path: &str) -> i64 {
    std::fs::metadata(path).map_or(0, |m| m.len() as i64)
}

fn dir_size(dir: &Path) -> i64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_size(&e.path()),
            Ok(_) => e.metadata().map_or(0, |m| m.len() as i64),
            Err(_) => 0,
        })
        .sum()
}

#[cfg(windows)]
fn drive_space(path: &Path) -> (Option<i64>, Option<i64>) {
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let mut free = 0u64;
    let mut total = 0u64;
    let ok = unsafe { GetDiskFreeSpaceExW(&HSTRING::from(path.as_os_str()), Some(&mut free), Some(&mut total), None) }.is_ok();
    if ok {
        (Some(free as i64), Some(total as i64))
    } else {
        (None, None)
    }
}

#[cfg(not(windows))]
fn drive_space(_: &Path) -> (Option<i64>, Option<i64>) {
    (None, None)
}

fn open(state: &AppState) -> Result<Library, String> {
    Library::open(&db_path(&state.base_dir)).map_err(|e| e.to_string())
}

/// Everything the Storage page shows.
#[tauri::command(async)]
pub fn storage_overview(state: State<AppState>) -> Result<Storage, String> {
    let lib = open(&state)?;
    let settings = lib.settings().map_err(|e| e.to_string())?;
    let live = state.status.lock().unwrap().match_id;
    let matches = lib.list_matches().map_err(|e| e.to_string())?;
    let champion_of = |id: Option<i64>| id.and_then(|id| matches.iter().find(|m| m.row.id == id)).map(|m| m.row.champion.clone()).unwrap_or_default();

    let mut recordings: Vec<RecordingItem> = matches
        .iter()
        .filter_map(|m| {
            let path = m.row.recording_path.as_deref()?;
            let bytes = file_len(path);
            (bytes > 0).then(|| RecordingItem {
                match_id: m.row.id,
                champion: m.row.champion.clone(),
                queue: m.row.queue.clone(),
                result: m.row.result.clone(),
                started_at: m.row.started_at,
                bytes,
                clips: m.clip_count,
                live: Some(m.row.id) == live,
            })
        })
        .collect();
    recordings.sort_by_key(|r| std::cmp::Reverse(r.bytes));
    let recordings_bytes = recordings.iter().map(|r| r.bytes).sum();

    let clips = lib.clips(None).map_err(|e| e.to_string())?;
    let clips_bytes = clips.iter().map(|c| file_len(&c.path) + c.thumbnail_path.as_deref().map_or(0, file_len)).sum();

    let data_bytes = file_len(&db_path(&state.base_dir).to_string_lossy()) + dir_size(&state.base_dir.join("ddragon")) + dir_size(&state.base_dir.join("ranks"));
    let where_recordings = settings.recordings_dir.clone().unwrap_or_else(|| state.base_dir.clone());
    let (drive_free, drive_total) = drive_space(&where_recordings);

    let online_ids = lib.cloud_clips().map_err(|e| e.to_string())?;
    let item = |c: &library::ClipRow, bytes: i64| OnlineClip {
        clip_id: c.id,
        title: c.title.clone(),
        champion: champion_of(c.match_id),
        created_at: c.created_at,
        bytes,
        favorite: c.favorite,
        web: c.web,
    };
    let mut online_clips: Vec<OnlineClip> = clips.iter().filter_map(|c| online_ids.get(&c.id).map(|(_, _, bytes)| item(c, *bytes))).collect();
    online_clips.sort_by_key(|c| std::cmp::Reverse(c.bytes));
    let kept_off = clips.iter().filter(|c| c.web == -1).map(|c| item(c, 0)).collect();

    Ok(Storage {
        recordings,
        recordings_bytes,
        clips: clips.len(),
        clips_bytes,
        cache_bytes: dir_size(&state.base_dir.join("web-cache")),
        data_bytes,
        drive_free,
        drive_total,
        keep_recent: settings.keep_recent_recordings,
        retention_days: settings.retention_days,
        max_gb: settings.max_recordings_gb,
        online: Online {
            signed_in: cloud::load_session(&lib).is_some(),
            auto_upload: settings.cloud.auto_upload,
            favorites: settings.cloud.clips_favorites,
            recent_days: settings.cloud.clips_recent_days,
            matches: lib.cloud_synced().map_err(|e| e.to_string())?.len(),
            clips_bytes: online_clips.iter().map(|c| c.bytes).sum(),
            clips: online_clips,
            quota_bytes: ONLINE_QUOTA,
            budget_bytes: settings.cloud.clips_budget_mb as i64 * 1024 * 1024,
            kept_off,
        },
    })
}

/// Delete these matches' full recordings (their clips and timelines stay).
/// The match being recorded is skipped. Returns how many were deleted.
#[tauri::command(async)]
pub fn delete_recordings(state: State<AppState>, ids: Vec<i64>) -> Result<usize, String> {
    let lib = open(&state)?;
    let live = state.status.lock().unwrap().match_id;
    let mut n = 0;
    for id in ids.into_iter().filter(|id| Some(*id) != live) {
        engine::manage::delete_recording(&lib, id)?;
        n += 1;
    }
    crate::log(&state.base_dir, &format!("storage: {n} full recordings deleted"));
    Ok(n)
}

/// Remove web copies left over from uploads. Returns the bytes freed.
#[tauri::command(async)]
pub fn clear_web_cache(state: State<AppState>) -> Result<i64, String> {
    let dir = state.base_dir.join("web-cache");
    let freed = dir_size(&dir);
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.flatten() {
            let _ = std::fs::remove_file(e.path());
        }
    }
    Ok(freed)
}

/// Whether a clip goes on the website: 0 by the rules, 1 always, -1 never.
/// The next upload applies it.
#[tauri::command]
pub fn set_clip_web(state: State<AppState>, id: i64, web: i64) -> Result<(), String> {
    open(&state)?.set_clip_web(id, web).map_err(|e| e.to_string())?;
    state.cloud.kick();
    Ok(())
}

/// Remove every match and clip this PC put online, and turn automatic
/// uploads off so they don't go straight back up.
#[tauri::command(async)]
pub fn cloud_wipe(state: State<AppState>) -> Result<cloud::WipeReport, String> {
    let lib = open(&state)?;
    let mut settings = lib.settings().map_err(|e| e.to_string())?;
    settings.cloud.auto_upload = false;
    lib.save_settings(&settings).map_err(|e| e.to_string())?;
    // Stop an upload that may be under way.
    state.cloud.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let mut session = cloud::load_session(&lib).ok_or("Sign in first (Settings › Online history).")?;
    let client = cloud::Config::new(&settings.cloud.url, &settings.cloud.anon_key).and_then(cloud::Client::new).map_err(|e| e.to_string())?;
    let report = cloud::wipe(&lib, &client, &mut session, now_unix()).map_err(|e| e.to_string())?;
    crate::log(&state.base_dir, &format!("online history removed: {} matches, {} clips; automatic uploads turned off", report.matches, report.clips));
    Ok(report)
}

//! Uploads to the online match history in the background: shortly after
//! start-up, after each match, after deletes and imports, every 15 minutes,
//! and when asked from Settings. Never while a match is being played.

use crate::AppState;
use engine::runner::db_path;
use library::Library;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Manager};

const EVERY: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, Default, Serialize)]
pub struct CloudStatus {
    pub busy: bool,
    pub done: usize,
    pub total: usize,
    /// Unix seconds of the last finished upload.
    pub last_sync: Option<i64>,
    /// What the last upload did, in plain words.
    pub last_result: String,
    pub last_error: String,
    /// "matches" or "clips": what the progress counts.
    pub stage: String,
    /// Clips online and the space their web copies take.
    pub clips_online: usize,
    pub clips_bytes: i64,
}

#[derive(Clone, Copy, Default)]
struct Job {
    /// Upload every match again.
    full: bool,
    /// Asked for in Settings: run even with automatic uploads off.
    manual: bool,
}

pub struct CloudWorker {
    tx: Mutex<Sender<Job>>,
    rx: Mutex<Option<Receiver<Job>>>,
    pub status: Arc<Mutex<CloudStatus>>,
    pub stop: Arc<AtomicBool>,
}

impl CloudWorker {
    pub fn new() -> CloudWorker {
        let (tx, rx) = channel();
        CloudWorker { tx: Mutex::new(tx), rx: Mutex::new(Some(rx)), status: Default::default(), stop: Default::default() }
    }

    /// Upload changes soon, if signed in and automatic uploads are on.
    pub fn kick(&self) {
        let _ = self.tx.lock().unwrap().send(Job::default());
    }

    /// Upload now (all matches with `full`), even with automatic uploads off.
    pub fn upload(&self, full: bool) {
        let _ = self.tx.lock().unwrap().send(Job { full, manual: true });
    }

    pub fn spawn(&self, app: AppHandle) {
        let Some(rx) = self.rx.lock().unwrap().take() else { return };
        std::thread::spawn(move || {
            // The first look a minute after start-up, then every 15 minutes.
            let mut wait = Duration::from_secs(60);
            loop {
                let mut job = match rx.recv_timeout(wait) {
                    Ok(job) => job,
                    Err(RecvTimeoutError::Timeout) => Job::default(),
                    Err(RecvTimeoutError::Disconnected) => return,
                };
                wait = EVERY;
                // Let a burst of changes (a delete of many matches) settle.
                let settle = if job.manual { 1 } else { 5 };
                while let Ok(more) = rx.recv_timeout(Duration::from_secs(settle)) {
                    job.full |= more.full;
                    job.manual |= more.manual;
                }
                run(&app, job);
            }
        });
    }
}

fn run(app: &AppHandle, job: Job) {
    let state = app.state::<AppState>();
    let cloud = &state.cloud;
    let in_match = || state.status.lock().unwrap().match_id.is_some();
    let set = |f: &dyn Fn(&mut CloudStatus)| f(&mut cloud.status.lock().unwrap());
    if in_match() {
        if job.manual {
            set(&|s| s.last_error = "Not uploaded: a match is being recorded. It uploads after the game.".into());
        }
        return;
    }
    let Ok(mut lib) = Library::open(&db_path(&state.base_dir)) else { return };
    fill_builds(&state.base_dir, &mut lib);
    let settings = lib.settings().unwrap_or_default();
    if !job.manual && !settings.cloud.auto_upload {
        return;
    }
    let Some(mut session) = cloud::load_session(&lib) else {
        if job.manual {
            set(&|s| s.last_error = "Sign in first.".into());
        }
        return;
    };
    let client = match cloud::Config::new(&settings.cloud.url, &settings.cloud.anon_key).and_then(cloud::Client::new) {
        Ok(c) => c,
        Err(e) => {
            set(&|s| s.last_error = e.to_string());
            return;
        }
    };
    cloud.stop.store(false, Ordering::Relaxed);
    set(&|s| {
        s.busy = true;
        s.done = 0;
        s.total = 0;
        s.stage = "matches".into();
        s.last_error.clear();
    });
    let result = cloud::sync(
        &mut lib,
        &client,
        &mut session,
        job.full,
        &crate::commands::now_unix,
        &mut |done, total| set(&|s| {
            s.done = done;
            s.total = total;
        }),
        // Give way to a game.
        &|| cloud.stop.load(Ordering::Relaxed) || in_match(),
    );
    // Then the clips: web copies of favorites and recent clips.
    let opts = cloud::ClipOptions {
        favorites: settings.cloud.clips_favorites,
        recent_days: settings.cloud.clips_recent_days,
        budget_bytes: settings.cloud.clips_budget_mb as i64 * 1024 * 1024,
    };
    let clips = match &result {
        Ok(_) => {
            set(&|s| {
                s.stage = "clips".into();
                s.done = 0;
                s.total = 0;
            });
            let ffmpeg = library::Ffmpeg::locate(settings.ffmpeg_path.as_deref());
            Some(cloud::sync_clips(
                &mut lib,
                &client,
                &mut session,
                &ffmpeg,
                &state.base_dir.join("web-cache"),
                opts,
                crate::commands::now_unix(),
                &mut |done, total| set(&|s| {
                    s.done = done;
                    s.total = total;
                }),
                &|| cloud.stop.load(Ordering::Relaxed) || in_match(),
            ))
        }
        Err(_) => None,
    };
    let mut s = cloud.status.lock().unwrap();
    s.busy = false;
    match result.and_then(|r| match clips { Some(Ok(c)) => Ok((r, c)), Some(Err(e)) => Err(e), None => Ok((r, cloud::ClipReport::default())) }) {
        Ok((report, clips)) => {
            s.last_sync = Some(crate::commands::now_unix());
            let mut said = report.describe();
            if clips.uploaded + clips.removed > 0 {
                said = format!("{said}; clips: {} uploaded, {} removed", clips.uploaded, clips.removed);
            }
            if clips.over_budget > 0 {
                said = format!("{said}; {} clips left off to stay within the space limit", clips.over_budget);
            }
            s.last_result = said;
            s.clips_online = clips.online;
            s.clips_bytes = clips.online_bytes;
            if report.uploaded + report.deleted + clips.uploaded + clips.removed + clips.updated > 0 {
                crate::log(&state.base_dir, &format!("online history: {} ({} matches unchanged, {} clips unchanged)", s.last_result, report.unchanged, clips.unchanged));
            }
            for f in clips.failed.iter().take(10) {
                crate::log(&state.base_dir, &format!("online history: clip not uploaded: {f}"));
            }
            if !clips.failed.is_empty() {
                s.last_error = format!("{} clip(s) could not be uploaded; see riftclip.log.", clips.failed.len());
            }
        }
        Err(e) => {
            if matches!(e, cloud::Error::SignedOut) {
                let _ = cloud::sign_out(&lib);
            }
            s.last_error = e.to_string();
            crate::log(&state.base_dir, &format!("online history: upload failed: {e}"));
        }
    }
}

/// Items, runes and damage for recent matches, from the League client's
/// match history, when the client is open. Saved before uploading, so they
/// go online in the same pass.
fn fill_builds(base_dir: &std::path::Path, lib: &mut Library) {
    let Some(champs) = league::ddragon::load(&base_dir.join("ddragon")).map(|d| d.champions) else { return };
    let Some(creds) = league::process::ProcessWatcher::new().client_credentials() else { return };
    let client = league::client::LcuClient::new(&creds);
    let Ok(puuid) = client.my_puuid() else { return };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    match engine::backfill::fill_builds(lib, |oldest| engine::backfill::fetch_history(&client, &puuid, oldest), |id| client.game(id).ok(), &champs, now) {
        Ok(0) => {}
        Ok(n) => crate::log(base_dir, &format!("builds: items, runes and damage filled in for {n} matches")),
        Err(e) => crate::log(base_dir, &format!("builds: {e}")),
    }
}

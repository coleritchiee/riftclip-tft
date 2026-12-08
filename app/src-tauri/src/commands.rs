//! Commands the library window can call.

use crate::AppState;
use engine::manage;
use engine::runner::{db_path, Command};
use library::{AppSettings, ClipRow, EventRow, Ffmpeg, Library, MatchRow, MatchSummary, PlayerRow};
use serde::Serialize;
use std::path::Path;
use tauri::{AppHandle, Emitter, Manager, State};

fn lib(state: &AppState) -> Result<Library, String> {
    Library::open(&db_path(&state.base_dir)).map_err(|e| e.to_string())
}

pub fn now_unix() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

#[tauri::command]
pub fn list_matches(state: State<AppState>) -> Result<Vec<MatchSummary>, String> {
    lib(&state)?.list_matches().map_err(|e| e.to_string())
}

/// The players of a batch of matches, for the match history page.
#[tauri::command]
pub fn match_players(state: State<AppState>, ids: Vec<i64>) -> Result<Vec<(i64, Vec<PlayerRow>)>, String> {
    lib(&state)?.players_for(&ids).map_err(|e| e.to_string())
}

#[derive(Serialize)]
pub struct MatchDetails {
    #[serde(rename = "match")]
    row: MatchRow,
    players: Vec<PlayerRow>,
    events: Vec<EventRow>,
    clips: Vec<ClipRow>,
}

#[tauri::command]
pub fn match_details(state: State<AppState>, id: i64) -> Result<MatchDetails, String> {
    let lib = lib(&state)?;
    let e = |e: library::Error| e.to_string();
    Ok(MatchDetails {
        row: lib.get_match(id).map_err(e)?,
        players: lib.players(id).map_err(e)?,
        events: lib.events(id).map_err(e)?,
        clips: lib.clips(Some(id)).map_err(e)?,
    })
}

#[tauri::command]
pub fn list_clips(state: State<AppState>) -> Result<Vec<ClipRow>, String> {
    lib(&state)?.clips(None).map_err(|e| e.to_string())
}

/// Cut a clip out of a match's recording. Runs ffmpeg, so it is async to keep
/// the window responsive.
#[tauri::command(async)]
pub fn create_clip(state: State<AppState>, match_id: i64, start: f64, end: f64, title: String, audio: Option<String>) -> Result<ClipRow, String> {
    let lib = lib(&state)?;
    let settings = lib.settings().map_err(|e| e.to_string())?;
    let ffmpeg = Ffmpeg::locate(settings.ffmpeg_path.as_deref());
    if !ffmpeg.is_available() {
        return Err("ffmpeg was not found. Install it (winget install Gyan.FFmpeg) or set its path in Settings.".into());
    }
    let audio = audio.unwrap_or_default();
    let clip = manage::create_clip(&lib, &ffmpeg, &state.base_dir, match_id, start, end, &title, &audio, &settings.audio, now_unix())?;
    state.cloud.kick();
    Ok(clip)
}

/// The microphones that can be recorded, as (device id, name).
#[tauri::command(async)]
pub fn list_microphones() -> Vec<(String, String)> {
    engine::real::microphones()
}

/// Cut a clip again with another sound (Game, Game + Discord, ...), from its
/// match's full recording.
#[tauri::command(async)]
pub fn set_clip_audio(state: State<AppState>, clip_id: i64, audio: String) -> Result<ClipRow, String> {
    let lib = lib(&state)?;
    let settings = lib.settings().map_err(|e| e.to_string())?;
    let ffmpeg = Ffmpeg::locate(settings.ffmpeg_path.as_deref());
    if !ffmpeg.is_available() {
        return Err("ffmpeg was not found (see Settings › Hotkey and tools).".into());
    }
    let clip = manage::set_clip_audio(&lib, &ffmpeg, clip_id, &audio, &settings.audio)?;
    state.cloud.kick();
    Ok(clip)
}

/// How many ms a match's sound is moved earlier now, and the setting new
/// recordings get.
#[derive(Serialize)]
pub struct AudioSync {
    current: f64,
    default: f64,
}

#[tauri::command]
pub fn audio_sync(state: State<AppState>, match_id: i64) -> Result<AudioSync, String> {
    let lib = lib(&state)?;
    Ok(AudioSync {
        current: lib.audio_shift(match_id).map_err(|e| e.to_string())?,
        default: lib.settings().map_err(|e| e.to_string())?.audio_shift_ms,
    })
}

/// Move a match's sound so it is `total_ms` earlier than as recorded, in its
/// full recording and all its clips (no re-encoding), and use the same
/// amount for new recordings. The window must not be playing these files.
/// Progress of `set_audio_sync`, sent to the window as "audio-sync-progress".
#[derive(Serialize, Clone)]
struct SyncProgress {
    /// 0 to 1 over all files, by their length.
    fraction: f64,
    /// 1-based number of the file being done, and how many there are.
    file: usize,
    files: usize,
    /// What is being done: "Full recording" or a clip's title.
    label: String,
}

#[tauri::command(async)]
pub fn set_audio_sync(app: AppHandle, state: State<AppState>, match_id: i64, total_ms: f64) -> Result<(), String> {
    if !total_ms.is_finite() || total_ms.abs() > 1000.0 {
        return Err("Enter a number of milliseconds between -1000 and 1000.".into());
    }
    if state.status.lock().unwrap().match_id == Some(match_id) {
        return Err("This match is still being recorded.".into());
    }
    let lib = lib(&state)?;
    let mut settings = lib.settings().map_err(|e| e.to_string())?;
    let ffmpeg = Ffmpeg::locate(settings.ffmpeg_path.as_deref());
    if !ffmpeg.is_available() {
        return Err("ffmpeg was not found. Install it (winget install Gyan.FFmpeg) or set its path in Settings.".into());
    }
    let m = lib.get_match(match_id).map_err(|e| e.to_string())?;
    let delta = total_ms - lib.audio_shift(match_id).map_err(|e| e.to_string())?;
    if delta.abs() >= 0.5 {
        // (file, length in seconds, label)
        let files: Vec<(String, f64, String)> = m
            .recording_path
            .map(|p| (p, m.duration, "Full recording".to_string()))
            .into_iter()
            .chain(lib.clips(Some(match_id)).map_err(|e| e.to_string())?.into_iter().map(|c| (c.path, c.end - c.start, c.title)))
            .filter(|(p, _, _)| Path::new(p).is_file())
            .collect();
        let total: f64 = files.iter().map(|(_, len, _)| len.max(1.0)).sum();
        let mut done = 0.0;
        for (i, (f, len, label)) in files.iter().enumerate() {
            let len = len.max(1.0);
            let mut last = -1.0;
            let mut report = |frac: f64| {
                let fraction = (done + frac * len) / total;
                if fraction - last >= 0.005 || frac >= 1.0 {
                    last = fraction;
                    let _ = app.emit("audio-sync-progress", SyncProgress { fraction, file: i + 1, files: files.len(), label: label.clone() });
                }
            };
            report(0.0);
            ffmpeg.shift_audio_with_progress(Path::new(f), delta, len, &mut report).map_err(|e| e.to_string())?;
            done += len;
        }
        lib.set_audio_shift(match_id, total_ms).map_err(|e| e.to_string())?;
        crate::log(&state.base_dir, &format!("audio of match {match_id} moved {delta:+.0} ms ({} files), now {total_ms:+.0} ms", files.len()));
    }
    settings.audio_shift_ms = total_ms;
    lib.save_settings(&settings).map_err(|e| e.to_string())?;
    state.send(Command::ReloadSettings);
    Ok(())
}

#[tauri::command]
pub fn rename_clip(state: State<AppState>, id: i64, title: String) -> Result<(), String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("A clip needs a name.".into());
    }
    lib(&state)?.rename_clip(id, title).map_err(|_| "That clip no longer exists.".to_string())?;
    state.cloud.kick();
    Ok(())
}

#[tauri::command]
pub fn set_favorite(state: State<AppState>, id: i64, favorite: bool) -> Result<(), String> {
    lib(&state)?.set_favorite(id, favorite).map_err(|_| "That clip no longer exists.".to_string())?;
    // A new favorite goes online (and an old one leaves) with the next upload.
    state.cloud.kick();
    Ok(())
}

#[tauri::command]
pub fn delete_clip(state: State<AppState>, id: i64) -> Result<(), String> {
    manage::delete_clip(&lib(&state)?, id)?;
    state.cloud.kick();
    Ok(())
}

#[tauri::command]
pub fn delete_recording(state: State<AppState>, match_id: i64) -> Result<(), String> {
    if state.status.lock().unwrap().match_id == Some(match_id) {
        return Err("This match is still being recorded.".into());
    }
    manage::delete_recording(&lib(&state)?, match_id)
}

#[tauri::command]
pub fn delete_match(state: State<AppState>, match_id: i64) -> Result<(), String> {
    if state.status.lock().unwrap().match_id == Some(match_id) {
        return Err("This match is still being recorded.".into());
    }
    manage::delete_match(&lib(&state)?, match_id)?;
    state.cloud.kick();
    Ok(())
}

#[tauri::command]
pub fn get_settings(state: State<AppState>) -> Result<AppSettings, String> {
    lib(&state)?.settings().map_err(|e| e.to_string())
}

/// Save settings and apply them: the recorder picks them up for the next
/// match, and the mark hotkey is re-registered. Returns a warning to show the
/// user if the hotkey could not be registered.
#[tauri::command]
pub fn save_settings(app: AppHandle, state: State<AppState>, settings: AppSettings) -> Result<Option<String>, String> {
    if !(1_000..=100_000).contains(&settings.bitrate_kbps) {
        return Err("Bitrate must be between 1,000 and 100,000 kbps.".into());
    }
    if ![30, 60].contains(&settings.fps) {
        return Err("Frame rate must be 30 or 60.".into());
    }
    let a = &settings.audio;
    if [a.game_volume, a.discord_volume, a.mic_volume, a.system_volume].iter().any(|v| *v > 200) {
        return Err("Volumes must be between 0% and 200%.".into());
    }
    let pads = [settings.auto_clips.pad_before, settings.auto_clips.pad_after];
    if pads.iter().any(|p| !p.is_finite() || !(0.0..=120.0).contains(p)) {
        return Err("Clip padding must be between 0 and 120 seconds.".into());
    }
    let h = &settings.hotkeys;
    for key in [&h.mark, &h.show_ranks, &h.replay_fullscreen, &h.replay_close] {
        engine::hotkey::parse(key)?;
    }
    if let Some(key) = settings.duplicate_hotkey() {
        return Err(format!("The hotkey {key} is used for two things. Give each one its own key."));
    }
    if !(0.5..=3.0).contains(&settings.overlay.scale) {
        return Err("Overlay size must be between 50% and 300%.".into());
    }
    if !(engine::replay::MIN_LENGTH_SECS..=engine::replay::MAX_LENGTH_SECS).contains(&settings.replay.length_secs) {
        return Err("Replay length must be between 3 and 30 seconds.".into());
    }
    if settings.heading_font.is_empty() || settings.heading_font.len() > 32 || !settings.heading_font.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("Unknown heading font.".into());
    }
    let lib = lib(&state)?;
    lib.save_settings(&settings).map_err(|e| e.to_string())?;
    state.send(Command::ReloadSettings);
    if let Some(a) = &settings.archive_dir {
        let _ = app.asset_protocol_scope().allow_directory(a, true);
    }
    if let Err(e) = crate::autostart::apply(settings.start_with_windows) {
        crate::log(&state.base_dir, &e);
    }
    // Apply new recording limits now, never touching a match being recorded.
    let recording = state.status.lock().unwrap().match_id;
    match manage::apply_retention(&lib, &settings.retention_policy(), now_unix(), recording) {
        Ok(n) if n > 0 => crate::log(&state.base_dir, &format!("deleted {n} old full recording(s) after a settings change")),
        Err(e) => crate::log(&state.base_dir, &format!("could not delete old recordings: {e}")),
        _ => {}
    }
    Ok(crate::register_hotkeys(&app, &state).err())
}

/// What the app is doing right now, for the window's status line.
#[tauri::command]
pub fn get_status(state: State<AppState>) -> crate::StatusInfo {
    state.status.lock().unwrap().clone()
}

#[derive(Serialize)]
pub struct AppInfo {
    data_folder: String,
    ffmpeg_found: bool,
    /// This build's commit (short) and date, empty if unknown.
    version: String,
    version_date: String,
    /// Whether this build can update itself (its source folder is here).
    can_update: bool,
}

#[tauri::command]
pub fn app_info(state: State<AppState>) -> AppInfo {
    let ffmpeg_path = lib(&state).ok().and_then(|l| l.settings().ok()).and_then(|s| s.ffmpeg_path);
    AppInfo {
        data_folder: state.base_dir.to_string_lossy().into_owned(),
        ffmpeg_found: Ffmpeg::locate(ffmpeg_path.as_deref()).is_available(),
        version: crate::update::BUILT_COMMIT.chars().take(7).collect(),
        version_date: crate::update::BUILT_DATE.to_string(),
        can_update: crate::update::source_dir().is_some(),
    }
}

/// Open a file or folder with its default program.
pub fn reveal(path: &Path) {
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(path).spawn();
    #[cfg(not(windows))]
    let _ = std::process::Command::new("xdg-open").arg(path).spawn();
}

fn inside_data_folder(state: &AppState, path: &str) -> Result<std::path::PathBuf, String> {
    let target = Path::new(path).canonicalize().map_err(|_| "That file no longer exists.".to_string())?;
    let base = state.base_dir.canonicalize().map_err(|e| e.to_string())?;
    if !target.starts_with(&base) {
        return Err("That file is outside the Riftclip folder.".into());
    }
    Ok(target)
}

/// Open a recording or clip in the default player. Only paths inside the
/// data folder are accepted.
#[tauri::command]
pub fn open_path(state: State<AppState>, path: String) -> Result<(), String> {
    reveal(&inside_data_folder(&state, &path)?);
    Ok(())
}

/// Show a file in File Explorer with it selected.
#[tauri::command]
pub fn show_in_folder(state: State<AppState>, path: String) -> Result<(), String> {
    let target = inside_data_folder(&state, &path)?;
    #[cfg(windows)]
    {
        // Explorer wants a plain path, not the \\?\ form canonicalize returns.
        let plain = target.to_string_lossy().trim_start_matches(r"\\?\").to_string();
        let _ = std::process::Command::new("explorer").arg(format!("/select,{plain}")).spawn();
    }
    #[cfg(not(windows))]
    reveal(target.parent().unwrap_or(&target));
    Ok(())
}

#[tauri::command]
pub fn open_data_folder(state: State<AppState>) {
    reveal(&state.base_dir);
}

/// The replay page asks for its replay when it loads, in case the request
/// to play arrived before it was listening.
#[tauri::command]
pub fn replay_pending(state: State<AppState>) -> Option<crate::replay_window::Play> {
    state.replay.lock().unwrap().pending.clone()
}

/// The replay page finished playing: close the window.
#[tauri::command]
pub fn replay_finished(app: AppHandle) {
    crate::replay_window::hide(&app);
}

/// The replay page reports what it is doing, for the log.
#[tauri::command]
pub fn replay_log(state: State<AppState>, message: String) {
    let message: String = message.chars().take(300).collect();
    crate::log(&state.base_dir, &format!("replay page: {message}"));
}

/// op.gg links for a match's players (in the order `match_details` lists
/// them) and multi-search links for each team.
#[derive(Serialize)]
pub struct OpggLinks {
    players: Vec<Option<String>>,
    allies: Option<String>,
    enemies: Option<String>,
}

fn links_for(lib: &Library, match_id: i64) -> Result<OpggLinks, String> {
    let m = lib.get_match(match_id).map_err(|e| e.to_string())?;
    let players = lib.players(match_id).map_err(|e| e.to_string())?;
    let my_team = players.iter().find(|p| p.is_me).map(|p| p.team.clone()).unwrap_or_default();
    let team_ids = |mine: bool| -> Vec<&str> {
        players.iter().filter(|p| (p.team == my_team) == mine).map(|p| p.riot_id.as_str()).collect()
    };
    Ok(OpggLinks {
        players: players.iter().map(|p| league::opgg::profile_url(&m.region, &p.riot_id)).collect(),
        allies: league::opgg::multisearch_url(&m.region, &team_ids(true)),
        enemies: league::opgg::multisearch_url(&m.region, &team_ids(false)),
    })
}

#[tauri::command]
pub fn opgg_links(state: State<AppState>, match_id: i64) -> Result<OpggLinks, String> {
    links_for(&lib(&state)?, match_id)
}

/// Sites the window may open links to.
const LINK_SITES: [&str; 6] = ["https://www.op.gg/", "https://op.gg/", "https://www.onetricks.gg/", "https://summonerselect.com/", "https://tftflow.com/", "https://www.twitch.tv/"];

/// Open a link in the default browser. Only links to the sites in `LINK_SITES` are accepted.
#[tauri::command]
pub fn open_opgg(url: String) -> Result<(), String> {
    if !LINK_SITES.iter().any(|site| url.starts_with(site)) || url.chars().any(|c| c.is_whitespace() || c == '"') {
        return Err("Only op.gg and onetricks.gg links can be opened.".into());
    }
    open_url(&url);
    Ok(())
}

fn open_url(url: &str) {
    #[cfg(windows)]
    let _ = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn();
    #[cfg(not(windows))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

/// Tray menu: the enemy team of the current match (or the latest one) on op.gg.
pub fn open_enemies_on_opgg(app: &AppHandle) {
    let state = app.state::<AppState>();
    let Ok(lib) = lib(&state) else { return };
    let current = state.status.lock().unwrap().match_id;
    let match_id = current.or_else(|| lib.list_matches().ok().and_then(|m| m.first().map(|m| m.row.id)));
    match match_id.map(|id| links_for(&lib, id)) {
        Some(Ok(OpggLinks { enemies: Some(url), .. })) => {
            crate::log(&state.base_dir, &format!("opening op.gg: {url}"));
            open_url(&url);
        }
        _ => crate::log(&state.base_dir, "op.gg: no enemy players with a Riot ID in the current or latest match"),
    }
}

/// Full screen for the library window (the large player view).
#[tauri::command]
pub fn set_fullscreen(app: AppHandle, fullscreen: bool) -> Result<(), String> {
    let window = app.get_webview_window("library").ok_or("The library window is not open.")?;
    window.set_fullscreen(fullscreen).map_err(|e| e.to_string())
}

/// Performance numbers for a match and the matches before it.
#[tauri::command]
pub fn match_stats(state: State<AppState>, match_id: i64) -> Result<library::stats::StatsReport, String> {
    library::stats::report(&lib(&state)?, match_id, 20).map_err(|e| e.to_string())
}

/// My lane lead in a match against my champion's par (Summoner Select).
#[derive(Serialize)]
pub struct MatchPar {
    /// Why there is nothing to show, in plain words (empty when there is).
    reason: String,
    champion: String,
    role: String,
    patch: String,
    /// Games the champion's par is based on.
    games: u64,
    first_minute: f64,
    /// Per minute from `first_minute`: par, where its games usually stand,
    /// and the range half of them stand in.
    par: Vec<f64>,
    /// How much a lead is worth (log-odds per million gold), per minute.
    worth: Vec<f64>,
    usual: Vec<f64>,
    low: Vec<f64>,
    high: Vec<f64>,
    /// (minute, my lane lead) through the game.
    lane: Vec<(f64, i64)>,
    /// My standing at 10, 15 and 20 minutes, where the game got that far.
    points: Vec<ParPoint>,
    source: String,
}

#[derive(Serialize)]
pub struct ParPoint {
    minute: f64,
    lead: i64,
    par: i64,
    win_pct: f64,
}

#[tauri::command(async)]
pub fn match_par(state: State<AppState>, match_id: i64) -> Result<MatchPar, String> {
    const ROLES: [&str; 5] = ["Top", "Jungle", "Mid", "Bot", "Support"];
    let lib = lib(&state)?;
    let mut out = MatchPar {
        reason: String::new(), champion: String::new(), role: String::new(), patch: String::new(), games: 0, first_minute: 5.0,
        par: vec![], worth: vec![], usual: vec![], low: vec![], high: vec![], lane: vec![], points: vec![], source: league::par::SOURCE_URL.into(),
    };
    let me = lib.players(match_id).map_err(|e| e.to_string())?.into_iter().find(|p| p.is_me);
    let Some(me) = me.filter(|p| !p.champion.is_empty()) else {
        out.reason = "Par needs your champion and role, which this match does not have.".into();
        return Ok(out);
    };
    out.champion = me.champion.clone();
    let Some(role) = league::par::role_index(&me.position) else {
        out.reason = "Par is for games with lanes (Summoner's Rift); this match has no role for you.".into();
        return Ok(out);
    };
    out.role = ROLES[role].into();
    let lane: Vec<(f64, i64)> = lib.lane_samples(match_id).map_err(|e| e.to_string())?.into_iter().map(|(t, d)| (t / 60.0, d)).collect();
    if lane.is_empty() {
        out.reason = "Your lane gold lead is recorded for matches played from this version on.".into();
        return Ok(out);
    }
    let Some(table) = league::par::load(&state.base_dir.join("par")) else {
        out.reason = "Par data could not be downloaded from Summoner Select (no connection?).".into();
        return Ok(out);
    };
    let champs = league::ddragon::load(&state.base_dir.join("ddragon")).map(|d| d.champions);
    let dd = champs.as_ref().and_then(|c| c.dd_for_name(&me.champion).map(str::to_string)).unwrap_or_else(|| me.champion.replace([' ', '\'', '.'], ""));
    let Some(entry) = table.get(&dd, role) else {
        out.reason = format!("Summoner Select has no par for {} in {} (too few games).", me.champion, out.role);
        return Ok(out);
    };
    out.patch = table.patch.clone();
    out.games = entry.games;
    out.first_minute = table.first_minute;
    out.par = entry.par.clone();
    out.worth = entry.worth.clone();
    out.usual = entry.usual.clone();
    out.low = entry.low.clone();
    out.high = entry.high.clone();
    for minute in [10.0, 15.0, 20.0] {
        // The sample nearest that minute, if the game got there.
        let Some(&(t, lead)) = lane.iter().min_by(|a, b| (a.0 - minute).abs().total_cmp(&(b.0 - minute).abs())) else { continue };
        if (t - minute).abs() > 0.75 {
            continue;
        }
        out.points.push(ParPoint {
            minute,
            lead,
            par: entry.par_at(table.first_minute, minute).round() as i64,
            win_pct: (entry.win_chance(table.first_minute, minute, lead as f64) * 1000.0).round() / 10.0,
        });
    }
    out.lane = lane;
    Ok(out)
}

/// Local image files for champion portraits, by champion name. Missing ones
/// are downloaded once and cached in the data folder; names without an icon
/// are left out.
#[tauri::command(async)]
pub fn champion_icons(state: State<AppState>, names: Vec<String>) -> std::collections::HashMap<String, String> {
    let cache = state.base_dir.join("ddragon");
    let mut out = std::collections::HashMap::new();
    for name in names.into_iter().take(64) {
        if out.contains_key(&name) || name.trim().is_empty() {
            continue;
        }
        if let Some(path) = league::ddragon::champion_icon(&cache, &name) {
            out.insert(name, path.to_string_lossy().into_owned());
        }
    }
    out
}

/// Summoner profile icon image files by icon id, for the ids that have one;
/// downloaded once and cached in the data folder.
#[tauri::command(async)]
pub fn profile_icons(state: State<AppState>, ids: Vec<u32>) -> std::collections::HashMap<u32, String> {
    let cache = state.base_dir.join("ddragon");
    ids.into_iter()
        .filter(|&i| i > 0)
        .take(16)
        .filter_map(|i| league::ddragon::profile_icon(&cache, i).map(|p| (i, p.to_string_lossy().into_owned())))
        .collect()
}

/// Ranked emblem image files by tier (as given), for the tiers that have one.
#[tauri::command]
pub fn rank_icons(state: State<AppState>, tiers: Vec<String>) -> std::collections::HashMap<String, String> {
    let dir = state.base_dir.join("ranks");
    tiers
        .into_iter()
        .take(16)
        .filter_map(|t| league::ddragon::rank_emblem(&dir, &t).map(|p| (t, p.to_string_lossy().into_owned())))
        .collect()
}

/// The current champ select, or nothing when not in one.
#[tauri::command]
pub fn get_champ_select(state: State<AppState>) -> Option<engine::champselect::ChampSelectView> {
    state.champ_select.lock().unwrap().clone()
}

/// The tab the window was opened for (champ select), once.
#[tauri::command]
pub fn take_start_tab(state: State<AppState>) -> Option<String> {
    state.start_tab.lock().unwrap().take()
}

// ---------------------------------------------------------------- Outplayed import

#[derive(Serialize)]
pub struct ImportSummary {
    archive: String,
    /// Whether Outplayed's records were found (else only folders were searched).
    records: bool,
    games: usize,
    clips: usize,
    gigabytes: f64,
    /// Drives the clips are on, e.g. ["C:", "D:"].
    drives: Vec<String>,
    /// Unix times of the first and last game.
    first: Option<i64>,
    last: Option<i64>,
    /// Files that looked like clips but could not be read (left in place).
    skipped: usize,
    /// Clips in Outplayed's records that were found nowhere.
    missing: usize,
    /// Clips imported earlier, to gather into the archive.
    relocate: usize,
    relocate_gigabytes: f64,
}

/// Where imported clips go: the archive folder setting, or the data folder's clips folder.
pub fn archive_dir(base: &Path, settings: &AppSettings) -> std::path::PathBuf {
    settings.archive_dir.clone().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| base.join("clips"))
}

/// Plan an import: every League clip in Outplayed's records, wherever it is,
/// plus clips in Outplayed's folder (and `folder`, if given) the records miss,
/// all going to the archive folder (`archive` sets it). Remembers the plan.
#[tauri::command(async)]
pub fn outplayed_scan(app: AppHandle, state: State<AppState>, folder: Option<String>, archive: Option<String>) -> Result<ImportSummary, String> {
    let clean = |s: Option<String>| s.map(|f| f.trim().trim_matches('"').to_string()).filter(|f| !f.is_empty()).map(std::path::PathBuf::from);
    let lib = lib(&state)?;
    let mut settings = lib.settings().map_err(|e| e.to_string())?;
    if let Some(a) = clean(archive) {
        if !a.is_absolute() {
            return Err("Enter the archive folder as a full path, e.g. E:\\RiftclipArchive.".into());
        }
        if settings.archive_dir.as_ref() != Some(&a) {
            settings.archive_dir = Some(a);
            lib.save_settings(&settings).map_err(|e| e.to_string())?;
        }
    }
    let archive = archive_dir(&state.base_dir, &settings);
    std::fs::create_dir_all(&archive).map_err(|e| format!("could not use {} as the archive folder: {e}", archive.display()))?;
    let _ = app.asset_protocol_scope().allow_directory(&archive, true);

    let mut folders: Vec<std::path::PathBuf> = engine::import::default_folder().into_iter().filter(|f| f.is_dir()).collect();
    if let Some(f) = clean(folder) {
        if !f.is_dir() {
            return Err(format!("{} was not found.", f.display()));
        }
        folders.push(f);
    }
    let meta = engine::outplayed::load();
    let plan = engine::import::plan_all(&lib, &meta, &folders, &archive).map_err(|e| e.to_string())?;
    let summary = ImportSummary {
        archive: archive.display().to_string(),
        records: !meta.is_empty(),
        games: plan.games.len(),
        clips: plan.clip_count(),
        gigabytes: plan.bytes() as f64 / 1e9,
        drives: plan.drives(),
        first: plan.games.first().map(|g| g.start),
        last: plan.games.last().map(|g| g.start),
        skipped: plan.skipped,
        missing: plan.missing,
        relocate: plan.relocate.len(),
        relocate_gigabytes: plan.relocate_bytes() as f64 / 1e9,
    };
    *state.import_plan.lock().unwrap() = Some(plan);
    Ok(summary)
}

#[derive(Serialize, Clone)]
struct ImportProgress {
    stage: &'static str,
    done: usize,
    total: usize,
    game_start: i64,
}

#[derive(Serialize)]
pub struct ImportResult {
    matches: usize,
    clips: usize,
    failed: Vec<String>,
}

/// Carry out the plan from `outplayed_scan`, reporting "import-progress".
#[tauri::command(async)]
pub fn outplayed_import(app: AppHandle, state: State<AppState>) -> Result<ImportResult, String> {
    let plan = state.import_plan.lock().unwrap().take().ok_or("Look for clips first.")?;
    let mut lib = lib(&state)?;
    let ffmpeg = Ffmpeg::locate(lib.settings().map_err(|e| e.to_string())?.ffmpeg_path.as_deref());
    let mut last = 0usize;
    let archive = archive_dir(&state.base_dir, &lib.settings().map_err(|e| e.to_string())?);
    let report = engine::import::run(&mut lib, &ffmpeg, &archive, &plan, now_unix(), &mut |p| {
        // A stage change, every 1% or so, and the end.
        let step = (p.total / 100).max(5);
        if p.done == p.total || p.done >= last + step || p.done < last || p.done == 0 {
            last = p.done;
            let _ = app.emit("import-progress", ImportProgress { stage: p.stage, done: p.done, total: p.total, game_start: p.game_start });
        }
    })
    .map_err(|e| e.to_string())?;
    crate::log(&state.base_dir, &format!("imported from Outplayed into {}: {} matches, {} clips, {} not moved", archive.display(), report.matches, report.clips, report.failed.len()));
    for f in report.failed.iter().take(20) {
        crate::log(&state.base_dir, &format!("not imported: {f}"));
    }
    state.cloud.kick();
    Ok(ImportResult { matches: report.matches, clips: report.clips, failed: report.failed.into_iter().take(5).collect() })
}

#[derive(Serialize)]
pub struct FillResult {
    /// Filled in from Outplayed's own records, and moments added.
    from_outplayed: usize,
    moments: usize,
    /// Whether the League client was there to read match history from.
    client: bool,
    filled: usize,
    /// Matches still without a champion.
    remaining: usize,
    /// Games read from the match history, and the oldest one's time.
    history: usize,
    oldest: Option<i64>,
}

/// Fill in imported Outplayed matches: first from Outplayed's own records
/// (champion, K/D/A and the moments in each clip), then, for any
/// still without a champion, from the League client's match history if the
/// client is open.
#[tauri::command(async)]
pub fn fill_champions(state: State<AppState>) -> Result<FillResult, String> {
    let mut lib = lib(&state)?;
    let champs = league::ddragon::load(&state.base_dir.join("ddragon")).map(|d| d.champions);
    let name_of = |dd: &str| champs.as_ref().and_then(|c| c.name_for_dd_id(dd)).map(str::to_string);

    let backups = engine::outplayed::backup_files();
    let meta = engine::outplayed::load();
    let applied = engine::outplayed::apply(&mut lib, &meta, &name_of).map_err(|e| e.to_string())?;
    state.cloud.kick();
    crate::log(&state.base_dir, &format!(
        "Outplayed records ({}): {} sessions, {} clips known; {} matches filled in, {} moments added",
        engine::outplayed::describe(&backups), meta.sessions.len(), meta.clips.len(), applied.matches, applied.moments
    ));

    let missing: Vec<i64> = lib.list_matches().map_err(|e| e.to_string())?.into_iter().filter(|m| m.row.champion.is_empty()).map(|m| m.row.started_at).collect();
    let mut result = FillResult { from_outplayed: applied.matches, moments: applied.moments, client: false, filled: 0, remaining: missing.len(), history: 0, oldest: None };
    let Some(&oldest_needed) = missing.iter().min() else { return Ok(result) };
    let (Some(creds), Some(champs)) = (league::process::ProcessWatcher::new().client_credentials(), champs.as_ref()) else { return Ok(result) };
    let client = league::client::LcuClient::new(&creds);
    let Ok(puuid) = client.my_puuid() else { return Ok(result) };
    result.client = true;
    let history = engine::backfill::fetch_history(&client, &puuid, oldest_needed);
    result.filled = engine::backfill::fill_from_history(&mut lib, &history, champs).map_err(|e| e.to_string())?;
    result.remaining = lib.list_matches().map_err(|e| e.to_string())?.iter().filter(|m| m.row.champion.is_empty()).count();
    result.history = history.len();
    result.oldest = history.iter().map(|g| g.created).min();
    crate::log(&state.base_dir, &format!("match history: {} games read (oldest {:?}), {} matches filled in, {} still without a champion", result.history, result.oldest, result.filled, result.remaining));
    Ok(result)
}

#[derive(Serialize)]
pub struct DetectResult {
    filled: usize,
    needed: usize,
    stopped: bool,
    /// Why it stopped by itself (a game started), if it did.
    reason: Option<String>,
}

/// Recognise the champion of imported matches that still have none from the
/// ability icons in their clips, reporting "detect-progress". Matches are
/// saved as they are recognised; `stop_detect` ends it early.
#[tauri::command(async)]
pub fn detect_champions(app: AppHandle, state: State<AppState>) -> Result<DetectResult, String> {
    use std::sync::atomic::Ordering;
    let in_game = || state.status.lock().unwrap().match_id.is_some();
    if in_game() {
        return Err("A match is being recorded. Recognise champions after the game.".into());
    }
    let mut lib = lib(&state)?;
    let ffmpeg = Ffmpeg::locate(lib.settings().map_err(|e| e.to_string())?.ffmpeg_path.as_deref());
    if !ffmpeg.is_available() {
        return Err("ffmpeg was not found (see Settings → Hotkey and tools).".into());
    }
    let _ = app.emit("detect-progress", ImportProgress { stage: "Getting the ability icons", done: 0, total: 1, game_start: 0 });
    let icons = league::ddragon::ability_icons(&state.base_dir.join("ddragon")).ok_or("Could not get the ability icons from Riot's Data Dragon (no internet connection?).")?;
    let m = engine::champdetect::matcher(&icons);
    // Places found by earlier versions could be in the scenery: start afresh.
    let _ = std::fs::remove_file(state.base_dir.join("champion-layouts.json"));
    let layouts_file = state.base_dir.join("champion-layouts-2.json");
    let mut layouts = engine::champdetect::Layouts::load(&layouts_file);
    state.detect_stop.store(false, Ordering::Relaxed);
    let mut last = (0usize, "");
    let mut game_started = false;
    let report = engine::champdetect::run(&mut lib, &ffmpeg, &m, &mut layouts, &layouts_file, &state.detect_stop, &mut |p| {
        // It uses every core, so give way to a game.
        if in_game() {
            game_started = true;
            state.detect_stop.store(true, Ordering::Relaxed);
        }
        let step = (p.total / 200).max(1);
        if p.stage != last.1 || p.done == p.total || p.done >= last.0 + step || p.done < last.0 {
            last = (p.done, p.stage);
            let _ = app.emit("detect-progress", ImportProgress { stage: p.stage, done: p.done, total: p.total, game_start: p.game_start });
        }
    })
    .map_err(|e| e.to_string())?;
    crate::log(&state.base_dir, &format!(
        "recognised champions from video: {} of {} matches filled in, {} ability bar layouts known ({} new){}",
        report.filled, report.needed, layouts.count(), report.layouts_found, if report.stopped { ", stopped early" } else { "" }
    ));
    for note in &report.notes {
        crate::log(&state.base_dir, &format!("  {note}"));
    }
    state.cloud.kick();
    Ok(DetectResult {
        filled: report.filled,
        needed: report.needed,
        stopped: report.stopped,
        reason: game_started.then(|| "A game started.".to_string()),
    })
}

#[tauri::command]
pub fn stop_detect(state: State<AppState>) {
    state.detect_stop.store(true, std::sync::atomic::Ordering::Relaxed);
}

// ---------------------------------------------------------------- updates

/// The last update check (made in the background), if any.
#[tauri::command]
pub fn update_status(state: State<AppState>) -> Option<Result<crate::update::UpdateInfo, String>> {
    state.update.lock().unwrap().clone()
}

/// Check for updates now.
#[tauri::command(async)]
pub fn update_check(state: State<AppState>) -> Result<crate::update::UpdateInfo, String> {
    let result = crate::update::check(now_unix());
    *state.update.lock().unwrap() = Some(result.clone());
    result
}

/// Pull and install the update in a PowerShell window; Riftclip quits and
/// starts again when it is done. Refused while a match is being recorded.
#[tauri::command]
pub fn update_install(state: State<AppState>) -> Result<(), String> {
    if state.status.lock().unwrap().match_id.is_some() {
        return Err("A match is being recorded. Update after the game.".into());
    }
    crate::log(&state.base_dir, "installing an update (install.ps1 -Pull)");
    crate::update::install()
}

// ---------------------------------------------------------------- TFT lines

fn tft_dir(state: &AppState) -> std::path::PathBuf {
    state.base_dir.join("tftflow")
}

/// tftflow's comps for the current set, with the units, items, augments and
/// traits the Lines page offers. Cached a day in the data folder (`tftflow`);
/// `refresh` downloads again. Icons are kept in `tftflow/img`: ones not kept
/// yet are downloaded in the background, and `tft-images` is sent to the
/// window when they are in. Nothing is read from the game.
#[tauri::command(async)]
pub fn tft_data(app: AppHandle, state: State<AppState>, refresh: bool) -> Result<tft::Dataset, String> {
    if !refresh {
        if let Some(d) = state.tft.lock().unwrap().clone() {
            return Ok(d);
        }
    }
    let dir = tft_dir(&state);
    let raw = tft::fetch::load(&dir, refresh).map_err(|e| format!("could not load comps from tftflow.com: {e}"))?;
    let mut data = raw.clone();
    tft::fetch::localize(&mut data, &dir);
    {
        let edits = read_tft_edits(&state);
        tft::units::apply_edits(&mut data, &edits.units);
        tft::units::rank_units(&mut data, &edits.units);
        tft::traits::apply_edits(&mut data, &edits.traits);
    }
    *state.tft.lock().unwrap() = Some(data.clone());
    if !tft::fetch::missing_images(&raw, &dir).is_empty() && !state.tft_images.swap(true, std::sync::atomic::Ordering::SeqCst) {
        std::thread::spawn(move || {
            let saved = tft::fetch::cache_images(&raw, &dir);
            let state = app.state::<AppState>();
            let mut data = raw;
            tft::fetch::localize(&mut data, &dir);
            {
        let edits = read_tft_edits(&state);
        tft::units::apply_edits(&mut data, &edits.units);
        tft::units::rank_units(&mut data, &edits.units);
        tft::traits::apply_edits(&mut data, &edits.traits);
    }
            *state.tft.lock().unwrap() = Some(data);
            state.tft_images.store(false, std::sync::atomic::Ordering::SeqCst);
            if saved > 0 {
                let _ = app.emit("tft-images", saved);
            }
        });
    }
    Ok(data)
}

/// Lines ranked against what the player entered: by tier with the
/// conditions they meet, then by fit.
#[tauri::command]
pub fn tft_rank(state: State<AppState>, inventory: tft::Inventory) -> Result<Vec<tft::LineScore>, String> {
    let data = planning_data(&state).ok_or("The comps are not loaded yet.")?;
    let mut lines = tft::rank(&data, &inventory);
    // How the player's augments and items do in each comp on the ladder.
    // (Comps scouted as contested drop even without ladder data.)
    let r = if crate::current_settings(&state).tft_rank_by_ladder { Some(ladder_report(&state, None)).filter(|r| r.boards >= 200) } else { None };
    if r.is_some() || !inventory.contested.is_empty() {
        tft::meta::add_ladder_evidence(&mut lines, &r.unwrap_or_default(), &inventory);
    }
    Ok(lines)
}

fn tft_edits_file(state: &AppState) -> std::path::PathBuf {
    tft_dir(state).join("packages.json")
}

/// The player's edits to packages and feeders (`tftflow/packages.json`, which
/// can also be edited by hand).
fn read_tft_edits(state: &AppState) -> tft::packages::Edits {
    std::fs::read_to_string(tft_edits_file(state)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Packages, feeders and pivots, with the player's edits applied.
#[tauri::command(async)]
pub fn tft_analysis(state: State<AppState>) -> Result<tft::packages::Analysis, String> {
    let guard = state.tft.lock().unwrap();
    let data = guard.as_ref().ok_or("The comps are not loaded yet.")?;
    Ok(tft::packages::analyze(data, &read_tft_edits(&state)))
}

/// The player's edits as they are saved.
#[tauri::command]
pub fn tft_get_edits(state: State<AppState>) -> tft::packages::Edits {
    read_tft_edits(&state)
}

/// Save the player's edits and return the result.
#[tauri::command(async)]
pub fn tft_save_edits(state: State<AppState>, edits: tft::packages::Edits) -> Result<tft::packages::Analysis, String> {
    let file = tft_edits_file(&state);
    std::fs::create_dir_all(tft_dir(&state)).map_err(|e| e.to_string())?;
    let text = serde_json::to_string_pretty(&edits).map_err(|e| e.to_string())?;
    let tmp = file.with_extension("part");
    std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &file)).map_err(|e| format!("could not save {}: {e}", file.display()))?;
    let mut guard = state.tft.lock().unwrap();
    let data = guard.as_mut().ok_or("The comps are not loaded yet.")?;
    tft::units::apply_edits(data, &edits.units);
    tft::units::rank_units(data, &edits.units);
    tft::traits::apply_edits(data, &edits.traits);
    Ok(tft::packages::analyze(data, &edits))
}

fn tft_tags_file(state: &AppState) -> std::path::PathBuf {
    tft_dir(state).join("shop_tags.json")
}

/// The units to highlight in the shop and the player's saved tag sets
/// (`tftflow/shop_tags.json`).
#[tauri::command]
pub fn tft_get_tags(state: State<AppState>) -> tft::shop::ShopTags {
    read_tft_tags(&state)
}

pub fn read_tft_tags(state: &AppState) -> tft::shop::ShopTags {
    std::fs::read_to_string(tft_tags_file(state)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// The comps for the shop reader: as loaded by the window, else from the cache.
pub fn tft_dataset(state: &AppState) -> Option<tft::Dataset> {
    if let Some(d) = state.tft.lock().unwrap().clone() {
        return Some(d);
    }
    tft::fetch::load(&tft_dir(state), false).ok()
}

#[tauri::command]
pub fn tft_save_tags(state: State<AppState>, tags: tft::shop::ShopTags) -> Result<(), String> {
    let file = tft_tags_file(&state);
    std::fs::create_dir_all(tft_dir(&state)).map_err(|e| e.to_string())?;
    let text = serde_json::to_string_pretty(&tags).map_err(|e| e.to_string())?;
    let tmp = file.with_extension("part");
    std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &file)).map_err(|e| format!("could not save {}: {e}", file.display()))
}

// ---------------------------------------------------------------- TFT history

fn tft_history_file(state: &AppState) -> std::path::PathBuf {
    tft_dir(state).join("history.json")
}

fn read_tft_history(state: &AppState) -> Vec<tft::history::TftGame> {
    std::fs::read_to_string(tft_history_file(state)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Kept TFT games with stats, and the recorded match of each game where there is one.
#[derive(Serialize)]
pub struct TftHistory {
    games: Vec<tft::history::TftGame>,
    stats: tft::history::Stats,
    /// Game id -> recorded match id.
    recordings: std::collections::BTreeMap<String, i64>,
}

fn tft_history_view(state: &AppState) -> TftHistory {
    let mut games = read_tft_history(state);
    let data = state.tft.lock().unwrap().clone().unwrap_or_default();
    for g in &mut games {
        tft::history::resolve(g, &data);
    }
    let stats = tft::history::stats(&games, &data);
    // A recorded TFT match that started within a few minutes of the game.
    let matches: Vec<MatchRow> = lib(state).and_then(|l| l.list_matches().map_err(|e| e.to_string())).map(|m| m.into_iter().map(|m| m.row).filter(|m| m.game_mode == engine::TFT_MODE).collect()).unwrap_or_default();
    let recordings = games
        .iter()
        .filter_map(|g| matches.iter().filter(|m| (m.started_at - g.started_at).abs() < 600).min_by_key(|m| (m.started_at - g.started_at).abs()).map(|m| (g.id.clone(), m.id)))
        .collect();
    TftHistory { games, stats, recordings }
}

/// Read the player's recent TFT games from Riot's TFT match API (with their
/// API key, Riot ID and server from Settings) and keep the new ones.
/// Returns how many were new.
pub fn sync_tft_history(state: &AppState) -> Result<usize, String> {
    let settings = crate::current_settings(state);
    if settings.riot_api_key.trim().is_empty() || settings.riot_id.trim().is_empty() {
        return Err("Set your Riot API key and Riot ID in Settings > Teamfight Tactics first.".into());
    }
    let api = tft::riot::RiotApi::new(&settings.riot_api_key)?;
    let puuid = api.puuid_for(&settings.riot_id, &settings.riot_platform)?;
    let mut kept = read_tft_history(state);
    let known: Vec<String> = kept.iter().map(|g| g.id.clone()).collect();
    let new = api.games(&puuid, &settings.riot_platform, 30, &known)?;
    let added = tft::history::merge(&mut kept, new);
    // The rank now, for LP over sessions.
    if let Err(e) = snapshot_lp(state, &api, &puuid, &settings.riot_platform) {
        crate::log(&state.base_dir, &format!("TFT rank: {e}"));
    }
    if added > 0 {
        std::fs::create_dir_all(tft_dir(state)).map_err(|e| e.to_string())?;
        let file = tft_history_file(state);
        let tmp = file.with_extension("part");
        let text = serde_json::to_string(&kept).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &file)).map_err(|e| e.to_string())?;
    }
    Ok(added)
}

/// Another player's recent games (not kept), by Riot ID, on a server.
#[tauri::command(async)]
pub fn tft_lookup(state: State<AppState>, riot_id: String, platform: String) -> Result<TftHistory, String> {
    let settings = crate::current_settings(&state);
    let api = tft::riot::RiotApi::new(&settings.riot_api_key).map_err(|_| "Set your Riot API key in Settings > Teamfight Tactics first.".to_string())?;
    let platform = if platform.trim().is_empty() { settings.riot_platform.clone() } else { platform };
    let puuid = api.puuid_for(&riot_id, &platform)?;
    let mut games = api.games(&puuid, &platform, 20, &[])?;
    let data = state.tft.lock().unwrap().clone().unwrap_or_default();
    for g in &mut games {
        tft::history::resolve(g, &data);
    }
    games.sort_by(|a, b| b.started_at.cmp(&a.started_at));
    let stats = tft::history::stats(&games, &data);
    Ok(TftHistory { games, stats, recordings: Default::default() })
}

#[tauri::command(async)]
pub fn tft_history(state: State<AppState>) -> TftHistory {
    tft_history_view(&state)
}

/// Sync from Riot's API now, then return the history.
#[tauri::command(async)]
pub fn tft_history_sync(state: State<AppState>) -> Result<TftHistory, String> {
    sync_tft_history(&state)?;
    Ok(tft_history_view(&state))
}

// ---------------------------------------------------------------- TFT explorer

fn tft_pool_file(state: &AppState) -> std::path::PathBuf {
    tft_dir(state).join("explorer.json")
}

/// The Explorer's boards, loaded once (names resolved to tftflow's).
fn with_pool<T>(state: &AppState, f: impl FnOnce(&mut Vec<tft::history::TftGame>) -> T) -> T {
    let mut guard = state.tft_pool.lock().unwrap();
    if guard.is_none() {
        let mut pool: Vec<tft::history::TftGame> = std::fs::read_to_string(tft_pool_file(state)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        if let Some(data) = state.tft.lock().unwrap().as_ref() {
            pool.iter_mut().for_each(|g| tft::history::resolve(g, data));
        }
        *guard = Some(pool);
    }
    f(guard.as_mut().unwrap())
}

fn save_pool(state: &AppState) -> Result<(), String> {
    let text = with_pool(state, |p| serde_json::to_string(p)).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(tft_dir(state)).map_err(|e| e.to_string())?;
    let file = tft_pool_file(state);
    let tmp = file.with_extension("part");
    std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &file)).map_err(|e| e.to_string())
}

#[derive(Serialize)]
pub struct ExploreAnswer {
    #[serde(flatten)]
    answer: tft::explorer::Answer,
    /// Matches in the pool.
    matches: usize,
    collecting: bool,
}

/// Filter the Explorer's boards and break them down.
#[tauri::command(async)]
pub fn tft_explore(state: State<AppState>, query: tft::explorer::Query) -> ExploreAnswer {
    let (answer, matches) = with_pool(&state, |p| (tft::explorer::explore(p, &query), p.iter().map(|g| g.id.as_str()).collect::<std::collections::BTreeSet<_>>().len()));
    ExploreAnswer { answer, matches, collecting: state.tft_collecting.load(std::sync::atomic::Ordering::SeqCst) }
}

#[derive(Clone, Serialize)]
pub struct CollectProgress {
    stage: String,
    done: usize,
    total: usize,
    new_matches: usize,
    finished: bool,
    error: Option<String>,
}

/// Collect boards for the Explorer from Riot's API in the background: the
/// player's own recent matches (`source` "mine") or those of the top
/// `players` of a ladder ("challenger", "grandmaster", "master"), `games`
/// matches each. Every player of each match is kept. Progress is sent as
/// `tft-collect`; matches already in the pool are not downloaded again.
#[tauri::command]
pub fn tft_collect(app: AppHandle, state: State<AppState>, source: String, players: u32, games: u32) -> Result<(), String> {
    use std::sync::atomic::Ordering;
    let settings = crate::current_settings(&state);
    tft::riot::RiotApi::new(&settings.riot_api_key).map_err(|_| "Set your Riot API key in Settings > Teamfight Tactics first.".to_string())?;
    if state.tft_collecting.load(Ordering::SeqCst) {
        return Err("Already collecting.".into());
    }
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        let send = |p: CollectProgress| {
            let _ = app.emit("tft-collect", p);
        };
        let result = collect_ladder(&state, &source, players, games, &mut |p| send(p));
        state.tft_collecting.store(false, Ordering::SeqCst);
        let (new_matches, error) = match result {
            Ok(n) => (n, None),
            Err(e) => {
                let _ = save_pool(&state);
                (0, Some(e))
            }
        };
        send(CollectProgress { stage: "Done".into(), done: 0, total: 0, new_matches, finished: true, error });
    });
    Ok(())
}

/// Collect boards from Riot's API into the pool: the player's own recent
/// matches (`source` "mine") or those of the top `players` of a ladder
/// ("challenger", "grandmaster", "master"), `games` each. New matches only.
/// Gives how many boards were added.
pub fn collect_ladder(state: &AppState, source: &str, players: u32, games: u32, send: &mut dyn FnMut(CollectProgress)) -> Result<usize, String> {
    use std::sync::atomic::Ordering;
    let settings = crate::current_settings(state);
    let api = tft::riot::RiotApi::new(&settings.riot_api_key).map_err(|_| "Set your Riot API key in Settings > Teamfight Tactics first.".to_string())?;
    if state.tft_collecting.swap(true, Ordering::SeqCst) {
        return Err("Already collecting.".into());
    }
    state.tft_collect_stop.store(false, Ordering::SeqCst);
    let platform = settings.riot_platform.clone();
    let progress = |stage: &str, done: usize, total: usize, new_matches: usize| CollectProgress { stage: stage.into(), done, total, new_matches, finished: false, error: None };
    let result = (|| -> Result<usize, String> {
        send(progress("Finding players", 0, 0, 0));
        let puuids: Vec<String> = if source == "mine" {
            vec![api.puuid_for(&settings.riot_id, &platform)?]
        } else {
            api.ladder(source, &platform)?.into_iter().take(players.clamp(1, 300) as usize).collect()
        };
        let mut ids: Vec<String> = Vec::new();
        for (i, p) in puuids.iter().enumerate() {
            if state.tft_collect_stop.load(Ordering::SeqCst) {
                break;
            }
            send(progress("Listing matches", i, puuids.len(), 0));
            for id in api.match_ids(p, &platform, games.clamp(1, 100))? {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
        let known: std::collections::BTreeSet<String> = with_pool(state, |p| p.iter().map(|g| g.id.clone()).collect());
        ids.retain(|id| !known.contains(id));
        let data = state.tft.lock().unwrap().clone().unwrap_or_default();
        let mut added = 0;
        for (i, id) in ids.iter().enumerate() {
            if state.tft_collect_stop.load(Ordering::SeqCst) {
                break;
            }
            send(progress("Downloading matches", i, ids.len(), added));
            let mut boards = tft::history::parse_all(&api.match_data(id, &platform)?);
            boards.iter_mut().for_each(|g| tft::history::resolve(g, &data));
            added += with_pool(state, |p| tft::explorer::add_matches(p, boards));
            if added % 20 == 0 {
                let _ = save_pool(state);
            }
        }
        // Keep the newest four patches: older boards say little about now.
        with_pool(state, |p| {
            let keep: Vec<String> = tft::meta::patches(p).into_iter().take(4).collect();
            if keep.len() == 4 {
                p.retain(|g| keep.contains(&g.patch));
            }
        });
        save_pool(state)?;
        Ok(added)
    })();
    if result.is_err() {
        let _ = save_pool(state);
    }
    state.tft_collecting.store(false, Ordering::SeqCst);
    result
}

// ---------------------------------------------------------------- the ladder report

fn tactics_file(state: &AppState) -> std::path::PathBuf {
    tft_dir(state).join("tactics.json")
}

fn read_tactics(state: &AppState) -> Option<tft::tactics::Stats> {
    std::fs::read_to_string(tactics_file(state)).ok().and_then(|t| serde_json::from_str(&t).ok())
}

/// Read tactics.tools' public stat pages again (no key needed) and keep them.
pub fn refresh_tactics(state: &AppState) -> Result<u32, String> {
    let pages = tft::tactics::fetch_pages()?;
    let stats = tft::tactics::parse(&pages, now_unix())?;
    std::fs::create_dir_all(tft_dir(state)).map_err(|e| e.to_string())?;
    std::fs::write(tactics_file(state), serde_json::to_string(&stats).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    Ok(stats.boards)
}

#[tauri::command(async)]
pub fn tft_tactics_refresh(state: State<AppState>) -> Result<u32, String> {
    refresh_tactics(&state)
}

/// The ladder report for a patch (newest when empty, "all" for every
/// patch), made again only when the pool, the comps or the patch changed.
/// Without enough boards of the player's own collection, tactics.tools'
/// public stats stand in (when that is turned on).
pub fn ladder_report(state: &AppState, patch: Option<&str>) -> tft::meta::Report {
    let data = tft_dataset(state).unwrap_or_default();
    let (n, last) = with_pool(state, |p| (p.len(), p.iter().map(|g| g.started_at).max().unwrap_or(0)));
    let tactics = if crate::current_settings(state).tft_tactics_source { read_tactics(state) } else { None };
    let key = format!("{}|{n}|{last}|{}|{}", patch.unwrap_or(""), data.fetched_at, tactics.as_ref().map_or(0, |t| t.read_at));
    if let Some((k, r)) = state.tft_meta.lock().unwrap().as_ref() {
        if *k == key {
            return r.clone();
        }
    }
    let mut r = with_pool(state, |p| tft::meta::report(p, &data, patch.filter(|p| !p.is_empty())));
    if r.boards < 200 {
        if let Some(t) = tactics.filter(|t| patch.is_none_or(|p| p.is_empty() || p == "all" || p == t.patch)) {
            r = tft::tactics::report(&t, &data);
        }
    }
    *state.tft_meta.lock().unwrap() = Some((key, r.clone()));
    r
}

/// The comps with the tiers to plan with: tftflow's, moved by ladder results
/// where there are enough of them (when that is turned on).
pub fn planning_data(state: &AppState) -> Option<tft::Dataset> {
    let data = tft_dataset(state)?;
    if !crate::current_settings(state).tft_rank_by_ladder {
        return Some(data);
    }
    let r = ladder_report(state, None);
    if r.boards < 200 {
        return Some(data);
    }
    // (With tactics.tools' few comps, the blend keeps tftflow's tiers
    // where there are few boards.)
    Some(tft::meta::with_planning_tiers(&data, &tft::meta::planning_tiers(&r)))
}

#[derive(Serialize)]
pub struct MetaView {
    report: tft::meta::Report,
    patches: Vec<String>,
    /// Boards in the pool, all patches.
    pool: usize,
    collecting: bool,
    /// When the pool was last saved, or tactics.tools last read (unix seconds).
    updated: Option<i64>,
    rank_by_ladder: bool,
}

#[tauri::command(async)]
pub fn tft_meta(state: State<AppState>, patch: Option<String>) -> MetaView {
    let report = ladder_report(&state, patch.as_deref());
    let (pool, patches) = with_pool(&state, |p| (p.len(), tft::meta::patches(p)));
    let updated = if report.source == "tactics.tools" {
        read_tactics(&state).map(|t| t.read_at)
    } else {
        std::fs::metadata(tft_pool_file(&state)).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64)
    };
    MetaView { report, patches, pool, collecting: state.tft_collecting.load(std::sync::atomic::Ordering::SeqCst), updated, rank_by_ladder: crate::current_settings(&state).tft_rank_by_ladder }
}

/// What wins inside one comp on the ladder.
#[tauri::command(async)]
pub fn tft_comp_data(state: State<AppState>, comp: u64, patch: Option<String>) -> Option<tft::meta::CompData> {
    let data = tft_dataset(&state)?;
    with_pool(&state, |p| tft::meta::comp_data(p, &data, comp, patch.as_deref().filter(|p| !p.is_empty())))
}

#[tauri::command]
pub fn tft_collect_stop(state: State<AppState>) {
    state.tft_collect_stop.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// Empty the Explorer's pool.
#[tauri::command]
pub fn tft_pool_clear(state: State<AppState>) -> Result<(), String> {
    with_pool(&state, |p| p.clear());
    save_pool(&state)
}

// ---------------------------------------------------------------- TFT streamers

fn streamers_file(state: &AppState) -> std::path::PathBuf {
    tft_dir(state).join("streamers.json")
}

fn read_streamers(state: &AppState) -> tft::streamers::Store {
    std::fs::read_to_string(streamers_file(state)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn write_streamers(state: &AppState, store: &tft::streamers::Store) -> Result<(), String> {
    std::fs::create_dir_all(tft_dir(state)).map_err(|e| e.to_string())?;
    let file = streamers_file(state);
    let tmp = file.with_extension("part");
    let text = serde_json::to_string(store).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &file)).map_err(|e| e.to_string())
}

#[derive(Serialize)]
pub struct PlayerView {
    tracked: tft::streamers::Tracked,
    games: usize,
    stats: tft::history::Stats,
    /// Most recent games first.
    recent: Vec<tft::history::TftGame>,
}

#[derive(Serialize)]
pub struct RecordingRef {
    match_id: i64,
    path: String,
    started_at: i64,
}

#[derive(Serialize)]
pub struct StreamersView {
    players: Vec<PlayerView>,
    openers: Vec<tft::streamers::OpenerRow>,
    vods: Vec<tft::streamers::VodRecord>,
    /// Riftclip's own TFT recordings, to analyse the same way.
    recordings: Vec<RecordingRef>,
    analyzing: bool,
    /// Tracked players' games are being fetched; when that last finished.
    syncing: bool,
    synced_at: Option<i64>,
    /// Stats over every tracked player (key "") and each one (by Riot ID).
    overviews: std::collections::BTreeMap<String, tft::streamers::Overview>,
    /// Patches of tracked players' games, newest first.
    patches: Vec<String>,
    trends: Option<tft::streamers::Trends>,
}

/// Tracked players with their stats, what their openers turn into, the
/// analysed VODs and the player's own TFT recordings.
#[tauri::command(async)]
pub fn tft_streamers(state: State<AppState>, patch: Option<String>) -> StreamersView {
    let store = read_streamers(&state);
    let data = tft_dataset(&state).unwrap_or_default();
    let players = store
        .tracked
        .iter()
        .map(|t| {
            let mut games = store.games.get(&t.riot_id).cloned().unwrap_or_default();
            games.iter_mut().for_each(|g| tft::history::resolve(g, &data));
            PlayerView { tracked: t.clone(), games: games.len(), stats: tft::history::stats(&games, &data), recent: games.into_iter().take(12).collect() }
        })
        .collect();
    let recordings = lib(&state)
        .and_then(|l| l.list_matches().map_err(|e| e.to_string()))
        .map(|m| m.into_iter().map(|m| m.row).filter(|m| m.game_mode == engine::TFT_MODE).filter_map(|m| Some(RecordingRef { match_id: m.id, path: m.recording_path?, started_at: m.started_at })).collect())
        .unwrap_or_default();
    StreamersView {
        openers: tft::streamers::opener_stats(&store.vods, &data),
        players,
        vods: store.vods.clone(),
        recordings,
        analyzing: state.tft_vod_running.load(std::sync::atomic::Ordering::SeqCst),
        syncing: state.tft_streamers_syncing.load(std::sync::atomic::Ordering::SeqCst),
        synced_at: store.synced_at,
        overviews: std::iter::once((String::new(), tft::streamers::overview_on(&store, None, patch.as_deref().filter(|p| !p.is_empty()), &data)))
            .chain(store.tracked.iter().map(|t| (t.riot_id.clone(), tft::streamers::overview_on(&store, Some(std::slice::from_ref(&t.riot_id)), patch.as_deref().filter(|p| !p.is_empty()), &data))))
            .collect(),
        patches: tft::streamers::patches(&store),
        trends: tft::streamers::trends(&store, &data),
    }
}

#[tauri::command]
pub fn tft_streamers_set_tracked(state: State<AppState>, tracked: Vec<tft::streamers::Tracked>) -> Result<(), String> {
    let mut store = read_streamers(&state);
    // "Name#TAG", or just the name: the tag is found on the first sync.
    store.tracked = tracked.into_iter().map(|mut t| {
        t.riot_id = t.riot_id.trim().to_string();
        t
    }).filter(|t| !t.riot_id.is_empty() && !t.riot_id.ends_with('#')).collect();
    write_streamers(&state, &store)
}

/// A tracked player's recent games from Riot's API. Every board of those
/// matches also goes into the Explorer. Returns how many games were new.
#[tauri::command(async)]
pub fn tft_streamer_sync(state: State<AppState>, riot_id: String) -> Result<usize, String> {
    sync_player(&state, &riot_id).map(|(_, n)| n)
}

/// Fetch one tracked player's new games. A player added by name alone gets
/// their tag here and keeps it. Gives the Riot ID and how many games were new.
pub fn sync_player(state: &AppState, riot_id: &str) -> Result<(String, usize), String> {
    let settings = crate::current_settings(state);
    let api = tft::riot::RiotApi::new(&settings.riot_api_key).map_err(|_| "Set your Riot API key in Settings > Teamfight Tactics first.".to_string())?;
    let store = read_streamers(state);
    let platform = store.tracked.iter().find(|t| t.riot_id == riot_id).map(|t| t.platform.clone()).filter(|p| !p.is_empty()).unwrap_or(settings.riot_platform.clone());
    let (full_id, puuid) = api.find_player(riot_id, &platform)?;
    // Saved under the full Riot ID from now on.
    if full_id != riot_id {
        let mut store = read_streamers(state);
        for t in store.tracked.iter_mut().filter(|t| t.riot_id == riot_id) {
            t.riot_id = full_id.clone();
        }
        let mut seen = std::collections::BTreeSet::new();
        store.tracked.retain(|t| seen.insert(t.riot_id.clone()));
        if let Some(g) = store.games.remove(riot_id) {
            store.games.entry(full_id.clone()).or_default().extend(g);
        }
        for r in store.vods.iter_mut().filter(|r| r.player == riot_id) {
            r.player = full_id.clone();
        }
        write_streamers(state, &store)?;
    }
    let store = read_streamers(state);
    let known: std::collections::BTreeSet<String> = store.games.get(&full_id).map(|g| g.iter().map(|g| g.id.clone()).collect()).unwrap_or_default();
    // A new player's last 60 games, then whatever is new.
    let count = if known.is_empty() { 60 } else { 20 };
    let data = tft_dataset(state).unwrap_or_default();
    let mut mine = Vec::new();
    for id in api.match_ids(&puuid, &platform, count)?.into_iter().filter(|id| !known.contains(id)) {
        let m = api.match_data(&id, &platform)?;
        mine.extend(tft::history::parse_history(&m, &puuid));
        let mut boards = tft::history::parse_all(&m);
        boards.iter_mut().for_each(|g| tft::history::resolve(g, &data));
        with_pool(state, |p| tft::explorer::add_matches(p, boards));
    }
    let _ = save_pool(state);
    // Read again: the file may have changed while the matches downloaded.
    let mut store = read_streamers(state);
    let added = tft::history::merge(store.games.entry(full_id.clone()).or_default(), mine);
    // Analysed VODs of the player find their matches now.
    let games = store.games.get(&full_id).cloned().unwrap_or_default();
    for r in store.vods.iter_mut().filter(|r| r.player == full_id) {
        tft::streamers::link_matches(r, &games, &data);
    }
    write_streamers(state, &store)?;
    Ok((full_id, added))
}

#[derive(Clone, Serialize)]
pub struct PlayersSync {
    pub done: usize,
    pub total: usize,
    pub player: String,
    pub added: usize,
    pub error: Option<String>,
    pub finished: bool,
}

/// Fetch every tracked player's new games, one after another, sending
/// progress as `tft-streamers-sync`. False when a sync is already running
/// or there is nothing to do.
pub fn sync_all(app: &AppHandle) -> bool {
    use std::sync::atomic::Ordering;
    let state = app.state::<AppState>();
    let players: Vec<String> = read_streamers(&state).tracked.into_iter().map(|t| t.riot_id).collect();
    if players.is_empty() || state.tft_streamers_syncing.swap(true, Ordering::SeqCst) {
        return false;
    }
    let total = players.len();
    let mut added_all = 0;
    for (i, p) in players.iter().enumerate() {
        let r = sync_player(&state, p);
        let (player, added, error) = match r {
            Ok((id, n)) => (id, n, None),
            Err(e) => (p.clone(), 0, Some(e)),
        };
        added_all += added;
        let key_refused = error.as_deref().is_some_and(|e| e.contains("key"));
        let _ = app.emit("tft-streamers-sync", PlayersSync { done: i + 1, total, player, added, error, finished: false });
        if key_refused {
            break;
        }
    }
    let mut store = read_streamers(&state);
    store.synced_at = Some(now_unix());
    let _ = write_streamers(&state, &store);
    state.tft_streamers_syncing.store(false, Ordering::SeqCst);
    let _ = app.emit("tft-streamers-sync", PlayersSync { done: total, total, player: String::new(), added: added_all, error: None, finished: true });
    true
}

/// Start fetching every tracked player's games in the background.
#[tauri::command]
pub fn tft_streamers_sync_all(app: AppHandle, state: State<AppState>) -> Result<(), String> {
    if crate::current_settings(&state).riot_api_key.trim().is_empty() {
        return Err("Set your Riot API key in Settings > Teamfight Tactics first.".into());
    }
    if state.tft_streamers_syncing.load(std::sync::atomic::Ordering::SeqCst) {
        return Err("Already fetching games.".into());
    }
    std::thread::spawn(move || {
        sync_all(&app);
    });
    Ok(())
}

#[derive(Clone, Serialize)]
pub struct WatchProgress {
    /// Games read so far and how many will be.
    pub game: usize,
    pub games: usize,
    pub player: String,
    /// Frames of the current game.
    pub frame: usize,
    pub frames: usize,
    pub openers: usize,
    pub error: Option<String>,
    pub finished: bool,
}

/// At most this many games are read in one go (the newest first).
const WATCH_MAX: usize = 25;

/// Watch tracked streamers' Twitch VODs for their openers: for each of their
/// Riot games that a VOD covers and that has not been read yet, read the
/// early game (stage and traits every 20 s, from about stage 1-4 until 3-2)
/// straight from the stream, and keep the opener with the game's placement.
/// Progress goes out as `tft-watch`. `only` limits it to one player.
pub fn watch_all(app: &AppHandle, only: Option<String>) -> Result<usize, String> {
    use std::sync::atomic::Ordering;
    let state = app.state::<AppState>();
    let settings = crate::current_settings(&state);
    let tool = settings.tft_stream_tool.trim().trim_matches('"').to_string();
    if tool.is_empty() {
        return Err("Choose yt-dlp or streamlink in Settings > Teamfight Tactics to watch VODs.".into());
    }
    let ffmpeg = Ffmpeg::locate(settings.ffmpeg_path.as_deref());
    if !ffmpeg.is_available() {
        return Err("ffmpeg was not found (Settings > Hotkey and tools).".into());
    }
    let data = tft_dataset(&state).ok_or("Open TFT lines once so the comps are loaded.")?;
    // Without a Twitch application, VODs are listed with yt-dlp; without
    // Riot games, games are found on screen (see `watch_keyless`).
    let twitch = tft::twitch::Twitch::new(&settings.twitch_client_id, &settings.twitch_client_secret).ok();
    if state.tft_vod_running.swap(true, Ordering::SeqCst) {
        return Err("A video is already being read.".into());
    }
    state.tft_vod_stop.store(false, Ordering::SeqCst);
    let send = |p: WatchProgress| {
        let _ = app.emit("tft-watch", p);
    };
    let result = (|| -> Result<usize, String> {
        let mut ocr = FrameOcr(recorder::screen_text::ScreenText::new().map_err(|e| format!("text recognition is not available: {e}"))?);
        let r = |a: [f32; 4]| (a[0], a[1], a[2], a[3]);
        let layout = tft::vod::VodLayout { stage: r(settings.tft_vod_stage), traits: r(settings.tft_vod_traits), level: r(settings.tft_vod_level), placement: r(settings.tft_vod_placement), streak: r(settings.tft_vod_streak), gold: r(settings.tft_vod_gold) };
        let analysis = tft::packages::analyze(&data, &read_tft_edits(&state));
        // What to read: (player, VOD, Riot game, seconds into the VOD).
        let store = read_streamers(&state);
        let done = tft::streamers::watched(&store);
        let mut todo = Vec::new();
        let mut keyless: Vec<(String, tft::twitch::Vod)> = Vec::new();
        let tool_path = std::path::Path::new(&tool);
        for t in store.tracked.iter().filter(|t| !t.twitch.trim().is_empty() && only.as_ref().is_none_or(|o| *o == t.riot_id)) {
            let games = store.games.get(&t.riot_id).cloned().unwrap_or_default();
            let Some(twitch) = twitch.as_ref().filter(|_| !games.is_empty()) else {
                // No Riot games or no Twitch application: whole VODs, read on screen.
                match tft::twitch::vods_with_tool(tool_path, &t.twitch) {
                    Ok(v) => {
                        let read: std::collections::BTreeSet<&str> = store.vods.iter().filter(|r| r.scanned || !r.games.is_empty()).map(|r| r.source.as_str()).collect();
                        keyless.extend(v.into_iter().filter(|v| !read.contains(v.url.as_str())).take(2).map(|v| (t.riot_id.clone(), v)));
                    }
                    Err(e) => send(WatchProgress { game: 0, games: 0, player: t.riot_id.clone(), frame: 0, frames: 0, openers: 0, error: Some(e), finished: false }),
                }
                continue;
            };
            let mut vods = match twitch.vods(&t.twitch) {
                Ok(v) => v,
                Err(e) => {
                    send(WatchProgress { game: 0, games: 0, player: t.riot_id.clone(), frame: 0, frames: 0, openers: 0, error: Some(e), finished: false });
                    continue;
                }
            };
            tft::twitch::place_games(&mut vods, &games);
            for v in vods {
                for (id, at) in &v.games {
                    if let Some(g) = games.iter().find(|g| &g.id == id).filter(|_| !done.contains(id)) {
                        todo.push((t.riot_id.clone(), v.clone(), g.clone(), *at));
                    }
                }
            }
        }
        todo.sort_by(|a, b| b.2.started_at.cmp(&a.2.started_at));
        todo.truncate(WATCH_MAX);
        let total = todo.len();
        let mut openers = 0;
        let mut urls: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        for (i, (player, vod, game, at)) in todo.into_iter().enumerate() {
            if state.tft_vod_stop.load(Ordering::SeqCst) {
                break;
            }
            let url = match urls.get(&vod.url) {
                Some(u) => u.clone(),
                None => {
                    let u = tft::vod::stream_url(std::path::Path::new(&tool), &vod.url)?;
                    urls.insert(vod.url.clone(), u.clone());
                    u
                }
            };
            // The game starts at `at` (plus any stream delay); stage 2-1 is
            // a few minutes in and 3-2 about a quarter of an hour.
            let mut last = std::time::Instant::now();
            let obs = tft::vod::watch_window(ffmpeg.path(), &url, at + 120.0, (at + 18.0 * 60.0).min(vod.duration), 20.0, (3, 2), &layout, &mut ocr, &data, &mut |frame, frames| {
                if last.elapsed().as_millis() > 400 {
                    last = std::time::Instant::now();
                    send(WatchProgress { game: i, games: total, player: player.clone(), frame, frames, openers, error: None, finished: false });
                }
                !state.tft_vod_stop.load(Ordering::SeqCst)
            });
            let obs = match obs {
                Ok(o) => o,
                Err(e) if e == "stopped" => break,
                Err(e) => {
                    send(WatchProgress { game: i + 1, games: total, player: player.clone(), frame: 0, frames: 0, openers, error: Some(e), finished: false });
                    continue;
                }
            };
            let mut g = tft::streamers::summarize(&obs, &data, Some(&analysis));
            g.placement = Some(game.placement).filter(|p| *p > 0);
            g.match_id = Some(game.id.clone());
            if let Some(c) = tft::history::closest_comp(&game, &data) {
                g.final_comp = Some(c);
            }
            if g.opener.is_some() || !g.opener_traits.is_empty() {
                openers += 1;
            }
            // Saved game by game, so a stop keeps what was read.
            let mut store = read_streamers(&state);
            let pos = store.vods.iter().position(|r| r.source == vod.url).unwrap_or_else(|| {
                store.vods.insert(0, tft::streamers::VodRecord { player: player.clone(), source: vod.url.clone(), started_at: Some(vod.started_at), analyzed_at: now_unix(), games: Vec::new(), scanned: false });
                0
            });
            let rec = &mut store.vods[pos];
            rec.analyzed_at = now_unix();
            rec.games.push(g);
            rec.games.sort_by(|a, b| a.start.total_cmp(&b.start));
            write_streamers(&state, &store)?;
        }
        // Whole VODs without Riot's data, two per player at most per run (the
        // newest first): a sparse pass finds the games, then each one's early
        // game is read as above and its placement from the end-of-game banner.
        keyless.sort_by(|a, b| b.1.started_at.cmp(&a.1.started_at));
        for (vi, (player, vod)) in keyless.into_iter().enumerate() {
            if state.tft_vod_stop.load(Ordering::SeqCst) {
                break;
            }
            let url = match tft::vod::stream_url(tool_path, &vod.url) {
                Ok(u) => u,
                Err(e) => {
                    send(WatchProgress { game: 0, games: 0, player: player.clone(), frame: 0, frames: 0, openers, error: Some(e), finished: false });
                    continue;
                }
            };
            let duration = if vod.duration > 0.0 { vod.duration } else { tft::vod::probe(ffmpeg.path(), std::path::Path::new(&url)).map(|p| p.0).unwrap_or(0.0) };
            let mut last = std::time::Instant::now();
            let found = tft::vod::scan_games(ffmpeg.path(), &url, 0.0, duration, 90.0, &layout, &mut ocr, &mut |t, total| {
                if last.elapsed().as_millis() > 600 {
                    last = std::time::Instant::now();
                    send(WatchProgress { game: vi, games: 0, player: format!("{player}: finding games"), frame: (t / 90.0) as usize, frames: (total / 90.0) as usize, openers, error: None, finished: false });
                }
                !state.tft_vod_stop.load(Ordering::SeqCst)
            });
            let found = match found {
                Ok(f) => f,
                Err(e) if e == "stopped" => break,
                Err(e) => {
                    send(WatchProgress { game: 0, games: 0, player: player.clone(), frame: 0, frames: 0, openers, error: Some(e), finished: false });
                    continue;
                }
            };
            let total = found.len();
            for (gi, (start, end)) in found.into_iter().enumerate() {
                if state.tft_vod_stop.load(Ordering::SeqCst) {
                    break;
                }
                let mut last = std::time::Instant::now();
                let obs = tft::vod::watch_window(ffmpeg.path(), &url, (start - 60.0).max(0.0), (start + 18.0 * 60.0).min(end + 60.0), 20.0, (3, 2), &layout, &mut ocr, &data, &mut |frame, frames| {
                    if last.elapsed().as_millis() > 400 {
                        last = std::time::Instant::now();
                        send(WatchProgress { game: gi, games: total, player: player.clone(), frame, frames, openers, error: None, finished: false });
                    }
                    !state.tft_vod_stop.load(Ordering::SeqCst)
                });
                let Ok(obs) = obs else { continue };
                let mut g = tft::streamers::summarize(&obs, &data, Some(&analysis));
                g.placement = tft::vod::read_placement(ffmpeg.path(), &url, end, 150.0, &layout, &mut ocr);
                g.end = end;
                if g.opener.is_some() || !g.opener_traits.is_empty() {
                    openers += 1;
                }
                let mut store = read_streamers(&state);
                let pos = store.vods.iter().position(|r| r.source == vod.url).unwrap_or_else(|| {
                    store.vods.insert(0, tft::streamers::VodRecord { player: player.clone(), source: vod.url.clone(), started_at: Some(vod.started_at).filter(|t| *t > 0), analyzed_at: now_unix(), games: Vec::new(), scanned: false });
                    0
                });
                store.vods[pos].games.push(g);
                store.vods[pos].analyzed_at = now_unix();
                write_streamers(&state, &store)?;
            }
            // Done with this VOD (even with no games in it).
            let mut store = read_streamers(&state);
            match store.vods.iter_mut().find(|r| r.source == vod.url) {
                Some(r) => r.scanned = true,
                None => store.vods.insert(0, tft::streamers::VodRecord { player: player.clone(), source: vod.url.clone(), started_at: Some(vod.started_at).filter(|t| *t > 0), analyzed_at: now_unix(), games: Vec::new(), scanned: true }),
            }
            write_streamers(&state, &store)?;
        }
        Ok(openers)
    })();
    state.tft_vod_running.store(false, Ordering::SeqCst);
    match &result {
        Ok(n) => send(WatchProgress { game: 0, games: 0, player: String::new(), frame: 0, frames: 0, openers: *n, error: None, finished: true }),
        Err(e) => send(WatchProgress { game: 0, games: 0, player: String::new(), frame: 0, frames: 0, openers: 0, error: Some(e.clone()), finished: true }),
    }
    result
}

/// Start watching tracked streamers' VODs (all, or one player) in the
/// background.
#[tauri::command]
pub fn tft_streamers_watch(app: AppHandle, state: State<AppState>, riot_id: Option<String>) -> Result<(), String> {
    if state.tft_vod_running.load(std::sync::atomic::Ordering::SeqCst) {
        return Err("A video is already being read.".into());
    }
    std::thread::spawn(move || {
        let _ = watch_all(&app, riot_id);
    });
    Ok(())
}

/// Track the built-in list of top streamers (those not tracked already).
#[tauri::command]
pub fn tft_streamers_add_top(state: State<AppState>) -> Result<usize, String> {
    let mut store = read_streamers(&state);
    let have = |name: &str, store: &tft::streamers::Store| store.tracked.iter().any(|t| t.riot_id.split('#').next().unwrap_or("").eq_ignore_ascii_case(name));
    let mut n = 0;
    for (name, platform, twitch) in tft::streamers::TOP_STREAMERS {
        if !have(name, &store) {
            store.tracked.push(tft::streamers::Tracked { riot_id: name.to_string(), platform: platform.to_string(), twitch: twitch.to_string() });
            n += 1;
        }
    }
    write_streamers(&state, &store)?;
    Ok(n)
}

/// Reads video frames with Windows' text recognition.
struct FrameOcr(recorder::screen_text::ScreenText);

impl tft::vod::Ocr for FrameOcr {
    fn text(&mut self, bgra: &[u8], width: u32, height: u32) -> Result<String, String> {
        self.0.read_pixels(bgra, width, height).map_err(|e| e.to_string())
    }
}

#[derive(Clone, Serialize)]
struct VodProgress {
    done: f64,
    total: f64,
    finished: bool,
    games: usize,
    error: Option<String>,
}

/// Read a video (a VOD file or a recording) in the background: its games,
/// openers and what they became. `player` is whose games they are (Riot ID)
/// and `started_at` when the video starts (unix seconds), to find the Riot
/// matches. Progress is sent as `tft-vod`.
#[tauri::command]
pub fn tft_vod_analyze(app: AppHandle, state: State<AppState>, path: String, player: String, started_at: Option<i64>, every: f64) -> Result<(), String> {
    use std::sync::atomic::Ordering;
    let file = std::path::PathBuf::from(path.trim().trim_matches('"'));
    if !file.is_file() {
        return Err(format!("{} is not a file", file.display()));
    }
    if state.tft_vod_running.swap(true, Ordering::SeqCst) {
        return Err("A video is already being read.".into());
    }
    state.tft_vod_stop.store(false, Ordering::SeqCst);
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        let send = |p: VodProgress| {
            let _ = app.emit("tft-vod", p);
        };
        let mut last = std::time::Instant::now();
        let result = read_video(&state, &file, &player, started_at, every, &mut |done, total| {
            if last.elapsed().as_millis() > 400 {
                last = std::time::Instant::now();
                send(VodProgress { done, total, finished: false, games: 0, error: None });
            }
        });
        state.tft_vod_running.store(false, Ordering::SeqCst);
        match result {
            Ok(games) => send(VodProgress { done: 1.0, total: 1.0, finished: true, games, error: None }),
            Err(e) => send(VodProgress { done: 0.0, total: 0.0, finished: true, games: 0, error: Some(e) }),
        }
    });
    Ok(())
}

/// Read a video file into a VOD record of `player`'s games (kept in the
/// streamers store, replacing an earlier read of the same file). Stops when
/// `tft_vod_stop` is set. Gives how many games it found.
pub fn read_video(state: &AppState, file: &std::path::Path, player: &str, started_at: Option<i64>, every: f64, progress: &mut dyn FnMut(f64, f64)) -> Result<usize, String> {
    use std::sync::atomic::Ordering;
    let settings = crate::current_settings(state);
    let ffmpeg = Ffmpeg::locate(settings.ffmpeg_path.as_deref());
    if !ffmpeg.is_available() {
        return Err("ffmpeg was not found (Settings > Hotkey and tools).".into());
    }
    let data = tft_dataset(state).ok_or("Open TFT lines once so the comps are loaded.")?;
    let mut ocr = FrameOcr(recorder::screen_text::ScreenText::new().map_err(|e| format!("text recognition is not available: {e}"))?);
    let r = |a: [f32; 4]| (a[0], a[1], a[2], a[3]);
    let layout = tft::vod::VodLayout { stage: r(settings.tft_vod_stage), traits: r(settings.tft_vod_traits), level: r(settings.tft_vod_level), placement: r(settings.tft_vod_placement), streak: r(settings.tft_vod_streak), gold: r(settings.tft_vod_gold) };
    let obs = tft::vod::analyze(ffmpeg.path(), file, every, &layout, &mut ocr, &data, &mut |done, total| {
        progress(done, total);
        !state.tft_vod_stop.load(Ordering::SeqCst)
    })?;
    let analysis = tft::packages::analyze(&data, &read_tft_edits(state));
    let games: Vec<tft::streamers::VodGame> = tft::streamers::split_games(&obs).iter().map(|g| tft::streamers::summarize(g, &data, Some(&analysis))).collect();
    let n = games.len();
    let mut store = read_streamers(state);
    let mut record = tft::streamers::VodRecord { player: player.trim().to_string(), source: file.display().to_string(), started_at, analyzed_at: now_unix(), games, scanned: true };
    if let Some(matches) = store.games.get(&record.player) {
        tft::streamers::link_matches(&mut record, matches, &data);
    } else if record.player == settings.riot_id {
        tft::streamers::link_matches(&mut record, &read_tft_history(state), &data);
    }
    store.vods.retain(|v| v.source != record.source);
    store.vods.insert(0, record);
    write_streamers(state, &store)?;
    Ok(n)
}

/// Read the player's own TFT recordings that have not been read yet (newest
/// first, up to `max`), for the post-game review. Skipped while another
/// video is being read. Gives how many were read.
pub fn read_own_recordings(state: &AppState, max: usize) -> usize {
    use std::sync::atomic::Ordering;
    let settings = crate::current_settings(state);
    if settings.riot_id.trim().is_empty() || tft_dataset(state).is_none() {
        return 0;
    }
    let done: std::collections::BTreeSet<String> = read_streamers(state).vods.into_iter().map(|v| v.source).collect();
    let mut todo: Vec<(std::path::PathBuf, i64)> = lib(state)
        .and_then(|l| l.list_matches().map_err(|e| e.to_string()))
        .map(|m| m.into_iter().map(|m| m.row).filter(|m| m.game_mode == engine::TFT_MODE).filter_map(|m| Some((std::path::PathBuf::from(m.recording_path?), m.started_at))).collect())
        .unwrap_or_default();
    todo.retain(|(p, _)| p.is_file() && !done.contains(&p.display().to_string()));
    todo.sort_by(|a, b| b.1.cmp(&a.1));
    let mut n = 0;
    for (file, started) in todo.into_iter().take(max) {
        if state.tft_vod_running.swap(true, Ordering::SeqCst) {
            break;
        }
        state.tft_vod_stop.store(false, Ordering::SeqCst);
        let r = read_video(state, &file, &settings.riot_id, Some(started), 6.0, &mut |_, _| {});
        state.tft_vod_running.store(false, Ordering::SeqCst);
        match r {
            Ok(_) => n += 1,
            Err(e) => {
                crate::log(&state.base_dir, &format!("reading {}: {e}", file.display()));
                break;
            }
        }
    }
    n
}

// ---------------------------------------------------------------- TFT plan, advice, review

/// Stage 1: units to hold for the components (and items) entered, and what
/// each component that could drop would change.
#[tauri::command(async)]
pub fn tft_hold_plan(state: State<AppState>, inventory: tft::Inventory) -> Result<tft::plan::HoldPlan, String> {
    let data = planning_data(&state).ok_or("No comps loaded.")?;
    Ok(tft::plan::hold_plan(&data, &inventory))
}

/// What tracked players did from boards like the units entered.
#[tauri::command(async)]
pub fn tft_pro_advice(state: State<AppState>, units: Vec<String>) -> Result<tft::streamers::ProAdvice, String> {
    let data = tft_dataset(&state).ok_or("No comps loaded.")?;
    Ok(tft::streamers::pro_advice(&read_streamers(&state), &units, &data))
}

fn lp_file(state: &AppState) -> std::path::PathBuf {
    tft_dir(state).join("lp.json")
}

fn read_lp(state: &AppState) -> Vec<tft::review::LpSnapshot> {
    std::fs::read_to_string(lp_file(state)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Keep the player's rank now (from Riot's API), when it changed.
fn snapshot_lp(state: &AppState, api: &tft::riot::RiotApi, puuid: &str, platform: &str) -> Result<(), String> {
    let Some((tier, division, lp)) = api.rank(puuid, platform)? else { return Ok(()) };
    let mut snaps = read_lp(state);
    let now = tft::review::LpSnapshot { at: now_unix(), tier, division, lp };
    // One after each game (not twice within minutes for the same rank).
    if snaps.last().is_some_and(|s| s.value() == now.value() && now.at - s.at < 600) {
        return Ok(());
    }
    snaps.push(now);
    std::fs::create_dir_all(tft_dir(state)).map_err(|e| e.to_string())?;
    std::fs::write(lp_file(state), serde_json::to_string(&snaps).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

#[derive(Serialize)]
pub struct ReviewView {
    review: tft::review::Review,
    sessions: Vec<tft::review::Session>,
    lp: Vec<tft::review::LpSnapshot>,
    tilt: Option<String>,
    patches: Vec<String>,
    patch: Option<String>,
    /// Game id -> recorded match id.
    recordings: std::collections::BTreeMap<String, i64>,
    /// Own recordings not read yet.
    unread: usize,
}

/// The player's games reviewed against tracked players (on `patch`; the
/// newest when not given, "all" for every patch), with sessions and LP.
#[tauri::command(async)]
pub fn tft_review(state: State<AppState>, patch: Option<String>) -> Result<ReviewView, String> {
    let data = tft_dataset(&state).unwrap_or_default();
    let settings = crate::current_settings(&state);
    let store = read_streamers(&state);
    let history = tft_history_view(&state);
    let mut patches = tft::streamers::patches(&store);
    for g in &history.games {
        if !g.patch.is_empty() && !patches.contains(&g.patch) {
            patches.push(g.patch.clone());
        }
    }
    patches.sort_by(|a, b| {
        let v = |p: &str| p.split('.').map(|x| x.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>();
        v(b).cmp(&v(a))
    });
    let patch = match patch.as_deref() {
        Some("all") => None,
        Some(p) if !p.is_empty() => Some(p.to_string()),
        _ => patches.first().cloned(),
    };
    let ladder = ladder_report(&state, patch.as_deref().or(Some("all")));
    let review = tft::review::review(&store, &settings.riot_id, &history.games, patch.as_deref(), &data, Some(&ladder).filter(|r| r.boards >= 200));
    let lp = read_lp(&state);
    let sessions = tft::review::sessions(&history.games, &lp);
    let tilt = tft::review::tilt(&sessions, now_unix(), 3);
    let read: std::collections::BTreeSet<String> = store.vods.iter().map(|v| v.source.clone()).collect();
    let unread = lib(&state)
        .and_then(|l| l.list_matches().map_err(|e| e.to_string()))
        .map(|m| m.into_iter().map(|m| m.row).filter(|m| m.game_mode == engine::TFT_MODE).filter_map(|m| m.recording_path).filter(|p| std::path::Path::new(p).is_file() && !read.contains(p)).count())
        .unwrap_or(0);
    Ok(ReviewView { review, sessions, lp, tilt, patches, patch, recordings: history.recordings, unread })
}

/// Read the player's unread TFT recordings now, in the background
/// (progress as `tft-review`).
#[tauri::command]
pub fn tft_review_read(app: AppHandle) {
    std::thread::spawn(move || {
        let n = read_own_recordings(&app.state::<AppState>(), 20);
        let _ = app.emit("tft-review", n);
    });
}

/// Trends among tracked players between the newest two patches.
#[tauri::command(async)]
pub fn tft_trends(state: State<AppState>) -> Option<tft::streamers::Trends> {
    let data = tft_dataset(&state).unwrap_or_default();
    tft::streamers::trends(&read_streamers(&state), &data)
}

/// After a TFT game: sessions, and a nudge after a run of bottom-four games.
pub fn after_tft_game(app: &AppHandle) {
    let state = app.state::<AppState>();
    let lp = read_lp(&state);
    let sessions = tft::review::sessions(&read_tft_history(&state), &lp);
    if let Some(msg) = tft::review::tilt(&sessions, now_unix(), 3) {
        let _ = app.emit("tft-tilt", msg);
    }
}

#[tauri::command]
pub fn tft_vod_stop(state: State<AppState>) {
    state.tft_vod_stop.store(true, std::sync::atomic::Ordering::SeqCst);
}

#[tauri::command]
pub fn tft_vod_delete(state: State<AppState>, source: String) -> Result<(), String> {
    let mut store = read_streamers(&state);
    store.vods.retain(|v| v.source != source);
    write_streamers(&state, &store)
}

/// A tracked player's Twitch VODs (Twitch's official API), with their games
/// placed inside them.
#[tauri::command(async)]
pub fn tft_twitch_vods(state: State<AppState>, riot_id: String) -> Result<Vec<tft::twitch::Vod>, String> {
    let settings = crate::current_settings(&state);
    let store = read_streamers(&state);
    let tracked = store.tracked.iter().find(|t| t.riot_id == riot_id).ok_or("Not a tracked player.")?;
    if tracked.twitch.trim().is_empty() {
        return Err("Add the player's Twitch channel first.".into());
    }
    let twitch = tft::twitch::Twitch::new(&settings.twitch_client_id, &settings.twitch_client_secret)?;
    let mut vods = twitch.vods(&tracked.twitch)?;
    tft::twitch::place_games(&mut vods, store.games.get(&riot_id).map(Vec::as_slice).unwrap_or_default());
    Ok(vods)
}

// ---- online match history

#[derive(Serialize)]
pub struct CloudInfo {
    signed_in: bool,
    email: String,
    /// Matches uploaded so far.
    uploaded: usize,
    #[serde(flatten)]
    status: crate::cloud_sync::CloudStatus,
}

#[tauri::command]
pub fn cloud_status(state: State<AppState>) -> Result<CloudInfo, String> {
    let lib = lib(&state)?;
    let session = cloud::load_session(&lib);
    let mut status = state.cloud.status.lock().unwrap().clone();
    if let Ok(clips) = lib.cloud_clips() {
        status.clips_online = clips.len();
        status.clips_bytes = clips.values().map(|c| c.2).sum();
    }
    Ok(CloudInfo {
        signed_in: session.is_some(),
        email: session.map(|s| s.email).unwrap_or_default(),
        uploaded: lib.cloud_synced().map(|m| m.len()).unwrap_or(0),
        status,
    })
}

/// Email a sign-in code. Stores the project URL and key in the settings.
#[tauri::command(async)]
pub fn cloud_send_code(state: State<AppState>, url: String, anon_key: String, email: String) -> Result<(), String> {
    let config = cloud::Config::new(&url, &anon_key).map_err(|e| e.to_string())?;
    let lib = lib(&state)?;
    let mut settings = lib.settings().map_err(|e| e.to_string())?;
    settings.cloud.url = config.url.clone();
    settings.cloud.anon_key = config.anon_key.clone();
    lib.save_settings(&settings).map_err(|e| e.to_string())?;
    cloud::Client::new(config).and_then(|c| c.send_code(&email)).map_err(|e| e.to_string())
}

/// Sign in with email and password (set on the website), then upload the
/// library. Stores the project URL and key in the settings.
#[tauri::command(async)]
pub fn cloud_sign_in(state: State<AppState>, url: String, anon_key: String, email: String, password: String) -> Result<(), String> {
    let config = cloud::Config::new(&url, &anon_key).map_err(|e| e.to_string())?;
    let lib = lib(&state)?;
    let mut settings = lib.settings().map_err(|e| e.to_string())?;
    settings.cloud.url = config.url.clone();
    settings.cloud.anon_key = config.anon_key.clone();
    lib.save_settings(&settings).map_err(|e| e.to_string())?;
    let session = cloud::Client::new(config).and_then(|c| c.sign_in_password(&email, &password)).map_err(|e| e.to_string())?;
    signed_in(&state, &lib, session)
}

fn signed_in(state: &AppState, lib: &Library, session: cloud::Session) -> Result<(), String> {
    // Another account (or project) holds none of what was uploaded before.
    if cloud::load_session(lib).is_none_or(|old| old.user_id != session.user_id) {
        lib.clear_cloud_synced().map_err(|e| e.to_string())?;
    }
    cloud::save_session(lib, &session).map_err(|e| e.to_string())?;
    crate::log(&state.base_dir, "online history: signed in");
    state.cloud.upload(false);
    Ok(())
}

/// Sign in with the emailed code, then upload the library.
#[tauri::command(async)]
pub fn cloud_verify(state: State<AppState>, email: String, code: String) -> Result<(), String> {
    let lib = lib(&state)?;
    let settings = lib.settings().map_err(|e| e.to_string())?;
    let client = cloud::Config::new(&settings.cloud.url, &settings.cloud.anon_key).and_then(cloud::Client::new).map_err(|e| e.to_string())?;
    let session = client.verify(&email, &code).map_err(|e| e.to_string())?;
    signed_in(&state, &lib, session)
}

/// Upload changes now, or every match again with `full`.
#[tauri::command]
pub fn cloud_upload(state: State<AppState>, full: bool) {
    state.cloud.upload(full);
}

#[tauri::command]
pub fn cloud_stop(state: State<AppState>) {
    state.cloud.stop.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Sign out here. What was uploaded stays online.
#[tauri::command]
pub fn cloud_sign_out(state: State<AppState>) -> Result<(), String> {
    state.cloud.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    cloud::sign_out(&lib(&state)?).map_err(|e| e.to_string())?;
    crate::log(&state.base_dir, "online history: signed out");
    Ok(())
}

/// Every match with the facts the analytics page works from.
#[tauri::command(async)]
pub fn insight_matches(state: State<AppState>) -> Result<Vec<library::insights::InsightMatch>, String> {
    library::insights::all(&lib(&state)?).map_err(|e| e.to_string())
}

/// Cut every clip again from its match's recording, where that is still kept,
/// so its sound is in step with the picture (older cuts could be up to a
/// second apart). Reports progress as "recut-progress".
#[tauri::command(async)]
pub fn recut_clips(app: AppHandle, state: State<AppState>) -> Result<manage::RecutReport, String> {
    let lib = lib(&state)?;
    let settings = lib.settings().map_err(|e| e.to_string())?;
    let ffmpeg = Ffmpeg::locate(settings.ffmpeg_path.as_deref());
    if !ffmpeg.is_available() {
        return Err("ffmpeg was not found (see Settings › Hotkey and tools).".into());
    }
    let recording = state.status.lock().unwrap().match_id;
    let report = manage::recut_clips(&lib, &ffmpeg, recording, &settings.audio, &mut |done, total| {
        let _ = app.emit("recut-progress", (done, total));
    })?;
    state.cloud.kick();
    crate::log(&state.base_dir, &format!("clips cut again: {} done, {} without a recording, {} failed", report.recut, report.no_recording, report.failed.len()));
    for f in report.failed.iter().take(20) {
        crate::log(&state.base_dir, &format!("  not cut again: {f}"));
    }
    Ok(report)
}

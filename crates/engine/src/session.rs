use crate::naming::{matches_dir, path_string, timestamp};
use crate::post::PostJob;
use league::ranks::RankedPlayer;
use league::{classify, AllGameData, EventTracker, EventType, GameEvent, Involvement, Roster, TimeMap};
use library::{AppSettings, Library, MatchRow, NewEvent, NewMatch, PlayerRow};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Starts recordings. Implemented by the real recorder and by test fakes.
pub trait RecorderBackend {
    fn start(&mut self, output: &Path, settings: &AppSettings) -> Result<Box<dyn ActiveRecording>, String>;
}

pub trait ActiveRecording {
    /// Seconds since the recording began.
    fn elapsed(&self) -> f64;
    /// False once the captured window is gone.
    fn is_running(&self) -> bool;
    /// Finish the file; returns its length in seconds and, optionally, a
    /// note for the log (e.g. how the audio was kept in step).
    fn stop(self: Box<Self>) -> Result<Stopped, String>;
}

#[derive(Debug, Clone, Default)]
pub struct Stopped {
    pub duration: f64,
    pub note: Option<String>,
    /// What each audio track of the file holds (see `library::audiomix`).
    pub audio_tracks: Vec<String>,
}

/// Stand-in clock used when recording is off or failed to start, so events
/// still get a consistent timeline.
struct NoRecording(Instant);

impl ActiveRecording for NoRecording {
    fn elapsed(&self) -> f64 {
        self.0.elapsed().as_secs_f64()
    }
    fn is_running(&self) -> bool {
        true
    }
    fn stop(self: Box<Self>) -> Result<Stopped, String> {
        Ok(Stopped { duration: self.0.elapsed().as_secs_f64(), note: None, audio_tracks: Vec::new() })
    }
}

/// Things the engine reports back from `tick`.
#[derive(Debug)]
pub enum Notice {
    MatchStarted { match_id: i64, champion: String, recording: bool },
    /// Recording was wanted but could not start; the match is still tracked.
    RecordingFailed(String),
    Event { rec_time: f64, event: GameEvent },
    /// The match is over. Run the job (off the polling thread) to finish the files.
    MatchFinished(PostJob),
    Error(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Idle,
    InGame { match_id: i64, recording: bool, elapsed: f64 },
}

struct Session {
    match_id: i64,
    started_at: i64,
    stem: String,
    recording: Box<dyn ActiveRecording>,
    /// The raw file being written, if recording is on.
    raw_path: Option<PathBuf>,
    timemap: TimeMap,
    tracker: EventTracker,
    last_data: AllGameData,
    result: &'static str,
    /// Recording time at which the game reported it was over.
    game_end_at: Option<f64>,
    /// Recording time of the last stored gold sample.
    last_gold_at: Option<f64>,
    /// When the game was rejoined after it closed (e.g. a crash), the same
    /// match continues: this is the length of what was already recorded,
    /// added to every time of this part.
    offset: f64,
    /// Game clock when this part began; earlier events were already handled
    /// (or happened while the game was closed) and are not announced again.
    resumed_at_game_time: Option<f64>,
    /// Added to the game's event ids in a rejoined part (they may start over).
    id_shift: i64,
    /// A Teamfight Tactics game: tracked without reading the game.
    tft: bool,
}

impl Session {
    /// Seconds into the match's recording (all parts).
    fn now(&self) -> f64 {
        self.offset + self.recording.elapsed()
    }
}

/// A game rejoined within this long of the previous part ending continues it.
const REJOIN_WINDOW_SECS: i64 = 30 * 60;

/// The game mode stored for Teamfight Tactics matches (as the client names it).
pub const TFT_MODE: &str = "TFT";

/// How long to keep recording after the game reports its end (nexus explosion).
const END_GRACE_SECS: f64 = 8.0;

pub struct Engine {
    lib: Library,
    backend: Box<dyn RecorderBackend>,
    base_dir: PathBuf,
    settings: AppSettings,
    session: Option<Session>,
    /// After a match ends, wait for the game process to exit before starting
    /// another one (the API keeps answering on the end-of-game screen).
    await_exit: bool,
    /// Ranks and queue from the League client for the current (or upcoming) match.
    ranks: Vec<RankedPlayer>,
    queue: String,
    region: String,
}

impl Engine {
    pub fn new(lib: Library, backend: Box<dyn RecorderBackend>, base_dir: PathBuf) -> library::Result<Self> {
        let settings = lib.settings()?;
        Ok(Engine { lib, backend, base_dir, settings, session: None, await_exit: false, ranks: Vec::new(), queue: String::new(), region: String::new() })
    }

    pub fn library(&self) -> &Library {
        &self.lib
    }

    pub fn library_mut(&mut self) -> &mut Library {
        &mut self.lib
    }

    pub fn settings(&self) -> &AppSettings {
        &self.settings
    }

    /// Re-read settings from the database (they apply from the next match).
    pub fn reload_settings(&mut self) -> library::Result<()> {
        self.settings = self.lib.settings()?;
        Ok(())
    }

    pub fn status(&self) -> Status {
        match &self.session {
            None => Status::Idle,
            Some(s) => Status::InGame {
                match_id: s.match_id,
                recording: s.raw_path.is_some(),
                elapsed: s.now(),
            },
        }
    }

    /// Hand over what the League client reported for this game: ranks and the
    /// queue name. May arrive before or during the match; it is stored with
    /// the match and forgotten when the match ends.
    pub fn set_client_info(&mut self, ranks: Vec<RankedPlayer>, queue: String, region: String) -> library::Result<()> {
        self.ranks = ranks;
        self.queue = queue;
        self.region = region;
        if let Some(s) = &self.session {
            self.lib.set_players(s.match_id, &player_rows(&s.last_data, &self.ranks))?;
            self.store_client_info(s.match_id)?;
        }
        Ok(())
    }

    fn store_client_info(&self, match_id: i64) -> library::Result<()> {
        if !self.queue.is_empty() {
            self.lib.set_match_queue(match_id, &self.queue)?;
        }
        if !self.region.is_empty() {
            self.lib.set_match_region(match_id, &self.region)?;
        }
        Ok(())
    }

    /// The file being recorded and how far into that file the recording is,
    /// while a match is being recorded.
    pub fn recording_file(&self) -> Option<(PathBuf, f64)> {
        let s = self.session.as_ref()?;
        Some((s.raw_path.clone()?, s.recording.elapsed()))
    }

    /// Match time at the start of the file being recorded: 0, or the length
    /// of the earlier part when the game was rejoined.
    pub fn recording_offset(&self) -> f64 {
        self.session.as_ref().map_or(0.0, |s| s.offset)
    }

    /// Store the gold lead for the chart, at most every few seconds. Games
    /// without opponents (Practice Tool) have no lead to store.
    pub fn record_gold(&mut self, report: &league::GoldReport) {
        const EVERY_SECS: f64 = 5.0;
        let Some(s) = self.session.as_mut() else { return };
        if report.enemy_total == 0 && report.lanes.is_empty() {
            return;
        }
        let now = s.now();
        if s.last_gold_at.is_some_and(|t| now - t < EVERY_SECS) {
            return;
        }
        let lane = my_lane_diff(&s.last_data, report);
        if self.lib.insert_gold_sample_with_lane(s.match_id, now, s.last_data.game_data.game_time, report.diff, lane).is_ok() {
            s.last_gold_at = Some(now);
        }
    }

    /// The most recent game state, for the overlay.
    pub fn live(&self) -> Option<&AllGameData> {
        self.session.as_ref().map(|s| &s.last_data)
    }

    /// Advance the engine. Call about once a second with whether the game
    /// process exists and, if the live API answered, its data.
    pub fn tick(&mut self, game_running: bool, live: Option<&AllGameData>, now_unix: i64) -> Vec<Notice> {
        let mut notices = Vec::new();
        if !game_running {
            self.await_exit = false;
        }

        if self.session.is_none() {
            if let (true, false, Some(data)) = (game_running, self.await_exit, live) {
                if data.me().is_some() {
                    if let Err(e) = self.begin(data, now_unix, &mut notices) {
                        notices.push(Notice::Error(format!("could not start tracking the match: {e}")));
                    }
                }
            }
        }

        if let Some(session) = self.session.as_mut() {
            if let Some(data) = live {
                if let Err(e) = Self::ingest(&self.lib, session, data, &mut notices) {
                    notices.push(Notice::Error(format!("could not store events: {e}")));
                }
            }
            let now = session.now();
            let over = !game_running
                || !session.recording.is_running()
                || session.game_end_at.is_some_and(|t| now >= t + END_GRACE_SECS);
            if over {
                self.await_exit = game_running;
                match self.finish(now_unix) {
                    Ok(job) => notices.push(Notice::MatchFinished(job)),
                    Err(e) => notices.push(Notice::Error(format!("could not finish the match: {e}"))),
                }
            }
        }
        notices
    }

    /// The match this game continues, if it is the same game rejoined after
    /// it closed (a crash or disconnect): the latest match never reached its
    /// end, ended a short while ago, had the same champions, and this game's
    /// clock is already past where that one stopped.
    fn rejoined_match(&self, data: &AllGameData, champion: &str, now_unix: i64) -> Option<MatchRow> {
        let prev = self.lib.latest_match().ok()??;
        if !prev.result.is_empty() || prev.champion != champion || prev.game_mode != data.game_data.game_mode {
            return None;
        }
        let ended = prev.started_at + prev.duration.round() as i64;
        if now_unix < ended - 60 || now_unix - ended > REJOIN_WINDOW_SECS {
            return None;
        }
        let game_time = data.game_data.game_time;
        if game_time < 60.0 || game_time + 5.0 < self.lib.last_game_time(prev.id).ok()? {
            return None;
        }
        let mut before: Vec<String> = self.lib.players(prev.id).ok()?.into_iter().map(|p| p.champion).collect();
        let mut now: Vec<String> = data.all_players.iter().map(|p| p.champion_name.clone()).collect();
        before.sort();
        now.sort();
        (before == now).then_some(prev)
    }

    fn begin(&mut self, data: &AllGameData, now_unix: i64, notices: &mut Vec<Notice>) -> library::Result<()> {
        let champion = data.me().map(|p| p.champion_name.clone()).unwrap_or_default();
        let rejoined = self.rejoined_match(data, &champion, now_unix);
        // A rejoined match keeps its name; the new part gets its own raw file.
        let stem = rejoined
            .as_ref()
            .and_then(|m| m.recording_path.as_deref())
            .and_then(|p| Path::new(p).file_name().map(|n| n.to_string_lossy().trim_end_matches(".mp4").trim_end_matches(".rec").to_string()))
            .unwrap_or_else(|| format!("{}_{}", timestamp(now_unix), crate::naming::slug(&champion)));
        let file_stem = if rejoined.is_some() { format!("{stem}_part_{}", timestamp(now_unix)) } else { stem.clone() };

        let mut raw_path = None;
        let mut recording: Box<dyn ActiveRecording> = Box::new(NoRecording(Instant::now()));
        if self.settings.record_enabled {
            let dir = matches_dir(&self.base_dir);
            let path = dir.join(format!("{file_stem}.rec.mp4"));
            let started = std::fs::create_dir_all(&dir)
                .map_err(|e| format!("create {}: {e}", dir.display()))
                .and_then(|_| self.backend.start(&path, &self.settings));
            match started {
                Ok(r) => {
                    recording = r;
                    raw_path = Some(path);
                }
                Err(e) => notices.push(Notice::RecordingFailed(e)),
            }
        }

        let (match_id, started_at, offset, id_shift) = match &rejoined {
            Some(prev) => {
                self.lib.reopen_match(prev.id)?;
                self.lib.insert_event(
                    prev.id,
                    &NewEvent {
                        game_event_id: None,
                        ty: EventType::Manual,
                        involvement: Involvement::None,
                        rec_time: prev.duration,
                        game_time: data.game_data.game_time,
                        detail: "Game rejoined (the time it was closed is skipped)".into(),
                    },
                )?;
                (prev.id, prev.started_at, prev.duration, self.lib.rejoin_count(prev.id)? * library::PART_ID_STEP)
            }
            None => {
                let id = self.lib.insert_match(&NewMatch {
                    started_at: now_unix,
                    champion: champion.clone(),
                    game_mode: data.game_data.game_mode.clone(),
                    recording_path: raw_path.as_deref().map(path_string),
                })?;
                (id, now_unix, 0.0, 0)
            }
        };
        self.lib.set_players(match_id, &player_rows(data, &self.ranks))?;
        self.store_client_info(match_id)?;

        notices.push(Notice::MatchStarted { match_id, champion, recording: raw_path.is_some() });
        self.session = Some(Session {
            match_id,
            started_at,
            stem,
            recording,
            raw_path,
            timemap: TimeMap::new(),
            tracker: EventTracker::new(),
            last_data: data.clone(),
            result: "",
            game_end_at: None,
            last_gold_at: None,
            offset,
            resumed_at_game_time: rejoined.is_some().then_some(data.game_data.game_time),
            id_shift,
            tft: false,
        });
        Ok(())
    }

    /// Advance the engine in a Teamfight Tactics game, which is never read:
    /// the match runs from the game process starting to it closing (or the
    /// recorded window going away). Call about once a second.
    pub fn tick_tft(&mut self, game_running: bool, now_unix: i64) -> Vec<Notice> {
        let mut notices = Vec::new();
        if !game_running {
            self.await_exit = false;
        }
        if self.session.is_none() && game_running && !self.await_exit {
            if let Err(e) = self.begin_tft(now_unix, &mut notices) {
                notices.push(Notice::Error(format!("could not start tracking the match: {e}")));
            }
        }
        if let Some(session) = self.session.as_ref() {
            if !game_running || !session.recording.is_running() {
                self.await_exit = game_running;
                match self.finish(now_unix) {
                    Ok(job) => notices.push(Notice::MatchFinished(job)),
                    Err(e) => notices.push(Notice::Error(format!("could not finish the match: {e}"))),
                }
            }
        }
        notices
    }

    fn begin_tft(&mut self, now_unix: i64, notices: &mut Vec<Notice>) -> library::Result<()> {
        let stem = format!("{}_tft", timestamp(now_unix));
        let mut raw_path = None;
        let mut recording: Box<dyn ActiveRecording> = Box::new(NoRecording(Instant::now()));
        if self.settings.record_enabled {
            let dir = matches_dir(&self.base_dir);
            let path = dir.join(format!("{stem}.rec.mp4"));
            let started = std::fs::create_dir_all(&dir)
                .map_err(|e| format!("create {}: {e}", dir.display()))
                .and_then(|_| self.backend.start(&path, &self.settings));
            match started {
                Ok(r) => {
                    recording = r;
                    raw_path = Some(path);
                }
                Err(e) => notices.push(Notice::RecordingFailed(e)),
            }
        }
        let match_id = self.lib.insert_match(&NewMatch {
            started_at: now_unix,
            champion: TFT_MODE.into(),
            game_mode: TFT_MODE.into(),
            recording_path: raw_path.as_deref().map(path_string),
        })?;
        self.store_client_info(match_id)?;
        notices.push(Notice::MatchStarted { match_id, champion: TFT_MODE.into(), recording: raw_path.is_some() });
        self.session = Some(Session {
            match_id,
            started_at: now_unix,
            stem,
            recording,
            raw_path,
            timemap: TimeMap::new(),
            tracker: EventTracker::new(),
            last_data: AllGameData::default(),
            result: "",
            game_end_at: None,
            last_gold_at: None,
            offset: 0.0,
            resumed_at_game_time: None,
            id_shift: 0,
            tft: true,
        });
        Ok(())
    }

    /// Seconds into the current match's recording, if a match is tracked.
    pub fn match_time(&self) -> Option<f64> {
        self.session.as_ref().map(Session::now)
    }

    /// Whether the match being tracked is a Teamfight Tactics game.
    pub fn in_tft(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.tft)
    }

    fn ingest(lib: &Library, s: &mut Session, data: &AllGameData, notices: &mut Vec<Notice>) -> library::Result<()> {
        let now = s.now();
        s.timemap.observe(now, data.game_data.game_time);
        let roster = Roster::from_game(data);
        for raw in s.tracker.take_new(&data.events.events) {
            let Some(event) = classify(raw, &roster) else { continue };
            // Events from before the recording began (joining late) clamp to
            // its start: 0, or where a rejoined game's new part begins.
            let rec_time = s.timemap.to_recording(event.game_time).unwrap_or(now).min(now).max(s.offset);
            // A rejoined game may send earlier events again: ones already
            // stored are skipped, and none of them is announced.
            let earlier = s.resumed_at_game_time.is_some_and(|t| event.game_time < t - 1.0);
            if earlier && lib.has_event_like(s.match_id, &event.detail, event.game_time)? {
                continue;
            }
            if event.ty == EventType::GameEnd {
                s.game_end_at = Some(now);
                s.result = match raw.result.as_str() {
                    "Win" => "win",
                    "Lose" => "loss",
                    _ => "",
                };
            }
            lib.insert_event(
                s.match_id,
                &NewEvent {
                    game_event_id: Some(event.id as i64 + s.id_shift),
                    ty: event.ty,
                    involvement: event.involvement,
                    rec_time,
                    game_time: event.game_time,
                    detail: event.detail.clone(),
                },
            )?;
            if !earlier {
                notices.push(Notice::Event { rec_time, event });
            }
        }
        s.last_data = data.clone();
        Ok(())
    }

    /// Add a manual marker at the current moment. Returns its recording time,
    /// or `None` when no match is being tracked.
    pub fn mark(&mut self) -> Option<f64> {
        self.mark_as("Manual mark", None)
    }

    /// Add a marker with this text, now or at an earlier recording time.
    /// Returns its recording time, or `None` when no match is being tracked.
    pub fn mark_as(&mut self, detail: &str, at: Option<f64>) -> Option<f64> {
        let s = self.session.as_ref()?;
        let now = s.now();
        let rec_time = at.unwrap_or(now).clamp(s.offset, now);
        let game_time = if s.tft { rec_time } else { s.last_data.game_data.game_time };
        self.lib
            .insert_event(
                s.match_id,
                &NewEvent {
                    game_event_id: None,
                    ty: EventType::Manual,
                    involvement: Involvement::None,
                    rec_time,
                    game_time,
                    detail: detail.into(),
                },
            )
            .ok()?;
        Some(rec_time)
    }

    /// Stop the current session now (used on shutdown). Returns the job to run.
    pub fn stop(&mut self, now_unix: i64) -> Option<PostJob> {
        self.session.as_ref()?;
        self.finish(now_unix).ok()
    }

    fn finish(&mut self, now_unix: i64) -> library::Result<PostJob> {
        let s = self.session.take().expect("finish is only called with a session");
        let fallback = s.recording.elapsed();
        let (part, recorder_note, stop_error, audio_tracks) = match s.recording.stop() {
            Ok(d) => (d.duration, d.note, None, d.audio_tracks),
            Err(e) => (fallback, None, Some(e), Vec::new()),
        };
        let duration = s.offset + part;
        // Final scoreboard as last seen.
        self.lib.set_players(s.match_id, &player_rows(&s.last_data, &self.ranks))?;
        self.lib.finish_match(s.match_id, duration, s.result)?;
        if !audio_tracks.is_empty() {
            self.lib.set_match_audio_tracks(s.match_id, &audio_tracks)?;
        }
        self.ranks.clear();
        self.queue.clear();
        self.region.clear();
        Ok(PostJob {
            match_id: s.match_id,
            started_at: s.started_at,
            stem: s.stem,
            raw_path: s.raw_path,
            duration,
            base_dir: self.base_dir.clone(),
            rules: self.settings.auto_clips.clone(),
            retention: self.settings.retention_policy(),
            now_unix,
            stop_error,
            part_start: s.offset,
            recorder_note,
            audio_shift_ms: self.settings.audio_shift_ms,
        })
    }
}

/// My lead over my lane opponent, from the gold report's row with my champion.
pub fn my_lane_diff(data: &AllGameData, report: &league::GoldReport) -> Option<i64> {
    let me = data.me()?;
    report.lanes.iter().find(|l| l.ally_champion == me.champion_name).map(|l| l.diff)
}

fn player_rows(data: &AllGameData, ranks: &[RankedPlayer]) -> Vec<PlayerRow> {
    let me = data.active_player.names();
    data.all_players
        .iter()
        .map(|p| {
            // Rank rows made on the loading screen carry the client's names;
            // later ones carry the game's. Match on either, then on team + champion.
            let names = p.names();
            let ranked = ranks
                .iter()
                .find(|r| names.matches(&r.name))
                .or_else(|| ranks.iter().find(|r| !r.champion.is_empty() && r.champion == p.champion_name && r.team == p.team));
            let rank = ranked.map(|r| r.rank.clone()).unwrap_or_default();
            let mastery = ranked.and_then(|r| r.mastery).unwrap_or_default();
            let riot_id = if p.riot_id.contains('#') {
                p.riot_id.clone()
            } else if !p.riot_id_game_name.is_empty() && !p.riot_id_tag_line.is_empty() {
                format!("{}#{}", p.riot_id_game_name, p.riot_id_tag_line)
            } else {
                ranks.iter().find(|r| names.matches(&r.name)).map(|r| r.riot_id.clone()).unwrap_or_default()
            };
            PlayerRow {
                team: p.team.clone(),
                riot_id,
                is_me: [&p.riot_id_game_name, &p.summoner_name, &p.riot_id].into_iter().any(|n| me.matches(n)),
                name: p.display_name().to_string(),
                champion: p.champion_name.clone(),
                position: p.position.clone(),
                rank_tier: rank.tier,
                rank_division: rank.division,
                rank_lp: rank.lp,
                wins: rank.wins,
                losses: rank.losses,
                kills: p.scores.kills as i64,
                deaths: p.scores.deaths as i64,
                assists: p.scores.assists as i64,
                cs: p.scores.creep_score as i64,
                mastery_level: mastery.level,
                mastery_points: mastery.points,
                profile_icon: ranked.map_or(0, |r| r.icon as i64),
                build: None,
            }
        })
        .collect()
}

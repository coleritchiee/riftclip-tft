//! The real recorder, wired to the engine's traits.

use crate::session::{ActiveRecording, RecorderBackend, Stopped};
use library::AppSettings;
use recorder::{Recorder, RecordingHandle, Settings, Target};
use std::path::Path;

/// Records the League game window.
#[derive(Default)]
pub struct GameRecorder;

impl RecorderBackend for GameRecorder {
    fn start(&mut self, output: &Path, settings: &AppSettings) -> Result<Box<dyn ActiveRecording>, String> {
        let rec = Settings { fps: settings.fps, bitrate_kbps: settings.bitrate_kbps, audio_source: recorder::AudioSource::parse(&settings.audio_source), ..Settings::default() };
        Recorder::start(&Target::ProcessName(league::GAME_PROCESS.to_string()), output, &rec)
            .map(|h| Box::new(Active(h)) as Box<dyn ActiveRecording>)
            .map_err(|e| e.to_string())
    }
}

struct Active(RecordingHandle);

impl ActiveRecording for Active {
    fn elapsed(&self) -> f64 {
        self.0.elapsed().as_secs_f64()
    }
    fn is_running(&self) -> bool {
        self.0.is_running()
    }
    fn stop(self: Box<Self>) -> Result<Stopped, String> {
        self.0.stop().map(|s| Stopped { duration: s.duration.as_secs_f64(), note: s.audio_sync }).map_err(|e| e.to_string())
    }
}

//! Reading a TFT video (a streamer's VOD or one of Riftclip's own
//! recordings): every few seconds, the stage label and the trait panel are
//! cut out of the picture with ffmpeg and read with a text recogniser, giving
//! the observations `streamers` turns into games. Only keyframes are decoded,
//! so hours of video go quickly.

use crate::streamers::{parse_stage, parse_traits, Observation};
use crate::Dataset;
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};

/// A rectangle as fractions of the picture: x, y, width, height.
pub type Rect = (f32, f32, f32, f32);

/// Where TFT shows the stage and the trait panel, as fractions of the
/// picture (defaults for a full-screen 16:9 game; a streamer's layout may
/// need others).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VodLayout {
    pub stage: Rect,
    pub traits: Rect,
}

impl Default for VodLayout {
    fn default() -> Self {
        VodLayout { stage: (0.36, 0.0, 0.14, 0.045), traits: (0.0, 0.17, 0.15, 0.6) }
    }
}

/// Reads text from a picture (BGRA pixels, width, height).
pub trait Ocr {
    fn text(&mut self, bgra: &[u8], width: u32, height: u32) -> Result<String, String>;
}

/// A video's length in seconds and picture size, from ffmpeg.
pub fn probe(ffmpeg: &Path, file: &Path) -> Result<(f64, u32, u32), String> {
    let out = Command::new(ffmpeg).arg("-hide_banner").arg("-i").arg(file).stdout(Stdio::null()).stderr(Stdio::piped()).output().map_err(|e| format!("could not run ffmpeg: {e}"))?;
    let text = String::from_utf8_lossy(&out.stderr);
    let duration = text
        .split("Duration: ")
        .nth(1)
        .and_then(|s| s.split(',').next())
        .and_then(|d| {
            let p: Vec<f64> = d.trim().split(':').filter_map(|x| x.parse().ok()).collect();
            (p.len() == 3).then(|| p[0] * 3600.0 + p[1] * 60.0 + p[2])
        })
        .ok_or_else(|| format!("{} is not a video ffmpeg can read", file.display()))?;
    let size = text
        .lines()
        .filter(|l| l.contains("Video:"))
        .flat_map(|l| l.split([' ', ',']))
        .find_map(|w| {
            let (a, b) = w.split_once('x')?;
            Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?))
        })
        .filter(|(w, h)| *w > 16 && *h > 16)
        .ok_or("the video's size could not be read")?;
    Ok((duration, size.0, size.1))
}

/// Cut `rect` out of the video every `every` seconds, scaled to `width`
/// pixels wide, and hand each picture (index, BGRA, width, height) to `each`
/// until it returns false.
pub fn crops(ffmpeg: &Path, file: &Path, every: f64, rect: Rect, width: u32, video: (u32, u32), mut each: impl FnMut(usize, &[u8], u32, u32) -> bool) -> Result<usize, String> {
    let (x, y, w, h) = rect;
    let (vw, vh) = (video.0 as f32, video.1 as f32);
    let (cw, ch) = ((w * vw).round().max(2.0), (h * vh).round().max(2.0));
    let height = (((ch / cw) * width as f32).round() as u32).max(2) & !1;
    let width = width & !1;
    let filter = format!("fps=1/{every},crop={cw}:{ch}:{}:{},scale={width}:{height},format=bgra", (x * vw).round(), (y * vh).round());
    let mut child = Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-skip_frame", "nokey"])
        .arg("-i")
        .arg(file)
        .args(["-an", "-vf", &filter, "-f", "rawvideo", "pipe:1"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("could not run ffmpeg: {e}"))?;
    let mut out = child.stdout.take().ok_or("no output from ffmpeg")?;
    let size = (width * height * 4) as usize;
    let mut buf = vec![0u8; size];
    let mut n = 0;
    loop {
        match out.read_exact(&mut buf) {
            Ok(()) => {
                if !each(n, &buf, width, height) {
                    let _ = child.kill();
                    break;
                }
                n += 1;
            }
            Err(_) => break,
        }
    }
    let _ = child.wait();
    Ok(n)
}

/// Read a video into observations: the stage and traits every `every`
/// seconds. `progress(done, total)` is called as it goes (seconds of video)
/// and stops it by returning false.
pub fn analyze(ffmpeg: &Path, file: &Path, every: f64, layout: &VodLayout, ocr: &mut dyn Ocr, data: &Dataset, progress: &mut dyn FnMut(f64, f64) -> bool) -> Result<Vec<Observation>, String> {
    let (duration, w, h) = probe(ffmpeg, file)?;
    let every = every.clamp(1.0, 120.0);
    let mut obs: Vec<Observation> = Vec::new();
    let mut error = None;
    // The stage first (small and quick); the traits only where there is one.
    crops(ffmpeg, file, every, layout.stage, 360, (w, h), |i, px, cw, ch| {
        let t = i as f64 * every;
        match ocr.text(px, cw, ch) {
            Ok(text) => obs.push(Observation { t, stage: parse_stage(&text), traits: Vec::new() }),
            Err(e) => {
                error = Some(e);
                return false;
            }
        }
        progress(t / 2.0, duration)
    })?;
    if let Some(e) = error {
        return Err(e);
    }
    let mut stopped = false;
    crops(ffmpeg, file, every, layout.traits, 420, (w, h), |i, px, cw, ch| {
        let t = i as f64 * every;
        if let Some(o) = obs.get_mut(i) {
            if o.stage.is_some() {
                if let Ok(text) = ocr.text(px, cw, ch) {
                    o.traits = parse_traits(&text, data);
                }
            }
        }
        let go = progress(duration / 2.0 + t / 2.0, duration);
        stopped = !go;
        go
    })?;
    if stopped {
        return Err("stopped".into());
    }
    progress(duration, duration);
    Ok(obs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Trait;

    fn have_ffmpeg() -> bool {
        Command::new("ffmpeg").arg("-version").output().is_ok_and(|o| o.status.success())
    }

    /// A 30-second test video, 1280x720, keyframe every second.
    fn video(dir: &Path) -> std::path::PathBuf {
        let f = dir.join("vod.mp4");
        let ok = Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=size=1280x720:rate=10:duration=30", "-c:v", "libx264", "-g", "10", "-pix_fmt", "yuv420p", "-y"])
            .arg(&f)
            .status()
            .is_ok_and(|s| s.success());
        assert!(ok, "could not make the test video");
        f
    }

    #[test]
    fn layout_defaults_are_on_screen() {
        let l = VodLayout::default();
        for (x, y, w, h) in [l.stage, l.traits] {
            assert!(x >= 0.0 && y >= 0.0 && x + w <= 1.0 && y + h <= 1.0);
        }
    }

    #[test]
    fn crops_come_out_every_few_seconds() {
        if !have_ffmpeg() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let f = video(dir.path());
        let (duration, w, h) = probe(Path::new("ffmpeg"), &f).unwrap();
        assert!((duration - 30.0).abs() < 0.5);
        assert_eq!((w, h), (1280, 720));
        let mut sizes = Vec::new();
        let n = crops(Path::new("ffmpeg"), &f, 5.0, (0.0, 0.0, 0.5, 0.25), 200, (w, h), |_, px, cw, ch| {
            sizes.push((px.len(), cw, ch));
            true
        })
        .unwrap();
        assert!((6..=7).contains(&n), "{n} crops");
        assert!(sizes.iter().all(|&(len, cw, ch)| cw == 200 && ch == 56 && len == (cw * ch * 4) as usize), "{sizes:?}");
        // Stopping early.
        assert_eq!(crops(Path::new("ffmpeg"), &f, 5.0, (0.0, 0.0, 0.5, 0.25), 200, (w, h), |i, _, _, _| i < 1).unwrap(), 1);
        assert!(probe(Path::new("ffmpeg"), &dir.path().join("missing.mp4")).is_err());
    }

    /// Reads back what a script says the screen shows at each crop.
    struct Script(Vec<&'static str>, usize);
    impl Ocr for Script {
        fn text(&mut self, _: &[u8], _: u32, _: u32) -> Result<String, String> {
            let t = self.0.get(self.1).copied().unwrap_or("");
            self.1 += 1;
            Ok(t.to_string())
        }
    }

    #[test]
    fn a_video_becomes_observations() {
        if !have_ffmpeg() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let f = video(dir.path());
        let mut data = Dataset::default();
        data.traits.insert("Penta".into(), Trait { api: "Penta".into(), name: "Pentakill".into(), icon: String::new(), breakpoints: vec![2, 4], styles: vec![], ..Default::default() });
        // Stage crops at 0, 10, 20 s, then trait crops for the frames with a
        // stage (0 and 20 s; 10 s showed none).
        let mut ocr = Script(vec!["Stage 1-2", "", "2-1", "", "2 Pentakill 2/4"], 0);
        let mut calls = 0;
        let obs = analyze(Path::new("ffmpeg"), &f, 10.0, &VodLayout::default(), &mut ocr, &data, &mut |_, _| {
            calls += 1;
            true
        })
        .unwrap();
        assert_eq!(obs.len(), 3);
        assert_eq!((obs[0].t, obs[0].stage), (0.0, Some((1, 2))));
        assert_eq!(obs[1].stage, None);
        assert_eq!((obs[2].t, obs[2].stage), (20.0, Some((2, 1))));
        assert_eq!(obs[2].traits, vec![("Penta".to_string(), 2)]);
        assert!(calls >= 6);
    }
}

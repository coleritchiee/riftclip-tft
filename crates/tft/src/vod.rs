//! Reading a TFT video (a streamer's VOD or one of Riftclip's own
//! recordings): every few seconds, the stage label and the trait panel are
//! cut out of the picture with ffmpeg and read with a text recogniser, giving
//! the observations `streamers` turns into games. Only keyframes are decoded,
//! so hours of video go quickly.

use crate::streamers::{active, parse_level, parse_panel, parse_stage, Observation};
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
    /// The player's level ("Lvl. 5", above the shop on the left), read when
    /// the stage cannot be.
    pub level: Rect,
    /// Where the placement shows when a game ends for the player ("4th").
    pub placement: Rect,
    /// The streak badge by the gold (a flame for wins, ice for losses).
    #[serde(default = "default_streak")]
    pub streak: Rect,
    /// The gold count by the shop.
    #[serde(default = "default_gold")]
    pub gold: Rect,
}

fn default_gold() -> Rect {
    VodLayout::default().gold
}

fn default_streak() -> Rect {
    VodLayout::default().streak
}

impl Default for VodLayout {
    fn default() -> Self {
        VodLayout { stage: (0.36, 0.0, 0.14, 0.045), traits: (0.0, 0.17, 0.15, 0.6), level: (0.15, 0.815, 0.1, 0.045), placement: (0.3, 0.2, 0.4, 0.45), streak: (0.5, 0.8, 0.06, 0.05), gold: (0.44, 0.805, 0.06, 0.045) }
    }
}

/// Fill in an observation from the trait panel's text.
fn read_panel(o: &mut Observation, text: &str, data: &Dataset) {
    o.all_traits = parse_panel(text, data);
    o.traits = active(&o.all_traits, data);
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
            Ok(text) => obs.push(Observation { t, stage: parse_stage(&text), ..Default::default() }),
            Err(e) => {
                error = Some(e);
                return false;
            }
        }
        progress(t / 3.0, duration)
    })?;
    if let Some(e) = error {
        return Err(e);
    }
    // The level: for when each level was reached, and to place frames
    // whose stage could not be read.
    {
        crops(ffmpeg, file, every, layout.level, 240, (w, h), |i, px, cw, ch| {
            if let Some(o) = obs.get_mut(i) {
                if let Ok(text) = ocr.text(px, cw, ch) {
                    o.level = parse_level(&text);
                }
            }
            progress(duration / 3.0 + i as f64 * every / 3.0, duration)
        })?;
    }
    // The streak badge, for frames placed in a game.
    crops(ffmpeg, file, every, layout.streak, 160, (w, h), |i, px, cw, ch| {
        if let Some(o) = obs.get_mut(i).filter(|o| o.when().is_some()) {
            o.streak = read_streak(px, cw, ch, ocr);
        }
        true
    })?;
    let mut stopped = false;
    crops(ffmpeg, file, every, layout.traits, 420, (w, h), |i, px, cw, ch| {
        let t = i as f64 * every;
        if let Some(o) = obs.get_mut(i) {
            if o.when().is_some() {
                if let Ok(text) = ocr.text(px, cw, ch) {
                    read_panel(o, &text, data);
                }
            }
        }
        let go = progress(duration * 2.0 / 3.0 + t / 3.0, duration);
        stopped = !go;
        go
    })?;
    if stopped {
        return Err("stopped".into());
    }
    progress(duration, duration);
    Ok(obs)
}

// ---------------------------------------------------------------- watching streams

/// Twitch VODs are 16:9; frames are grabbed at this size.
pub const FRAME: (u32, u32) = (1920, 1080);

/// The address of a VOD's video, from the tool the player chose and
/// installed (yt-dlp or streamlink), so ffmpeg can read moments of it
/// without downloading the whole broadcast.
pub fn stream_url(tool: &Path, vod_url: &str) -> Result<String, String> {
    let name = tool.file_stem().map(|s| s.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let mut cmd = Command::new(tool);
    if name.contains("streamlink") {
        cmd.args(["--stream-url", vod_url, "1080p60,1080p,720p60,720p,best"]);
    } else {
        cmd.args(["-g", "-f", "best[height<=1080]/best", vod_url]);
    }
    let out = cmd.stdin(Stdio::null()).stderr(Stdio::piped()).output().map_err(|e| format!("could not run {}: {e}", tool.display()))?;
    let text = String::from_utf8_lossy(&out.stdout);
    match text.lines().map(str::trim).find(|l| l.starts_with("http")) {
        Some(u) if out.status.success() => Ok(u.to_string()),
        _ => Err(format!("{} could not open {vod_url}: {}", tool.display(), String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("no stream"))),
    }
}

/// One frame of a video (a file or a stream address) at `t` seconds, as
/// BGRA pixels at `FRAME` size. Only the stretch of video around that moment
/// is fetched.
pub fn frame_at(ffmpeg: &Path, input: &str, t: f64) -> Result<Vec<u8>, String> {
    let (w, h) = FRAME;
    let out = Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-ss", &format!("{:.2}", t.max(0.0)), "-i", input, "-frames:v", "1", "-an"])
        .args(["-vf", &format!("scale={w}:{h},format=bgra"), "-f", "rawvideo", "pipe:1"])
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("could not run ffmpeg: {e}"))?;
    let size = (w * h * 4) as usize;
    if out.stdout.len() < size {
        return Err(format!("no picture at {t:.0} s: {}", String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("")));
    }
    Ok(out.stdout[..size].to_vec())
}

/// A rectangle (fractions) cut out of a BGRA picture.
pub fn crop(bgra: &[u8], width: u32, height: u32, rect: Rect) -> (Vec<u8>, u32, u32) {
    let (x, y, w, h) = rect;
    let x0 = ((x * width as f32).round() as u32).min(width.saturating_sub(1));
    let y0 = ((y * height as f32).round() as u32).min(height.saturating_sub(1));
    let cw = ((w * width as f32).round() as u32).clamp(1, width - x0);
    let ch = ((h * height as f32).round() as u32).clamp(1, height - y0);
    let mut out = Vec::with_capacity((cw * ch * 4) as usize);
    for row in y0..y0 + ch {
        let start = ((row * width + x0) * 4) as usize;
        out.extend_from_slice(&bgra[start..start + (cw * 4) as usize]);
    }
    (out, cw, ch)
}

/// Read the early game of one game in a video: a frame every `every`
/// seconds from `from` to `to` (seconds into the video), stopping once the
/// game is past `until` (the stage the opener has turned into a board by).
/// `progress(done, total)` stops it by returning false.
#[allow(clippy::too_many_arguments)]
pub fn watch_window(
    ffmpeg: &Path,
    input: &str,
    from: f64,
    to: f64,
    every: f64,
    until: (u8, u8),
    layout: &VodLayout,
    ocr: &mut dyn Ocr,
    data: &Dataset,
    progress: &mut dyn FnMut(usize, usize) -> bool,
) -> Result<Vec<Observation>, String> {
    let every = every.clamp(5.0, 120.0);
    let total = (((to - from) / every).ceil() as usize).max(1);
    let (w, h) = FRAME;
    let mut obs = Vec::new();
    let mut misses = 0;
    for i in 0..total {
        if !progress(i, total) {
            return Err("stopped".into());
        }
        let t = from + i as f64 * every;
        let frame = match frame_at(ffmpeg, input, t) {
            Ok(f) => f,
            Err(e) => {
                // A few missing pictures are fine; many mean the stream is gone.
                misses += 1;
                if misses > 3 {
                    return Err(e);
                }
                continue;
            }
        };
        let (px, cw, ch) = crop(&frame, w, h, layout.stage);
        let mut o = Observation { t, stage: parse_stage(&ocr.text(&px, cw, ch)?), ..Default::default() };
        let (px, cw, ch) = crop(&frame, w, h, layout.level);
        o.level = parse_level(&ocr.text(&px, cw, ch)?);
        if o.when().is_some() {
            let (px, cw, ch) = crop(&frame, w, h, layout.traits);
            read_panel(&mut o, &ocr.text(&px, cw, ch)?, data);
            let (px, cw, ch) = crop(&frame, w, h, layout.streak);
            o.streak = read_streak(&px, cw, ch, ocr);
            let (px, cw, ch) = crop(&frame, w, h, layout.gold);
            o.gold = ocr.text(&px, cw, ch).ok().as_deref().and_then(crate::streamers::parse_gold);
        }
        let done = o.when().is_some_and(|s| s >= until);
        obs.push(o);
        if done {
            break;
        }
    }
    progress(total, total);
    Ok(obs)
}

/// The streak in a crop of the badge by the gold: its colour says which kind
/// (warm flame: wins; cold ice: losses) and the text its length. Positive
/// for wins, negative for losses; none when there is no badge.
pub fn read_streak(bgra: &[u8], width: u32, height: u32, ocr: &mut dyn Ocr) -> Option<i32> {
    let (mut warm, mut cold) = (0usize, 0usize);
    for px in bgra.chunks_exact(4) {
        let (b, g, r) = (px[0] as i32, px[1] as i32, px[2] as i32);
        if r > 170 && g > 50 && g < 190 && b < 100 && r - b > 110 {
            warm += 1;
        } else if b > 160 && r < 140 && b - r > 60 {
            cold += 1;
        }
    }
    let total = (width * height) as usize;
    // At least 2% of the badge area in one colour, clearly more than the other.
    let min = (total / 50).max(4);
    let sign = if warm >= min && warm > cold * 2 {
        1
    } else if cold >= min && cold > warm * 2 {
        -1
    } else {
        return None;
    };
    let text = ocr.text(bgra, width, height).ok()?;
    let n: i32 = text.split(|c: char| !c.is_ascii_digit()).find(|p| !p.is_empty())?.parse().ok()?;
    (1..=20).contains(&n).then_some(sign * n)
}

// ---------------------------------------------------------------- whole VODs without Riot's data

/// The placement in recognised end-of-game text: "4th", "1st place",
/// "You placed 2nd".
pub fn parse_placement(text: &str) -> Option<u32> {
    let lower = text.to_lowercase();
    let chars: Vec<char> = lower.chars().collect();
    for i in 0..chars.len() {
        let Some(d) = chars[i].to_digit(10) else { continue };
        if !(1..=8).contains(&d) || (i > 0 && chars[i - 1].is_ascii_digit()) || chars.get(i + 1).is_some_and(|c| c.is_ascii_digit()) {
            continue;
        }
        let rest: String = chars[i + 1..].iter().take(3).collect::<String>().trim_start().to_string();
        let suffix = match d {
            1 => "st",
            2 => "nd",
            3 => "rd",
            _ => "th",
        };
        if rest.starts_with(suffix) {
            return Some(d);
        }
    }
    None
}

/// The games in a video, found by reading only the stage every `every`
/// seconds from `from`: (start, end) in seconds into the video, where a game
/// starts at a stage-1 (or early stage-2) frame after no game or after a
/// later stage, and ends at its last frame with a stage.
#[allow(clippy::too_many_arguments)]
pub fn scan_games(ffmpeg: &Path, input: &str, from: f64, duration: f64, every: f64, layout: &VodLayout, ocr: &mut dyn Ocr, progress: &mut dyn FnMut(f64, f64) -> bool) -> Result<Vec<(f64, f64)>, String> {
    let (w, h) = FRAME;
    let every = every.clamp(20.0, 300.0);
    let mut seen: Vec<(f64, (u8, u8))> = Vec::new();
    let mut misses = 0;
    let mut t = from.max(0.0);
    while t < duration {
        if !progress(t, duration) {
            return Err("stopped".into());
        }
        match frame_at(ffmpeg, input, t) {
            Ok(f) => {
                misses = 0;
                let (px, cw, ch) = crop(&f, w, h, layout.stage);
                if let Some(s) = parse_stage(&ocr.text(&px, cw, ch)?) {
                    seen.push((t, s));
                }
            }
            Err(e) => {
                misses += 1;
                if misses > 5 {
                    return Err(e);
                }
            }
        }
        t += every;
    }
    Ok(games_in(&seen, every))
}

/// Games from (time, stage) readings: a new game when the stage goes back,
/// or after a gap of over 15 minutes with none (the stage is often unreadable
/// for a while: carousels, close-ups, the streamer's overlays).
pub fn games_in(seen: &[(f64, (u8, u8))], every: f64) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64, (u8, u8))> = Vec::new();
    for &(t, s) in seen {
        match out.last_mut() {
            Some((_, end, last)) if s >= *last && t - *end <= (every * 6.0).max(900.0) => {
                *end = t;
                *last = s;
            }
            // A stray earlier reading within a game (a misread): skip it.
            Some((_, end, last)) if s.0 == last.0 && t - *end <= every * 2.0 => {}
            _ => out.push((t, t, s)),
        }
    }
    // A game is only worth reading if it got to stage 2 and was seen early.
    out.into_iter().filter(|(_, _, last)| last.0 >= 2).map(|(a, b, _)| (a, b)).collect()
}

/// The placement shown as a game ends: frames every 8 s from `from` for
/// `span` seconds.
pub fn read_placement(ffmpeg: &Path, input: &str, from: f64, span: f64, layout: &VodLayout, ocr: &mut dyn Ocr) -> Option<u32> {
    let (w, h) = FRAME;
    let mut t = from.max(0.0);
    while t <= from + span {
        if let Ok(f) = frame_at(ffmpeg, input, t) {
            let (px, cw, ch) = crop(&f, w, h, layout.placement);
            if let Some(p) = ocr.text(&px, cw, ch).ok().as_deref().and_then(parse_placement) {
                return Some(p);
            }
        }
        t += 8.0;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Trait;

    #[test]
    fn streak_badges_by_colour() {
        struct Says(&'static str);
        impl Ocr for Says {
            fn text(&mut self, _: &[u8], _: u32, _: u32) -> Result<String, String> {
                Ok(self.0.to_string())
            }
        }
        // 10x10 BGRA: a quarter flame-orange, the rest dark.
        let pic = |b: u8, g: u8, r: u8, n: usize| -> Vec<u8> { (0..100).flat_map(|i| if i < n { [b, g, r, 255] } else { [20, 20, 20, 255] }).collect() };
        assert_eq!(read_streak(&pic(30, 120, 240, 25), 10, 10, &mut Says("5")), Some(5));
        assert_eq!(read_streak(&pic(230, 140, 60, 25), 10, 10, &mut Says("x3")), Some(-3));
        assert_eq!(read_streak(&pic(20, 20, 20, 0), 10, 10, &mut Says("4")), None, "no badge");
        assert_eq!(read_streak(&pic(30, 120, 240, 25), 10, 10, &mut Says("")), None, "no number");
    }

    #[test]
    fn placements_and_games_from_readings() {
        assert_eq!(parse_placement("4th"), Some(4));
        assert_eq!(parse_placement("You placed 1st!"), Some(1));
        assert_eq!(parse_placement("2 nd place"), Some(2));
        assert_eq!(parse_placement("3th"), None);
        assert_eq!(parse_placement("12th"), None);
        assert_eq!(parse_placement("Stage 4-2"), None);
        // Two games: 1-2 .. 5-3, then 1-1 .. 4-1; a lone 1-x blip is not a game.
        let seen = vec![(0.0, (1, 2)), (90.0, (2, 1)), (180.0, (2, 5)), (270.0, (2, 3)), (360.0, (3, 2)), (900.0, (5, 3)), (1500.0, (1, 1)), (1590.0, (2, 2)), (2000.0, (4, 1)), (5000.0, (1, 3))];
        assert_eq!(games_in(&seen, 90.0), vec![(0.0, 900.0), (1500.0, 2000.0)]);
    }

    #[test]
    fn crops_cut_the_right_pixels() {
        // 4x2 picture, each pixel's blue channel is its index.
        let px: Vec<u8> = (0..8u8).flat_map(|i| [i, 0, 0, 255]).collect();
        let (c, w, h) = crop(&px, 4, 2, (0.5, 0.5, 0.5, 0.5));
        assert_eq!((w, h), (2, 1));
        assert_eq!(c.chunks(4).map(|p| p[0]).collect::<Vec<_>>(), vec![6, 7]);
        // Off the edge is clipped.
        let (_, w, h) = crop(&px, 4, 2, (0.75, 0.0, 0.9, 0.9));
        assert_eq!((w, h), (1, 2));
    }

    #[test]
    fn watching_a_window_stops_once_past_the_opener() {
        if !have_ffmpeg() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let f = video(dir.path());
        let f = f.to_string_lossy().to_string();
        let mut data = Dataset::default();
        data.traits.insert("Penta".into(), Trait { api: "Penta".into(), name: "Pentakill".into(), icon: String::new(), breakpoints: vec![2, 4], styles: vec![], ..Default::default() });
        data.traits.insert("Jugg".into(), Trait { api: "Jugg".into(), name: "Juggernaut".into(), icon: String::new(), breakpoints: vec![2, 4], styles: vec![], ..Default::default() });
        // Frames at 2, 7, 12, 17, 22 s: the stage (else the level), then the
        // traits for each frame placed in the game.
        let mut ocr = Script(vec!["1-4", "Lvl. 2", "", "2-1", "Lvl. 3", "2 Pentakill\n1 Juggernaut", "nothing", "", "", "Lvl. 4  2/6", "3 Pentakill", "3-2", "Lv 6", "4 Pentakill"], 0);
        let obs = watch_window(Path::new("ffmpeg"), &f, 2.0, 28.0, 5.0, (3, 2), &VodLayout::default(), &mut ocr, &data, &mut |_, _| true).unwrap();
        assert_eq!(obs.len(), 5, "{obs:?}");
        assert_eq!(obs[1].stage, Some((2, 1)));
        assert_eq!(obs[1].traits, vec![("Penta".to_string(), 2)]);
        assert_eq!(obs[1].all_traits, vec![("Penta".to_string(), 2), ("Jugg".to_string(), 1)]);
        assert_eq!((obs[2].stage, obs[2].level), (None, None));
        assert_eq!((obs[3].stage, obs[3].level, obs[3].when()), (None, Some(4), Some((2, 3))));
        assert_eq!(obs[3].traits, vec![("Penta".to_string(), 3)]);
        assert_eq!((obs[4].t, obs[4].stage), (22.0, Some((3, 2))));
        assert!(frame_at(Path::new("ffmpeg"), &f, 5.0).unwrap().len() == (FRAME.0 * FRAME.1 * 4) as usize);
    }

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
        for (x, y, w, h) in [l.stage, l.traits, l.level, l.placement] {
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
        fn text(&mut self, _: &[u8], w: u32, _: u32) -> Result<String, String> {
            // The streak and gold crops (6% of 1920 wide; 160 from a file) aren't scripted.
            if w == 115 || w == 160 {
                return Ok(String::new());
            }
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
        // Then the level for the frame with no stage (10 s: none either).
        let mut ocr = Script(vec!["Stage 1-2", "", "2-1", "", "", "", "", "2 Pentakill 2/4"], 0);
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

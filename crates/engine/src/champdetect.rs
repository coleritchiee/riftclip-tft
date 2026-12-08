//! Recognising the champion of imported matches that came without one, from
//! the ability icons (Q, W, E, R) in their clips. See the `vision` crate.
//!
//! Where the ability bar sits depends on the resolution and League's HUD
//! scale, so it is first found on a sample of games ("calibrating", slow) and
//! saved; every game is then checked against the saved places (quick). A
//! game is only filled in when its frames agree.

use crate::import::{Progress, MODE};
use library::{Ffmpeg, Library, PlayerRow};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use vision::image::RgbImage;
use vision::{Detection, Layout, Matcher};

/// Most clips looked at per game, and moments per clip.
const CLIPS_PER_GAME: usize = 4;
const MOMENTS: [f64; 2] = [0.35, 0.75];
/// Games sampled to find the ability bar each round.
const SAMPLE: usize = 30;
const ROUNDS: usize = 4;

/// The icon matcher from Data Dragon's ability icons (see
/// `league::ddragon::ability_icons`). Icons that cannot be read are skipped.
pub fn matcher(icons: &[(league::ddragon::Abilities, [PathBuf; 4])]) -> Matcher {
    let read = |p: &PathBuf| vision::image::open(p).ok().map(|i| i.to_rgb8());
    let champions = icons
        .iter()
        .filter_map(|(a, files)| {
            let imgs: Vec<RgbImage> = files.iter().filter_map(read).collect();
            let imgs: [RgbImage; 4] = imgs.try_into().ok()?;
            Some((a.id.clone(), a.name.clone(), imgs))
        })
        .collect();
    Matcher::new(champions)
}

/// Where the ability bar was found, per frame size; kept in a JSON file so
/// it is only searched for once.
#[derive(Debug, Default, Clone)]
pub struct Layouts(HashMap<(u32, u32), Vec<Layout>>);

impl Layouts {
    pub fn load(path: &Path) -> Layouts {
        let Ok(text) = std::fs::read_to_string(path) else { return Layouts::default() };
        let Ok(map) = serde_json::from_str::<HashMap<String, Vec<Vec<f32>>>>(&text) else { return Layouts::default() };
        let mut out = HashMap::new();
        for (k, v) in map {
            let Some((w, h)) = k.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))) else { continue };
            let ls: Vec<Layout> = v.iter().filter_map(|l| Layout::from_slice(l)).collect();
            if !ls.is_empty() {
                out.insert((w, h), ls);
            }
        }
        Layouts(out)
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let map: HashMap<String, Vec<Vec<f32>>> = self.0.iter().map(|((w, h), ls)| (format!("{w}x{h}"), ls.iter().map(Layout::to_vec).collect())).collect();
        std::fs::write(path, serde_json::to_string_pretty(&map).unwrap_or_default())
    }

    /// The places known for frames of this shape (the HUD sits at the same
    /// share of the frame at any resolution, so 720p, 1080p and 1440p clips
    /// share their places).
    pub fn get(&self, size: (u32, u32)) -> Vec<Layout> {
        let want = shape(size);
        let mut out: Vec<Layout> = Vec::new();
        for (s, ls) in &self.0 {
            if want.abs_diff(shape(*s)) <= 8 {
                for l in ls {
                    if !out.iter().any(|o| vision::same_place(o, l)) {
                        out.push(*l);
                    }
                }
            }
        }
        out
    }

    /// Add a layout unless one in the same place is known for this shape;
    /// true if added.
    pub fn add(&mut self, size: (u32, u32), layout: Layout) -> bool {
        if self.get(size).iter().any(|l| vision::same_place(l, &layout)) {
            return false;
        }
        self.0.entry(size).or_default().push(layout);
        true
    }

    pub fn count(&self) -> usize {
        self.0.values().map(Vec::len).sum()
    }
}

/// Width over height in thousandths (1777 for 16:9).
fn shape((w, h): (u32, u32)) -> u32 {
    w * 1000 / h.max(1)
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Report {
    /// Games that got a champion.
    pub filled: usize,
    /// Games that needed one.
    pub needed: usize,
    /// New places of the ability bar found this time.
    pub layouts_found: usize,
    pub stopped: bool,
    /// What happened along the way, for the log: why games were not
    /// recognised, when none or few were.
    pub notes: Vec<String>,
}

/// Counts of why games were not recognised, kept across worker threads.
#[derive(Default)]
struct Tally {
    no_frame: AtomicUsize,
    no_layout: AtomicUsize,
    no_reading: AtomicUsize,
    disagree: AtomicUsize,
    first_error: std::sync::Mutex<Option<String>>,
    sizes: std::sync::Mutex<HashMap<(u32, u32), usize>>,
}

impl Tally {
    fn failed_grab(&self, e: String) {
        let mut first = self.first_error.lock().unwrap();
        if first.is_none() {
            *first = Some(e);
        }
    }
}

struct Game {
    id: i64,
    started_at: i64,
    /// (clip file, seconds into it), in the order to try.
    frames: Vec<(PathBuf, f64)>,
}

/// Moments to look at, spread over the game: one per clip from a few clips
/// (last, first, middle ...), then a second moment from each.
fn frames_for(clips: &[library::ClipRow]) -> Vec<(PathBuf, f64)> {
    let clips: Vec<&library::ClipRow> = clips.iter().filter(|c| Path::new(&c.path).is_file() && c.end > c.start).collect();
    let n = clips.len();
    let mut picked: Vec<usize> = Vec::new();
    for i in [n.wrapping_sub(1), 0, n / 2, n / 4, n * 3 / 4] {
        if i < n && !picked.contains(&i) && picked.len() < CLIPS_PER_GAME {
            picked.push(i);
        }
    }
    let mut out = Vec::new();
    for share in MOMENTS {
        for &i in &picked {
            let c = clips[i];
            out.push((PathBuf::from(&c.path), (c.end - c.start) * share));
        }
    }
    out
}

fn grab(ffmpeg: &Ffmpeg, path: &Path, at: f64) -> Result<RgbImage, String> {
    let png = ffmpeg.frame_png(path, at).map_err(|e| format!("{}: {e}", path.display()))?;
    vision::image::load_from_memory(&png).map(|i| i.to_rgb8()).map_err(|e| format!("{}: {e}", path.display()))
}

/// The surest confident reading of a frame over the known layouts.
fn judge(frame: &RgbImage, layouts: &[Layout], m: &Matcher) -> Option<Detection> {
    layouts.iter().filter_map(|l| vision::classify(frame, l, m)).filter(Detection::confident).max_by(|a, b| a.score.total_cmp(&b.score))
}

/// The champion the readings agree on: the most common one, if it is the
/// only one or clearly ahead (a stray misreading is outvoted).
pub fn decide(votes: &[usize]) -> Option<usize> {
    let mut count: HashMap<usize, usize> = HashMap::new();
    for v in votes {
        *count.entry(*v).or_default() += 1;
    }
    let (&best, &n) = count.iter().max_by_key(|(c, n)| (**n, std::cmp::Reverse(**c)))?;
    let others = votes.len() - n;
    (others == 0 || (n >= 2 && n >= 3 * others)).then_some(best)
}

/// Enough to stop looking at more frames.
fn settled(votes: &[usize]) -> bool {
    votes.len() >= 2 && votes.iter().all(|v| *v == votes[0])
}

fn read_game(game: &Game, ffmpeg: &Ffmpeg, layouts: &Layouts, m: &Matcher, tally: &Tally) -> Option<usize> {
    let mut votes = Vec::new();
    let mut grabbed = false;
    for (path, at) in &game.frames {
        let frame = match grab(ffmpeg, path, *at) {
            Ok(f) => f,
            Err(e) => {
                tally.failed_grab(e);
                continue;
            }
        };
        grabbed = true;
        *tally.sizes.lock().unwrap().entry(frame.dimensions()).or_default() += 1;
        let known = layouts.get(frame.dimensions());
        if known.is_empty() {
            // Same setup all game: nothing to compare against.
            tally.no_layout.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        if let Some(d) = judge(&frame, &known, m) {
            votes.push(d.champion);
            if settled(&votes) {
                break;
            }
        }
    }
    let decided = decide(&votes);
    if decided.is_none() {
        let counter = if !grabbed {
            &tally.no_frame
        } else if votes.is_empty() {
            &tally.no_reading
        } else {
            &tally.disagree
        };
        counter.fetch_add(1, Ordering::Relaxed);
    }
    decided
}

fn set_champion(lib: &mut Library, id: i64, champion: &str) -> library::Result<()> {
    lib.set_match_champion(id, champion)?;
    let mut players = lib.players(id)?;
    match players.iter_mut().find(|p| p.is_me) {
        Some(me) => me.champion = champion.to_string(),
        None => players.push(PlayerRow { is_me: true, champion: champion.to_string(), ..Default::default() }),
    }
    lib.set_players(id, &players)
}

/// Fill in the champion of imported matches that have none. Results are saved
/// game by game, so stopping (`stop`) keeps what was found.
pub fn run(lib: &mut Library, ffmpeg: &Ffmpeg, m: &Matcher, layouts: &mut Layouts, layouts_file: &Path, stop: &AtomicBool, progress: &mut dyn FnMut(Progress)) -> library::Result<Report> {
    let mut todo = Vec::new();
    let (mut without, mut no_clips, mut missing_example) = (0, 0, None);
    for s in lib.list_matches()? {
        if s.row.game_mode != MODE || !s.row.champion.is_empty() {
            continue;
        }
        without += 1;
        let clips = lib.clips(Some(s.row.id))?;
        let frames = frames_for(&clips);
        if frames.is_empty() {
            no_clips += 1;
            if missing_example.is_none() {
                missing_example = clips.first().map(|c| format!("{} (from {:.1} to {:.1} s)", c.path, c.start, c.end));
            }
        } else {
            todo.push(Game { id: s.row.id, started_at: s.row.started_at, frames });
        }
    }
    let mut report = Report { needed: todo.len(), ..Report::default() };
    report.notes.push(format!("{without} imported matches without a champion; {no_clips} of them have no clip file to look at{}", missing_example.map(|e| format!(", e.g. {e}")).unwrap_or_default()));
    let tally = Tally::default();
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, 8);

    for round in 0..ROUNDS {
        if todo.is_empty() || stop.load(Ordering::Relaxed) {
            break;
        }
        // Find the ability bar on a sample of the games still to do (a
        // different moment each round), unless the saved places already work.
        let found = calibrate(&todo, round, ffmpeg, m, layouts, workers, stop, progress, &mut report.notes);
        if found > 0 {
            report.layouts_found += found;
            let _ = layouts.save(layouts_file);
        } else if round > 0 {
            break;
        }

        let total = todo.len();
        let next = AtomicUsize::new(0);
        let (tx, rx) = std::sync::mpsc::channel::<(usize, Option<usize>)>();
        let mut done_ids = std::collections::HashSet::new();
        let shared: &Layouts = layouts;
        std::thread::scope(|scope| -> library::Result<()> {
            for _ in 0..workers {
                let (tx, todo, next, tally) = (tx.clone(), &todo, &next, &tally);
                scope.spawn(move || loop {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(game) = todo.get(i) else { break };
                    if tx.send((i, read_game(game, ffmpeg, shared, m, tally))).is_err() {
                        break;
                    }
                });
            }
            drop(tx);
            for (n, (i, champ)) in rx.iter().enumerate() {
                let game = &todo[i];
                if let Some(c) = champ {
                    set_champion(lib, game.id, &m.champions[c].name)?;
                    report.filled += 1;
                    done_ids.insert(game.id);
                }
                progress(Progress { stage: "Recognising champions", done: n + 1, total, game_start: game.started_at });
            }
            Ok(())
        })?;
        todo.retain(|g| !done_ids.contains(&g.id));
    }
    report.stopped = stop.load(Ordering::Relaxed);
    let n = |a: &AtomicUsize| a.load(Ordering::Relaxed);
    report.notes.push(format!(
        "not recognised: {} with no readable frame, {} at a screen size with no known ability bar, {} with no sure reading, {} with readings that disagree",
        n(&tally.no_frame), n(&tally.no_layout), n(&tally.no_reading), n(&tally.disagree)
    ));
    let sizes = tally.sizes.lock().unwrap();
    let mut sizes: Vec<_> = sizes.iter().map(|((w, h), c)| format!("{w}x{h} ({c})")).collect();
    sizes.sort();
    report.notes.push(format!("frame sizes read: {}", if sizes.is_empty() { "none".into() } else { sizes.join(", ") }));
    if let Some(e) = tally.first_error.lock().unwrap().take() {
        report.notes.push(format!("first frame that could not be read: {e}"));
    }
    Ok(report)
}

/// Search sampled frames for the ability bar; the number of new places found.
#[allow(clippy::too_many_arguments)]
fn calibrate(todo: &[Game], round: usize, ffmpeg: &Ffmpeg, m: &Matcher, layouts: &mut Layouts, workers: usize, stop: &AtomicBool, progress: &mut dyn FnMut(Progress), notes: &mut Vec<String>) -> usize {
    let step = (todo.len() / SAMPLE).max(1);
    let picks: Vec<(PathBuf, f64)> = todo
        .iter()
        .skip(round % step)
        .step_by(step)
        .take(SAMPLE)
        .filter_map(|g| g.frames.get(round % g.frames.len()).cloned())
        .collect();
    let total = picks.len() + 1;
    progress(Progress { stage: "Finding the ability bar", done: 0, total, game_start: 0 });
    let next = AtomicUsize::new(0);
    let frames: Vec<Result<RgbImage, String>> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let mut got = Vec::new();
                    while let Some((p, at)) = picks.get(next.fetch_add(1, Ordering::Relaxed)) {
                        got.push(grab(ffmpeg, p, *at));
                    }
                    got
                })
            })
            .collect();
        handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect::<Vec<Result<RgbImage, String>>>()
    });
    let failed: Vec<&String> = frames.iter().filter_map(|f| f.as_ref().err()).collect();
    let mut note = format!("round {}: {} sample frames, {} could not be read", round + 1, picks.len(), failed.len());
    if let Some(e) = failed.first() {
        note += &format!(" (e.g. {e})");
    }
    notes.push(note);
    let frames: Vec<RgbImage> = frames.into_iter().flatten().collect();
    // Grouped by shape, not size: clips saved at 720p, 1080p and 1440p of
    // the same game setup show the bar at the same share of the frame.
    let mut by_shape: HashMap<u32, Vec<RgbImage>> = HashMap::new();
    for f in frames {
        by_shape.entry(shape(f.dimensions()) / 10).or_default().push(f);
    }
    let mut found = 0;
    let mut done = 0;
    for (_, group) in by_shape {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let size = group[0].dimensions();
        // Frames the saved places already read need no search.
        let known = layouts.get(size);
        let total_frames = group.len();
        let unread: Vec<RgbImage> = group.into_iter().filter(|f| judge(f, &known, m).is_none()).collect();
        let mut searches = Vec::new();
        for f in &unread {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            searches.extend(vision::find_layout(f, m));
            done += 1;
            progress(Progress { stage: "Finding the ability bar", done, total, game_start: 0 });
        }
        let agreed = vision::agree(&searches);
        if let Some(l) = agreed {
            found += usize::from(layouts.add(size, l));
        }
        // What the searches found, for the log.
        let looks: Vec<String> = searches
            .iter()
            .take(8)
            .map(|d| format!("{} {:.2}/{:.2} at x {:.3} y {:.3} size {:.3}", m.champions[d.champion].name, d.score, d.margin, d.layout.slots[3].x, d.layout.slots[3].y, d.layout.slots[3].h))
            .collect();
        notes.push(format!(
            "  shape of {}x{}: {} frames, {} not read by known places; ability bar {}; searches found: {}",
            size.0,
            size.1,
            total_frames,
            unread.len(),
            if agreed.is_some() { "found" } else { "not agreed on" },
            looks.join(" | ")
        ));
    }
    progress(Progress { stage: "Finding the ability bar", done: total, total, game_start: 0 });
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voting() {
        assert_eq!(decide(&[]), None);
        assert_eq!(decide(&[4]), Some(4));
        assert_eq!(decide(&[4, 4]), Some(4));
        assert_eq!(decide(&[4, 7]), None);
        assert_eq!(decide(&[4, 4, 7]), None);
        assert_eq!(decide(&[4, 4, 4, 7]), Some(4));
        assert!(settled(&[3, 3]) && !settled(&[3]) && !settled(&[3, 4]));
    }

    #[test]
    fn layouts_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("l.json");
        let r = |x: f32| vision::Rect { x, y: 0.9, w: 0.03, h: 0.05 };
        let l = Layout { slots: [r(0.4), r(0.44), r(0.48), r(0.52)] };
        let mut ls = Layouts::default();
        assert!(ls.add((2560, 1440), l));
        assert!(!ls.add((2560, 1440), l), "same place twice");
        ls.save(&file).unwrap();
        let back = Layouts::load(&file);
        assert_eq!(back.get((2560, 1440)), vec![l]);
        // Same shape, other size: the same place.
        assert_eq!(back.get((1280, 720)), vec![l]);
        assert!(back.get((1280, 1024)).is_empty());
        let mut back = back;
        assert!(!back.add((1920, 1080), l), "same place, same shape");
        assert_eq!(back.count(), 1);
    }

    #[test]
    fn spreads_frames_over_the_game() {
        let dir = tempfile::tempdir().unwrap();
        let clips: Vec<library::ClipRow> = (0..6)
            .map(|i| {
                let path = dir.path().join(format!("{i}.mp4"));
                std::fs::write(&path, b"x").unwrap();
                library::ClipRow { id: i, favorite: false, match_id: Some(1), start: i as f64 * 100.0, end: i as f64 * 100.0 + 20.0, path: path.to_string_lossy().into(), thumbnail_path: None, title: String::new(), auto: true, created_at: 0, audio: String::new(), web: 0 }
            })
            .collect();
        let f = frames_for(&clips);
        assert_eq!(f.len(), 8);
        assert!(f[0].0.ends_with("5.mp4") && f[1].0.ends_with("0.mp4"));
        assert!((f[0].1 - 7.0).abs() < 1e-9 && (f[4].1 - 15.0).abs() < 1e-9);
    }
}

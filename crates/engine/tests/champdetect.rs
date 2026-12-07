//! "Recognise from video" end to end: clips made from a real in-game frame
//! (Kalista over snowy ground, `crates/vision/tests/fixtures`), imported
//! matches without a champion, and a fresh start with no saved places.

use engine::champdetect::{run, Layouts};
use library::{Ffmpeg, Library, NewClip, NewMatch};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use vision::image::RgbImage;

fn fixtures() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../vision/tests/fixtures")
}

fn matcher() -> vision::Matcher {
    let dir = fixtures().join("icons");
    let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().filter_map(|e| e.file_name().to_string_lossy().split_once('-').map(|(n, _)| n.to_string())).collect();
    names.sort();
    names.dedup();
    let champs = names
        .into_iter()
        .map(|n| {
            let icon = |k: usize| vision::image::open(dir.join(format!("{n}-{k}.png"))).unwrap().to_rgb8();
            let icons: [RgbImage; 4] = [icon(0), icon(1), icon(2), icon(3)];
            (n.clone(), n, icons)
        })
        .collect();
    vision::Matcher::new(champs)
}

#[test]
fn recognises_imported_matches_from_their_clips() {
    let ffmpeg = Ffmpeg::locate(None);
    if !ffmpeg.is_available() {
        eprintln!("ffmpeg not found; skipped");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    // A few seconds of video of the frame, as H.264 clips like Outplayed's,
    // saved at a different resolution for each game (as in a real library:
    // 720p, 1080p and 1440p), so no two games share a frame size.
    let make_clip = |w: u32, h: u32| {
        let clip = dir.path().join(format!("clip{w}.mp4"));
        let ok = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-loop", "1", "-i"])
            .arg(fixtures().join("kalista-1000x563.jpg"))
            .args(["-t", "4", "-r", "10", "-vf", &format!("scale={w}:{h}"), "-pix_fmt", "yuv420p", "-c:v", "libx264", "-y"])
            .arg(&clip)
            .status()
            .unwrap()
            .success();
        assert!(ok, "could not make the test clip");
        clip
    };
    let clips = [make_clip(1280, 720), make_clip(1920, 1080), make_clip(2560, 1440)];

    let mut lib = Library::open_in_memory().unwrap();
    let mut ids = Vec::new();
    for g in 0..3 {
        let id = lib.insert_match(&NewMatch { started_at: 1_700_000_000 + g * 3600, champion: String::new(), game_mode: engine::import::MODE.into(), recording_path: None }).unwrap();
        for c in 0..2 {
            let path = dir.path().join(format!("g{g}c{c}.mp4"));
            std::fs::copy(&clips[g as usize], &path).unwrap();
            lib.insert_clip(&NewClip { match_id: Some(id), start: c as f64 * 60.0, end: c as f64 * 60.0 + 4.0, path: path.to_string_lossy().into(), thumbnail_path: None, title: String::new(), auto: true, created_at: 0 }).unwrap();
        }
        ids.push(id);
    }

    let mut layouts = Layouts::default();
    let report = run(&mut lib, &ffmpeg, &matcher(), &mut layouts, &dir.path().join("layouts.json"), &AtomicBool::new(false), &mut |_| {}).unwrap();
    for n in &report.notes {
        eprintln!("{n}");
    }
    assert_eq!((report.filled, report.needed), (3, 3), "{:?}", report.notes);
    for id in ids {
        assert_eq!(lib.get_match(id).unwrap().champion, "Kalista");
    }
}

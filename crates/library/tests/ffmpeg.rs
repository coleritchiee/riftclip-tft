//! Runs the real ffmpeg against a generated fragmented recording that mimics
//! what the recorder writes (H.264 60 fps, 1 s keyframes, AAC, fragmented MP4).
//! Skipped when ffmpeg/ffprobe are not installed.

use library::Ffmpeg;
use std::path::Path;
use std::process::Command;

fn have(tool: &str) -> bool {
    Command::new(tool).arg("-version").output().is_ok_and(|o| o.status.success())
}

fn duration(path: &Path) -> f64 {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", "format=duration", "-of", "default=nw=1:nk=1"])
        .arg(path)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse().unwrap()
}

fn stream_kinds(path: &Path) -> String {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", "stream=codec_name", "-of", "csv=p=0"])
        .arg(path)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).split_whitespace().collect::<Vec<_>>().join(",")
}

#[test]
fn remux_cut_and_thumbnail() {
    if !have("ffmpeg") || !have("ffprobe") {
        eprintln!("skipping: ffmpeg/ffprobe not installed");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let raw = dir.path().join("raw.mp4");
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=320x180:rate=60", "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000"])
        .args(["-t", "20", "-c:v", "libx264", "-preset", "ultrafast", "-g", "60", "-keyint_min", "60", "-sc_threshold", "0", "-bf", "0", "-pix_fmt", "yuv420p"])
        .args(["-c:a", "aac", "-movflags", "frag_keyframe+empty_moov+default_base_moof"])
        .arg(&raw)
        .status()
        .unwrap();
    assert!(status.success());

    let ff = Ffmpeg::locate(None);
    assert!(ff.is_available());

    let full = dir.path().join("full.mp4");
    ff.remux(&raw, &full).unwrap();
    assert!((duration(&full) - 20.0).abs() < 0.2, "remux keeps the length: {}", duration(&full));
    assert_eq!(stream_kinds(&full), "h264,aac");

    // Cut 7.4 s – 13.4 s. With 1 s keyframes the clip may start up to 1 s early.
    let clip = dir.path().join("clip.mp4");
    let from = ff.cut(&full, 7.4, 13.4, &clip).unwrap();
    assert!((6.3..=7.4).contains(&from), "starts on the keyframe at or before 7.4 s: {from}");
    let d = duration(&clip);
    assert!((5.9..=7.1).contains(&d), "clip length within one keyframe interval: {d}");
    assert!((d - (13.4 - from)).abs() < 0.15, "runs from the keyframe to the end asked for: {d} vs {}", 13.4 - from);
    // Picture and sound start together (they used to differ by up to a second).
    let starts = std::process::Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", "stream=start_time", "-of", "csv=p=0"])
        .arg(&clip)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.trim().trim_end_matches(',').parse::<f64>().ok()).collect::<Vec<_>>())
        .unwrap_or_default();
    if starts.len() == 2 {
        assert!((starts[0] - starts[1]).abs() < 0.05, "tracks start together: {starts:?}");
    }
    assert_eq!(stream_kinds(&clip), "h264,aac");

    let thumb = dir.path().join("thumb.jpg");
    ff.thumbnail(&full, 5.0, &thumb).unwrap();
    assert!(std::fs::metadata(&thumb).unwrap().len() > 500);

    assert!(ff.cut(&full, 5.0, 5.0, &clip).is_err());
    let err = ff.remux(&dir.path().join("missing.mp4"), &full).unwrap_err();
    assert!(matches!(err, library::Error::Ffmpeg(_)));
    assert!(!Ffmpeg::new(dir.path().join("no-such-ffmpeg")).is_available());
}

/// A recording with the default mix and each source on its own track: the
/// remux keeps every track, and a clip can be cut with other tracks mixed.
#[test]
fn several_audio_tracks_survive_and_mix() {
    if !have("ffmpeg") || !have("ffprobe") {
        eprintln!("skipping: ffmpeg/ffprobe not installed");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let raw = dir.path().join("raw.mp4");
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=320x180:rate=60"])
        .args(["-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000", "-f", "lavfi", "-i", "sine=frequency=660:sample_rate=48000", "-f", "lavfi", "-i", "sine=frequency=880:sample_rate=48000"])
        .args(["-map", "0:v", "-map", "1:a", "-map", "2:a", "-map", "3:a", "-ac", "2"])
        .args(["-t", "12", "-c:v", "libx264", "-preset", "ultrafast", "-g", "60", "-keyint_min", "60", "-sc_threshold", "0", "-bf", "0", "-pix_fmt", "yuv420p"])
        .args(["-c:a", "aac", "-movflags", "frag_keyframe+empty_moov+default_base_moof"])
        .arg(&raw)
        .status()
        .unwrap();
    assert!(status.success());
    let ff = Ffmpeg::locate(None);
    let full = dir.path().join("full.mp4");
    ff.remux(&raw, &full).unwrap();
    assert_eq!(stream_kinds(&full), "h264,aac,aac,aac", "every audio track kept");

    let clip = dir.path().join("clip.mp4");
    let from = ff.cut_with_audio(&full, 4.4, 8.4, &clip, Some(&[(1, 1.0), (2, 0.5)])).unwrap();
    assert!((3.3..=4.4).contains(&from), "starts on a keyframe: {from}");
    assert_eq!(stream_kinds(&clip), "h264,aac", "one mixed sound");
    let d = duration(&clip);
    assert!((d - (8.4 - from)).abs() < 0.15, "length: {d}");

    // No mix asked for: the first track, copied.
    let plain = dir.path().join("plain.mp4");
    ff.cut_with_audio(&full, 4.4, 8.4, &plain, None).unwrap();
    assert_eq!(stream_kinds(&plain), "h264,aac");
}

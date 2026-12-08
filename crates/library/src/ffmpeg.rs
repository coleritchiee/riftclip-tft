//! Thin wrapper around the `ffmpeg` executable for the three file operations
//! the library needs. All of them copy streams without re-encoding except the
//! thumbnail.

use crate::{Error, Result};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Clone)]
pub struct Ffmpeg {
    exe: PathBuf,
}

fn secs(t: f64) -> OsString {
    format!("{:.3}", t.max(0.0)).into()
}

/// Arguments to turn a fragmented recording into a normal, instantly seekable MP4.
pub fn remux_args(src: &Path, dst: &Path) -> Vec<OsString> {
    vec![
        "-y".into(), "-v".into(), "error".into(),
        "-i".into(), src.into(),
        // Every track: with Discord or the microphone recorded there are several sounds.
        "-map".into(), "0".into(),
        "-c".into(), "copy".into(),
        "-movflags".into(), "+faststart".into(),
        dst.into(),
    ]
}

/// Arguments to make the web copy of a clip: 720p at 60 fps, about 4 Mbps,
/// H.264 and AAC, able to start playing before it has fully loaded. `encoder`
/// is "h264_nvenc" (the graphics card, when there is one) or "libx264".
pub fn web_copy_args(src: &Path, dst: &Path, encoder: &str) -> Vec<OsString> {
    let mut a: Vec<OsString> = vec![
        "-y".into(), "-v".into(), "error".into(),
        "-i".into(), src.into(),
        "-vf".into(), "scale=-2:720:flags=lanczos,fps=60".into(),
        "-c:v".into(), encoder.into(),
    ];
    if encoder == "h264_nvenc" {
        a.extend(["-preset", "p5", "-rc", "vbr"].map(OsString::from));
    } else {
        a.extend(["-preset", "medium"].map(OsString::from));
    }
    a.extend(
        ["-profile:v", "high", "-pix_fmt", "yuv420p", "-b:v", "4M", "-maxrate", "5M", "-bufsize", "8M", "-g", "120", "-c:a", "aac", "-b:a", "128k", "-ac", "2", "-movflags", "+faststart"]
            .map(OsString::from),
    );
    a.push(dst.into());
    a
}

/// Arguments to list the keyframes of `src` between `from` and `to` seconds
/// (only keyframes are decoded, so this is quick). `showinfo` prints each
/// one's time on stderr; see [`parse_keyframes`].
pub fn keyframes_args(src: &Path, from: f64, to: f64) -> Vec<OsString> {
    vec![
        "-v".into(), "info".into(),
        "-copyts".into(),
        "-skip_frame".into(), "nokey".into(),
        "-ss".into(), secs(from.max(0.0)),
        "-to".into(), secs(to),
        "-i".into(), src.into(),
        "-an".into(), "-map".into(), "0:v:0".into(),
        "-vf".into(), "showinfo".into(),
        "-f".into(), "null".into(), "-".into(),
    ]
}

/// Keyframe times from the `showinfo` lines `keyframes_args` makes ffmpeg print.
pub fn parse_keyframes(stderr: &str) -> Vec<f64> {
    stderr
        .lines()
        .filter(|l| l.contains("Parsed_showinfo"))
        .filter_map(|l| l.split("pts_time:").nth(1))
        .filter_map(|rest| rest.split_whitespace().next()?.parse::<f64>().ok())
        .collect()
}

/// Arguments to cut `[start, end]` seconds out of `src` without re-encoding.
/// The cut starts on the keyframe at or before `start`.
pub fn cut_args(src: &Path, start: f64, end: f64, dst: &Path) -> Vec<OsString> {
    vec![
        "-y".into(), "-v".into(), "error".into(),
        "-ss".into(), secs(start),
        "-i".into(), src.into(),
        "-t".into(), secs(end - start),
        "-c".into(), "copy".into(),
        "-avoid_negative_ts".into(), "make_zero".into(),
        "-movflags".into(), "+faststart".into(),
        dst.into(),
    ]
}

/// Arguments to cut `[start, end]` out of `src` like [`cut_args`], with the
/// sound made from other audio tracks than the first: `mix` lists (audio
/// track index, volume). The picture is copied; only the sound is encoded.
/// The tracks are added with `amerge` and `pan` (exact sums, on any ffmpeg).
pub fn cut_mix_args(src: &Path, start: f64, end: f64, dst: &Path, mix: &[(usize, f32)]) -> Vec<OsString> {
    let inputs: String = mix.iter().map(|(t, _)| format!("[0:a:{t}]")).collect();
    let (left, right): (Vec<String>, Vec<String>) = mix
        .iter()
        .enumerate()
        .map(|(i, (_, v))| (format!("{v:.2}*c{}", 2 * i), format!("{v:.2}*c{}", 2 * i + 1)))
        .unzip();
    let merge = if mix.len() > 1 { format!("amerge=inputs={},", mix.len()) } else { String::new() };
    let graph = format!("{inputs}{merge}pan=stereo|c0={}|c1={}[aout]", left.join("+"), right.join("+"));
    vec![
        "-y".into(), "-v".into(), "error".into(),
        "-ss".into(), secs(start),
        "-i".into(), src.into(),
        "-t".into(), secs(end - start),
        "-filter_complex".into(), graph.into(),
        "-map".into(), "0:v:0".into(), "-map".into(), "[aout]".into(),
        "-c:v".into(), "copy".into(),
        "-c:a".into(), "aac".into(), "-b:a".into(), "192k".into(),
        "-avoid_negative_ts".into(), "make_zero".into(),
        "-movflags".into(), "+faststart".into(),
        dst.into(),
    ]
}

/// Arguments to copy `src` to `dst` (made seekable) with the sound moved
/// `audio_earlier_ms` earlier relative to the picture (negative: later),
/// without re-encoding: the other track is started that much later.
pub fn sync_args(src: &Path, dst: &Path, audio_earlier_ms: f64) -> Vec<OsString> {
    let shift = format!("{:.3}", audio_earlier_ms.abs() / 1000.0);
    let (video_offset, audio_offset) = if audio_earlier_ms >= 0.0 { (shift, "0".to_string()) } else { ("0".to_string(), shift) };
    vec![
        "-y".into(), "-v".into(), "error".into(),
        "-itsoffset".into(), video_offset.into(), "-i".into(), src.into(),
        "-itsoffset".into(), audio_offset.into(), "-i".into(), src.into(),
        "-map".into(), "0:v:0".into(), "-map".into(), "1:a?".into(),
        "-c".into(), "copy".into(),
        "-movflags".into(), "+faststart".into(),
        dst.into(),
    ]
}

/// Arguments to join recordings end to end without re-encoding. `list` is a
/// concat list file naming the parts (see [`concat_list`]).
pub fn concat_args(list: &Path, dst: &Path) -> Vec<OsString> {
    vec![
        "-y".into(), "-v".into(), "error".into(),
        "-f".into(), "concat".into(), "-safe".into(), "0".into(),
        "-i".into(), list.into(),
        "-map".into(), "0".into(),
        "-c".into(), "copy".into(),
        "-movflags".into(), "+faststart".into(),
        dst.into(),
    ]
}

/// Contents of an ffmpeg concat list for `parts`.
pub fn concat_list(parts: &[&Path]) -> String {
    parts
        .iter()
        .map(|p| format!("file '{}'\n", p.to_string_lossy().replace('\\', "/").replace('\'', "'\\''")))
        .collect()
}

/// Arguments to save one frame at `at` seconds as a small JPEG (clip cards).
pub fn thumbnail_args(src: &Path, at: f64, dst: &Path) -> Vec<OsString> {
    vec![
        "-y".into(), "-v".into(), "error".into(),
        "-ss".into(), secs(at),
        "-i".into(), src.into(),
        "-frames:v".into(), "1".into(),
        "-vf".into(), "scale=480:-2".into(),
        "-q:v".into(), "4".into(),
        dst.into(),
    ]
}

/// Arguments to save one frame at `at` seconds as a full-resolution JPEG
/// (the match picture shown in the player before it plays).
pub fn poster_args(src: &Path, at: f64, dst: &Path) -> Vec<OsString> {
    vec![
        "-y".into(), "-v".into(), "error".into(),
        "-ss".into(), secs(at),
        "-i".into(), src.into(),
        "-frames:v".into(), "1".into(),
        "-q:v".into(), "2".into(),
        dst.into(),
    ]
}

/// Arguments to write one full-resolution frame at `at` seconds to stdout as
/// an uncompressed-ish PNG (quick to make and to read back).
pub fn frame_args(src: &Path, at: f64) -> Vec<OsString> {
    vec![
        "-v".into(), "error".into(),
        "-ss".into(), secs(at),
        "-i".into(), src.into(),
        "-frames:v".into(), "1".into(),
        "-an".into(),
        "-c:v".into(), "png".into(), "-compression_level".into(), "1".into(),
        "-f".into(), "image2pipe".into(), "-".into(),
    ]
}

/// Length of an MP4 file in seconds, read from its movie header (no ffmpeg
/// needed). `None` if the file has none (e.g. a fragmented one still being
/// written) or is not an MP4.
pub fn mp4_duration(path: &Path) -> Option<f64> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    // Box header: size, type; size 1 means a 64-bit size follows.
    let header = |f: &mut std::fs::File, at: u64| -> Option<(u64, [u8; 4], u64)> {
        f.seek(SeekFrom::Start(at)).ok()?;
        let mut h = [0u8; 8];
        f.read_exact(&mut h).ok()?;
        let size = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as u64;
        let kind = [h[4], h[5], h[6], h[7]];
        if size == 1 {
            let mut big = [0u8; 8];
            f.read_exact(&mut big).ok()?;
            Some((u64::from_be_bytes(big), kind, 16))
        } else if size == 0 {
            Some((len - at, kind, 8))
        } else {
            Some((size, kind, 8))
        }
    };
    // Top level: find moov; inside it: mvhd.
    let mut at = 0;
    let (moov_at, moov_end) = loop {
        let (size, kind, head) = header(&mut f, at)?;
        if size < head {
            return None;
        }
        if &kind == b"moov" {
            break (at + head, at + size);
        }
        at += size;
        if at >= len {
            return None;
        }
    };
    let mut at = moov_at;
    while at < moov_end {
        let (size, kind, head) = header(&mut f, at)?;
        if size < head {
            return None;
        }
        if &kind == b"mvhd" {
            f.seek(SeekFrom::Start(at + head)).ok()?;
            let mut body = [0u8; 32];
            f.read_exact(&mut body).ok()?;
            let (scale, duration) = if body[0] == 1 {
                (u32::from_be_bytes(body[20..24].try_into().ok()?) as f64, u64::from_be_bytes(body[24..32].try_into().ok()?) as f64)
            } else {
                (u32::from_be_bytes(body[12..16].try_into().ok()?) as f64, u32::from_be_bytes(body[16..20].try_into().ok()?) as f64)
            };
            return (scale > 0.0 && duration > 0.0).then(|| duration / scale);
        }
        at += size;
    }
    None
}

/// Width of a JPEG image in pixels, read from its frame header.
pub fn jpeg_width(path: &Path) -> Option<u32> {
    let data = std::fs::read(path).ok()?;
    if data.get(..2)? != [0xFF, 0xD8] {
        return None;
    }
    let mut i = 2;
    while i + 4 <= data.len() {
        if data[i] != 0xFF {
            return None;
        }
        let marker = data[i + 1];
        if marker == 0xFF {
            i += 1;
            continue;
        }
        let len = u16::from_be_bytes([data[i + 2], data[i + 3]]) as usize;
        // Start-of-frame markers (C0..CF except C4, C8, CC) hold the size.
        if (0xC0..=0xCF).contains(&marker) && ![0xC4, 0xC8, 0xCC].contains(&marker) {
            let w = data.get(i + 7..i + 9)?;
            return Some(u16::from_be_bytes([w[0], w[1]]) as u32);
        }
        i += 2 + len;
    }
    None
}

impl Ffmpeg {
    pub fn new(exe: impl Into<PathBuf>) -> Self {
        Ffmpeg { exe: exe.into() }
    }

    /// Use `configured` if given, else an `ffmpeg` next to the running
    /// program, else whatever `ffmpeg` is on PATH.
    pub fn locate(configured: Option<&Path>) -> Self {
        if let Some(p) = configured {
            return Ffmpeg::new(p);
        }
        let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
        if let Some(beside) = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join(name))) {
            if beside.is_file() {
                return Ffmpeg::new(beside);
            }
        }
        Ffmpeg::new(name)
    }

    /// Whether the executable can be started at all.
    /// The ffmpeg program used.
    pub fn path(&self) -> &Path {
        &self.exe
    }

    pub fn is_available(&self) -> bool {
        self.command().arg("-version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(&self.exe);
        cmd.stdin(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console flash
        }
        cmd
    }

    /// Like `run`, reporting how far through `length` seconds of media
    /// ffmpeg is (0 to 1) as it works.
    fn run_with_progress(&self, args: Vec<OsString>, length: f64, progress: &mut dyn FnMut(f64)) -> Result<()> {
        use std::io::{BufRead, Read};
        let mut child = self
            .command()
            .args(["-progress", "pipe:1", "-nostats"])
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| Error::Ffmpeg(format!("could not start {}: {e}", self.exe.display())))?;
        // Read errors on their own thread so a full pipe never blocks ffmpeg.
        let mut stderr = child.stderr.take();
        let errors = std::thread::spawn(move || {
            let mut text = String::new();
            if let Some(e) = stderr.as_mut() {
                let _ = e.read_to_string(&mut text);
            }
            text
        });
        if let Some(out) = child.stdout.take() {
            for line in std::io::BufReader::new(out).lines().map_while(|l| l.ok()) {
                if let Some(us) = line.strip_prefix("out_time_us=").and_then(|v| v.trim().parse::<f64>().ok()) {
                    if length > 0.0 {
                        progress((us / 1e6 / length).clamp(0.0, 1.0));
                    }
                }
            }
        }
        let status = child.wait().map_err(|e| Error::Ffmpeg(e.to_string()))?;
        let errors = errors.join().unwrap_or_default();
        if status.success() {
            progress(1.0);
            Ok(())
        } else {
            Err(Error::Ffmpeg(errors.trim().to_string()))
        }
    }

    fn run(&self, args: Vec<OsString>) -> Result<()> {
        let out = self
            .command()
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| Error::Ffmpeg(format!("could not start {}: {e}", self.exe.display())))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(Error::Ffmpeg(String::from_utf8_lossy(&out.stderr).trim().to_string()))
        }
    }

    /// Finalize a recording; with `audio_earlier_ms` not zero, also move its
    /// sound (see [`sync_args`]).
    pub fn remux_synced(&self, src: &Path, dst: &Path, audio_earlier_ms: f64) -> Result<()> {
        if audio_earlier_ms.abs() < 0.5 {
            self.remux(src, dst)
        } else {
            self.run(sync_args(src, dst, audio_earlier_ms))
        }
    }

    /// Move the sound of `file` in place (through a temporary file beside it).
    pub fn shift_audio(&self, file: &Path, audio_earlier_ms: f64) -> Result<()> {
        self.shift_audio_with_progress(file, audio_earlier_ms, 0.0, &mut |_| {})
    }

    /// [`Ffmpeg::shift_audio`], reporting progress through `length` seconds.
    pub fn shift_audio_with_progress(&self, file: &Path, audio_earlier_ms: f64, length: f64, progress: &mut dyn FnMut(f64)) -> Result<()> {
        let tmp = file.with_extension("sync.mp4");
        if let Err(e) = self.run_with_progress(sync_args(file, &tmp, audio_earlier_ms), length, progress) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        std::fs::rename(&tmp, file).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            Error::Ffmpeg(format!("could not replace {} (is it open somewhere?): {e}", file.display()))
        })
    }

    pub fn remux(&self, src: &Path, dst: &Path) -> Result<()> {
        self.run(remux_args(src, dst))
    }

    /// Join `parts` end to end into `dst`.
    pub fn concat(&self, parts: &[&Path], dst: &Path) -> Result<()> {
        let list = dst.with_extension("parts.txt");
        std::fs::write(&list, concat_list(parts)).map_err(|e| Error::Ffmpeg(format!("could not write {}: {e}", list.display())))?;
        let result = self.run(concat_args(&list, dst));
        let _ = std::fs::remove_file(&list);
        result
    }

    /// Cut `[start, end]` out of `src` without re-encoding. Returns where the
    /// clip really starts: the keyframe at or before `start`.
    ///
    /// The video of a copied cut can only start on a keyframe, but newer
    /// ffmpeg versions start the sound exactly at the time asked for and then
    /// line both up at zero, so the sound ran ahead of the picture by up to a
    /// keyframe interval (a second). Cutting from the keyframe itself starts
    /// both tracks at the same moment on any version.
    pub fn cut(&self, src: &Path, start: f64, end: f64, dst: &Path) -> Result<f64> {
        if end <= start {
            return Err(Error::Ffmpeg("clip end must be after its start".into()));
        }
        let from = self.keyframe_at_or_before(src, start).unwrap_or(start);
        // Just after the keyframe, so rounding can never land the seek on the
        // keyframe before it.
        self.run(cut_args(src, from + 0.002, end, dst))?;
        Ok(from)
    }

    /// [`Ffmpeg::cut`] with the sound mixed from other audio tracks (see
    /// [`cut_mix_args`]); `None` keeps the first track as it is.
    pub fn cut_with_audio(&self, src: &Path, start: f64, end: f64, dst: &Path, mix: Option<&[(usize, f32)]>) -> Result<f64> {
        let Some(mix) = mix.filter(|m| !m.is_empty()) else { return self.cut(src, start, end, dst) };
        if end <= start {
            return Err(Error::Ffmpeg("clip end must be after its start".into()));
        }
        let from = self.keyframe_at_or_before(src, start).unwrap_or(start);
        self.run(cut_mix_args(src, from + 0.002, end, dst, mix))?;
        Ok(from)
    }

    /// Make the web copy of a clip (see [`web_copy_args`]): on the graphics
    /// card when it can, else on the processor.
    pub fn web_copy(&self, src: &Path, dst: &Path) -> Result<()> {
        self.run(web_copy_args(src, dst, "h264_nvenc")).or_else(|_| self.run(web_copy_args(src, dst, "libx264")))
    }

    /// The last keyframe at or before `t` (within the 2.5 s before it), if found.
    pub fn keyframe_at_or_before(&self, src: &Path, t: f64) -> Option<f64> {
        let out = self.command().args(keyframes_args(src, t - 2.5, t + 0.1)).stdout(Stdio::null()).stderr(Stdio::piped()).output().ok()?;
        if !out.status.success() {
            return None;
        }
        parse_keyframes(&String::from_utf8_lossy(&out.stderr)).into_iter().filter(|k| *k <= t + 0.0005).fold(None, |best: Option<f64>, k| Some(best.map_or(k, |b| b.max(k))))
    }

    pub fn thumbnail(&self, src: &Path, at: f64, dst: &Path) -> Result<()> {
        self.run(thumbnail_args(src, at, dst))
    }

    /// One full-resolution frame as PNG bytes.
    pub fn frame_png(&self, src: &Path, at: f64) -> Result<Vec<u8>> {
        let out = self
            .command()
            .args(frame_args(src, at))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| Error::Ffmpeg(format!("could not start {}: {e}", self.exe.display())))?;
        if out.status.success() && out.stdout.starts_with(b"\x89PNG") {
            Ok(out.stdout)
        } else {
            Err(Error::Ffmpeg(String::from_utf8_lossy(&out.stderr).trim().to_string()))
        }
    }

    /// Full-resolution frame, written beside `dst` first so a failure leaves
    /// any existing picture in place.
    pub fn poster(&self, src: &Path, at: f64, dst: &Path) -> Result<()> {
        let tmp = dst.with_extension("tmp.jpg");
        self.run(poster_args(src, at, &tmp))?;
        std::fs::rename(&tmp, dst).map_err(|e| Error::Ffmpeg(format!("could not save {}: {e}", dst.display())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyframe_times_are_read_from_showinfo() {
        let err = "[Parsed_showinfo_0 @ 0x5] n:   0 pts: 121281 pts_time:2.02135 duration: 1000 fmt:yuv420p iskey:1\n\
                   frame=    1 fps=0.0 q=-0.0 size=N/A time=00:00:02.02\n\
                   [Parsed_showinfo_0 @ 0x5] n:   1 pts: 181281 pts_time:3.02135 duration: 1000 iskey:1\n";
        assert_eq!(parse_keyframes(err), vec![2.02135, 3.02135]);
        assert!(parse_keyframes("nothing here").is_empty());
    }

    #[test]
    fn reads_jpeg_width() {
        let dir = std::env::temp_dir().join(format!("riftclip-jpeg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // SOI, an APP0 segment, then a baseline frame header 2560 x 1440.
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x4A, 0x46];
        jpeg.extend([0xFF, 0xC0, 0x00, 0x11, 0x08, 0x05, 0xA0, 0x0A, 0x00, 0x03]);
        let path = dir.join("a.jpg");
        std::fs::write(&path, &jpeg).unwrap();
        assert_eq!(jpeg_width(&path), Some(2560));
        std::fs::write(&path, b"not a jpeg").unwrap();
        assert_eq!(jpeg_width(&path), None);
        assert_eq!(jpeg_width(&dir.join("missing.jpg")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn poster_keeps_full_resolution() {
        let args: Vec<String> = poster_args(Path::new("in.mp4"), 120.0, Path::new("out.jpg")).iter().map(|a| a.to_string_lossy().into_owned()).collect();
        assert!(!args.iter().any(|a| a.starts_with("scale=")));
        assert!(args.windows(2).any(|w| w == ["-ss", "120.000"]));
    }
}

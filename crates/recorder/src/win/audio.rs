//! The recording's sound, from WASAPI: the game alone (process loopback, the
//! default), or the whole computer (loopback of the default output device),
//! plus optionally Discord (process loopback of Discord: the others' voices)
//! and the default microphone. Each source is kept in step with the video on
//! its own (see `sync.rs`), then they are mixed into the one track (`mix.rs`).

use super::encoder::{AUDIO_BLOCK, AUDIO_RATE};
use super::{qpc_100ns, Shared};
use crate::mix::Mixer;
use crate::sync::AudioAligner;
use crate::AudioSources;
use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use wasapi::{AudioCaptureClient, AudioClient, DeviceEnumerator, Direction, Handle, SampleType, StreamMode, WaveFormat};

const TICKS: i64 = 10_000_000;
/// Buffer asked for on the extra sources: room for the 10 ms polling below.
const EXTRA_BUFFER_HNS: i64 = 2_000_000;

/// Active capture devices: (id, name). On a thread of its own, so COM is
/// set up the way the audio code needs whatever thread calls this.
pub(crate) fn microphones() -> Vec<(String, String)> {
    std::thread::spawn(|| {
        let _ = wasapi::initialize_mta();
        let Ok(list) = DeviceEnumerator::new().and_then(|e| e.get_device_collection(Direction::Capture)) else { return Vec::new() };
        let n = list.get_nbr_devices().unwrap_or(0);
        (0..n)
            .filter_map(|i| list.get_device_at_index(i).ok())
            .filter_map(|d| Some((d.get_id().ok()?, d.get_friendlyname().unwrap_or_else(|_| "Microphone".into()))))
            .collect()
    })
    .join()
    .unwrap_or_default()
}

#[derive(Clone, Copy)]
enum Kind {
    Game(u32),
    WholeComputer,
    Discord,
    Mic,
}

impl Kind {
    /// The name the track gets (see `Stats::audio_tracks`).
    fn key(self) -> &'static str {
        match self {
            Kind::Game(_) => "game",
            Kind::WholeComputer => "system",
            Kind::Discord => "discord",
            Kind::Mic => "mic",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Kind::Game(_) => "game",
            Kind::WholeComputer => "whole computer",
            Kind::Discord => "Discord",
            Kind::Mic => "microphone",
        }
    }
}

struct Source {
    kind: Kind,
    client: AudioClient,
    event: Handle,
    capture: AudioCaptureClient,
    volume: f32,
}

/// Open one source in the shared float format the mixer works in. `mic`:
/// the microphone's device id (empty: the Windows default); `notes` gets
/// anything worth reporting (a chosen microphone that is gone).
fn open_source(kind: Kind, volume: f32, mic: &str, notes: &mut Vec<String>) -> Result<Source, String> {
    let format = WaveFormat::new(32, 32, SampleType::Float, AUDIO_RATE as usize, 2, None);
    let what = kind.name();
    let (mut client, buffer) = match kind {
        // Unchanged from game-only recording.
        Kind::Game(pid) => (AudioClient::new_application_loopback_client(pid, true).map_err(|e| format!("open {what} audio: {e}"))?, 0),
        Kind::Discord => {
            let pid = discord_pid().ok_or_else(|| "Discord is not running".to_string())?;
            (AudioClient::new_application_loopback_client(pid, true).map_err(|e| format!("open {what} audio: {e}"))?, EXTRA_BUFFER_HNS)
        }
        Kind::WholeComputer | Kind::Mic => {
            let direction = if matches!(kind, Kind::Mic) { Direction::Capture } else { Direction::Render };
            let enumerator = DeviceEnumerator::new().map_err(|e| format!("find the {what} device: {e}"))?;
            let chosen = if matches!(kind, Kind::Mic) && !mic.is_empty() {
                let found = enumerator.get_device(mic).ok();
                if found.is_none() {
                    notes.push("the chosen microphone was not found; the Windows default was used".into());
                }
                found
            } else {
                None
            };
            let device = match chosen {
                Some(d) => d,
                None => enumerator.get_default_device(direction).map_err(|e| format!("find the {what} device: {e}"))?,
            };
            (device.get_iaudioclient().map_err(|e| format!("open {what} audio: {e}"))?, EXTRA_BUFFER_HNS)
        }
    };
    // A render device opened for capture records what it plays (loopback).
    let mode = StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: buffer };
    client.initialize_client(&format, Direction::Capture, mode, None).map_err(|e| format!("initialize {what} audio: {e}"))?;
    let event = client.set_get_eventhandle().map_err(|e| format!("{what} audio event: {e}"))?;
    let capture = client.get_audiocaptureclient().map_err(|e| format!("{what} audio capture: {e}"))?;
    Ok(Source { kind, client, event, capture, volume })
}

/// The Discord process whose parent is not Discord (the app's root, whose
/// process tree includes the voice engine). Stable, PTB and Canary.
fn discord_pid() -> Option<u32> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    const NAMES: [&str; 3] = ["discord.exe", "discordptb.exe", "discordcanary.exe"];
    let mut found: Vec<(u32, u32)> = Vec::new(); // (pid, parent)
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(snap, &mut entry).is_ok();
        while ok {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_lowercase();
            if NAMES.contains(&name.as_str()) {
                found.push((entry.th32ProcessID, entry.th32ParentProcessID));
            }
            ok = Process32NextW(snap, &mut entry).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    found.iter().find(|(_, parent)| !found.iter().any(|(p, _)| p == parent)).map(|(pid, _)| *pid)
}

/// What to open, in order. The first source that opens is the one waited on.
fn wanted(game_pid: u32, s: &AudioSources) -> Vec<(Kind, f32)> {
    let mut list = vec![(Kind::Game(game_pid), s.game_volume)];
    if s.discord {
        list.push((Kind::Discord, s.discord_volume));
    }
    if s.mic {
        list.push((Kind::Mic, s.mic_volume));
    }
    if s.whole_computer {
        list.push((Kind::WholeComputer, s.system_volume));
    }
    list
}

/// Write one stretch of sound: the mix on the first track, then (with
/// several sources) each source on its own.
fn write(shared: &Shared, t: &crate::mix::Take, base: i64, separate: bool) -> Result<(), crate::Error> {
    let pts = base + t.at * TICKS / AUDIO_RATE as i64;
    shared.encoder.write_audio(0, &t.mix, pts)?;
    if separate {
        for (i, pcm) in t.lanes.iter().enumerate() {
            shared.encoder.write_audio(i + 1, pcm, pts)?;
        }
    }
    Ok(())
}

/// Per source: alignment, and capture latency for the report.
struct Lane {
    align: AudioAligner,
    latency_sum: i64,
    alive: bool,
}

/// The audio devices live on their own thread (COM objects stay where they
/// were made). `open` waits until they are ready, `begin` starts capturing.
pub(crate) struct AudioThread {
    go: Sender<Arc<Shared>>,
    thread: JoinHandle<()>,
    /// What each audio track of the file holds (see `Stats::audio_tracks`).
    pub tracks: Vec<String>,
}

impl AudioThread {
    /// Opens the sources asked for. Fails only if none opens; a source that
    /// cannot open (Discord not running, no microphone) is left out and named
    /// in the report written when the recording stops.
    pub fn open(game_pid: u32, sources: &AudioSources) -> Result<Self, String> {
        let wanted = wanted(game_pid, sources);
        let mix_names = sources.mix.clone();
        let mic_device = sources.mic_device.clone();
        let (ready_tx, ready_rx) = channel::<Result<Vec<String>, String>>();
        let (go_tx, go_rx) = channel::<Arc<Shared>>();
        let thread = std::thread::Builder::new()
            .name("riftclip-audio".into())
            .spawn(move || {
                let _ = wasapi::initialize_mta();
                let mut srcs: Vec<Source> = Vec::new();
                let mut missing: Vec<String> = Vec::new();
                let mut notes: Vec<String> = Vec::new();
                for (kind, volume) in wanted {
                    match open_source(kind, volume, &mic_device, &mut notes) {
                        Ok(s) => srcs.push(s),
                        Err(e) => missing.push(e),
                    }
                }
                if srcs.is_empty() {
                    let _ = ready_tx.send(Err(missing.join("; ")));
                    return;
                }
                // One source: one track. Several: the default mix first, then
                // each on its own. A mix naming none of those that opened is
                // the game alone (or whatever opened first).
                let mut in_mix: Vec<bool> = srcs.iter().map(|s| mix_names.iter().any(|n| n == s.kind.key())).collect();
                if !in_mix.contains(&true) {
                    in_mix[0] = true;
                }
                let tracks: Vec<String> = if srcs.len() == 1 {
                    vec![srcs[0].kind.key().to_string()]
                } else {
                    let mixed: Vec<&str> = srcs.iter().zip(&in_mix).filter(|(_, m)| **m).map(|(s, _)| s.kind.key()).collect();
                    std::iter::once(format!("mix:{}", mixed.join(","))).chain(srcs.iter().map(|s| s.kind.key().to_string())).collect()
                };
                let separate = tracks.len() > 1;
                let _ = ready_tx.send(Ok(tracks));
                // Dropped sender means the recording never started.
                let Ok(shared) = go_rx.recv() else { return };

                // Audio is placed by the capture time WASAPI gives each
                // packet, on the same clock as the video frames (see sync.rs).
                // Every source starts its run at the same time, so the mixer
                // can line them up sample by sample.
                let base = (qpc_100ns() - shared.start).max(0);
                let mut mixer = Mixer::new(&srcs.iter().zip(&in_mix).map(|(s, m)| (s.volume, *m)).collect::<Vec<_>>());
                let mut lanes: Vec<Lane> = srcs.iter().map(|_| Lane { align: AudioAligner::new(AUDIO_RATE, base), latency_sum: 0, alive: true }).collect();
                for (i, s) in srcs.iter().enumerate() {
                    if let Err(e) = s.client.start_stream() {
                        missing.push(format!("start {} audio: {e}", s.kind.name()));
                        lanes[i].alive = false;
                        mixer.end(i);
                    }
                }
                let single = srcs.len() == 1;

                'capture: while !shared.stop.load(Ordering::Relaxed) && mixer.any_alive() {
                    // One source: wake on its packets (at least every 100 ms
                    // while it is silent). Several: look at them all every 10 ms.
                    let _ = srcs[0].event.wait_for_event(if single { 100 } else { 10 });

                    for (i, s) in srcs.iter().enumerate() {
                        let lane = &mut lanes[i];
                        if !lane.alive {
                            continue;
                        }
                        loop {
                            let n = match s.capture.get_next_packet_size() {
                                Ok(Some(n)) => n,
                                Ok(None) => break,
                                Err(_) => {
                                    // The device went away (unplugged, Discord closed).
                                    lane.alive = false;
                                    mixer.end(i);
                                    break;
                                }
                            };
                            if n == 0 {
                                break;
                            }
                            let mut packet: VecDeque<u8> = VecDeque::new();
                            let Ok(info) = s.capture.read_from_device_to_deque(&mut packet) else { break };
                            let frames = (packet.len() / 8) as i64; // 2 channels x 4 bytes
                            if frames == 0 {
                                continue;
                            }
                            let now = qpc_100ns();
                            // A usable capture time: reported, not flagged, and recent.
                            let ts = info.timestamp as i64;
                            let captured = (ts > 0 && !info.flags.timestamp_error && (now - ts).abs() < 50_000_000).then_some(ts);
                            if let Some(t) = captured {
                                lane.latency_sum += now - t;
                            }
                            let place = lane.align.place(captured.map(|t| t - shared.start), frames, now - shared.start);
                            mixer.silence(i, place.silence);
                            lane.align.advance(place.silence.max(0));
                            let keep = frames - place.skip;
                            if keep <= 0 {
                                continue;
                            }
                            let samples: Vec<f32> = if info.flags.silent {
                                vec![0.0; keep as usize * 2]
                            } else {
                                packet
                                    .make_contiguous()
                                    .chunks_exact(4)
                                    .skip(place.skip as usize * 2)
                                    .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                                    .collect()
                            };
                            mixer.samples(i, &samples);
                            lane.align.advance(keep);
                        }
                        // Loopback delivers nothing while the sound is silent:
                        // pad so the mixer and the muxer are never left waiting.
                        if lane.alive {
                            let fill = lane.align.idle_fill(qpc_100ns() - shared.start);
                            mixer.silence(i, fill);
                            lane.align.advance(fill.max(0));
                        }
                    }

                    while let Some(t) = mixer.take() {
                        debug_assert_eq!(t.mix.len() % AUDIO_BLOCK as usize, 0);
                        if write(&shared, &t, base, separate).is_err() {
                            break 'capture;
                        }
                    }
                }
                // What the sources still hold.
                for i in 0..srcs.len() {
                    mixer.end(i);
                }
                if let Some(t) = mixer.take() {
                    let _ = write(&shared, &t, base, separate);
                }
                for s in &srcs {
                    let _ = s.client.stop_stream();
                }

                let ms = |samples: i64| samples * 1000 / AUDIO_RATE as i64;
                let mut report: Vec<String> = srcs
                    .iter()
                    .zip(&lanes)
                    .map(|(s, l)| {
                        let a = &l.align;
                        let latency = if a.stamped > 0 { l.latency_sum / a.stamped as i64 / 10_000 } else { 0 };
                        format!(
                            "{} audio: {} packets placed by capture time, {} without one; capture latency about {latency} ms; {} corrections ({} ms of gaps filled, {} ms dropped, {} ms pulled back to arrival time)",
                            s.kind.name(),
                            a.stamped,
                            a.unstamped,
                            a.corrections,
                            ms(a.filled),
                            ms(a.trimmed),
                            ms(a.pulled_back)
                        )
                    })
                    .collect();
                if !missing.is_empty() {
                    report.push(format!("not recorded: {}", missing.join("; ")));
                }
                report.extend(notes);
                *shared.audio_sync.lock().unwrap() = Some(report.join(" | "));
            })
            .map_err(|e| format!("start audio thread: {e}"))?;

        match ready_rx.recv() {
            Ok(Ok(tracks)) => Ok(AudioThread { go: go_tx, thread, tracks }),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("audio thread exited before it was ready".into()),
        }
    }

    pub fn begin(self, shared: Arc<Shared>) -> Self {
        let _ = self.go.send(shared);
        self
    }

    pub fn join(self) {
        drop(self.go);
        let _ = self.thread.join();
    }
}

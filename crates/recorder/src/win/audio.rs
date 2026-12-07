//! WASAPI process loopback: the game's own sound, optionally mixed with
//! Discord's, or everything the computer plays except Riftclip.

use super::encoder::AUDIO_RATE;
use super::{qpc_100ns, Shared};
use crate::sync::{AudioAligner, Mixer};
use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use wasapi::{AudioClient, Direction, SampleType, StreamMode, WaveFormat};

/// The audio device lives on its own thread (COM objects stay where they were
/// made). `open` waits until the device is ready, `begin` starts capturing.
pub(crate) struct AudioThread {
    go: Sender<Arc<Shared>>,
    thread: JoinHandle<()>,
}

/// One process loopback capture: a process (and its children), or with
/// `include` false everything except that process tree.
pub(crate) struct Loopback {
    pub pid: u32,
    pub include: bool,
}

impl AudioThread {
    /// Open the captures. The first is required; later ones (Discord) are
    /// added when they open and skipped when they don't.
    pub fn open(sources: Vec<Loopback>) -> Result<Self, String> {
        let (ready_tx, ready_rx) = channel::<Result<(), String>>();
        let (go_tx, go_rx) = channel::<Arc<Shared>>();
        let thread = std::thread::Builder::new()
            .name("riftclip-audio".into())
            .spawn(move || {
                let _ = wasapi::initialize_mta();
                let open_one = |src: &Loopback| -> Result<_, String> {
                    // The format the game mixes in; converted to 16-bit when mixed.
                    let format = WaveFormat::new(32, 32, SampleType::Float, AUDIO_RATE as usize, 2, None);
                    let mut client = AudioClient::new_application_loopback_client(src.pid, src.include).map_err(|e| format!("open process audio: {e}"))?;
                    let mode = StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: 0 };
                    client.initialize_client(&format, Direction::Capture, mode, None).map_err(|e| format!("initialize process audio: {e}"))?;
                    let event = client.set_get_eventhandle().map_err(|e| format!("audio event: {e}"))?;
                    let capture = client.get_audiocaptureclient().map_err(|e| format!("audio capture: {e}"))?;
                    Ok((client, event, capture))
                };
                let mut opened = Vec::new();
                for (i, src) in sources.iter().enumerate() {
                    match open_one(src) {
                        Ok(v) => opened.push(v),
                        Err(e) if i == 0 => {
                            let _ = ready_tx.send(Err(e));
                            return;
                        }
                        Err(_) => {} // an extra source that didn't open: recorded without it
                    }
                }
                let _ = ready_tx.send(Ok(()));
                // Dropped sender means the recording never started.
                let Ok(shared) = go_rx.recv() else { return };
                for (client, _, _) in &opened {
                    let _ = client.start_stream();
                }

                // Each source is placed by the capture time WASAPI gives its
                // packets, on the same clock as the video frames (see
                // sync.rs), then the sources are mixed into one track.
                let base = (qpc_100ns() - shared.start).max(0);
                let mut aligns: Vec<AudioAligner> = opened.iter().map(|_| AudioAligner::new(AUDIO_RATE, base)).collect();
                let mut out = AudioAligner::new(AUDIO_RATE, base);
                let mut mixer = Mixer::new(opened.len());
                let mut latency_sum: i64 = 0; // capture-to-arrival, 100 ns, stamped packets (first source)
                let wait_ms = if opened.len() > 1 { 20 } else { 100 };

                'capture: while !shared.stop.load(Ordering::Relaxed) {
                    // Wake at least every 100 ms (20 ms when mixing) even when silent.
                    let _ = opened[0].1.wait_for_event(wait_ms);

                    for (si, (_, _, capture)) in opened.iter().enumerate() {
                        while let Ok(Some(n)) = capture.get_next_packet_size() {
                            if n == 0 {
                                break;
                            }
                            let mut packet: VecDeque<u8> = VecDeque::new();
                            let Ok(info) = capture.read_from_device_to_deque(&mut packet) else { break };
                            let frames = (packet.len() / 8) as i64; // 2 channels x 4 bytes
                            if frames == 0 {
                                continue;
                            }
                            let now = qpc_100ns();
                            // A usable capture time: reported, not flagged, and recent.
                            let ts = info.timestamp as i64;
                            let captured = (ts > 0 && !info.flags.timestamp_error && (now - ts).abs() < 50_000_000).then_some(ts);
                            if let (Some(t), 0) = (captured, si) {
                                latency_sum += now - t;
                            }
                            let align = &mut aligns[si];
                            let place = align.place(captured.map(|t| t - shared.start), frames, now - shared.start);
                            mixer.silence(si, place.silence);
                            align.advance(place.silence.max(0));
                            let keep = frames - place.skip;
                            if keep <= 0 {
                                continue;
                            }
                            let samples: Vec<f32> = packet
                                .make_contiguous()
                                .chunks_exact(4)
                                .skip((place.skip * 2).max(0) as usize)
                                .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                                .collect();
                            mixer.push(si, &samples);
                            align.advance(keep);
                        }
                        // Loopback delivers nothing while a source is silent:
                        // fill so the mix (and the muxer) never wait on it.
                        let fill = aligns[si].idle_fill(qpc_100ns() - shared.start);
                        mixer.silence(si, fill);
                        aligns[si].advance(fill.max(0));
                    }

                    let ready = mixer.ready() as i64;
                    if ready > 0 {
                        let pcm = mixer.take();
                        if shared.encoder.write_audio(&pcm, out.next_time()).is_err() {
                            break 'capture;
                        }
                        out.advance(ready);
                    }
                }
                for (client, _, _) in &opened {
                    let _ = client.stop_stream();
                }
                let ms = |samples: i64| samples * 1000 / AUDIO_RATE as i64;
                let a = &aligns[0];
                let latency = if a.stamped > 0 { latency_sum / a.stamped as i64 / 10_000 } else { 0 };
                *shared.audio_sync.lock().unwrap() = Some(format!(
                    "audio: {} source(s) mixed; {} packets placed by capture time, {} without one; capture latency about {latency} ms; {} corrections ({} ms of gaps filled, {} ms dropped, {} ms pulled back to arrival time)",
                    opened.len(),
                    a.stamped,
                    a.unstamped,
                    a.corrections,
                    ms(a.filled),
                    ms(a.trimmed),
                    ms(a.pulled_back)
                ));
            })
            .map_err(|e| format!("start audio thread: {e}"))?;

        match ready_rx.recv() {
            Ok(Ok(())) => Ok(AudioThread { go: go_tx, thread }),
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

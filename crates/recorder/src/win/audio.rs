//! WASAPI process loopback: captures only what the target process plays.

use super::encoder::{AUDIO_BLOCK, AUDIO_RATE};
use super::{qpc_100ns, Shared};
use crate::sync::AudioAligner;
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

impl AudioThread {
    pub fn open(pid: u32) -> Result<Self, String> {
        let (ready_tx, ready_rx) = channel::<Result<(), String>>();
        let (go_tx, go_rx) = channel::<Arc<Shared>>();
        let thread = std::thread::Builder::new()
            .name("riftclip-audio".into())
            .spawn(move || {
                let _ = wasapi::initialize_mta();
                let opened = (|| -> Result<_, String> {
                    // The format the game mixes in; converted to 16-bit below.
                    let format = WaveFormat::new(32, 32, SampleType::Float, AUDIO_RATE as usize, 2, None);
                    let mut client = AudioClient::new_application_loopback_client(pid, true)
                        .map_err(|e| format!("open process audio: {e}"))?;
                    let mode = StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: 0 };
                    client
                        .initialize_client(&format, Direction::Capture, mode, None)
                        .map_err(|e| format!("initialize process audio: {e}"))?;
                    let event = client.set_get_eventhandle().map_err(|e| format!("audio event: {e}"))?;
                    let capture = client.get_audiocaptureclient().map_err(|e| format!("audio capture: {e}"))?;
                    Ok((client, event, capture))
                })();
                let (client, event, capture) = match opened {
                    Ok(v) => {
                        let _ = ready_tx.send(Ok(()));
                        v
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                };
                // Dropped sender means the recording never started.
                let Ok(shared) = go_rx.recv() else { return };
                if client.start_stream().is_err() {
                    return;
                }

                // Audio is placed by the capture time WASAPI gives each
                // packet, on the same clock as the video frames (see sync.rs).
                let mut align = AudioAligner::new(AUDIO_RATE, (qpc_100ns() - shared.start).max(0));
                let mut latency_sum: i64 = 0; // capture-to-arrival, 100 ns, stamped packets
                let write_silence = |align: &mut AudioAligner, frames: i64| -> bool {
                    if frames <= 0 {
                        return true;
                    }
                    let silence = vec![0u8; frames as usize * AUDIO_BLOCK as usize];
                    let ok = shared.encoder.write_audio(&silence, align.next_time()).is_ok();
                    align.advance(frames);
                    ok
                };

                'capture: while !shared.stop.load(Ordering::Relaxed) {
                    // Wake at least every 100 ms even when the game is silent.
                    let _ = event.wait_for_event(100);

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
                        if let Some(t) = captured {
                            latency_sum += now - t;
                        }
                        let place = align.place(captured.map(|t| t - shared.start), frames, now - shared.start);
                        if !write_silence(&mut align, place.silence) {
                            break 'capture;
                        }
                        let keep = frames - place.skip;
                        if keep <= 0 {
                            continue;
                        }
                        let mut pcm = Vec::with_capacity(keep as usize * AUDIO_BLOCK as usize);
                        let mut sample = [0u8; 4];
                        for (i, chunk) in packet.make_contiguous().chunks_exact(4).enumerate() {
                            if (i as i64) < place.skip * 2 {
                                continue;
                            }
                            sample.copy_from_slice(chunk);
                            let v = (f32::from_le_bytes(sample).clamp(-1.0, 1.0) * 32767.0) as i16;
                            pcm.extend_from_slice(&v.to_le_bytes());
                        }
                        if shared.encoder.write_audio(&pcm, align.next_time()).is_err() {
                            break 'capture;
                        }
                        align.advance(keep);
                    }

                    // Loopback delivers nothing while the process is silent:
                    // pad so the muxer is never left waiting for this track.
                    let fill = align.idle_fill(qpc_100ns() - shared.start);
                    if !write_silence(&mut align, fill) {
                        break;
                    }
                }
                let _ = client.stop_stream();
                let ms = |samples: i64| samples * 1000 / AUDIO_RATE as i64;
                let latency = if align.stamped > 0 { latency_sum / align.stamped as i64 / 10_000 } else { 0 };
                *shared.audio_sync.lock().unwrap() = Some(format!(
                    "audio: {} packets placed by capture time, {} without one; capture latency about {latency} ms; {} corrections ({} ms of gaps filled, {} ms dropped, {} ms pulled back to arrival time)",
                    align.stamped,
                    align.unstamped,
                    align.corrections,
                    ms(align.filled),
                    ms(align.trimmed),
                    ms(align.pulled_back)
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

//! Mixing several audio sources (the game, Discord, the microphone) for the
//! recording: the default mix for its first audio track, and each source on
//! its own for the tracks after it, so a clip can later be cut with a
//! different choice of sources.
//!
//! Each source is kept in step with the video on its own (see `sync.rs`):
//! every source's run of samples starts at the same recording time, so the
//! n-th sample of every source belongs at the same moment. The mixer holds
//! what each source has delivered and hands out the part that every source
//! still running has reached, summed at each source's volume. A source that
//! stops (its device went away) is no longer waited for.

use std::collections::VecDeque;

struct Lane {
    /// Interleaved stereo samples not handed out yet, as captured.
    buf: VecDeque<f32>,
    /// Stereo frames delivered so far.
    written: i64,
    volume: f32,
    /// Part of the default mix.
    in_mix: bool,
    alive: bool,
}

/// What [`Mixer::take`] hands out: from frame `at`, the default mix and each
/// source on its own (16-bit stereo PCM, all the same length).
pub struct Take {
    pub at: i64,
    pub mix: Vec<u8>,
    pub lanes: Vec<Vec<u8>>,
}

fn to_pcm(samples: impl Iterator<Item = f32>, n: usize) -> Vec<u8> {
    let mut pcm = Vec::with_capacity(n * 2);
    for s in samples {
        pcm.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    pcm
}

pub struct Mixer {
    lanes: Vec<Lane>,
    /// Frames mixed and handed out so far.
    out: i64,
}

impl Mixer {
    /// One lane per source: its volume in the default mix (1.0 = as it was
    /// played) and whether it is in that mix at all.
    pub fn new(lanes: &[(f32, bool)]) -> Self {
        let lanes = lanes.iter().map(|&(volume, in_mix)| Lane { buf: VecDeque::new(), written: 0, volume: volume.max(0.0), in_mix, alive: true }).collect();
        Mixer { lanes, out: 0 }
    }

    /// `frames` frames of silence from `lane`.
    pub fn silence(&mut self, lane: usize, frames: i64) {
        let l = &mut self.lanes[lane];
        if frames <= 0 || !l.alive {
            return;
        }
        l.buf.extend(std::iter::repeat_n(0.0, frames as usize * 2));
        l.written += frames;
    }

    /// Interleaved stereo samples from `lane`.
    pub fn samples(&mut self, lane: usize, stereo: &[f32]) {
        let l = &mut self.lanes[lane];
        if !l.alive {
            return;
        }
        l.buf.extend(stereo.iter().copied());
        l.written += (stereo.len() / 2) as i64;
    }

    /// `lane` will deliver nothing more; what it already gave is still mixed.
    pub fn end(&mut self, lane: usize) {
        self.lanes[lane].alive = false;
    }

    /// Whether any source is still delivering.
    pub fn any_alive(&self) -> bool {
        self.lanes.iter().any(|l| l.alive)
    }

    /// Frames delivered by `lane` so far.
    pub fn written(&self, lane: usize) -> i64 {
        self.lanes[lane].written
    }

    /// Everything that every running source has reached. `None` when
    /// nothing is ready yet.
    pub fn take(&mut self) -> Option<Take> {
        let ready = self.lanes.iter().filter(|l| l.alive).map(|l| l.written).min()
            // Nothing running any more: flush what is left.
            .or_else(|| self.lanes.iter().map(|l| l.written).max())?;
        let frames = ready - self.out;
        if frames <= 0 {
            return None;
        }
        let n = frames as usize * 2;
        let mut sum = vec![0f32; n];
        let mut lanes = Vec::with_capacity(self.lanes.len());
        for l in &mut self.lanes {
            let have = l.buf.len().min(n);
            let mut own: Vec<f32> = l.buf.drain(..have).collect();
            own.resize(n, 0.0);
            if l.in_mix {
                for (s, v) in sum.iter_mut().zip(&own) {
                    *s += v * l.volume;
                }
            }
            lanes.push(to_pcm(own.into_iter(), n));
        }
        let at = self.out;
        self.out = ready;
        Some(Take { at, mix: to_pcm(sum.into_iter(), n), lanes })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pcm_to_i16(pcm: &[u8]) -> Vec<i16> {
        pcm.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect()
    }

    #[test]
    fn one_source_passes_through_unchanged() {
        let mut m = Mixer::new(&[(1.0, true)]);
        m.samples(0, &[0.5, -0.5, 1.5, -1.5]);
        let t = m.take().unwrap();
        assert_eq!(t.at, 0);
        assert_eq!(pcm_to_i16(&t.mix), vec![16383, -16383, 32767, -32767], "clamped like before");
        assert_eq!(t.lanes[0], t.mix);
        assert!(m.take().is_none(), "nothing new");
    }

    #[test]
    fn waits_for_the_slowest_source_then_sums_at_volume() {
        let mut m = Mixer::new(&[(1.0, true), (0.5, true)]);
        m.samples(0, &[0.2, 0.2, 0.2, 0.2, 0.2, 0.2]); // 3 frames
        assert!(m.take().is_none(), "the second source has given nothing yet");
        m.samples(1, &[0.4, 0.4]); // 1 frame, at half volume in the mix
        let t = m.take().unwrap();
        assert_eq!(t.at, 0);
        assert_eq!(pcm_to_i16(&t.mix), vec![13106, 13106], "0.2 + 0.4 x 0.5");
        assert_eq!(pcm_to_i16(&t.lanes[1]), vec![13106, 13106], "its own track keeps it as captured");
        m.silence(1, 2);
        let t = m.take().unwrap();
        assert_eq!(t.at, 1);
        assert_eq!(pcm_to_i16(&t.mix), vec![6553; 4]);
    }

    #[test]
    fn sources_left_out_of_the_mix_still_get_their_own_track() {
        let mut m = Mixer::new(&[(1.0, true), (1.0, false)]);
        m.samples(0, &[0.1, 0.1]);
        m.samples(1, &[0.5, 0.5]);
        let t = m.take().unwrap();
        assert_eq!(pcm_to_i16(&t.mix), vec![3276, 3276]);
        assert_eq!(pcm_to_i16(&t.lanes[1]), vec![16383, 16383]);
    }

    #[test]
    fn a_stopped_source_is_no_longer_waited_for() {
        let mut m = Mixer::new(&[(1.0, true), (1.0, true)]);
        m.samples(0, &[0.1; 8]); // 4 frames
        m.samples(1, &[0.1; 2]); // 1 frame
        m.end(1);
        let t = m.take().unwrap();
        let s = pcm_to_i16(&t.mix);
        assert_eq!(s.len(), 8);
        assert_eq!(&s[..2], &[6553, 6553], "both while both had sound");
        assert_eq!(&s[2..], &[3276; 6], "then the game alone");
        assert_eq!(pcm_to_i16(&t.lanes[1]).len(), 8, "padded with silence to the same length");
        assert!(m.any_alive());
        m.end(0);
        assert!(!m.any_alive());
    }

    #[test]
    fn loud_sources_are_clamped_not_wrapped() {
        let mut m = Mixer::new(&[(1.0, true), (2.0, true)]);
        m.samples(0, &[0.9, -0.9]);
        m.samples(1, &[0.9, -0.9]);
        let t = m.take().unwrap();
        assert_eq!(pcm_to_i16(&t.mix), vec![32767, -32767]);
    }
}

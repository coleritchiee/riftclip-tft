//! Keeping the audio track in step with the video.
//!
//! Video frames carry the time Windows composed them, on the performance
//! counter clock. Audio packets from WASAPI carry the time their first sample
//! was captured, on the same clock. Audio is written as one continuous run of
//! samples; whenever a packet's own time and its place in that run disagree
//! by more than a small tolerance (capture latency, the sound card's clock
//! running at a slightly different speed, a stall), silence is inserted or
//! the start of the packet is dropped, so the audio never drifts away from
//! the picture. While the game is silent, WASAPI delivers nothing, so the run
//! is padded with silence up to shortly before "now".
//!
//! One more rule holds for every packet, with or without a usable time: a
//! sound cannot have been captured after it arrived, so a packet starts no
//! later than its arrival minus its own length. Without that, a packet with
//! no time that arrives late, after the padding, would be written after the
//! padding and push everything after it later, so the sound would fall
//! further and further behind the picture.

/// 100 ns units per second (the clock's unit).
const TICKS: i64 = 10_000_000;

#[derive(Debug)]
pub struct AudioAligner {
    rate: i64,
    /// Recording time of the first sample of the run, 100 ns units.
    base: i64,
    /// Samples in the run so far.
    written: i64,
    /// Disagreement tolerated before correcting, in samples.
    tolerance: i64,
    /// Samples of silence inserted to close gaps (not counting idle padding).
    pub filled: i64,
    /// Samples dropped because the run was ahead of a packet.
    pub trimmed: i64,
    /// Corrections made.
    pub corrections: u64,
    /// Packets placed by their own time, and packets without a usable one.
    pub stamped: u64,
    pub unstamped: u64,
    /// Samples removed because the run had got ahead of when packets arrived.
    pub pulled_back: i64,
}

/// What to do with one packet: `silence` samples go first, then the packet
/// from sample `skip` on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    pub silence: i64,
    pub skip: i64,
}

impl AudioAligner {
    /// `base`: recording time (100 ns) the run starts at.
    pub fn new(rate: u32, base: i64) -> Self {
        let rate = rate as i64;
        AudioAligner { rate, base, written: 0, tolerance: rate / 50, filled: 0, trimmed: 0, corrections: 0, stamped: 0, unstamped: 0, pulled_back: 0 }
    }

    /// Recording time (100 ns) of the next sample written.
    pub fn next_time(&self) -> i64 {
        self.base + self.written * TICKS / self.rate
    }


    /// Samples in the run so far.
    pub fn written(&self) -> i64 {
        self.written
    }

    /// Place a packet of `frames` samples captured at recording time
    /// `captured` (`None` when the packet had no usable time) that arrived at
    /// recording time `arrived`. The caller writes `silence` samples of
    /// silence, then the packet from `skip` on, and reports both with
    /// [`AudioAligner::advance`].
    pub fn place(&mut self, captured: Option<i64>, frames: i64, arrived: i64) -> Placement {
        let mut p = match captured {
            None => {
                self.unstamped += 1;
                Placement { silence: 0, skip: 0 }
            }
            Some(at) => {
                self.stamped += 1;
                let drift = (at - self.next_time()) * self.rate / TICKS; // + : packet is later than the run
                if drift > self.tolerance {
                    self.filled += drift;
                    self.corrections += 1;
                    Placement { silence: drift, skip: 0 }
                } else if drift < -self.tolerance {
                    let skip = (-drift).min(frames);
                    self.trimmed += skip;
                    self.corrections += 1;
                    Placement { silence: 0, skip }
                } else {
                    Placement { silence: 0, skip: 0 }
                }
            }
        };
        // The packet's first sample can be no later than its arrival minus
        // its length; allow a little for timing jitter.
        let latest = (arrived - frames * TICKS / self.rate) * self.rate / TICKS - (self.base * self.rate / TICKS);
        let start = self.written + p.silence - p.skip;
        let late = start - latest - self.rate / 20;
        if late > 0 {
            let less_silence = late.min(p.silence);
            p.silence -= less_silence;
            self.filled -= less_silence.min(self.filled);
            let more_skip = (late - less_silence).min(frames - p.skip);
            p.skip += more_skip;
            self.trimmed += more_skip;
            self.pulled_back += less_silence + more_skip;
            self.corrections += 1;
        }
        p
    }

    /// `samples` more were written.
    pub fn advance(&mut self, samples: i64) {
        self.written += samples.max(0);
    }

    /// While nothing arrives: samples of silence to write now so the run
    /// reaches 100 ms before `now` (recording time, 100 ns). Leaving that
    /// margin keeps the padding clear of packets still on their way.
    pub fn idle_fill(&self, now: i64) -> i64 {
        let due = (now - self.base) * self.rate / TICKS;
        let behind = due - self.written;
        if behind > self.rate / 5 {
            behind - self.rate / 10
        } else {
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: i64 = 10_000; // 100 ns units per millisecond

    #[test]
    fn packets_on_time_are_written_as_they_come() {
        let mut a = AudioAligner::new(48_000, 0);
        for i in 0..100 {
            let p = a.place(Some(i * 10 * MS + 3 * MS), 480, i * 10 * MS + 15 * MS); // 3 ms off: within tolerance
            assert_eq!(p, Placement { silence: 0, skip: 0 });
            a.advance(480);
        }
        assert_eq!((a.filled, a.trimmed, a.corrections), (0, 0, 0));
    }

    #[test]
    fn a_late_packet_gets_silence_before_it() {
        let mut a = AudioAligner::new(48_000, 0);
        a.advance(4_800); // 100 ms written
        let p = a.place(Some(250 * MS), 480, 270 * MS); // captured at 250 ms
        assert_eq!(p, Placement { silence: 7_200, skip: 0 });
        a.advance(p.silence + 480);
        assert_eq!(a.next_time(), 260 * MS);
    }

    #[test]
    fn an_early_packet_loses_its_start() {
        let mut a = AudioAligner::new(48_000, 0);
        a.advance(48_000); // the run is at 1 s
        let p = a.place(Some(950 * MS), 4_800, 1_060 * MS); // but this was captured at 950 ms
        assert_eq!(p, Placement { silence: 0, skip: 2_400 });
        a.advance(4_800 - p.skip);
        assert_eq!(a.next_time(), 1_050 * MS);
    }

    #[test]
    fn a_fast_sound_card_clock_is_corrected_over_time() {
        // The card delivers 48 048 samples per real second (0.1 % fast).
        let mut a = AudioAligner::new(48_000, 0);
        let mut real = 0i64;
        for _ in 0..60_000 {
            let at = real * TICKS / 48_048;
            let p = a.place(Some(at), 480, at + 15 * MS);
            a.advance(p.silence + 480 - p.skip);
            real += 480;
        }
        let drift_ms = (a.next_time() - real * TICKS / 48_048) / MS;
        assert!(drift_ms.abs() <= 25, "stays in step: {drift_ms} ms after 10 minutes");
        assert!(a.trimmed > 0);
    }

    #[test]
    fn silence_pads_only_up_to_shortly_before_now() {
        let mut a = AudioAligner::new(48_000, 0);
        assert_eq!(a.idle_fill(150 * MS), 0); // less than 200 ms behind
        assert_eq!(a.idle_fill(1_000 * MS), 43_200); // up to 900 ms
        a.advance(43_200);
        assert_eq!(a.idle_fill(1_050 * MS), 0);
    }

    #[test]
    fn packets_without_a_time_are_written_in_order() {
        let mut a = AudioAligner::new(48_000, 0);
        assert_eq!(a.place(None, 480, 30 * MS), Placement { silence: 0, skip: 0 });
        assert_eq!(a.unstamped, 1);
    }

    #[test]
    fn late_packets_without_a_time_cannot_push_the_sound_behind() {
        // The game is silent for a second: the run is padded up to 900 ms.
        let mut a = AudioAligner::new(48_000, 0);
        let fill = a.idle_fill(1_000 * MS);
        a.advance(fill);
        // Then sound resumes, but its packets carry no time and arrive in a
        // burst 300 ms late: 30 packets of 10 ms, all arriving at 1 000 ms.
        // They were captured from 700 ms on; without the rule they would be
        // written from 900 ms on, 200 ms late, and stay late.
        let mut writes = Vec::new();
        for _ in 0..30 {
            let p = a.place(None, 480, 1_000 * MS);
            writes.push(p);
            a.advance(p.silence + 480 - p.skip);
        }
        // Afterwards packets arrive on time, 10 ms each, still without a time.
        for i in 1..=100 {
            let p = a.place(None, 480, (1_000 + i * 10) * MS + 2 * MS);
            a.advance(p.silence + 480 - p.skip);
        }
        let lag_ms = (a.next_time() - 2_002 * MS) / MS;
        assert!(lag_ms <= 50, "the run ends no more than 50 ms after real time: {lag_ms} ms");
        assert!(a.pulled_back > 0);
    }

    #[test]
    fn packets_on_time_are_not_pulled_back() {
        let mut a = AudioAligner::new(48_000, 0);
        for i in 0..1000 {
            let p = a.place(None, 480, (i + 1) * 10 * MS + 4 * MS);
            assert_eq!(p, Placement { silence: 0, skip: 0 }, "packet {i}");
            a.advance(480);
        }
        assert_eq!(a.pulled_back, 0);
    }
}
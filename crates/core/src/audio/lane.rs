//! Keeps one sound source on the time of the recording.

use std::time::Duration;

use super::{OUTPUT_RATE, Resampler};
use crate::time::RecordingTime;

/// How far a buffer may be from its time before it is moved.
///
/// Time stamps jitter by a few milliseconds, which must not be corrected. Device clocks drift
/// away from the host clock by up to half a second in three hours, which must be.
pub const STEP: Duration = Duration::from_millis(20);

/// Sound fades in over this time after a step, so that it does not click.
const FADE: Duration = Duration::from_millis(3);

/// Channels that never got louder than this do not count when channels are averaged. An
/// interface with eight inputs and one microphone would otherwise be eight times too quiet.
const HEARD: f32 = 0.000_3;

/// Puts the buffers of one source end to end, at the right time and with one rate.
///
/// Gaps become silence and overlaps are cut, so the output has exactly one frame for every
/// moment of the recording. The input may change its rate and channels at any time.
#[derive(Debug)]
pub struct AudioLane {
    channels: usize,
    /// Rate of the current input.
    rate: u32,
    resampler: Resampler,
    /// Output frame at which the current input format started.
    origin: i64,
    /// Input frames since then.
    taken: i64,
    /// Output frames given so far.
    written: i64,
    /// Which input channels have carried sound.
    heard: Vec<bool>,
}

impl AudioLane {
    /// A lane that gives sound with one or two channels.
    #[must_use]
    pub fn new(channels: usize) -> Self {
        let channels = channels.clamp(1, 2);
        Self {
            channels,
            rate: OUTPUT_RATE,
            resampler: Resampler::new(OUTPUT_RATE, OUTPUT_RATE, channels),
            origin: 0,
            taken: 0,
            written: 0,
            heard: Vec::new(),
        }
    }

    /// Takes a buffer that was captured at `at`. Returns the output that it completes.
    pub fn push(
        &mut self,
        at: RecordingTime,
        rate: u32,
        channels: usize,
        samples: &[f32],
    ) -> Vec<f32> {
        let mut out = Vec::new();
        if rate == 0 || channels == 0 {
            return out;
        }
        if rate != self.rate {
            self.change_rate(rate, &mut out);
        }
        let mut samples = self.map_channels(channels, samples);
        let gap = RecordingTime(at.0 - self.position().0).frame(rate);
        if gap.unsigned_abs() > frames(STEP, rate) {
            if gap > 0 {
                self.silence(gap, &mut out);
            } else {
                let cut = usize::try_from(-gap).unwrap_or(usize::MAX).saturating_mul(self.channels);
                samples.drain(..cut.min(samples.len()));
            }
            self.fade_in(&mut samples);
        }
        self.feed(&samples, &mut out);
        out
    }

    /// Fills up to `until` with silence if the source is behind.
    pub fn fill_to(&mut self, until: RecordingTime) -> Vec<f32> {
        let mut out = Vec::new();
        self.silence(RecordingTime(until.0 - self.position().0).frame(self.rate), &mut out);
        out
    }

    /// Ends the lane at `end`. The whole output is then exactly as long as the recording, unless
    /// the source was already ahead of `end`.
    pub fn finish(mut self, end: RecordingTime) -> Vec<f32> {
        let mut out = self.fill_to(end);
        let before = out.len();
        std::mem::replace(&mut self.resampler, Resampler::new(1, 1, 1)).finish(&mut out);
        self.written += count((out.len() - before) / self.channels);
        let missing = end.frame(OUTPUT_RATE) - self.written;
        let length = count(out.len()) + missing * count(self.channels);
        out.resize(usize::try_from(length).unwrap_or(0), 0.0);
        out
    }

    /// The end of the sound that was taken, in recording time.
    #[must_use]
    pub fn position(&self) -> RecordingTime {
        let origin = RecordingTime::of_frame(self.origin, OUTPUT_RATE);
        RecordingTime(origin.0 + RecordingTime::of_frame(self.taken, self.rate).0)
    }

    /// Number of output channels.
    #[must_use]
    pub fn channels(&self) -> usize {
        self.channels
    }

    fn change_rate(&mut self, rate: u32, out: &mut Vec<f32>) {
        let next = Resampler::new(rate, OUTPUT_RATE, self.channels);
        let before = out.len();
        std::mem::replace(&mut self.resampler, next).finish(out);
        self.written += count((out.len() - before) / self.channels);
        self.origin = self.written;
        self.taken = 0;
        self.rate = rate;
        self.heard.clear();
    }

    fn silence(&mut self, count: i64, out: &mut Vec<f32>) {
        let count = usize::try_from(count).unwrap_or(0);
        self.feed(&vec![0.0; count * self.channels], out);
    }

    fn feed(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        let before = out.len();
        self.resampler.process(samples, out);
        self.taken += count(samples.len() / self.channels);
        self.written += count((out.len() - before) / self.channels);
    }

    fn map_channels(&mut self, channels: usize, samples: &[f32]) -> Vec<f32> {
        match (channels, self.channels) {
            (a, b) if a == b => samples.to_vec(),
            (1, _) => samples.iter().flat_map(|v| [*v, *v]).collect(),
            (_, 1) => {
                self.heard.resize(channels, false);
                for frame in samples.chunks_exact(channels) {
                    for (heard, v) in self.heard.iter_mut().zip(frame) {
                        *heard |= v.abs() > HEARD;
                    }
                }
                #[allow(clippy::cast_precision_loss, reason = "a handful of channels")]
                let count = self.heard.iter().filter(|h| **h).count().max(1) as f32;
                samples.chunks_exact(channels).map(|f| f.iter().sum::<f32>() / count).collect()
            }
            _ => samples.chunks_exact(channels).flat_map(|f| [f[0], f[1]]).collect(),
        }
    }

    fn fade_in(&self, samples: &mut [f32]) {
        let length = frames(FADE, self.rate);
        for (i, frame) in samples.chunks_mut(self.channels).take(length as usize).enumerate() {
            #[allow(clippy::cast_precision_loss, reason = "a few milliseconds")]
            let gain = i as f32 / length as f32;
            frame.iter_mut().for_each(|v| *v *= gain);
        }
    }
}

fn frames(d: Duration, rate: u32) -> u64 {
    u64::try_from(d.as_nanos()).unwrap_or(0) * u64::from(rate) / 1_000_000_000
}

fn count(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

#[cfg(test)]
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn ms(v: f64) -> RecordingTime {
        RecordingTime((v * 1e6) as i64)
    }

    /// A buffer whose samples say when they were captured, in milliseconds.
    fn stamped(at: f64, frames: usize, rate: u32) -> Vec<f32> {
        (0..frames).map(|i| (at + i as f64 * 1000.0 / f64::from(rate)) as f32).collect()
    }

    /// Largest distance in a part of the output between where a stamped sample is and where it
    /// should be, in milliseconds.
    fn worst_error(out: &[f32], part: std::ops::Range<usize>) -> f64 {
        let wrong = |i: usize| (f64::from(out[i]) - i as f64 / 48.0).abs();
        part.map(wrong).fold(0.0, f64::max)
    }

    #[test]
    fn a_late_start_becomes_silence() {
        let mut lane = AudioLane::new(1);
        let mut out = lane.push(ms(100.0), 48_000, 1, &[0.5; 480]);
        assert_eq!(out.len(), 4800 + 480);
        assert!(out[..4800].iter().all(|v| *v == 0.0));
        assert!((out[5279] - 0.5).abs() < f32::EPSILON);
        out.extend(lane.finish(ms(200.0)));
        assert_eq!(out.len(), 9600);
    }

    #[test]
    fn jitter_is_left_alone() {
        let mut lane = AudioLane::new(1);
        let mut out = Vec::new();
        for (i, jitter) in [0.0, 3.0, -4.0, 7.0, -9.0, 0.0].iter().enumerate() {
            out.extend(lane.push(ms(i as f64 * 10.0 + jitter), 48_000, 1, &[1.0; 480]));
        }
        assert_eq!(out, vec![1.0; 2880]);
    }

    #[test]
    fn an_overlap_is_cut() {
        let mut lane = AudioLane::new(1);
        assert_eq!(lane.push(ms(0.0), 48_000, 1, &[1.0; 4800]).len(), 4800);
        assert_eq!(lane.push(ms(50.0), 48_000, 1, &[1.0; 1200]).len(), 0, "already covered");
        assert_eq!(lane.push(ms(50.0), 48_000, 1, &[1.0; 4800]).len(), 2400);
        assert_eq!(lane.position(), ms(150.0));
    }

    #[test]
    fn sound_from_before_the_start_is_cut() {
        let mut lane = AudioLane::new(1);
        let out = lane.push(ms(-50.0), 48_000, 1, &stamped(-50.0, 4800, 48_000));
        assert_eq!(out.len(), 2400);
        assert!(worst_error(&out, 200..2400) < 0.1);
    }

    #[test]
    fn a_silent_source_keeps_up() {
        let mut lane = AudioLane::new(2);
        assert_eq!(lane.fill_to(ms(500.0)).len(), 24_000 * 2);
        assert_eq!(lane.fill_to(ms(400.0)).len(), 0);
        assert_eq!(lane.finish(ms(1000.0)).len(), 24_000 * 2);
    }

    #[test]
    fn a_headset_with_another_rate_takes_over() {
        let mut lane = AudioLane::new(1);
        let mut out = lane.push(ms(0.0), 48_000, 1, &stamped(0.0, 48_000, 48_000));
        out.extend(lane.push(ms(1300.0), 24_000, 1, &stamped(1300.0, 24_000, 24_000)));
        out.extend(lane.push(ms(2300.0), 44_100, 2, &{
            let mono = stamped(2300.0, 44_100, 44_100);
            mono.iter().flat_map(|v| [*v, *v]).collect::<Vec<_>>()
        }));
        out.extend(lane.finish(ms(3300.0)));
        assert_eq!(out.len(), 48 * 3300);
        // Look away from the changes, where the filter rings and the sound fades in.
        for part in [100..900, 1320..2280, 2320..3280] {
            assert!(worst_error(&out, part.start * 48..part.end * 48) < 0.2, "{part:?}");
        }
    }

    #[test]
    fn unused_inputs_of_an_interface_do_not_count() {
        let mut lane = AudioLane::new(1);
        let input: Vec<f32> = (0..480).flat_map(|_| [0.0, 0.5, 0.0, 0.0]).collect();
        assert_eq!(lane.push(ms(0.0), 48_000, 4, &input), vec![0.5; 480]);
        let mut lane = AudioLane::new(1);
        let input: Vec<f32> = (0..480).flat_map(|_| [0.3, 0.5]).collect();
        assert!(lane.push(ms(0.0), 48_000, 2, &input).iter().all(|v| (v - 0.4).abs() < 1e-6));
    }

    /// Requirement N2, for the length of N1.
    #[test]
    fn three_hours_with_a_drifting_clock_stay_in_sync() {
        for drift in [-100e-6, 100e-6] {
            let mut lane = AudioLane::new(1);
            let (mut frame, mut worst): (i64, f64) = (0, 0.0);
            let buffer = 4800;
            let count = 3 * 3600 * 10;
            for i in 0..count {
                // The device believes it runs at 48 kHz. The host clock sees it drift.
                let at = f64::from(i) * 100.0 * (1.0 + drift);
                let out = lane.push(ms(at), 48_000, 1, &vec![1.0; buffer]);
                frame += out.len() as i64;
                worst = worst.max((frame as f64 / 48.0 - at - 100.0).abs());
            }
            assert!(worst <= 20.1, "{worst} ms");
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(60))]

        /// Requirement N2 for any order of gaps, overlaps, late buffers and rate changes.
        #[test]
        fn every_sample_is_near_its_time(
            steps in proptest::collection::vec(
                (-60_i32..200, 1_usize..60, prop_oneof![4 => Just(48_000_u32), 1 => Just(24_000), 1 => Just(16_000)]),
                1..40,
            ),
        ) {
            let mut lane = AudioLane::new(1);
            let mut out: Vec<f32> = Vec::new();
            let mut at = 0.0_f64;
            for (gap, length, rate) in steps {
                at = (at + f64::from(gap)).max(0.0);
                let frames = length * rate as usize / 1000;
                // Constant sound, so that filters do not disturb the measurement.
                out.extend(lane.push(ms(at), rate, 1, &vec![1.0; frames]));
                at += length as f64;
                let behind = at - out.len() as f64 / 48.0;
                prop_assert!(behind <= 20.0 + 4.0, "{behind} ms are missing");
            }
            let end = ms(at + 100.0);
            let position = lane.position();
            out.extend(lane.finish(end.max(position)));
            prop_assert_eq!(out.len() as i64, end.max(position).frame(48_000));
        }
    }
}

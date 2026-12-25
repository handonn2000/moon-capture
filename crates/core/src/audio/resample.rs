//! Changes the sample rate of a stream without shifting it in time.

use std::f64::consts::PI;

/// Length of the filter to each side, in periods of the lower of the two rates.
const REACH: usize = 48;

/// Shape of the Kaiser window. Gives about 80 dB of distance to frequencies that do not fit.
const BETA: f64 = 8.0;

/// A windowed-sinc filter for any ratio of whole rates.
///
/// Output frame `n` is the input at exactly `n × from / to`, however the input is cut into
/// pieces. The filter looks ahead, so the last frames come with [`Resampler::finish`].
#[derive(Clone, Debug)]
pub struct Resampler {
    channels: usize,
    up: usize,
    down: usize,
    /// Input frames that the filter reaches to each side.
    half: usize,
    /// One set of `2 × half` factors for each of the `up` positions between two input frames.
    factors: Vec<f32>,
    /// Input that is still needed. Starts `half - 1` frames before the stream, with silence.
    input: Vec<f32>,
    /// Input frame at which the filter for the next output frame starts, counted in `input`.
    first: usize,
    /// Position of the next output frame between two input frames, from 0 to `up - 1`.
    phase: usize,
    taken: u64,
    given: u64,
}

impl Resampler {
    /// Converts `from` to `to` frames per second.
    #[must_use]
    pub fn new(from: u32, to: u32, channels: usize) -> Self {
        let (from, to, channels) = (from.max(1) as usize, to.max(1) as usize, channels.max(1));
        let common = gcd(from, to);
        let (up, down) = (to / common, from / common);
        let (half, factors) = if up == down { (1, Vec::new()) } else { filter(up, down) };
        Self {
            channels,
            up,
            down,
            half,
            factors,
            input: vec![0.0; (half - 1) * channels],
            first: 0,
            phase: 0,
            taken: 0,
            given: 0,
        }
    }

    /// Takes interleaved input and appends all output that it completes to `out`.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        self.taken += (input.len() / self.channels) as u64;
        if self.up == self.down {
            self.given = self.taken;
            out.extend_from_slice(input);
            return;
        }
        self.input.extend_from_slice(input);
        self.run(u64::MAX, out);
    }

    /// Ends the stream. In total, the output is as long as the input.
    pub fn finish(mut self, out: &mut Vec<f32>) {
        if self.up == self.down {
            return;
        }
        let total = (self.taken * self.up as u64).div_ceil(self.down as u64);
        self.input.resize(self.input.len() + 2 * self.half * self.channels, 0.0);
        self.run(total, out);
    }

    fn run(&mut self, total: u64, out: &mut Vec<f32>) {
        let (ch, len) = (self.channels, 2 * self.half);
        while (self.first + len) * ch <= self.input.len() && self.given < total {
            let factors = &self.factors[self.phase * len..][..len];
            let window = &self.input[self.first * ch..][..len * ch];
            for c in 0..ch {
                let samples = window[c..].iter().step_by(ch);
                out.push(samples.zip(factors).map(|(x, f)| x * f).sum());
            }
            self.given += 1;
            self.phase += self.down;
            self.first += self.phase / self.up;
            self.phase %= self.up;
        }
        let done = self.first.min(self.input.len() / ch);
        self.input.drain(..done * ch);
        self.first -= done;
    }
}

/// The reach of the filter in input frames, and its factors for every position.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, reason = "small numbers")]
fn filter(up: usize, down: usize) -> (usize, Vec<f32>) {
    let ratio = (up as f64 / down as f64).min(1.0);
    let half = (REACH as f64 / ratio).ceil() as usize;
    // The filter falls from full to nothing over `slope` around `cut`, both in periods per
    // input frame, and ends where frequencies stop to fit into the output.
    let slope = 72.0 / (2.285 * 2.0 * PI * (2 * half) as f64);
    let cut = 0.5 * ratio - slope / 2.0;
    let mut factors = Vec::with_capacity(up * 2 * half);
    for phase in 0..up {
        let start = factors.len();
        for tap in 0..2 * half {
            let x = tap as f64 - (half - 1) as f64 - phase as f64 / up as f64;
            let sinc = if x == 0.0 { 2.0 * cut } else { (2.0 * PI * cut * x).sin() / (PI * x) };
            let edge = (1.0 - (x / half as f64).powi(2)).max(0.0);
            factors.push((sinc * bessel(BETA * edge.sqrt())) as f32);
        }
        // Silence and steady values pass unchanged at every position.
        let sum: f32 = factors[start..].iter().sum();
        factors[start..].iter_mut().for_each(|f| *f /= sum);
    }
    (half, factors)
}

/// Modified Bessel function of the first kind, order zero.
fn bessel(x: f64) -> f64 {
    let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
    while term > sum * 1e-12 {
        term *= (x / (2.0 * k)).powi(2);
        sum += term;
        k += 1.0;
    }
    sum
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 { a } else { gcd(b, a % b) }
}

#[cfg(test)]
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn tone(hz: f64, rate: u32, seconds: f64) -> Vec<f32> {
        let n = (f64::from(rate) * seconds) as usize;
        (0..n).map(|i| (2.0 * PI * hz * i as f64 / f64::from(rate)).sin() as f32 * 0.5).collect()
    }

    fn convert(from: u32, to: u32, input: &[f32]) -> Vec<f32> {
        let (mut r, mut out) = (Resampler::new(from, to, 1), Vec::new());
        r.process(input, &mut out);
        r.finish(&mut out);
        out
    }

    /// Loudness of `x` in decibels, without the edges, where the tone starts and ends.
    fn db(x: &[f32]) -> f64 {
        let x = &x[x.len() / 10..x.len() * 9 / 10];
        10.0 * (x.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / x.len() as f64).log10()
    }

    #[test]
    fn a_tone_keeps_its_shape_and_its_time() {
        for (from, to) in [(48_000, 16_000), (44_100, 48_000), (24_000, 48_000), (96_000, 48_000)] {
            for hz in [200.0, 1000.0, 6500.0] {
                let out = convert(from, to, &tone(hz, from, 0.5));
                let ideal = tone(hz, to, 0.5);
                assert_eq!(out.len(), ideal.len());
                let error: Vec<f32> = out.iter().zip(&ideal).map(|(a, b)| a - b).collect();
                assert!(db(&error) < db(&ideal) - 65.0, "{from} to {to} at {hz} Hz");
            }
        }
    }

    #[test]
    fn frequencies_that_do_not_fit_are_removed() {
        for hz in [8_100.0, 10_000.0, 15_000.0, 23_000.0] {
            let out = convert(48_000, 16_000, &tone(hz, 48_000, 0.5));
            assert!(db(&out) < -75.0, "{hz} Hz is left with {} dB", db(&out));
        }
    }

    #[test]
    fn channels_stay_apart() {
        let left = tone(500.0, 48_000, 0.1);
        let input: Vec<f32> = left.iter().flat_map(|v| [*v, 0.25]).collect();
        let (mut r, mut out) = (Resampler::new(48_000, 16_000, 2), Vec::new());
        r.process(&input, &mut out);
        r.finish(&mut out);
        let alone = convert(48_000, 16_000, &left);
        assert_eq!(out.len(), alone.len() * 2);
        assert!(out.iter().step_by(2).zip(&alone).all(|(a, b)| (a - b).abs() < 1e-6));
        assert!(out[1..].iter().step_by(2).skip(60).take(1400).all(|v| (v - 0.25).abs() < 1e-4));
    }

    #[test]
    fn the_same_rate_changes_nothing() {
        let input = tone(440.0, 48_000, 0.1);
        assert_eq!(convert(48_000, 48_000, &input), input);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(40))]

        /// Pieces of any size give the same output as the whole.
        #[test]
        fn the_cut_does_not_matter(
            sizes in proptest::collection::vec(0_usize..700, 1..30),
            rates in prop_oneof![
                Just((48_000, 16_000)), Just((44_100, 48_000)), Just((16_000, 48_000)), Just((22_050, 16_000)),
            ],
        ) {
            let input = tone(700.0, rates.0, 0.3);
            let (mut r, mut out, mut at) = (Resampler::new(rates.0, rates.1, 1), Vec::new(), 0);
            for size in sizes {
                let end = (at + size).min(input.len());
                r.process(&input[at..end], &mut out);
                at = end;
            }
            r.process(&input[at..], &mut out);
            r.finish(&mut out);
            prop_assert_eq!(out, convert(rates.0, rates.1, &input));
        }
    }
}

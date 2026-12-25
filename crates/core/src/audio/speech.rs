//! Makes the sound that the transcriber reads.

use super::{OUTPUT_RATE, Resampler, SPEECH_RATE};

/// Turns the output of an [`AudioLane`](super::AudioLane) into 16 kHz mono with 16 bits.
#[derive(Debug)]
pub struct SpeechTap {
    channels: usize,
    resampler: Resampler,
}

impl SpeechTap {
    /// A tap for a lane with `channels` channels.
    #[must_use]
    pub fn new(channels: usize) -> Self {
        Self { channels: channels.max(1), resampler: Resampler::new(OUTPUT_RATE, SPEECH_RATE, 1) }
    }

    /// Takes output of the lane, returns the speech samples that it completes.
    pub fn push(&mut self, samples: &[f32]) -> Vec<i16> {
        let mut out = Vec::new();
        if self.channels == 1 {
            self.resampler.process(samples, &mut out);
        } else {
            #[allow(clippy::cast_precision_loss, reason = "one or two channels")]
            let count = self.channels as f32;
            let mono: Vec<f32> = samples
                .chunks_exact(self.channels)
                .map(|f| f.iter().sum::<f32>() / count)
                .collect();
            self.resampler.process(&mono, &mut out);
        }
        out.into_iter().map(to_i16).collect()
    }

    /// Ends the stream and returns the last samples.
    #[must_use]
    pub fn finish(self) -> Vec<i16> {
        let mut out = Vec::new();
        self.resampler.finish(&mut out);
        out.into_iter().map(to_i16).collect()
    }
}

#[allow(clippy::cast_possible_truncation, reason = "clamped to the range")]
fn to_i16(v: f32) -> i16 {
    (v * 32_767.0).round().clamp(-32_768.0, 32_767.0) as i16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_third_of_the_samples_and_the_mean_of_the_channels() {
        let mut tap = SpeechTap::new(2);
        let stereo: Vec<f32> = (0..48_000).flat_map(|_| [0.5, 0.25]).collect();
        let mut out = tap.push(&stereo);
        out.extend(tap.finish());
        assert_eq!(out.len(), 16_000);
        assert!(out[1000..15_000].iter().all(|v| (i32::from(*v) - 12_288).abs() < 3));
    }

    #[test]
    fn too_loud_sound_is_cut_not_wrapped() {
        assert_eq!(to_i16(1.5), 32_767);
        assert_eq!(to_i16(-1.5), -32_768);
    }
}

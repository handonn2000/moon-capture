//! Adds system sound and microphone for the first track of the file.

use std::collections::VecDeque;

/// Up to here the sum is left as it is.
const KNEE: f32 = 0.8;

/// Mixes stereo system sound with a mono microphone.
///
/// Both lanes fill their gaps, so equal positions mean equal times. The mixer waits until
/// both sides have a frame.
#[derive(Debug, Default)]
pub struct Mixer {
    system: VecDeque<f32>,
    microphone: VecDeque<f32>,
}

impl Mixer {
    /// Adds interleaved stereo sound of the Mac.
    pub fn push_system(&mut self, stereo: &[f32]) {
        self.system.extend(stereo);
    }

    /// Adds mono sound of the microphone.
    pub fn push_microphone(&mut self, mono: &[f32]) {
        self.microphone.extend(mono);
    }

    /// Takes all frames that both sides have, as interleaved stereo.
    pub fn take(&mut self) -> Vec<f32> {
        let frames = (self.system.len() / 2).min(self.microphone.len());
        self.system
            .drain(..frames * 2)
            .zip(self.microphone.drain(..frames).flat_map(|v| [v, v]))
            .map(|(a, b)| limit(a + b))
            .collect()
    }
}

/// Bends loud peaks instead of cutting them off.
fn limit(v: f32) -> f32 {
    if v.abs() <= KNEE {
        v
    } else {
        let room = 1.0 - KNEE;
        v.signum() * (KNEE + room * ((v.abs() - KNEE) / room).tanh())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_for_both_sides() {
        let mut m = Mixer::default();
        m.push_system(&[0.1, 0.2, 0.3, 0.4]);
        assert!(m.take().is_empty());
        m.push_microphone(&[0.5]);
        assert_eq!(m.take(), [0.6, 0.7]);
        m.push_microphone(&[0.0, 0.0, 0.0]);
        assert_eq!(m.take(), [0.3, 0.4]);
        assert!(m.take().is_empty());
    }

    #[test]
    fn loud_sums_stay_in_range_and_in_order() {
        let values: Vec<f32> = (0_u8..=200).map(|i| limit(f32::from(i) / 100.0)).collect();
        assert!(values.iter().all(|v| *v <= 1.0));
        assert!(values.windows(2).all(|w| w[0] <= w[1]));
        assert!((limit(0.7) - 0.7).abs() < f32::EPSILON);
        assert!((limit(-2.0) + limit(2.0)).abs() < f32::EPSILON);
    }
}

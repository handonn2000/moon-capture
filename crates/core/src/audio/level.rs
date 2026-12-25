//! Measures how loud a source is, for the bars in the menu.

/// Quieter than this counts as silence, in decibels below full scale.
const FLOOR: f32 = 60.0;

/// How fast the bar falls, in decibels per second.
const FALL: f32 = 24.0;

/// A peak meter that rises at once and falls slowly.
#[derive(Clone, Copy, Debug)]
pub struct LevelMeter {
    decibels: f32,
}

impl Default for LevelMeter {
    fn default() -> Self {
        Self { decibels: -FLOOR }
    }
}

impl LevelMeter {
    /// Takes the next piece of sound. `rate` counts all channels together.
    #[allow(clippy::cast_precision_loss, reason = "pieces are short")]
    pub fn push(&mut self, samples: &[f32], rate: u32) {
        let seconds = samples.len() as f32 / rate.max(1) as f32;
        let peak = samples.iter().fold(0.0_f32, |p, v| p.max(v.abs()));
        let now = 20.0 * peak.max(1e-6).log10();
        self.decibels = (self.decibels - FALL * seconds).max(now).clamp(-FLOOR, 0.0);
    }

    /// From 0 (silence) to 1 (as loud as possible).
    #[must_use]
    pub fn value(&self) -> f32 {
        1.0 + self.decibels / FLOOR
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rises_at_once_and_falls_slowly() {
        let mut m = LevelMeter::default();
        assert!(m.value().abs() < 1e-6);
        m.push(&[0.0, -1.0, 0.0], 48_000);
        assert!((m.value() - 1.0).abs() < 1e-6);
        m.push(&vec![0.0; 48_000], 48_000);
        assert!((m.value() - 0.6).abs() < 1e-3);
        m.push(&vec![0.0; 480_000], 48_000);
        assert!(m.value().abs() < 1e-6);
    }
}

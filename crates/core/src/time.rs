//! Two kinds of time that must not be mixed up.

use std::time::Duration;

const NANOS: i128 = 1_000_000_000;

/// A moment on the clock that stamps captured samples, in nanoseconds.
///
/// On macOS this is the host clock. Its zero point has no meaning.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CaptureTime(pub i64);

impl CaptureTime {
    /// The time that passed since `earlier`, negative if `earlier` is later.
    #[must_use]
    pub fn since(self, earlier: Self) -> i64 {
        self.0 - earlier.0
    }

    /// This moment, moved back.
    #[must_use]
    pub fn minus(self, by: Duration) -> Self {
        Self(self.0.saturating_sub(nanos(by)))
    }

    /// This moment, moved forward.
    #[must_use]
    pub fn plus(self, by: Duration) -> Self {
        Self(self.0.saturating_add(nanos(by)))
    }
}

/// A position in the recording, in nanoseconds. Zero is the first sample, pauses do not count.
///
/// Can be negative for samples from before the start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RecordingTime(pub i64);

impl RecordingTime {
    /// The start of the recording.
    pub const ZERO: Self = Self(0);

    /// The start of audio or video frame `index` at `rate` frames per second.
    #[must_use]
    pub fn of_frame(index: i64, rate: u32) -> Self {
        let rate = i128::from(rate.max(1));
        Self(clamp(div_round(i128::from(index) * NANOS, rate)))
    }

    /// The frame that is nearest to this moment at `rate` frames per second.
    #[must_use]
    pub fn frame(self, rate: u32) -> i64 {
        clamp(div_round(i128::from(self.0) * i128::from(rate), NANOS))
    }

    /// The last frame that starts at or before this moment.
    #[must_use]
    pub fn frame_floor(self, rate: u32) -> i64 {
        clamp((i128::from(self.0) * i128::from(rate)).div_euclid(NANOS))
    }

    /// Milliseconds, rounded to the nearest. Zero for negative times.
    #[must_use]
    pub fn millis(self) -> u64 {
        u64::try_from(self.frame(1000)).unwrap_or(0)
    }

    /// This moment, moved back.
    #[must_use]
    pub fn minus(self, by: Duration) -> Self {
        Self(self.0.saturating_sub(nanos(by)))
    }
}

fn nanos(d: Duration) -> i64 {
    i64::try_from(d.as_nanos()).unwrap_or(i64::MAX)
}

fn div_round(a: i128, b: i128) -> i128 {
    (a + b / 2).div_euclid(b)
}

fn clamp(v: i128) -> i64 {
    i64::try_from(v).unwrap_or(if v < 0 { i64::MIN } else { i64::MAX })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_and_times_convert_both_ways() {
        for rate in [30, 60, 16_000, 44_100, 48_000] {
            for index in [0, 1, 2, 29, 12_345, 518_400_000] {
                assert_eq!(RecordingTime::of_frame(index, rate).frame(rate), index);
            }
        }
    }

    #[test]
    fn rounds_to_the_nearest_frame() {
        assert_eq!(RecordingTime(16_666_666).frame(60), 1);
        assert_eq!(RecordingTime(8_000_000).frame(60), 0);
        assert_eq!(RecordingTime(8_400_000).frame(60), 1);
        assert_eq!(RecordingTime(-16_666_666).frame(60), -1);
        assert_eq!(RecordingTime(16_000_000).frame_floor(60), 0);
        assert_eq!(RecordingTime(-1).frame_floor(60), -1);
    }

    #[test]
    fn long_recordings_do_not_overflow() {
        let week = RecordingTime(7 * 24 * 3600 * 1_000_000_000);
        assert_eq!(week.frame(48_000), 7 * 24 * 3600 * 48_000);
        assert_eq!(RecordingTime(i64::MAX).frame(48_000), 9_223_372_036 * 48_000 + 41_029);
    }

    #[test]
    fn millis_are_never_negative() {
        assert_eq!(RecordingTime(1_499_999).millis(), 1);
        assert_eq!(RecordingTime(-5_000_000).millis(), 0);
    }
}

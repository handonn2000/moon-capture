//! Turns capture time into recording time.

use crate::time::{CaptureTime, RecordingTime};

/// Follows start, pause and resume, and places captured samples on the recording.
///
/// The recording starts with the first sample from any source, so that a slow camera or
/// microphone does not leave an empty beginning.
#[derive(Clone, Debug)]
pub struct Timeline {
    requested: CaptureTime,
    origin: Option<CaptureTime>,
    /// Length of all finished pauses, in nanoseconds.
    paused: i64,
    /// The latest pause. Its end is missing while it lasts.
    pause: Option<(CaptureTime, Option<CaptureTime>)>,
}

impl Timeline {
    /// `requested` is the moment the capture was asked for. A stale sample from before it
    /// cannot move the start of the recording back.
    #[must_use]
    pub fn new(requested: CaptureTime) -> Self {
        Self { requested, origin: None, paused: 0, pause: None }
    }

    /// Whether a sample has set the start of the recording.
    #[must_use]
    pub fn has_started(&self) -> bool {
        self.origin.is_some()
    }

    /// Whether the recording is paused.
    #[must_use]
    pub fn is_paused(&self) -> bool {
        matches!(self.pause, Some((_, None)))
    }

    /// The place of a sample in the recording, or nothing if it was captured during a pause.
    ///
    /// The first sample that is placed becomes the start of the recording.
    pub fn place(&mut self, at: CaptureTime) -> Option<RecordingTime> {
        match self.pause {
            Some((from, None)) if at >= from => return None,
            Some((from, Some(to))) if at >= from && at < to => return None,
            _ => {}
        }
        let origin = *self.origin.get_or_insert(at.max(self.requested));
        // A sample from before the latest pause can still arrive after it.
        let paused = match self.pause {
            Some((from, Some(to))) if at < from => self.paused - to.since(from),
            _ => self.paused,
        };
        Some(RecordingTime(at.since(origin) - paused))
    }

    /// Starts a pause. Does nothing during a pause.
    pub fn pause(&mut self, at: CaptureTime) {
        if !self.is_paused() {
            // Two pauses never overlap, even if the clock readings come out of order.
            let at = match self.pause {
                Some((_, Some(end))) => at.max(end),
                _ => at,
            };
            self.pause = Some((at, None));
        }
    }

    /// Ends a pause. Does nothing outside of a pause.
    pub fn resume(&mut self, at: CaptureTime) {
        if let Some((from, None)) = self.pause {
            let at = at.max(from);
            self.paused += at.since(from);
            self.pause = Some((from, Some(at)));
        }
    }

    /// How much was recorded up to `now`. Stands still during a pause.
    #[must_use]
    pub fn elapsed(&self, now: CaptureTime) -> RecordingTime {
        let Some(origin) = self.origin else { return RecordingTime::ZERO };
        let now = match self.pause {
            Some((from, None)) => from,
            _ => now,
        };
        RecordingTime((now.since(origin) - self.paused).max(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: i64 = 1_000_000_000;

    fn at(seconds: i64) -> CaptureTime {
        CaptureTime(seconds * S)
    }

    fn started() -> Timeline {
        let mut t = Timeline::new(at(100));
        assert_eq!(t.place(at(101)), Some(RecordingTime(0)));
        t
    }

    #[test]
    fn first_sample_is_zero() {
        let mut t = started();
        assert_eq!(t.place(at(103)), Some(RecordingTime(2 * S)));
        assert_eq!(t.elapsed(at(105)), RecordingTime(4 * S));
    }

    #[test]
    fn a_stale_first_sample_does_not_move_the_start_back() {
        let mut t = Timeline::new(at(100));
        assert_eq!(t.place(at(40)), Some(RecordingTime(-60 * S)));
        assert_eq!(t.place(at(100)), Some(RecordingTime(0)));
    }

    #[test]
    fn pauses_are_cut_out() {
        let mut t = started();
        t.pause(at(111));
        assert!(t.is_paused());
        assert_eq!(t.place(at(112)), None);
        assert_eq!(t.elapsed(at(115)), RecordingTime(10 * S));
        t.resume(at(121));
        assert_eq!(t.place(at(120)), None, "captured during the pause, delivered after it");
        assert_eq!(t.place(at(121)), Some(RecordingTime(10 * S)));
        assert_eq!(t.place(at(131)), Some(RecordingTime(20 * S)));
        assert_eq!(t.elapsed(at(131)), RecordingTime(20 * S));
    }

    #[test]
    fn a_late_sample_from_before_the_pause_keeps_its_place() {
        let mut t = started();
        t.pause(at(111));
        assert_eq!(t.place(at(110)), Some(RecordingTime(9 * S)));
        t.resume(at(121));
        assert_eq!(t.place(at(110)), Some(RecordingTime(9 * S)));
    }

    #[test]
    fn repeated_commands_do_nothing() {
        let mut t = started();
        t.resume(at(105));
        t.pause(at(111));
        t.pause(at(115));
        t.resume(at(121));
        t.resume(at(125));
        assert_eq!(t.place(at(131)), Some(RecordingTime(20 * S)));
    }

    #[test]
    fn several_pauses_add_up() {
        let mut t = started();
        for (from, to) in [(111, 121), (131, 141), (151, 161)] {
            t.pause(at(from));
            t.resume(at(to));
        }
        assert_eq!(t.place(at(161)), Some(RecordingTime(30 * S)));
    }
}

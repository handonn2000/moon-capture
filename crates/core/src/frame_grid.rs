//! Makes a constant frame rate from frames that arrive only when the screen changes.

use crate::time::RecordingTime;

/// How far the picture may be behind, in seconds, before slots are left out.
const LONGEST_LAG: i64 = 5;

/// Gives every frame a slot on a fixed grid and repeats the last frame in empty slots.
///
/// Holds at most two frames. When the writer is slow, the newest frame replaces the one that
/// is still waiting. When it is so slow that the picture falls more than five seconds behind,
/// slots are left out: the frame before them is then shown for longer.
#[derive(Debug)]
pub struct FrameGrid<F> {
    rate: u32,
    /// The next slot to write.
    next: i64,
    /// Slots before this one may be written.
    open: i64,
    shown: Option<F>,
    waiting: Option<(i64, F)>,
}

impl<F: Clone> FrameGrid<F> {
    /// A grid of `rate` slots per second.
    #[must_use]
    pub fn new(rate: u32) -> Self {
        Self { rate: rate.max(1), next: 0, open: 0, shown: None, waiting: None }
    }

    /// Takes a frame that was captured at `at`.
    ///
    /// Of two frames for one slot the newer one stays. A frame that comes too late for its
    /// slot goes to the next free one: it may be the last change before the screen stands
    /// still, so it must not be lost.
    pub fn offer(&mut self, at: RecordingTime, frame: F) {
        let slot = at.frame(self.rate).max(self.next);
        self.open = self.open.max(slot + 1);
        self.waiting = Some((slot, frame));
    }

    /// Says that frames from before `until` have arrived, so slots up to there may be filled.
    pub fn advance(&mut self, until: RecordingTime) {
        self.open = self.open.max(until.frame_floor(self.rate));
    }

    /// Fills the grid up to the end of the recording. At least one slot is written if there
    /// was a frame at all.
    pub fn finish(&mut self, end: RecordingTime) {
        self.open = self.open.max(end.frame(self.rate));
    }

    /// The next slot to write and its frame. Call this only when the writer can take a frame.
    ///
    /// Returns nothing before the first frame. The slots before it are filled with it then.
    pub fn pop(&mut self) -> Option<(i64, F)> {
        if !self.has_more() {
            return None;
        }
        let second = i64::from(self.rate);
        if self.open - self.next > LONGEST_LAG * second {
            self.next = self.open - second;
        }
        if self.waiting.as_ref().is_some_and(|(slot, _)| *slot <= self.next) {
            self.shown = self.waiting.take().map(|(_, frame)| frame);
        }
        let frame = self.shown.as_ref().or(self.waiting.as_ref().map(|(_, f)| f))?.clone();
        let slot = self.next;
        self.next += 1;
        Some((slot, frame))
    }

    /// Whether a frame has come yet.
    #[must_use]
    pub fn has_picture(&self) -> bool {
        self.shown.is_some() || self.waiting.is_some()
    }

    /// Whether slots are waiting to be written.
    #[must_use]
    pub fn has_more(&self) -> bool {
        self.next < self.open && self.has_picture()
    }

    /// The end of the last slot that was written.
    #[must_use]
    pub fn end(&self) -> RecordingTime {
        RecordingTime::of_frame(self.next, self.rate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn ms(v: i64) -> RecordingTime {
        RecordingTime(v * 1_000_000)
    }

    fn drain<F: Clone>(g: &mut FrameGrid<F>) -> Vec<(i64, F)> {
        std::iter::from_fn(|| g.pop()).collect()
    }

    #[test]
    fn repeats_the_last_frame_while_the_screen_stands_still() {
        let mut g = FrameGrid::new(10);
        g.offer(ms(0), 'a');
        g.offer(ms(300), 'b');
        assert_eq!(
            drain(&mut g),
            [(0, 'b'), (1, 'b'), (2, 'b'), (3, 'b')],
            "not drained in between"
        );

        let mut g = FrameGrid::new(10);
        g.offer(ms(0), 'a');
        assert_eq!(drain(&mut g), [(0, 'a')]);
        g.offer(ms(300), 'b');
        assert_eq!(drain(&mut g), [(1, 'a'), (2, 'a'), (3, 'b')]);
        g.advance(ms(650));
        assert_eq!(drain(&mut g), [(4, 'b'), (5, 'b')]);
        g.finish(ms(800));
        assert_eq!(drain(&mut g), [(6, 'b'), (7, 'b')]);
        assert_eq!(g.end(), ms(800));
    }

    #[test]
    fn fills_the_time_before_the_first_frame() {
        let mut g = FrameGrid::new(10);
        g.advance(ms(200));
        assert!(!g.has_more());
        assert_eq!(g.pop(), None);
        g.offer(ms(300), 'a');
        assert_eq!(drain(&mut g), [(0, 'a'), (1, 'a'), (2, 'a'), (3, 'a')]);
    }

    #[test]
    fn the_newest_frame_of_a_slot_stays() {
        let mut g = FrameGrid::new(10);
        g.offer(ms(100), 'a');
        g.offer(ms(120), 'b');
        assert_eq!(drain(&mut g), [(0, 'b'), (1, 'b')]);
    }

    #[test]
    fn a_late_frame_is_shown_in_the_next_slot() {
        let mut g = FrameGrid::new(10);
        g.offer(ms(0), 'a');
        g.advance(ms(500));
        assert_eq!(drain(&mut g).len(), 5);
        g.offer(ms(300), 'b');
        assert_eq!(drain(&mut g), [(5, 'b')]);
    }

    #[test]
    fn frames_from_before_the_start_take_the_first_slot() {
        let mut g = FrameGrid::new(10);
        g.offer(ms(-4000), 'a');
        assert_eq!(drain(&mut g), [(0, 'a')]);
    }

    #[test]
    fn nothing_is_written_without_a_frame() {
        let mut g: FrameGrid<char> = FrameGrid::new(30);
        g.finish(ms(10_000));
        assert_eq!(g.pop(), None);
        assert_eq!(g.end(), RecordingTime::ZERO);
    }

    #[test]
    fn a_writer_that_is_far_too_slow_skips_slots() {
        let mut g = FrameGrid::new(10);
        g.offer(ms(0), 'a');
        g.advance(ms(5_000));
        assert_eq!(g.pop(), Some((0, 'a')));
        g.offer(ms(6_000), 'b');
        assert_eq!(g.pop(), Some((51, 'a')), "one second is left");
        assert_eq!(drain(&mut g).last(), Some(&(60, 'b')));
    }

    proptest! {
        /// Whatever arrives and however slow the writer is: no slot twice, no hole while the
        /// writer keeps up, and the last frame is what the recording ends with.
        #[test]
        fn slots_go_up_and_the_last_frame_wins(
            steps in proptest::collection::vec((0_i64..400, -80_i64..80, 0_usize..6), 1..200),
            keeps_up in any::<bool>(),
        ) {
            let mut g = FrameGrid::new(30);
            let mut now = 0;
            let mut slots = Vec::new();
            for (id, (wait, jitter, room)) in steps.iter().enumerate() {
                now += wait;
                g.offer(ms(now + jitter), id);
                g.advance(ms(now - 200));
                let room = if keeps_up { room * 8 } else { *room };
                slots.extend((0..room).map_while(|_| g.pop()));
            }
            g.finish(ms(now + 500));
            slots.extend(drain(&mut g));
            prop_assert!(slots.windows(2).all(|w| w[0].0 < w[1].0));
            if keeps_up {
                prop_assert_eq!(slots.last().unwrap().0 + 1, i64::try_from(slots.len()).unwrap());
            }
            prop_assert!(slots.windows(2).all(|w| w[0].1 <= w[1].1), "frames never go back");
            prop_assert_eq!(slots.last().unwrap().1, steps.len() - 1);
            prop_assert!(g.end() >= ms(now + 480));
        }
    }
}

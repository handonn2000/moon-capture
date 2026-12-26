//! Decides when a stream has to be started again.
//!
//! macOS ends a stream when a display is unplugged, for example. It can also forget one: there is
//! no answer, or nothing comes any more, and no error says so. A meeting must not be lost by that.

use std::time::Duration;

use crate::time::CaptureTime;

/// How long macOS may take to answer before it is asked again. This doubles each time up to the
/// second number, because the user may have to read a question of macOS first.
const ANSWER: Duration = Duration::from_secs(4);
const MAX_ANSWER: Duration = Duration::from_secs(32);

/// How long to wait after an error.
const REST: Duration = Duration::from_secs(2);

/// How long nothing may come from a stream that sends something all the time. If a new stream is
/// quiet as well, there may be a good reason that we do not know, so this doubles, too.
const QUIET: Duration = Duration::from_secs(10);
const MAX_QUIET: Duration = Duration::from_secs(320);

/// When a stream was quiet for this long and then went on by itself, this is normal for it. From
/// then on it has the longest time.
const PAUSE: Duration = Duration::from_secs(2);

/// What to do about a stream now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// Nothing.
    Wait,
    /// Ask macOS for a new stream, and forget the one before.
    Start,
    /// The stream runs, although macOS has not said so.
    Runs,
}

/// Watches over a stream that is needed until the end of a recording.
#[derive(Clone, Debug)]
pub struct Supply {
    state: State,
    /// Since when there has been no stream.
    missing: Option<CaptureTime>,
    answer: Duration,
    quiet: Duration,
    /// Since when the stream has to send something all the time.
    steady: Option<CaptureTime>,
    /// Whether nothing had come for a while the last time that somebody looked.
    pauses: bool,
    /// Whether it has gone on by itself after a pause.
    irregular: bool,
}

#[derive(Clone, Copy, Debug)]
enum State {
    /// The next attempt begins at this moment.
    Rests(CaptureTime),
    /// macOS was asked at this moment.
    Asked(CaptureTime),
    /// Since this moment.
    Runs(CaptureTime),
}

impl Supply {
    /// There is no stream yet, and one is needed now.
    #[must_use]
    pub fn new(now: CaptureTime) -> Self {
        Self {
            state: State::Rests(now),
            missing: Some(now),
            answer: ANSWER,
            quiet: QUIET,
            steady: None,
            pauses: false,
            irregular: false,
        }
    }

    /// Looks at the clock. `heard` is when the stream has sent something for the last time, if it
    /// ever has. `steady` says that it sends something all the time, as streams with sound do.
    pub fn look(&mut self, now: CaptureTime, heard: Option<CaptureTime>, steady: bool) -> Next {
        match self.state {
            State::Rests(until) if now < until => return Next::Wait,
            State::Rests(_) => {}
            State::Asked(at) if now < at.plus(self.answer) => return Next::Wait,
            // The answer was lost, but this is one as well.
            State::Asked(_) if heard.is_some() => return Next::Runs,
            State::Asked(_) => self.answer = (self.answer * 2).min(MAX_ANSWER),
            State::Runs(since) => {
                if !steady {
                    (self.steady, self.pauses) = (None, false);
                    return Next::Wait;
                }
                let since = since.max(*self.steady.get_or_insert(now));
                let last = heard.map_or(since, |heard| heard.max(since));
                let pauses = now >= last.plus(PAUSE);
                self.irregular |= self.pauses && !pauses;
                self.pauses = pauses;
                if self.irregular {
                    self.quiet = MAX_QUIET;
                } else if last > since {
                    self.quiet = QUIET;
                }
                if now < last.plus(self.quiet) {
                    return Next::Wait;
                }
                self.quiet = (self.quiet * 2).min(MAX_QUIET);
                self.pauses = false;
            }
        }
        self.missing.get_or_insert(now);
        self.state = State::Asked(now);
        Next::Start
    }

    /// The stream that was asked for runs.
    pub fn runs(&mut self, now: CaptureTime) {
        self.state = State::Runs(now);
        self.missing = None;
        self.answer = ANSWER;
    }

    /// The stream has ended, or could not start.
    pub fn ended(&mut self, now: CaptureTime) {
        // If it has run until now, there is no reason to wait.
        let rest = if self.is_running() { Duration::ZERO } else { REST };
        self.missing.get_or_insert(now);
        self.state = State::Rests(now.plus(rest));
    }

    /// Whether there is a stream.
    #[must_use]
    pub fn is_running(&self) -> bool {
        matches!(self.state, State::Runs(_))
    }

    /// How long there has been no stream.
    #[must_use]
    pub fn missing(&self, now: CaptureTime) -> Duration {
        let nanos = self.missing.map_or(0, |since| now.since(since));
        Duration::from_nanos(u64::try_from(nanos).unwrap_or(0))
    }
}

/// How long the sound of the Mac may be silent before a new stream is needed. If that one is silent
/// as well, there is probably nothing to hear, so this doubles up to the second number.
const SILENT: Duration = Duration::from_secs(5);
const MAX_SILENT: Duration = Duration::from_secs(60);

/// Decides when a stream that delivers nothing but zeros has to be replaced.
///
/// macOS 26 can lose a program that it records. The stream goes on, but it is silent until there
/// is a new one. We cannot see the difference to an app that is really silent, but in that case
/// there is nothing to lose.
#[derive(Clone, Copy, Debug)]
pub struct Silence {
    since: CaptureTime,
    limit: Duration,
}

impl Silence {
    /// Nothing was heard yet.
    #[must_use]
    pub fn new(now: CaptureTime) -> Self {
        Self { since: now, limit: SILENT }
    }

    /// There was a sound.
    pub fn ends(&mut self, now: CaptureTime) {
        *self = Self::new(now);
    }

    /// Whether to replace the stream now.
    pub fn is_too_long(&mut self, now: CaptureTime) -> bool {
        if now < self.since.plus(self.limit) {
            return false;
        }
        *self = Self { since: now, limit: (self.limit * 2).min(MAX_SILENT) };
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_needs_a_new_stream() {
        let mut silence = Silence::new(at(0.0));
        let mut looks = |from: u32, to: u32| -> Vec<u32> {
            (from..to).filter(|now| silence.is_too_long(at(f64::from(*now)))).collect()
        };
        assert_eq!(looks(0, 200), [5, 15, 35, 75, 135, 195]);
        silence.ends(at(200.0));
        let mut looks = |from: u32, to: u32| -> Vec<u32> {
            (from..to).filter(|now| silence.is_too_long(at(f64::from(*now)))).collect()
        };
        assert_eq!(looks(200, 220), [205, 215]);
    }

    fn at(seconds: f64) -> CaptureTime {
        CaptureTime((seconds * 1e9) as i64 + 7_000_000_000)
    }

    /// A stream that has run since the beginning.
    fn running() -> Supply {
        let mut supply = Supply::new(at(0.0));
        assert_eq!(supply.look(at(0.0), None, true), Next::Start);
        supply.runs(at(0.1));
        assert_eq!(supply.look(at(0.1), None, true), Next::Wait);
        supply
    }

    /// Looks ten times per second. Gives the moments at which a new stream was needed.
    fn starts(supply: &mut Supply, from: f64, to: f64, steady: bool) -> Vec<f64> {
        let looks = (0..).map(|tick| from + f64::from(tick) * 0.1).take_while(|now| *now < to);
        looks
            .filter(|now| supply.look(at(*now), None, steady) == Next::Start)
            .map(|now| (now * 10.0).round() / 10.0)
            .collect()
    }

    #[test]
    fn asks_again_without_an_answer() {
        let mut supply = Supply::new(at(0.0));
        assert_eq!(starts(&mut supply, 0.0, 30.0, true), [0.0, 4.0, 12.0, 28.0]);
        assert_eq!(supply.missing(at(30.0)), Duration::from_secs(30));
        supply.runs(at(30.0));
        assert!(supply.is_running());
        assert_eq!(supply.missing(at(31.0)), Duration::ZERO);
        supply.ended(at(40.0));
        assert_eq!(starts(&mut supply, 40.0, 50.0, true), [40.0, 44.0]);
    }

    #[test]
    fn a_sample_is_an_answer() {
        let mut supply = Supply::new(at(0.0));
        assert_eq!(supply.look(at(0.0), None, true), Next::Start);
        // The real answer comes a moment after the first sample.
        assert_eq!(supply.look(at(0.2), Some(at(0.1)), true), Next::Wait);
        assert_eq!(supply.look(at(4.0), Some(at(3.9)), true), Next::Runs);
    }

    #[test]
    fn rests_after_an_error() {
        let mut supply = Supply::new(at(0.0));
        assert_eq!(supply.look(at(0.0), None, true), Next::Start);
        supply.ended(at(0.5));
        assert_eq!(starts(&mut supply, 0.5, 3.0, true), [2.5]);
        assert_eq!(supply.missing(at(3.0)), Duration::from_secs(3));
    }

    #[test]
    fn a_stream_that_ended_is_replaced_at_once() {
        let mut supply = running();
        supply.ended(at(60.0));
        assert!(!supply.is_running());
        assert_eq!(starts(&mut supply, 60.0, 63.0, true), [60.0]);
        assert_eq!(supply.missing(at(61.0)), Duration::from_secs(1));
        // The new one ends at once, so it is no use to hurry.
        supply.ended(at(63.0));
        assert_eq!(starts(&mut supply, 63.0, 66.0, true), [65.0]);
    }

    #[test]
    fn a_stream_that_sends_nothing_is_replaced() {
        let mut supply = running();
        // It worked for a minute.
        assert_eq!(supply.look(at(60.0), Some(at(60.0)), true), Next::Wait);
        assert_eq!(supply.look(at(69.0), Some(at(60.0)), true), Next::Wait);
        assert_eq!(supply.look(at(70.0), Some(at(60.0)), true), Next::Start);
        assert_eq!(supply.missing(at(71.0)), Duration::from_secs(1));
        // What the old one has sent does not count for the new one.
        supply.runs(at(71.0));
        assert_eq!(supply.look(at(72.0), None, true), Next::Wait);
    }

    /// Looks ten times per second at a stream that sends something at these times. Every new one
    /// runs at once. Gives the moments at which a new one was needed.
    fn replaced(supply: &mut Supply, sends: impl Fn(f64) -> bool, seconds: u32) -> Vec<f64> {
        let (mut heard, mut starts) = (None, Vec::new());
        for tick in 2..seconds * 10 {
            let now = f64::from(tick) / 10.0;
            if sends(now) {
                heard = Some(at(now));
            }
            if supply.look(at(now), heard, true) == Next::Start {
                starts.push(now);
                heard = None;
                supply.runs(at(now));
            }
        }
        starts
    }

    #[test]
    fn a_stream_that_goes_on_by_itself_is_left_alone() {
        // Sound comes only while somebody speaks.
        let speaks = |now: f64| now % 30.0 < 6.0;
        assert_eq!(replaced(&mut running(), speaks, 600), [15.9]);
        let speaks = |now: f64| now % 9.0 < 3.0;
        assert_eq!(replaced(&mut running(), speaks, 600), [0.0; 0]);
        // It worked for a while, and then it was forgotten.
        let works = |now: f64| now < 100.0;
        assert_eq!(replaced(&mut running(), works, 200), [109.9, 129.9, 169.9]);
    }

    #[test]
    fn silence_without_end_does_not_cause_a_storm() {
        let starts = replaced(&mut running(), |_| false, 3 * 3600);
        assert_eq!(starts[..5], [10.1, 30.1, 70.1, 150.1, 310.1]);
        assert!(starts.len() < 45, "{} in three hours", starts.len());
    }

    #[test]
    fn the_limit_is_short_again_once_a_new_stream_works() {
        let mut supply = running();
        for limit in [10.1, 30.1] {
            assert_eq!(supply.look(at(limit - 0.1), None, true), Next::Wait);
            assert_eq!(supply.look(at(limit), None, true), Next::Start);
            supply.runs(at(limit));
        }
        for tick in 302..350 {
            let now = at(f64::from(tick) / 10.0);
            assert_eq!(supply.look(now, Some(now), true), Next::Wait);
        }
        assert_eq!(supply.look(at(44.8), Some(at(34.9)), true), Next::Wait);
        assert_eq!(supply.look(at(44.9), Some(at(34.9)), true), Next::Start);
    }

    #[test]
    fn a_stream_of_pictures_may_be_quiet() {
        let mut supply = running();
        // Nobody has moved a window for an hour.
        assert_eq!(starts(&mut supply, 0.2, 3600.0, false), [0.0; 0]);
        // A microphone joins. From now on something has to come.
        assert_eq!(starts(&mut supply, 3600.0, 3611.0, true), [3610.0]);
    }
}

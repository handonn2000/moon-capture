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
        Self { state: State::Rests(now), missing: Some(now), answer: ANSWER, quiet: QUIET }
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
                let last = heard.unwrap_or(since).max(since);
                if !steady || now < last.plus(self.quiet) {
                    if last > since {
                        self.quiet = QUIET;
                    }
                    return Next::Wait;
                }
                self.quiet = (self.quiet * 2).min(MAX_QUIET);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: f64) -> CaptureTime {
        CaptureTime((seconds * 1e9) as i64 + 7_000_000_000)
    }

    /// A stream that has run since the beginning.
    fn running() -> Supply {
        let mut supply = Supply::new(at(0.0));
        assert_eq!(supply.look(at(0.0), None, true), Next::Start);
        supply.runs(at(0.1));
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

    #[test]
    fn silence_without_end_does_not_cause_a_storm() {
        let mut supply = running();
        let mut count = 0;
        for minute in 0..180 {
            for tick in 0..600 {
                let now = at(f64::from(minute) * 60.0 + f64::from(tick) * 0.1 + 0.2);
                if supply.look(now, None, true) == Next::Start {
                    count += 1;
                    supply.runs(now);
                }
            }
        }
        assert!((30..45).contains(&count), "{count} in three hours");
        // Once something comes, the limit is short again.
        let now = 180.0 * 60.0;
        assert_eq!(supply.look(at(now), Some(at(now)), true), Next::Wait);
        assert_eq!(supply.look(at(now + 9.9), Some(at(now)), true), Next::Wait);
        assert_eq!(supply.look(at(now + 10.0), Some(at(now)), true), Next::Start);
    }

    #[test]
    fn a_stream_of_pictures_may_be_quiet() {
        let mut supply = running();
        // Nobody has moved a window for an hour.
        assert_eq!(starts(&mut supply, 0.2, 3600.0, false), [0.0; 0]);
    }
}

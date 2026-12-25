//! Tells a person or a program what happens.

use std::{
    io::{self, IsTerminal, Write},
    time::{Duration, Instant},
};

use mooncapture_core::event::Event;

/// Progress is shown this often.
const PAUSE: Duration = Duration::from_millis(250);

/// Writes events. A reader that is gone does not matter, because the work goes on without it.
#[derive(Debug)]
pub(crate) struct Output {
    json: bool,
    /// When progress was shown, and what it was.
    last: Option<(Instant, Event)>,
}

impl Output {
    pub(crate) fn new(json: bool) -> Self {
        Self { json, last: None }
    }

    /// Shows progress, unless it was shown a moment ago or has not changed.
    pub(crate) fn progress(&mut self, event: Event) {
        let too_early = |(shown, old): &(Instant, Event)| shown.elapsed() < PAUSE || *old == event;
        if self.last.as_ref().is_some_and(too_early) {
            return;
        }
        if self.json {
            self.send(&event);
        } else if io::stderr().is_terminal() {
            let _ = write!(io::stderr(), "\r\x1b[K{}", describe(&event));
        }
        self.last = Some((Instant::now(), event));
    }

    pub(crate) fn send(&mut self, event: &Event) {
        if self.json {
            if let Ok(line) = serde_json::to_string(event) {
                let _ = writeln!(io::stdout(), "{line}");
            }
            return;
        }
        if self.last.take().is_some() && io::stderr().is_terminal() {
            let _ = write!(io::stderr(), "\r\x1b[K");
        }
        let _ = match event {
            Event::Failed { .. } => writeln!(io::stderr(), "{}", describe(event)),
            _ => writeln!(io::stdout(), "{}", describe(event)),
        };
    }
}

fn describe(event: &Event) -> String {
    match event {
        Event::Progress { done_ms, total_ms } => {
            format!("{} of {}", clock(*done_ms), clock(*total_ms))
        }
        Event::Downloading { done, total } => {
            format!("{} of {} MB", megabytes(*done), megabytes(*total))
        }
        Event::Model { id, size, missing } => {
            let state = match missing {
                0 => "ready".to_owned(),
                missing if missing == size => "not downloaded".to_owned(),
                missing => format!("{} MB missing", megabytes(*missing)),
            };
            format!("{id:<10} {:>5} MB  {state}", megabytes(*size))
        }
        Event::Finished(outcome) if outcome.files.is_empty() => "Nobody spoke.".to_owned(),
        Event::Finished(outcome) => {
            let files: Vec<_> = outcome.files.iter().map(|f| f.display().to_string()).collect();
            files.join("\n")
        }
        Event::Failed { message, .. } => format!("Error: {message}"),
    }
}

/// Rounded up, so that something missing is never shown as zero.
fn megabytes(bytes: u64) -> u64 {
    bytes.div_ceil(1_000_000)
}

fn clock(ms: u64) -> String {
    format!("{:02}:{:02}:{:02}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_get_sentences() {
        let model = |missing| Event::Model { id: "compact".into(), size: 364_000_000, missing };
        assert_eq!(describe(&model(0)), "compact      364 MB  ready");
        assert_eq!(describe(&model(364_000_000)), "compact      364 MB  not downloaded");
        assert_eq!(describe(&model(1)), "compact      364 MB  1 MB missing");
        let progress = Event::Progress { done_ms: 3_723_900, total_ms: 10_800_000 };
        assert_eq!(describe(&progress), "01:02:03 of 03:00:00");
    }
}

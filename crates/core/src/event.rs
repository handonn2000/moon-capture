//! What the transcriber tells the program that started it.
//!
//! With `--json` it writes one event per line to its standard output, as a JSON object. Its
//! exit code says the same as the last event.

use serde::{Deserialize, Serialize};

use crate::session::Outcome;

/// One line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    /// Part of a recording is recognised. Comes a few times per second.
    Progress {
        /// Everything before this point is recognised, in milliseconds.
        done_ms: u64,
        /// Length of the recording so far, in milliseconds.
        total_ms: u64,
    },
    /// Part of a model is downloaded. Comes a few times per second.
    Downloading {
        /// Bytes on disk.
        done: u64,
        /// Bytes that the model needs.
        total: u64,
    },
    /// A model in the catalogue.
    Model {
        /// Its name.
        id: String,
        /// Bytes that it takes on disk.
        size: u64,
        /// Bytes that are not downloaded yet. Zero if the model can be used.
        missing: u64,
    },
    /// The transcript is written.
    Finished(Outcome),
    /// The command failed. This is the last line.
    Failed {
        /// What to do about it.
        reason: Reason,
        /// What went wrong, in English.
        message: String,
    },
}

/// Why a command failed, as far as it matters to the program that started it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// Trying again may help.
    Other,
    /// The speech model must be downloaded first.
    ModelMissing,
    /// Another transcriber is at work, and will finish it.
    Busy,
    /// There is no connection to the server. A download goes on where it stopped.
    Offline,
}

impl Reason {
    /// Exit code of the transcriber. Code 2 is for wrong arguments.
    #[must_use]
    pub fn exit_code(self) -> u8 {
        match self {
            Self::Other => 1,
            Self::ModelMissing => 3,
            Self::Busy => 4,
            Self::Offline => 5,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_are_flat_objects() {
        let failed = Event::Failed { reason: Reason::ModelMissing, message: "x".into() };
        let finished = Event::Finished(Outcome {
            format: 1,
            files: vec!["/a.srt".into()],
            words: 3,
            echo_words: 0,
            skipped_segments: 0,
        });
        for (event, json) in [
            (
                Event::Progress { done_ms: 5, total_ms: 9 },
                r#"{"event":"progress","done_ms":5,"total_ms":9}"#,
            ),
            (failed, r#"{"event":"failed","reason":"model_missing","message":"x"}"#),
            (
                finished,
                r#"{"event":"finished","format":1,"files":["/a.srt"],"words":3,"echo_words":0,"skipped_segments":0}"#,
            ),
        ] {
            assert_eq!(serde_json::to_string(&event).unwrap(), json);
            assert_eq!(serde_json::from_str::<Event>(json).unwrap(), event);
        }
    }
}

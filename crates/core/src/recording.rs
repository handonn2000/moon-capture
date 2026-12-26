//! What the recorder tells the app.

use std::path::PathBuf;

use thiserror::Error;

use crate::time::RecordingTime;

/// Comes from the thread of the recorder.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The recording runs.
    Started {
        /// The session folder for the transcriber.
        session: Option<PathBuf>,
        /// How fast the disk fills up at most.
        bytes_per_second: u64,
    },
    /// Comes ten times per second.
    Progress(Progress),
    /// The sound of the Mac is no longer recorded, or is recorded again.
    SystemSound(bool),
    /// The recorded window was closed or hidden, or is there again. The sound goes on.
    Window(bool),
    /// The recorded app can still be heard, because macOS does not mute it.
    CannotMute(CaptureError),
    /// macOS has ended or forgotten the recording and we try to start it again, or it runs again.
    /// The clock goes on. The movie shows the last picture and is silent in between. This also
    /// comes before the start if macOS takes long to answer.
    Interrupted(bool),
    /// The recording is over. This is the last event.
    Finished(Ending),
}

/// How the recording goes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    /// Length so far, without pauses.
    pub length: RecordingTime,
    /// Whether it is paused.
    pub paused: bool,
    /// Loudness of the sound of the Mac, from 0 to 1. Nothing if it is not recorded.
    pub system: Option<f32>,
    /// Loudness of the microphone, from 0 to 1. Nothing if it is not recorded.
    pub microphone: Option<f32>,
    /// Whether the microphone has sent more than zeros since the last time. Even a silent room
    /// is not quite zero, so this says whether it works.
    pub microphone_works: bool,
    /// Name of the microphone. Nothing if none is connected.
    pub microphone_name: Option<String>,
    /// Free bytes on the disk with the movie, as far as they are known.
    pub free: Option<u64>,
}

/// What came out.
#[derive(Clone, Debug, PartialEq)]
pub struct Ending {
    /// Why it ended.
    pub reason: Reason,
    /// The movie, if there is something in it.
    pub movie: Option<PathBuf>,
    /// The session folder, if the transcriber has something to do.
    pub session: Option<PathBuf>,
    /// Length of the recording.
    pub length: RecordingTime,
}

impl Ending {
    /// A recording that did not happen.
    #[must_use]
    pub fn nothing(reason: Reason) -> Self {
        Self { reason, movie: None, session: None, length: RecordingTime::ZERO }
    }
}

/// Why a recording ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    /// The user wanted it.
    Asked,
    /// The window has been closed and the Mac has been silent for minutes.
    WindowClosed,
    /// There was hardly any room left.
    DiskFull,
    /// Something failed. What was recorded until then is kept if possible.
    Failed(CaptureError),
}

/// Why something could not be recorded.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum CaptureError {
    /// The user has to allow recording in System Settings first.
    #[error("macOS does not allow MoonCapture to record the screen")]
    ScreenNotAllowed,
    /// The user ended the recording with the controls of macOS.
    #[error("the recording was ended in the menu bar of macOS")]
    StoppedByUser,
    /// There is nothing to record.
    #[error("there is no display to record")]
    NoDisplay,
    /// No picture and no sound came at all.
    #[error("nothing was captured")]
    NothingCaptured,
    /// The encoder has not taken anything for a long time.
    #[error("the movie cannot be written fast enough")]
    TooSlow,
    /// macOS did not answer.
    #[error("no answer while {0}")]
    NoAnswer(&'static str),
    /// A file or folder cannot be written.
    #[error("{0}")]
    File(String),
    /// Any other error of macOS.
    #[error("error while {doing}: {message} ({domain} {code})")]
    System {
        /// What we wanted.
        doing: &'static str,
        /// The framework that failed.
        domain: String,
        /// Its number for the error.
        code: isize,
        /// Its description, in the language of the user.
        message: String,
    },
}

impl CaptureError {
    /// Whether the user has decided this. It would be wrong to try again.
    #[must_use]
    pub fn is_refusal(&self) -> bool {
        matches!(self, Self::ScreenNotAllowed | Self::StoppedByUser)
    }
}

/// What the user has said to a question of macOS.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Permission {
    /// We may.
    Granted,
    /// We may not. Only System Settings can change this.
    Denied,
    /// The user has not been asked.
    #[default]
    NotAsked,
}

/// A microphone that is connected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    /// Identifier that stays the same when the device is connected again.
    pub id: String,
    /// Name in the language of the user.
    pub name: String,
}

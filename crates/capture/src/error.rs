//! What can go wrong between us and macOS.

use objc2_foundation::NSError;
use thiserror::Error;

/// Domain of the errors of ScreenCaptureKit.
const SCREEN_CAPTURE: &str = "com.apple.ScreenCaptureKit.SCStreamErrorDomain";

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
    pub(crate) fn is_refusal(&self) -> bool {
        matches!(self, Self::ScreenNotAllowed | Self::StoppedByUser)
    }

    /// Translates an error object.
    pub(crate) fn new(doing: &'static str, error: &NSError) -> Self {
        let (domain, code) = (error.domain().to_string(), error.code());
        match (domain.as_str(), code) {
            (SCREEN_CAPTURE, -3801) => Self::ScreenNotAllowed,
            (SCREEN_CAPTURE, -3817) => Self::StoppedByUser,
            _ => Self::System {
                doing,
                domain,
                code,
                message: error.localizedDescription().to_string(),
            },
        }
    }

    /// Translates a status number. Zero means success.
    pub(crate) fn check(doing: &'static str, status: i32) -> Result<(), Self> {
        if status == 0 {
            return Ok(());
        }
        Err(Self::System {
            doing,
            domain: "OSStatus".into(),
            code: status as isize,
            message: "Core Media refused".into(),
        })
    }
}

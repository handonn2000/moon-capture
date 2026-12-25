//! Translates the errors of macOS.

use mooncapture_core::recording::CaptureError;
use objc2_foundation::NSError;

/// Domain of the errors of ScreenCaptureKit.
const SCREEN_CAPTURE: &str = "com.apple.ScreenCaptureKit.SCStreamErrorDomain";

/// Translates an error object. `doing` is what we wanted.
pub(crate) fn failure(doing: &'static str, error: &NSError) -> CaptureError {
    let (domain, code) = (error.domain().to_string(), error.code());
    match (domain.as_str(), code) {
        (SCREEN_CAPTURE, -3801) => CaptureError::ScreenNotAllowed,
        (SCREEN_CAPTURE, -3817) => CaptureError::StoppedByUser,
        _ => {
            let message = error.localizedDescription().to_string();
            CaptureError::System { doing, domain, code, message }
        }
    }
}

/// Translates a status number. Zero means success.
pub(crate) fn check(doing: &'static str, status: i32) -> Result<(), CaptureError> {
    if status == 0 {
        return Ok(());
    }
    Err(CaptureError::System {
        doing,
        domain: "OSStatus".into(),
        code: status as isize,
        message: "Core Media refused".into(),
    })
}

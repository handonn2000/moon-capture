//! What macOS lets us record.
//!
//! The user is asked once. After a refusal, only System Settings can change the answer.

use block2::RcBlock;
use objc2::runtime::Bool;
use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaType, AVMediaTypeAudio};
use objc2_core_graphics::{CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};

/// What the user has said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    /// We may.
    Granted,
    /// We may not. Only System Settings can change this.
    Denied,
    /// The user has not been asked.
    NotAsked,
}

/// Whether we may record the screen and the sound of the Mac.
///
/// macOS does not say whether the user was asked. After a change in System Settings, the answer
/// may stay the same until the app starts again.
#[must_use]
pub fn screen() -> bool {
    CGPreflightScreenCaptureAccess()
}

/// Shows the question of macOS about the screen, if the user has not seen it. Does not wait.
pub fn ask_for_screen() {
    CGRequestScreenCaptureAccess();
}

/// Whether we may record the microphone.
#[must_use]
pub fn microphone() -> Permission {
    // SAFETY: sound is one of the two kinds of media that have a permission.
    match unsafe { AVCaptureDevice::authorizationStatusForMediaType(sound()) } {
        AVAuthorizationStatus::Authorized => Permission::Granted,
        AVAuthorizationStatus::NotDetermined => Permission::NotAsked,
        _ => Permission::Denied,
    }
}

/// Shows the question of macOS about the microphone, if the user has not seen it. Calls `done`
/// with the answer, on another thread.
///
/// The app must have an `NSMicrophoneUsageDescription`, otherwise macOS ends it.
pub fn ask_for_microphone(done: impl Fn(bool) + Send + 'static) {
    let handler = RcBlock::new(move |granted: Bool| done(granted.as_bool()));
    // SAFETY: as above, and the handler may be called on any thread.
    unsafe {
        AVCaptureDevice::requestAccessForMediaType_completionHandler(sound(), &handler);
    }
}

/// The kind of media that microphones deliver.
pub(crate) fn sound() -> &'static AVMediaType {
    // SAFETY: a constant of AVFoundation.
    unsafe { AVMediaTypeAudio }.expect("exists since macOS 10.7")
}

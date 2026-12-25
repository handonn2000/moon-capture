//! MoonCapture, the app in the menu bar.
//!
//! It records, and it starts `mooncapture-transcriber` for the transcripts. What it shows and
//! what it does next is decided in [`mooncapture_core::ui`], where it is tested. This program
//! draws that with the controls of macOS and carries it out.

use std::process::ExitCode;

#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "macos")]
fn main() -> ExitCode {
    macos::run()
}

#[cfg(not(target_os = "macos"))]
fn main() -> ExitCode {
    eprintln!("MoonCapture needs a Mac with macOS 15.2 or newer.");
    ExitCode::FAILURE
}

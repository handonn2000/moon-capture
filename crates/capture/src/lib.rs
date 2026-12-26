//! Records the screen, the sound of the Mac and the microphone into a movie.
//!
//! This crate is a thin layer over ScreenCaptureKit and AVFoundation. What happens to the samples
//! in between is decided in [`mooncapture_core::assembler`], which is tested without a Mac.
//!
//! - [`permission`] asks macOS what we may record.
//! - [`picker`] and [`content`] say what to record, [`device`] with which microphone.
//! - [`meter`] shows that a microphone works.
//! - [`recorder`] records.
//!
//! The crate is empty on other systems.

#![cfg(target_os = "macos")]

pub mod content;
pub mod device;
mod error;
pub mod meter;
mod movie;
mod mute;
pub mod permission;
pub mod picker;
pub mod recorder;
mod sample;
mod stream;
mod system;
#[cfg(test)]
mod testing;

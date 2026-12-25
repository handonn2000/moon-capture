//! Sound from the first byte to the encoder and the transcriber.
//!
//! All sources take the same path: [`PcmLayout`] decodes a buffer, [`AudioLane`] puts it at its
//! time and brings it to [`OUTPUT_RATE`], and the result goes to the file, to the [`Mixer`], to
//! the [`LevelMeter`] and through a [`SpeechTap`] to the transcriber.
//!
//! Samples are 32-bit float from -1 to 1. Several channels are interleaved.

mod lane;
mod level;
mod mix;
mod pcm;
mod resample;
mod speech;

pub use lane::{AudioLane, STEP};
pub use level::LevelMeter;
pub use mix::Mixer;
pub use pcm::{PcmError, PcmLayout};
pub use resample::Resampler;
pub use speech::SpeechTap;

/// Frames per second of all sound in the recorded file.
pub const OUTPUT_RATE: u32 = 48_000;

/// Samples per second of the sound that the transcriber reads.
pub const SPEECH_RATE: u32 = 16_000;

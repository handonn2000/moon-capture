//! From the sound of a recording to its transcript.
//!
//! [`follow`] recognises the speech in a session folder, also while it is being recorded, and
//! [`write_transcript`] turns the words into the files of the user. Both are written against
//! the traits [`Engine`] and [`Punctuation`], so that their tests need no model.

mod decode;
mod engine;
mod error;
mod follow;
mod models;
#[cfg(feature = "engine")]
mod native;
mod punctuation;
mod segmenter;
#[cfg(test)]
mod tests;
#[cfg(feature = "engine")]
mod tiny;
mod track;
mod write;

pub use decode::{DecodeError, decode};
pub use engine::{Engine, EngineError, FRAME, Pieces, SpeechDetector};
pub use error::TranscribeError;
pub use follow::{Heard, Position, follow};
pub use models::{ModelError, ModelFiles, Models, Recognizer};
#[cfg(feature = "engine")]
pub use native::{NativeEngine, Processor, load};
pub use punctuation::{CunCapu, Punctuation, punctuate};
#[cfg(feature = "engine")]
pub use tiny::TinyEngine;
pub use write::write_transcript;

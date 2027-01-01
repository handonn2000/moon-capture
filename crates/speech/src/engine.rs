use mooncapture_core::transcript::Word;
use thiserror::Error;

/// Samples that share one probability of speech, 32 ms.
pub const FRAME: usize = 512;

/// The speech library failed.
#[derive(Debug, Error)]
#[error("{0}")]
pub struct EngineError(String);

impl EngineError {
    /// Keeps the message of any other error.
    pub fn new(message: impl ToString) -> Self {
        Self(message.to_string())
    }
}

/// Tells speech from other sound, for one track. Remembers what it heard before.
pub trait SpeechDetector {
    /// Listens to more sound, in any amount. Returns the probability of speech for every
    /// [`FRAME`] that is complete now.
    ///
    /// # Errors
    ///
    /// Fails if the speech library does.
    fn feed(&mut self, sound: &[f32]) -> Result<Vec<f32>, EngineError>;
}

/// How long the pieces of speech are that an engine gets, in milliseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pieces {
    /// Speech after a shorter pause than this goes into the same piece.
    pub join: u64,
    /// Longest piece.
    pub longest: u64,
}

impl Default for Pieces {
    fn default() -> Self {
        Self { join: 1_000, longest: 15_000 }
    }
}

/// Turns speech into words. All sound is 16 kHz, mono, from -1 to 1.
pub trait Engine {
    /// The pieces with which this engine makes the fewest errors.
    fn pieces(&self) -> Pieces {
        Pieces::default()
    }

    /// A detector for one more track.
    ///
    /// # Errors
    ///
    /// Fails if the speech library does.
    fn detector(&mut self) -> Result<Box<dyn SpeechDetector>, EngineError>;

    /// The words in a piece of sound. Their times count from its start.
    ///
    /// # Errors
    ///
    /// Fails if the speech library does.
    fn recognize(&mut self, sound: &[f32]) -> Result<Vec<Word>, EngineError>;
}

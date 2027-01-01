//! The smallest speech models: tinyASR by Telegram, on the main processor.

use std::{fs::File, io::Read, path::Path};

use flate2::read::GzDecoder;
use mooncapture_core::{audio::SPEECH_RATE, transcript::Word};
use tinyasr::{DEFAULT_BEAM, Files, Models, Transcription};
use transcribe_cpp::Model;

use crate::{
    engine::{Engine, EngineError, Pieces, SpeechDetector},
    native::{load_detector, threads},
};

/// Recognises speech with tinyASR. Speech is detected as for the other models, so that all of
/// them get the same pieces.
pub struct TinyEngine {
    recognizer: Models,
    detector: Model,
    language: &'static str,
}

impl TinyEngine {
    /// Loads a recogniser with the detector that it uses itself, both packed with gzip, and the
    /// detector that finds the pieces.
    ///
    /// # Errors
    ///
    /// Fails if a file is missing or damaged, or if the recogniser does not know the language.
    pub fn load(
        recognizer: &Path,
        own_detector: &Path,
        detector: &Path,
        language: &'static str,
    ) -> Result<Self, EngineError> {
        let files = Files { asr: &unpack(recognizer)?, vad: &unpack(own_detector)? };
        let mut recognizer = Models::load(files).map_err(EngineError::new)?;
        recognizer.set_threads(threads());
        // Says now whether the language is known, and not in the middle of a meeting.
        Transcription::new(&recognizer, language, DEFAULT_BEAM).map_err(EngineError::new)?;
        tracing::info!(language, "tinyASR loaded");
        Ok(Self { recognizer, detector: load_detector(detector)?, language })
    }
}

impl Engine for TinyEngine {
    /// It needs more around a word than the larger models do. With their pieces, 55 % of the
    /// English words in an hour of Vietnamese videos were right, with these 66 %. Pieces of a
    /// minute gain nothing more.
    fn pieces(&self) -> Pieces {
        Pieces { join: 3_000, longest: 30_000 }
    }

    fn detector(&mut self) -> Result<Box<dyn SpeechDetector>, EngineError> {
        Ok(Box::new(self.detector.vad_session().map_err(EngineError::new)?))
    }

    fn recognize(&mut self, sound: &[f32]) -> Result<Vec<Word>, EngineError> {
        let mut speech = Transcription::new(&self.recognizer, self.language, DEFAULT_BEAM)
            .map_err(EngineError::new)?;
        speech.push(sound);
        speech.finish();
        let length_ms = sound.len() as u64 * 1000 / u64::from(SPEECH_RATE);
        Ok(speech.flatten().filter_map(|word| timed(&word, length_ms)).collect())
    }
}

/// A word with its times in milliseconds, inside the sound.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "negative times become zero"
)]
fn timed(word: &tinyasr::Word, length_ms: u64) -> Option<Word> {
    let ms = |seconds: f32| ((seconds * 1000.0).round() as u64).min(length_ms);
    let text = word.text.trim().to_owned();
    let (start_ms, end_ms) = (ms(word.start), ms(word.end));
    (!text.is_empty()).then_some(Word { text, start_ms, end_ms: end_ms.max(start_ms) })
}

/// The content of a file that is packed with gzip.
fn unpack(path: &Path) -> Result<Vec<u8>, EngineError> {
    let failed = |e| EngineError::new(format!("{}: {e}", path.display()));
    let mut content = Vec::new();
    GzDecoder::new(File::open(path).map_err(failed)?).read_to_end(&mut content).map_err(failed)?;
    Ok(content)
}

#[cfg(test)]
mod tests {
    use std::{fs, io::Write};

    use flate2::{Compression, write::GzEncoder};

    use super::*;

    #[test]
    fn times_stay_inside_the_sound() {
        let word = |text: &str, start, end| {
            timed(&tinyasr::Word { text: text.into(), start, end, join: false }, 1000)
                .map(|w| (w.text, w.start_ms, w.end_ms))
        };
        assert_eq!(word(" Xin", -0.02, 0.3), Some(("Xin".into(), 0, 300)));
        assert_eq!(word("chào.", 0.9, 1.2), Some(("chào.".into(), 900, 1000)));
        assert_eq!(word("lùi", 0.5, 0.4), Some(("lùi".into(), 500, 500)));
        assert_eq!(word(" ", 0.1, 0.2), None);
    }

    #[test]
    fn packed_files_are_read_and_damaged_ones_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.gz");
        let mut packed = GzEncoder::new(Vec::new(), Compression::fast());
        packed.write_all(b"model").unwrap();
        let packed = packed.finish().unwrap();
        fs::write(&path, &packed).unwrap();
        assert_eq!(unpack(&path).unwrap(), b"model");
        fs::write(&path, &packed[..packed.len() - 6]).unwrap();
        assert!(unpack(&path).unwrap_err().to_string().contains("a.gz"));
        assert!(unpack(&dir.path().join("b.gz")).is_err());
        assert!(TinyEngine::load(&path, &path, &path, "vi").is_err());
    }
}

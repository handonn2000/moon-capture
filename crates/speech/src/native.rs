//! The speech models, run by transcribe.cpp.

use std::{num::NonZero, path::Path, thread};

use mooncapture_core::{audio::SPEECH_RATE, transcript::Word};
use transcribe_cpp::{
    Backend, Error, Model, ModelOptions, RunOptions, Session, SessionOptions, TimestampKind,
    Transcript, VadSession,
};

use crate::{
    engine::{Engine, EngineError, SpeechDetector},
    models::{ModelFiles, Recognizer},
    tiny::TinyEngine,
};

/// More threads than this gain little.
const THREADS: usize = 4;

/// The engine for a model. `language` is the main language of the speech, such as `vi`.
///
/// # Errors
///
/// Fails if a file is missing or damaged, or if there is not enough memory.
pub fn load(
    files: &ModelFiles,
    language: &str,
    processor: Processor,
) -> Result<Box<dyn Engine>, EngineError> {
    Ok(match &files.recognizer {
        Recognizer::Cohere(model) => {
            Box::new(NativeEngine::load(model, &files.detector, language, processor)?)
        }
        Recognizer::Tiny { vietnamese, english, detector } => {
            let (model, language) =
                if language == "vi" { (vietnamese, "vi") } else { (english, "en") };
            Box::new(TinyEngine::load(model, detector, &files.detector, language)?)
        }
    })
}

pub(crate) fn threads() -> usize {
    thread::available_parallelism().map_or(1, NonZero::get).min(THREADS)
}

/// The detector of speech, which is so small that the way to the graphics processor would take
/// longer.
pub(crate) fn load_detector(path: &Path) -> Result<Model, EngineError> {
    transcribe_cpp::init_logging();
    let options = ModelOptions { backend: Backend::Cpu, ..ModelOptions::default() };
    Model::load_with(path, &options).map_err(EngineError::new)
}

/// Where the speech model runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Processor {
    /// On the graphics processor if there is one that works, otherwise on the main one.
    #[default]
    Fastest,
    /// On the main processor, which also works when a graphics driver has a fault.
    Main,
}

/// Recognises speech with a model of the Cohere Transcribe family and detects it with Silero.
#[derive(Debug)]
pub struct NativeEngine {
    recognizer: Session,
    detector: Model,
    options: RunOptions,
}

impl NativeEngine {
    /// Loads both models. `language` is the main language of the speech, such as `vi`.
    ///
    /// # Errors
    ///
    /// Fails if a file is missing or damaged, or if there is not enough memory.
    pub fn load(
        recognizer: &Path,
        detector: &Path,
        language: &str,
        processor: Processor,
    ) -> Result<Self, EngineError> {
        transcribe_cpp::init_logging();
        let load = |path: &Path, backend| {
            Model::load_with(path, &ModelOptions { backend, ..ModelOptions::default() })
        };
        let model = match processor {
            Processor::Fastest => load(recognizer, Backend::Auto).or_else(|e| {
                tracing::warn!("trying the main processor: {e}");
                load(recognizer, Backend::Cpu)
            }),
            Processor::Main => load(recognizer, Backend::Cpu),
        };
        let model = model.map_err(EngineError::new)?;
        tracing::info!(backend = model.backend(), variant = model.variant(), "model loaded");
        let options = SessionOptions {
            n_threads: i32::try_from(threads()).unwrap_or(1),
            ..SessionOptions::default()
        };
        Ok(Self {
            recognizer: model.session_with(&options).map_err(EngineError::new)?,
            detector: load_detector(detector)?,
            options: RunOptions {
                language: Some(language.to_owned()),
                timestamps: TimestampKind::Word,
                ..RunOptions::default()
            },
        })
    }
}

impl Engine for NativeEngine {
    fn detector(&mut self) -> Result<Box<dyn SpeechDetector>, EngineError> {
        Ok(Box::new(self.detector.vad_session().map_err(EngineError::new)?))
    }

    fn recognize(&mut self, sound: &[f32]) -> Result<Vec<Word>, EngineError> {
        let transcript = match self.recognizer.run(sound, &self.options) {
            Ok(transcript) => transcript,
            // The model lost its way. What it wrote before that is good.
            Err(
                Error::OutputTruncated { partial: Some(partial), .. }
                | Error::OutputRepetition { partial: Some(partial), .. },
            ) => *partial,
            Err(e) => return Err(EngineError::new(e)),
        };
        Ok(words(&transcript, sound.len() as u64 * 1000 / u64::from(SPEECH_RATE)))
    }
}

impl SpeechDetector for VadSession {
    fn feed(&mut self, sound: &[f32]) -> Result<Vec<f32>, EngineError> {
        Ok(self.stream_feed(sound).map_err(EngineError::new)?.probs)
    }
}

/// The words with their times. Without times they are spread evenly over the sound.
fn words(transcript: &Transcript, length_ms: u64) -> Vec<Word> {
    let word = |text: &str, start_ms, end_ms| {
        let text = text.trim().to_owned();
        (!text.is_empty()).then_some(Word { text, start_ms, end_ms })
    };
    if !transcript.words.is_empty() {
        let ms = |t: i64| u64::try_from(t).unwrap_or(0).min(length_ms);
        let words = transcript.words.iter();
        return words.filter_map(|w| word(&w.text, ms(w.t0_ms), ms(w.t1_ms))).collect();
    }
    let texts: Vec<&str> = transcript.text.split_whitespace().collect();
    let at = |i: usize| i as u64 * length_ms / texts.len() as u64;
    texts.iter().enumerate().filter_map(|(i, text)| word(text, at(i), at(i + 1))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timed(text: &str, t0_ms: i64, t1_ms: i64) -> transcribe_cpp::Word {
        transcribe_cpp::Word { text: text.into(), t0_ms, t1_ms, ..Default::default() }
    }

    fn shown(transcript: &Transcript) -> Vec<(String, u64, u64)> {
        let words = words(transcript, 1000).into_iter();
        words.map(|w| (w.text, w.start_ms, w.end_ms)).collect()
    }

    #[test]
    fn times_stay_inside_the_sound() {
        let words = vec![timed(" Xin", -20, 300), timed(" ", 300, 310), timed("chào.", 300, 1200)];
        let transcript = Transcript { words, ..Default::default() };
        assert_eq!(shown(&transcript), [("Xin".into(), 0, 300), ("chào.".into(), 300, 1000)]);
    }

    #[test]
    fn text_without_times_is_spread() {
        let transcript = Transcript { text: " một  hai ".into(), ..Default::default() };
        assert_eq!(shown(&transcript), [("một".into(), 0, 500), ("hai".into(), 500, 1000)]);
        assert!(shown(&Transcript::default()).is_empty());
    }
}

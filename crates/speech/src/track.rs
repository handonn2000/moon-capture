//! One source of a session: from its sound file to its journal.

use std::{collections::VecDeque, path::PathBuf};

use mooncapture_core::{
    audio::SPEECH_RATE,
    journal::{Journal, Progress},
    session::{Session, Source, TranscriptRequest},
    spool::SpoolReader,
};

use crate::{
    engine::{Engine, Pieces, SpeechDetector},
    error::{TranscribeError, at},
    segmenter::{Piece, Segmenter},
};

/// Sound is read in blocks of this many samples.
const BLOCK: usize = SPEECH_RATE as usize;

/// Pieces that may wait in memory for the recogniser. A backlog stays on disk.
const WAITING: usize = 2;

/// Silence is noted in the journal once per minute.
const NOTE: u64 = 60 * SPEECH_RATE as u64;

/// Listens to a source and recognises its speech, piece by piece.
pub(crate) struct Listener {
    source: Source,
    sound: SpoolReader,
    sound_path: PathBuf,
    /// Next sample to read.
    heard: u64,
    detector: Box<dyn SpeechDetector>,
    segmenter: Segmenter,
    waiting: VecDeque<Piece>,
    journal: Journal,
    journal_path: PathBuf,
}

impl Listener {
    /// Continues after what the journal of the source says is done.
    pub(crate) fn open(
        session: &Session,
        source: Source,
        request: &TranscriptRequest,
        detector: Box<dyn SpeechDetector>,
        pieces: Pieces,
    ) -> Result<Self, TranscribeError> {
        let (sound_path, journal_path) = (session.sound(source), session.journal(source));
        let sound = SpoolReader::open(&sound_path).map_err(at(&sound_path))?;
        let journal = Journal::open(&journal_path, source, &request.model, &request.language)
            .map_err(at(&journal_path))?;
        let done = journal.progress().done;
        Ok(Self {
            source,
            sound,
            sound_path,
            heard: done,
            detector,
            segmenter: Segmenter::new(done, pieces),
            waiting: VecDeque::new(),
            journal,
            journal_path,
        })
    }

    /// Listens to the next second. Returns false if there is nothing new, or if enough speech
    /// is waiting already.
    pub(crate) fn listen(&mut self) -> Result<bool, TranscribeError> {
        if self.waiting.len() >= WAITING {
            return Ok(false);
        }
        let sound = self.sound.read(self.heard, BLOCK).map_err(at(&self.sound_path))?;
        if sound.is_empty() {
            return Ok(false);
        }
        self.heard += sound.len() as u64;
        let speech = self.detector.feed(&sound)?;
        self.waiting.extend(self.segmenter.push(&sound, &speech));
        let quiet = self.segmenter.quiet_until();
        if self.waiting.is_empty() && quiet >= self.journal.progress().done + NOTE {
            self.journal.quiet(quiet).map_err(at(&self.journal_path))?;
        }
        Ok(true)
    }

    /// Takes the rest of the speech. No sound may follow.
    pub(crate) fn finish(&mut self) {
        self.waiting.extend(self.segmenter.finish());
    }

    /// Start of the speech that waits longest for the recogniser.
    pub(crate) fn waits_since(&self) -> Option<u64> {
        self.waiting.front().map(|p| p.span.from)
    }

    /// Recognises the speech that waits longest.
    pub(crate) fn recognize(&mut self, engine: &mut dyn Engine) -> Result<(), TranscribeError> {
        let Some(piece) = self.waiting.pop_front() else { return Ok(()) };
        let failed = at(&self.journal_path);
        if self.journal.progress().must_skip(piece.span) {
            tracing::warn!(source = self.source.name(), ?piece.span, "left out");
            return self.journal.skipped(piece.span).map_err(failed);
        }
        if let Err(e) = self.journal.trying(piece.span) {
            return Err(failed(e));
        }
        let words = piece.place(engine.recognize(&piece.sound)?);
        self.journal.segment(piece.span, words).map_err(failed)
    }

    /// Everything before this sample is finished.
    pub(crate) fn finished_until(&self) -> u64 {
        self.waits_since().unwrap_or(self.segmenter.settled())
    }

    /// Number of samples that are there now.
    pub(crate) fn length(&self) -> Result<u64, TranscribeError> {
        self.sound.len().map_err(at(&self.sound_path))
    }

    pub(crate) fn into_parts(self) -> (Source, Progress) {
        (self.source, self.journal.into_progress())
    }
}

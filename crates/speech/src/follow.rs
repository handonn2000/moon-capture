//! Recognises the speech of a session, also while it is still being recorded.

use std::{thread, time::Duration};

use mooncapture_core::{
    audio::SPEECH_RATE,
    journal::Progress,
    session::{Role, Session, Source, State},
};
use serde::Serialize;

use crate::{engine::Engine, error::TranscribeError, track::Listener};

/// How often to look for new sound when there is nothing to do.
const POLL: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 1000 });

/// How far the transcript is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Position {
    /// Everything up to this point of the recording is recognised, in milliseconds.
    pub done_ms: u64,
    /// Length of the recording so far, in milliseconds.
    pub total_ms: u64,
}

/// The recognised words of a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heard {
    /// What is known about each source.
    pub tracks: Vec<(Source, Progress)>,
    /// Length of the recording in milliseconds.
    pub duration_ms: u64,
}

/// Recognises all speech in a session. Returns when everything is recognised and no more sound
/// can come, because the recorder has stopped or is gone.
///
/// Every finished piece is on disk before the next one starts, so this can be stopped at any
/// time and started again.
///
/// # Errors
///
/// Fails if the session cannot be read or written, or if the speech library fails. What was
/// recognised before that is kept.
pub fn follow(
    session: &Session,
    engine: &mut dyn Engine,
    report: &mut dyn FnMut(Position),
) -> Result<Heard, TranscribeError> {
    let manifest = session.manifest()?;
    let mut tracks = Vec::new();
    for source in &manifest.sources {
        let detector = engine.detector()?;
        tracks.push(Listener::open(
            session,
            *source,
            &manifest.transcript,
            detector,
            engine.pieces(),
        )?);
    }

    let mut complete = false;
    loop {
        let mut busy = false;
        for track in &mut tracks {
            busy |= track.listen()?;
        }
        busy |= recognize_oldest(&mut tracks, engine)?;
        report(position(&tracks)?);
        if busy {
            continue;
        }
        // All sound is read. If the recorder had stopped before that, there is no more.
        if complete {
            break;
        }
        complete =
            session.manifest()?.state == State::Stopped || !session.is_locked(Role::Recorder);
        if !complete {
            thread::sleep(POLL);
        }
    }

    tracks.iter_mut().for_each(Listener::finish);
    while recognize_oldest(&mut tracks, engine)? {
        report(position(&tracks)?);
    }
    let duration_ms = position(&tracks)?.total_ms;
    report(Position { done_ms: duration_ms, total_ms: duration_ms });
    let tracks = tracks.into_iter().map(Listener::into_parts).collect();
    Ok(Heard { tracks, duration_ms })
}

/// The recogniser serves the sources in order of time. Returns false if nothing was waiting.
fn recognize_oldest(
    tracks: &mut [Listener],
    engine: &mut dyn Engine,
) -> Result<bool, TranscribeError> {
    let waiting = tracks.iter_mut().filter_map(|t| Some((t.waits_since()?, t)));
    let Some((_, track)) = waiting.min_by_key(|(since, _)| *since) else { return Ok(false) };
    track.recognize(engine)?;
    Ok(true)
}

fn position(tracks: &[Listener]) -> Result<Position, TranscribeError> {
    let mut total = 0;
    for track in tracks {
        total = total.max(track.length()?);
    }
    let done = tracks.iter().map(Listener::finished_until).min().unwrap_or(total);
    let ms = |samples: u64| samples * 1000 / u64::from(SPEECH_RATE);
    Ok(Position { done_ms: ms(done.min(total)), total_ms: ms(total) })
}

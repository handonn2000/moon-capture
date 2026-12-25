//! The last step: from recognised words to the files of the user.

use std::fs;

use mooncapture_core::{
    files::write_atomic,
    naming::beside,
    session::{FORMAT, Outcome, Session, Source},
    transcript::{Heading, Track, Transcript, remove_echo, replace},
};

use crate::{
    error::{TranscribeError, at},
    follow::Heard,
    punctuation::{Punctuation, punctuate},
};

/// Writes the subtitles and the document next to the movie and marks the session as finished.
///
/// # Errors
///
/// Fails if a file cannot be written. The session is not finished then.
pub fn write_transcript(
    session: &Session,
    heard: Heard,
    punctuation: Option<&dyn Punctuation>,
) -> Result<Outcome, TranscribeError> {
    let manifest = session.manifest()?;
    let request = &manifest.transcript;
    let skipped_segments = heard.tracks.iter().map(|(_, progress)| progress.skipped).sum();
    let mut tracks = Vec::new();
    for (source, progress) in heard.tracks {
        let mut segments = progress.segments;
        if let Some(model) = punctuation
            && let Err(e) = punctuate(&mut segments, model)
        {
            tracing::warn!("no punctuation added: {e}");
        }
        for segment in &mut segments {
            replace(&mut segment.words, &request.replacements);
        }
        tracks.push(Track { source, segments });
    }
    let echo_words = without_echo(&mut tracks);
    let transcript = Transcript::new(tracks);

    let mut files = Vec::new();
    if transcript.word_count() > 0 {
        let movie = &manifest.movie;
        let heading = Heading {
            title: &manifest.title,
            started_at: manifest.started_at.as_ref(),
            duration_ms: heard.duration_ms,
            movie: &movie.file_name().unwrap_or_default().to_string_lossy(),
            locale: request.locale,
        };
        if let Some(folder) = movie.parent() {
            fs::create_dir_all(folder).map_err(at(folder))?;
        }
        for (extension, content) in
            [("srt", transcript.to_srt(request.locale)), ("md", transcript.to_markdown(&heading))]
        {
            let path = beside(movie, extension);
            write_atomic(&path, content.as_bytes()).map_err(at(&path))?;
            files.push(path);
        }
    }
    let words = transcript.word_count();
    let outcome = Outcome { format: FORMAT, files, words, echo_words, skipped_segments };
    session.save_outcome(&outcome)?;
    Ok(outcome)
}

/// Drops what the microphone picked up from the loudspeakers. Returns the number of words.
fn without_echo(tracks: &mut [Track]) -> usize {
    let [a, b] = tracks else { return 0 };
    let (system, microphone) = match a.source {
        Source::System => (a, b),
        Source::Microphone => (b, a),
    };
    remove_echo(&mut microphone.segments, &system.segments)
}

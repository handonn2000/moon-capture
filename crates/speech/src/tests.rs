//! Whole sessions with an engine that hears loudness instead of language: every level of
//! loudness is a word.

use std::{cell::RefCell, collections::HashSet, fs, io::Write, path::Path};

use mooncapture_core::{
    files::append_private,
    locale::Locale,
    session::{FORMAT, Manifest, Role, Session, Source, State, TranscriptRequest},
    settings::Replacement,
    spool::SpoolWriter,
    transcript::Word,
};
use proptest::prelude::*;

use crate::{
    Engine, EngineError, FRAME, Heard, SpeechDetector, TranscribeError, follow, write_transcript,
};

/// Samples per millisecond.
const MS: usize = 16;

/// Loudness of the word `1` as a sample.
const STEP: i16 = 300;

/// Recognises levels. Fails when it should, which depends on the words in the sound.
struct Levels<'a> {
    fails: &'a dyn Fn(&[Word]) -> bool,
}

impl Engine for Levels<'_> {
    fn detector(&mut self) -> Result<Box<dyn SpeechDetector>, EngineError> {
        Ok(Box::new(Loudness::default()))
    }

    fn recognize(&mut self, sound: &[f32]) -> Result<Vec<Word>, EngineError> {
        let level = |x: f32| (x * 32768.0 / f32::from(STEP)).round() as u32;
        let mut words = Vec::new();
        let mut start = 0;
        for run in sound.chunk_by(|a, b| level(*a) == level(*b)) {
            let (from, to) = (start / MS, (start + run.len()) / MS);
            start += run.len();
            if level(run[0]) > 0 {
                let (start_ms, end_ms) = (from as u64, to as u64);
                words.push(Word { text: level(run[0]).to_string(), start_ms, end_ms });
            }
        }
        if (self.fails)(&words) { Err(EngineError::new("no")) } else { Ok(words) }
    }
}

#[derive(Default)]
struct Loudness(Vec<f32>);

impl SpeechDetector for Loudness {
    fn feed(&mut self, sound: &[f32]) -> Result<Vec<f32>, EngineError> {
        self.0.extend_from_slice(sound);
        let whole = self.0.len() / FRAME * FRAME;
        let frames: Vec<f32> = self.0.drain(..whole).collect();
        let loud = |frame: &[f32]| frame.iter().any(|x| *x > 0.0);
        Ok(frames.chunks(FRAME).map(|f| if loud(f) { 1.0 } else { 0.0 }).collect())
    }
}

/// Sound in which the words `1`, `2`, … are said. Each comes with the silence before it and
/// its length, in milliseconds. Also returns what a perfect transcript contains.
fn say(plan: &[(usize, usize)]) -> (Vec<i16>, Vec<Word>) {
    let (mut sound, mut words) = (Vec::new(), Vec::new());
    for (i, (silence, length)) in plan.iter().enumerate() {
        let level = i % 100 + 1;
        sound.resize(sound.len() + silence * MS, 0);
        let start_ms = (sound.len() / MS) as u64;
        sound.resize(sound.len() + length * MS, level as i16 * STEP);
        words.push(Word { text: level.to_string(), start_ms, end_ms: start_ms + *length as u64 });
    }
    sound.resize(sound.len() + 300 * MS, 0);
    (sound, words)
}

fn manifest(folder: &Path, sources: &[Source], state: State) -> Manifest {
    Manifest {
        format: FORMAT,
        title: "Zoom".into(),
        started_at: None,
        movie: folder.join("Movies/Zoom.mp4"),
        state,
        sources: sources.to_vec(),
        transcript: TranscriptRequest {
            model: "compact".into(),
            language: "vi".into(),
            locale: Locale::Vi,
            punctuation: false,
            replacements: vec![Replacement { heard: "7".into(), written: "bảy".into() }],
        },
    }
}

/// A finished recording of both sides.
fn recorded(folder: &Path, system: &[i16], microphone: &[i16]) -> Session {
    let sources = [Source::System, Source::Microphone];
    let session = Session::create(folder, &manifest(folder, &sources, State::Stopped)).unwrap();
    for (source, sound) in sources.into_iter().zip([system, microphone]) {
        SpoolWriter::create(&session.sound(source)).unwrap().push(sound).unwrap();
    }
    session
}

fn transcribe(
    session: &Session,
    fails: &dyn Fn(&[Word]) -> bool,
) -> Result<Heard, TranscribeError> {
    follow(session, &mut Levels { fails }, &mut |_| {})
}

fn words(heard: &Heard, track: usize) -> Vec<Word> {
    heard.tracks[track].1.segments.iter().flat_map(|s| s.words.clone()).collect()
}

fn plan() -> impl Strategy<Value = Vec<(usize, usize)>> {
    // Mostly short gaps inside a sentence, sometimes a pause, sometimes a long silence.
    let gap = prop_oneof![8 => 60_usize..200, 3 => 400_usize..3_000, 1 => 5_000_usize..70_000];
    proptest::collection::vec((gap, 250_usize..700), 1..50)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// Every word is found once, at its time, however often the transcriber dies.
    #[test]
    fn nothing_is_lost_or_doubled(system in plan(), microphone in plan(), every in 1_usize..5) {
        let folder = tempfile::tempdir().unwrap();
        let ((a, said_a), (b, said_b)) = (say(&system), say(&microphone));
        let session = recorded(folder.path(), &a, &b);

        // Some pieces kill the transcriber the first time it tries them.
        let tried = RefCell::new(HashSet::new());
        let fails = |words: &[Word]| {
            let text: Vec<_> = words.iter().map(|w| w.text.clone()).collect();
            let is_new = tried.borrow_mut().insert(text);
            is_new && tried.borrow().len() % every == 0
        };
        let heard = loop {
            match transcribe(&session, &fails) {
                Ok(heard) => break heard,
                Err(TranscribeError::Engine(_)) => {
                    // The process died while it wrote a line.
                    let mut journal = append_private(&session.journal(Source::System)).unwrap();
                    journal.write_all(b"{\"segm").unwrap();
                }
                Err(e) => return Err(TestCaseError::fail(e.to_string())),
            }
        };

        prop_assert_eq!(words(&heard, 0), said_a);
        prop_assert_eq!(words(&heard, 1), said_b);
        prop_assert_eq!(heard.duration_ms, (a.len().max(b.len()) / MS) as u64);
    }
}

#[test]
fn a_piece_that_always_fails_is_left_out() {
    let folder = tempfile::tempdir().unwrap();
    let (sound, said) = say(&[(500, 400), (3_000, 400), (3_000, 400)]);
    let session = recorded(folder.path(), &sound, &[]);
    let fails = |words: &[Word]| words.iter().any(|w| w.text == "2");

    // The first restart begins after the first word and cuts the second one a little differently.
    for _ in 0..3 {
        assert!(transcribe(&session, &fails).is_err());
    }
    let heard = transcribe(&session, &fails).unwrap();
    assert_eq!(words(&heard, 0), [said[0].clone(), said[2].clone()]);
    assert_eq!(write_transcript(&session, heard, None).unwrap().skipped_segments, 1);
}

#[test]
fn follows_a_recording_until_it_stops() {
    let folder = tempfile::tempdir().unwrap();
    let (sound, said) = say(&[(200, 500); 40]);
    let manifest = manifest(folder.path(), &[Source::Microphone], State::Recording);
    let session = Session::create(folder.path(), &manifest).unwrap();
    let mut spool = SpoolWriter::create(&session.sound(Source::Microphone)).unwrap();

    // Whenever the transcriber has done something, the recorder has recorded a bit more.
    let mut recorder = Some(session.lock(Role::Recorder).unwrap());
    let mut parts = sound.chunks(23_456);
    let mut positions = Vec::new();
    let mut engine = Levels { fails: &|_| false };
    let heard = follow(&session, &mut engine, &mut |position| {
        positions.push(position);
        if let Some(part) = parts.next() {
            spool.push(part).unwrap();
        } else if recorder.is_some() {
            session.save_manifest(&Manifest { state: State::Stopped, ..manifest.clone() }).unwrap();
            recorder = None;
        }
    });
    let heard = heard.unwrap();

    assert_eq!(words(&heard, 0), said);
    assert!(positions.is_sorted_by_key(|p| p.done_ms), "{positions:?}");
    let end = positions.last().unwrap();
    assert_eq!((end.done_ms, end.total_ms), (heard.duration_ms, heard.duration_ms));
    let first_text = positions.iter().find(|p| p.done_ms > 0).unwrap();
    assert!(first_text.total_ms < end.total_ms, "must not wait for the end: {first_text:?}");

    // A recorder that died has not written that it stopped. What is there is the recording.
    session.save_manifest(&manifest).unwrap();
    assert_eq!(follow(&session, &mut engine, &mut |_| {}).unwrap(), heard);
}

#[test]
fn writes_both_files_next_to_the_movie() {
    let folder = tempfile::tempdir().unwrap();
    let (others, _) = say(&[(1_000, 400), (100, 400), (100, 400)]);
    let (me, _) = say(&[
        (4_000, 400),
        (100, 400),
        (100, 400),
        (100, 400),
        (100, 400),
        (100, 400),
        (100, 400),
    ]);
    let session = recorded(folder.path(), &others, &me);
    let heard = transcribe(&session, &|_| false).unwrap();
    let outcome = write_transcript(&session, heard, None).unwrap();

    let movies = folder.path().join("Movies");
    assert_eq!(outcome.files, [movies.join("Zoom.srt"), movies.join("Zoom.md")]);
    assert_eq!((outcome.words, outcome.echo_words, outcome.skipped_segments), (10, 0, 0));
    assert_eq!(session.outcome(), Some(outcome));
    let document = fs::read_to_string(movies.join("Zoom.md")).unwrap();
    assert!(document.contains("**00:00:01 Người khác:** 1 2 3\n"), "{document}");
    assert!(document.contains("**00:00:04 Tôi:** 1 2 3 4 5 6 bảy\n"), "{document}");
    assert!(!document.contains("Ghi lúc"), "the start is unknown: {document}");
}

#[test]
fn silence_makes_no_files() {
    let folder = tempfile::tempdir().unwrap();
    let session = recorded(folder.path(), &[0; 50_000], &[]);
    let heard = transcribe(&session, &|_| false).unwrap();
    let outcome = write_transcript(&session, heard, None).unwrap();
    assert!(outcome.files.is_empty() && !folder.path().join("Movies").exists());
}

//! The program from the outside, without a speech model.

#![allow(clippy::unwrap_used, reason = "a test may panic")]

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use mooncapture_core::{
    event::{Event, Reason},
    locale::Locale,
    session::{FORMAT, Manifest, Outcome, Role, Session, Source, State, TranscriptRequest},
};

/// Runs the program with its own empty data folder.
fn run(data: &Path, arguments: &[&str]) -> (Option<i32>, Vec<Event>) {
    let output = start(data, &[&["--json"], arguments].concat());
    let lines = String::from_utf8(output.stdout).unwrap();
    let events = lines.lines().map(|line| serde_json::from_str(line).expect(line)).collect();
    (output.status.code(), events)
}

fn start(data: &Path, arguments: &[&str]) -> Output {
    let mut program = Command::new(env!("CARGO_BIN_EXE_mooncapture-transcriber"));
    program.arg("--data-dir").arg(data).args(arguments).output().unwrap()
}

fn session(folder: &Path) -> Session {
    let manifest = Manifest {
        format: FORMAT,
        title: "Zoom".into(),
        started_at: None,
        movie: folder.join("a.mp4"),
        state: State::Stopped,
        sources: vec![Source::Microphone],
        transcript: TranscriptRequest {
            model: "compact".into(),
            language: "vi".into(),
            locale: Locale::En,
            punctuation: true,
            replacements: Vec::new(),
        },
    };
    let session = Session::create(folder, &manifest).unwrap();
    fs::write(session.sound(Source::Microphone), [0; 32_000]).unwrap();
    session
}

fn reason(events: &[Event]) -> Option<Reason> {
    match events.last() {
        Some(Event::Failed { reason, .. }) => Some(*reason),
        _ => None,
    }
}

#[test]
fn lists_models_that_are_not_here() {
    let data = tempfile::tempdir().unwrap();
    let (code, events) = run(data.path(), &["models", "list"]);
    assert_eq!(code, Some(0));
    let models = events.iter().map(|event| match event {
        Event::Model { id, size, missing } if size == missing => id.as_str(),
        _ => panic!("{event:?}"),
    });
    assert_eq!(models.collect::<Vec<_>>(), ["compact", "accurate", "tiny"]);
    assert!(fs::read_dir(data.path()).unwrap().next().is_none(), "looking changes nothing");
}

#[test]
fn says_what_is_missing() {
    let data = tempfile::tempdir().unwrap();
    let session = session(data.path());
    let folder = session.dir().to_str().unwrap();
    let (code, events) = run(data.path(), &["session", folder]);
    assert_eq!((code, reason(&events)), (Some(3), Some(Reason::ModelMissing)));
    let message = |events: &[Event]| format!("{:?}", events.last());
    assert!(message(&events).contains("compact"), "{events:?}");
    let (_, events) = run(data.path(), &["session", folder, "--model", "accurate"]);
    assert!(message(&events).contains("accurate"), "{events:?}");

    let lock = session.lock(Role::Transcriber).unwrap();
    let (code, events) = run(data.path(), &["session", folder]);
    assert_eq!((code, reason(&events)), (Some(4), Some(Reason::Busy)));
    drop(lock);

    let (code, events) = run(data.path(), &["session", "/nowhere"]);
    assert_eq!((code, reason(&events)), (Some(1), Some(Reason::Other)));
}

#[test]
fn a_finished_session_stays_as_it_is() {
    let data = tempfile::tempdir().unwrap();
    let session = session(data.path());
    let files = vec![data.path().join("a.srt")];
    let outcome = Outcome { format: FORMAT, files, words: 3, echo_words: 0, skipped_segments: 0 };
    session.save_outcome(&outcome).unwrap();
    let (code, events) = run(data.path(), &["session", session.dir().to_str().unwrap()]);
    assert_eq!((code, events), (Some(0), vec![Event::Finished(outcome)]));
}

#[test]
fn keeps_transcripts_that_exist() {
    let data = tempfile::tempdir().unwrap();
    let movie = data.path().join("talk.mp4");
    let path = movie.to_str().unwrap();
    let output = start(data.path(), &["file", path]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8(output.stderr).unwrap().contains("talk.mp4"));

    fs::write(&movie, "").unwrap();
    fs::write(data.path().join("talk.md"), "mine").unwrap();
    let (code, _) = run(data.path(), &["file", path]);
    assert_eq!(code, Some(1));
    let (code, _) = run(data.path(), &["file", path, "--force"]);
    assert_eq!(code, Some(3), "goes on until it needs the model");
    assert_eq!(fs::read(data.path().join("talk.md")).unwrap(), b"mine");
}

#[test]
fn wrong_arguments_have_their_own_code() {
    let data = tempfile::tempdir().unwrap();
    assert_eq!(start(data.path(), &["models", "pull", "huge"]).status.code(), Some(2));
}

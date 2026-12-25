//! From a session folder or a media file to a transcript.

use std::{fs, io, panic, path::Path, thread};

use mooncapture_core::{
    event::Event,
    locale::Locale,
    naming::beside,
    session::{FORMAT, Manifest, Outcome, Role, Session, Source, State, TranscriptRequest},
    settings::{Language, Model, Settings},
    spool::SpoolWriter,
};
use mooncapture_speech::{
    CunCapu, DecodeError, Heard, ModelFiles, Models, NativeEngine, Processor, Punctuation, decode,
    follow, write_transcript,
};

use crate::{args::FileArguments, failure::Failure, output::Output};

/// Writes the transcript of a session, unless that is already done.
pub(crate) fn session(
    folder: &Path,
    models: &Models,
    processor: Processor,
    output: &mut Output,
) -> Result<Outcome, Failure> {
    let session = Session::at(folder);
    let request = session.manifest()?.transcript;
    let _lock = session.lock(Role::Transcriber)?;
    if let Some(outcome) = session.outcome() {
        return Ok(outcome);
    }
    let model = Model::with_id(&request.model)
        .ok_or_else(|| Failure::UnknownModel(request.model.clone()))?;
    let files = models.find(model).ok_or(Failure::ModelMissing(model))?;
    let heard = listen(&session, &request, &files, processor, output)?;
    write(&session, &request, &files, heard)
}

/// Writes the transcript of a media file next to it.
///
/// The file takes the way of a live recording: one thread writes its sound into a session
/// while the other one recognises it.
pub(crate) fn file(
    arguments: &FileArguments,
    data_dir: &Path,
    models: &Models,
    processor: Processor,
    output: &mut Output,
) -> Result<Outcome, Failure> {
    let failed = |e: io::Error| Failure::File(arguments.file.clone(), e);
    let movie = fs::canonicalize(&arguments.file).map_err(failed)?;
    let transcripts = ["srt", "md"].map(|extension| beside(&movie, extension));
    if let Some(old) = transcripts.into_iter().find(|t| t.exists() && !arguments.force) {
        return Err(Failure::Exists(old));
    }
    let settings = Settings::read(&data_dir.join("settings.json")).unwrap_or_default();
    let model = arguments.model.map_or(settings.model, Model::from);
    let files = models.find(model).ok_or(Failure::ModelMissing(model))?;

    let root = data_dir.join("Files");
    remove_leftovers(&root);
    let request = request(settings, model, arguments.language.map(Language::from));
    let mut manifest = Manifest {
        format: FORMAT,
        title: movie.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
        started_at: None,
        movie: movie.clone(),
        state: State::Recording,
        sources: vec![Source::System],
        transcript: request.clone(),
    };
    let session = Session::create(&root, &manifest)?;
    let lock = session.lock(Role::Recorder)?;
    let sound = session.sound(Source::System);
    let mut spool = SpoolWriter::create(&sound).map_err(|e| Failure::File(sound, e))?;

    let heard = thread::scope(|scope| {
        let decoder = scope.spawn(|| {
            // Freed when this thread ends in any way, so that nobody waits for more sound.
            let _lock = lock;
            let decoded = decode(&movie, &mut |samples| spool.push(samples));
            manifest.state = State::Stopped;
            session.save_manifest(&manifest).map_err(Failure::from)?;
            decoded.map_err(|e: DecodeError| Failure::Decode(movie.clone(), e))
        });
        let heard = listen(&session, &request, &files, processor, output);
        decoder.join().unwrap_or_else(|e| panic::resume_unwind(e))?;
        heard
    });
    let outcome = heard.and_then(|heard| write(&session, &request, &files, heard));
    if let Err(e) = session.delete() {
        tracing::warn!("temporary files are left: {e}");
    }
    outcome
}

/// What the user wants, from the settings of the app and the command line.
fn request(settings: Settings, model: Model, language: Option<Language>) -> TranscriptRequest {
    let language = language.unwrap_or(settings.language);
    let variables = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter();
    let system = variables.filter_map(|name| std::env::var(name).ok()).find(|v| !v.is_empty());
    TranscriptRequest {
        model: model.id().to_owned(),
        language: language.code().to_owned(),
        locale: settings.locale.unwrap_or_else(|| Locale::best(system)),
        punctuation: language == Language::Vi,
        replacements: settings.replacements,
    }
}

fn listen(
    session: &Session,
    request: &TranscriptRequest,
    files: &ModelFiles,
    processor: Processor,
    output: &mut Output,
) -> Result<Heard, Failure> {
    let mut engine =
        NativeEngine::load(&files.recognizer, &files.detector, &request.language, processor)?;
    let heard = follow(session, &mut engine, &mut |position| {
        let (done_ms, total_ms) = (position.done_ms, position.total_ms);
        output.progress(Event::Progress { done_ms, total_ms });
    })?;
    Ok(heard)
}

fn write(
    session: &Session,
    request: &TranscriptRequest,
    files: &ModelFiles,
    heard: Heard,
) -> Result<Outcome, Failure> {
    let model = request.punctuation.then(|| CunCapu::load(&files.punctuation, &files.vocabulary));
    let model = model.and_then(|model| {
        model.inspect_err(|e| tracing::warn!("no punctuation will be added: {e}")).ok()
    });
    let punctuation = model.as_ref().map(|model| model as &dyn Punctuation);
    Ok(write_transcript(session, heard, punctuation)?)
}

/// Deletes the sound that earlier runs left behind because they were stopped.
fn remove_leftovers(root: &Path) {
    let old = Session::all(root).into_iter().filter(|session| !session.is_locked(Role::Recorder));
    for session in old {
        if let Err(e) = session.delete() {
            tracing::warn!("temporary files are left: {e}");
        }
    }
}

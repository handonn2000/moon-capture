//! The folder that the recorder and the transcriber share.
//!
//! `docs/session-format.md` describes the format and who writes what.

use std::{
    fs::{self, File, TryLockError},
    io,
    path::{Path, PathBuf},
};

use jiff::ZonedDateTime;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use thiserror::Error;

use crate::{
    files::{append_private, create_private_dir, write_atomic},
    locale::Locale,
    settings::{Language, Microphone, Replacement, Settings, SystemSound},
};

/// Version of the session folder that this program writes and reads.
pub const FORMAT: u32 = 1;

/// Where sound comes from, and with it who is speaking.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Sound of the Mac: the other people in the meeting.
    System,
    /// Sound of the microphone: the user.
    Microphone,
}

impl Source {
    /// The sources that the user wants to record.
    #[must_use]
    pub fn wanted(settings: &Settings) -> Vec<Self> {
        let system = settings.system_sound != SystemSound::Off;
        let microphone = settings.microphone != Microphone::Off;
        [(system, Self::System), (microphone, Self::Microphone)]
            .into_iter()
            .filter_map(|(wanted, source)| wanted.then_some(source))
            .collect()
    }

    /// Name in file names and logs.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Microphone => "microphone",
        }
    }
}

/// The two programs that work on a session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Writes the sound and the manifest.
    Recorder,
    /// Writes the journals and the result.
    Transcriber,
}

impl Role {
    fn name(self) -> &'static str {
        match self {
            Self::Recorder => "recorder",
            Self::Transcriber => "transcriber",
        }
    }
}

/// Whether more sound is coming.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// The recorder is still writing. If it does not hold its lock, it crashed.
    Recording,
    /// All sound is there.
    Stopped,
}

/// What `session.json` contains.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    /// Version of the folder, see [`FORMAT`].
    pub format: u32,
    /// What was recorded, such as the name of the app.
    pub title: String,
    /// Start of the recording, in the time zone of the user. Unknown for a file that somebody
    /// else recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<ZonedDateTime>,
    /// The movie. The transcript goes next to it, with the same name.
    pub movie: PathBuf,
    /// Whether more sound is coming.
    pub state: State,
    /// The sound files in the folder.
    pub sources: Vec<Source>,
    /// How to write the transcript.
    pub transcript: TranscriptRequest,
}

/// What the user wants from the transcript.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranscriptRequest {
    /// Name of the speech model in the catalogue.
    pub model: String,
    /// Main language of the meeting, such as `vi`.
    pub language: String,
    /// Language of headings and speaker names.
    pub locale: Locale,
    /// Whether to add missing punctuation.
    pub punctuation: bool,
    /// Words to write in another way.
    #[serde(default)]
    pub replacements: Vec<Replacement>,
}

impl TranscriptRequest {
    /// What the settings say. `locale` is the language of the interface.
    #[must_use]
    pub fn new(settings: &Settings, locale: Locale) -> Self {
        Self {
            model: settings.model.id().to_owned(),
            language: settings.language.code().to_owned(),
            locale,
            // The model for punctuation knows only Vietnamese.
            punctuation: settings.punctuation && settings.language == Language::Vi,
            // The app keeps lines that are not filled in yet.
            replacements: (settings.replacements.iter())
                .filter(|r| !r.heard.trim().is_empty() && !r.written.trim().is_empty())
                .cloned()
                .collect(),
        }
    }
}

/// What `result.json` contains.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    /// Version of the folder, see [`FORMAT`].
    pub format: u32,
    /// The transcript files. Empty if nobody spoke.
    pub files: Vec<PathBuf>,
    /// Number of words in the transcript.
    pub words: usize,
    /// Number of microphone words that were left out because the Mac played them.
    pub echo_words: usize,
    /// Number of pieces of sound that the speech model could not handle.
    pub skipped_segments: usize,
}

/// Why a session cannot be used.
#[derive(Debug, Error)]
pub enum SessionError {
    /// A file cannot be read or written.
    #[error("{path}: {source}")]
    File {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        source: io::Error,
    },
    /// A file has content that we do not understand.
    #[error("{path} is damaged: {source}")]
    Damaged {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        source: serde_json::Error,
    },
    /// The session is from a newer version of the program.
    #[error("the session has format {0}, this program knows format {FORMAT}")]
    Format(u32),
    /// Another process works on the session in the same role.
    #[error("another {} works on this session", .0.name())]
    Busy(Role),
}

/// A session folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    dir: PathBuf,
}

/// Keeps other processes with the same role away from a session, until it is dropped or the
/// process ends in any way.
#[derive(Debug)]
pub struct SessionLock {
    _file: File,
}

impl Session {
    /// Creates a new folder inside `root`, named after the start of the recording, or after
    /// the current time if that is unknown.
    ///
    /// # Errors
    ///
    /// Fails if the folder or its manifest cannot be written.
    pub fn create(root: &Path, manifest: &Manifest) -> Result<Self, SessionError> {
        let time = manifest.started_at.clone().unwrap_or_else(ZonedDateTime::now);
        let name = time.strftime("%Y%m%dT%H%M%S").to_string();
        let mut dir = root.join(&name);
        let mut number = 1;
        while let Err(source) = create_private_dir(&dir) {
            if source.kind() != io::ErrorKind::AlreadyExists {
                return Err(SessionError::File { path: dir, source });
            }
            number += 1;
            dir = root.join(format!("{name}-{number}"));
        }
        let session = Self { dir };
        session.save_manifest(manifest)?;
        Ok(session)
    }

    /// An existing folder. Its content is checked when it is read.
    #[must_use]
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// All sessions inside `root`, oldest first.
    #[must_use]
    pub fn all(root: &Path) -> Vec<Self> {
        let entries = fs::read_dir(root).into_iter().flatten().flatten().map(|e| e.path());
        let mut dirs: Vec<_> = entries.filter(|p| p.join("session.json").is_file()).collect();
        dirs.sort();
        dirs.into_iter().map(Self::at).collect()
    }

    /// The folder.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Name of the folder, which identifies the session.
    #[must_use]
    pub fn name(&self) -> String {
        self.dir.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }

    /// The sound file of a source.
    #[must_use]
    pub fn sound(&self, source: Source) -> PathBuf {
        self.dir.join(source.name()).with_extension("pcm")
    }

    /// The journal of a source.
    #[must_use]
    pub fn journal(&self, source: Source) -> PathBuf {
        self.dir.join(source.name()).with_extension("jsonl")
    }

    /// Reads the manifest.
    ///
    /// # Errors
    ///
    /// Fails if it is missing, damaged or from a newer version.
    pub fn manifest(&self) -> Result<Manifest, SessionError> {
        let path = self.dir.join("session.json");
        #[derive(Deserialize)]
        struct Version {
            format: u32,
        }
        let Version { format } = read_json(&path)?;
        if format != FORMAT {
            return Err(SessionError::Format(format));
        }
        read_json(&path)
    }

    /// Replaces the manifest. Only the recorder may do this.
    ///
    /// # Errors
    ///
    /// Fails if the folder cannot be written.
    pub fn save_manifest(&self, manifest: &Manifest) -> Result<(), SessionError> {
        write_json(&self.dir.join("session.json"), manifest)
    }

    /// The result, if the transcript is finished.
    #[must_use]
    pub fn outcome(&self) -> Option<Outcome> {
        read_json(&self.dir.join("result.json")).ok()
    }

    /// Marks the transcript as finished. Only the transcriber may do this.
    ///
    /// # Errors
    ///
    /// Fails if the folder cannot be written.
    pub fn save_outcome(&self, outcome: &Outcome) -> Result<(), SessionError> {
        write_json(&self.dir.join("result.json"), outcome)
    }

    /// Takes the session for one process with this role.
    ///
    /// # Errors
    ///
    /// Fails with [`SessionError::Busy`] if another one has it.
    pub fn lock(&self, role: Role) -> Result<SessionLock, SessionError> {
        let path = self.lock_file(role);
        let file = match append_private(&path) {
            Ok(file) => file,
            Err(source) => return Err(SessionError::File { path, source }),
        };
        match file.try_lock() {
            Ok(()) => Ok(SessionLock { _file: file }),
            Err(TryLockError::WouldBlock) => Err(SessionError::Busy(role)),
            Err(TryLockError::Error(source)) => Err(SessionError::File { path, source }),
        }
    }

    /// Whether a running process has the session in this role.
    #[must_use]
    pub fn is_locked(&self, role: Role) -> bool {
        let Ok(file) = File::open(self.lock_file(role)) else { return false };
        matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock))
    }

    fn lock_file(&self, role: Role) -> PathBuf {
        self.dir.join(role.name()).with_extension("lock")
    }

    /// Deletes the folder with the sound in it.
    ///
    /// # Errors
    ///
    /// Fails if a file cannot be deleted.
    pub fn delete(self) -> io::Result<()> {
        fs::remove_dir_all(self.dir)
    }
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T, SessionError> {
    let content =
        fs::read(path).map_err(|source| SessionError::File { path: path.to_path_buf(), source })?;
    serde_json::from_slice(&content)
        .map_err(|source| SessionError::Damaged { path: path.to_path_buf(), source })
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), SessionError> {
    let content = serde_json::to_vec_pretty(value)
        .map_err(|source| SessionError::Damaged { path: path.to_path_buf(), source })?;
    write_atomic(path, &content)
        .map_err(|source| SessionError::File { path: path.to_path_buf(), source })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn manifest() -> Manifest {
        Manifest {
            format: FORMAT,
            title: "Zoom".into(),
            started_at: Some("2026-12-25T14:03:11+07:00[Asia/Ho_Chi_Minh]".parse().unwrap()),
            movie: "/tmp/a.mp4".into(),
            state: State::Recording,
            sources: vec![Source::System, Source::Microphone],
            transcript: TranscriptRequest {
                model: "compact".into(),
                language: "vi".into(),
                locale: Locale::Vi,
                punctuation: true,
                replacements: Vec::new(),
            },
        }
    }

    #[test]
    fn a_session_goes_from_start_to_result() {
        let root = tempfile::tempdir().unwrap();
        let mut m = manifest();
        let s = Session::create(&root.path().join("Sessions"), &m).unwrap();
        assert_eq!(s.name(), "20261225T140311");
        assert_eq!(s.manifest().unwrap(), m);
        m.state = State::Stopped;
        s.save_manifest(&m).unwrap();
        assert_eq!(s.manifest().unwrap().state, State::Stopped);

        assert_eq!(s.outcome(), None);
        let outcome = Outcome {
            format: FORMAT,
            files: vec!["/tmp/a.srt".into()],
            words: 3,
            echo_words: 0,
            skipped_segments: 0,
        };
        s.save_outcome(&outcome).unwrap();
        assert_eq!(s.outcome(), Some(outcome));
        let dir = s.dir().to_path_buf();
        s.delete().unwrap();
        assert!(!dir.exists());
    }

    #[test]
    fn two_recordings_in_one_second_get_their_own_folders() {
        let root = tempfile::tempdir().unwrap();
        let names: Vec<_> =
            (0..3).map(|_| Session::create(root.path(), &manifest()).unwrap().name()).collect();
        assert_eq!(names, ["20261225T140311", "20261225T140311-2", "20261225T140311-3"]);
        let all: Vec<_> = Session::all(root.path()).iter().map(Session::name).collect();
        assert_eq!(all, names);
        assert!(Session::all(&root.path().join("missing")).is_empty());
    }

    #[test]
    fn a_newer_format_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let s = Session::create(root.path(), &manifest()).unwrap();
        fs::write(s.dir().join("session.json"), br#"{"format":2,"new":true}"#).unwrap();
        assert!(matches!(s.manifest(), Err(SessionError::Format(2))));
        fs::write(s.dir().join("session.json"), b"{").unwrap();
        assert!(matches!(s.manifest(), Err(SessionError::Damaged { .. })));
    }

    #[test]
    fn only_one_process_in_each_role() {
        let root = tempfile::tempdir().unwrap();
        let s = Session::create(root.path(), &manifest()).unwrap();
        assert!(!s.is_locked(Role::Transcriber), "nobody was ever there");
        let lock = s.lock(Role::Transcriber).unwrap();
        assert!(matches!(s.lock(Role::Transcriber), Err(SessionError::Busy(Role::Transcriber))));
        assert!(s.is_locked(Role::Transcriber) && !s.is_locked(Role::Recorder));
        assert!(s.lock(Role::Recorder).is_ok(), "the other role is free");
        drop(lock);
        assert!(!s.is_locked(Role::Transcriber));
        assert!(s.lock(Role::Transcriber).is_ok());
    }
}

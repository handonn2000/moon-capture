//! The recordings that the app has made.

use std::{fs, io, path::Path, path::PathBuf};

use jiff::ZonedDateTime;
use serde::{Deserialize, Serialize};

use crate::files::write_atomic;

/// Version of the file that this program writes and reads.
const FORMAT: u32 = 1;

/// Recordings that are remembered.
const LONGEST: usize = 50;

/// A recording. The files are the user's, so they can be gone at any time, or be on a disk that
/// is not connected.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recording {
    /// What was recorded.
    pub title: String,
    /// When it started.
    pub started_at: ZonedDateTime,
    /// Its length in milliseconds.
    pub length_ms: u64,
    /// The movie.
    pub movie: PathBuf,
    /// Whether the movie was there when we looked the last time.
    #[serde(skip)]
    pub there: bool,
}

/// The last recordings, newest first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct History {
    format: u32,
    recordings: Vec<Recording>,
}

impl Default for History {
    fn default() -> Self {
        Self { format: FORMAT, recordings: Vec::new() }
    }
}

impl History {
    /// Reads the file. It is only a convenience, so a file that cannot be read counts as empty.
    #[must_use]
    pub fn load(path: &Path) -> Self {
        let read = || serde_json::from_slice::<Self>(&fs::read(path).ok()?).ok();
        read().filter(|history| history.format == FORMAT).unwrap_or_default()
    }

    /// Writes the file.
    ///
    /// # Errors
    ///
    /// Fails if the folder cannot be written.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        write_atomic(path, &serde_json::to_vec_pretty(self)?)
    }

    /// Adds a recording, or replaces the one with the same movie.
    pub fn add(&mut self, recording: Recording) {
        self.recordings.retain(|old| old.movie != recording.movie);
        self.recordings.push(recording);
        self.recordings.sort_by(|a, b| b.started_at.cmp(&a.started_at));
        self.recordings.truncate(LONGEST);
    }

    /// Looks which movies are there. Asks the disk, so do not call this all the time.
    pub fn look(&mut self) {
        for recording in &mut self.recordings {
            recording.there = recording.movie.is_file();
        }
    }

    /// Whether a movie is in the list.
    #[must_use]
    pub fn has(&self, movie: &Path) -> bool {
        self.recordings.iter().any(|recording| recording.movie == movie)
    }

    /// The recordings whose movies are there, newest first.
    pub fn iter(&self) -> impl Iterator<Item = &Recording> {
        self.recordings.iter().filter(|recording| recording.there)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_what_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let recording = |name: &str, minute: u32| {
            let movie = dir.path().join(name);
            fs::write(&movie, "").unwrap();
            let time = format!("2026-12-25T14:{minute:02}:00+07:00[Asia/Ho_Chi_Minh]");
            let started_at = time.parse().unwrap();
            Recording { title: "Zoom".into(), started_at, length_ms: 1000, movie, there: true }
        };
        let lengths = |history: &History| history.iter().map(|r| r.length_ms).collect::<Vec<_>>();
        let mut history = History::default();
        history.add(recording("b.mp4", 5));
        history.add(recording("a.mp4", 1));
        history.add(Recording { length_ms: 9, ..recording("b.mp4", 5) });
        assert_eq!(lengths(&history), [9, 1000]);
        let path = dir.path().join("history.json");
        history.save(&path).unwrap();

        let movie = dir.path().join("a.mp4");
        fs::remove_file(&movie).unwrap();
        let mut history = History::load(&path);
        history.look();
        assert_eq!(lengths(&history), [9]);
        assert!(history.has(&movie));
        fs::write(&movie, "").unwrap();
        history.look();
        assert_eq!(lengths(&history), [9, 1000], "the disk is connected again");
        assert_eq!(History::load(&dir.path().join("none")), History::default());
    }
}

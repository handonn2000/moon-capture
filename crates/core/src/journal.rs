//! The list of finished segments that survives a crash.

use std::{
    fs::{self, File},
    io::{self, Write},
    path::Path,
};

use serde::{Deserialize, Serialize};

use crate::{
    files::append_private,
    session::{FORMAT, Source},
    transcript::{Segment, Word},
};

/// A segment that made the process die this often is not tried again.
const MAX_ATTEMPTS: u32 = 2;

/// A piece of a sound file, in samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    /// First sample.
    pub from: u64,
    /// First sample after the piece.
    pub to: u64,
}

/// The first line of a journal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Head {
    format: u32,
    source: Source,
    model: String,
    language: String,
}

/// One line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Line {
    Journal(Head),
    Trying(Span),
    Segment {
        #[serde(flatten)]
        span: Span,
        words: Vec<Word>,
    },
    Skipped(Span),
    Quiet {
        to: u64,
    },
}

/// What a journal says about the work done so far.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// All segments with words, in order.
    pub segments: Vec<Segment>,
    /// Everything before this sample is finished.
    pub done: u64,
    /// How often the segment after `done` was started without being finished.
    pub attempts: u32,
    /// This segment. After a restart it can be cut a little differently, and is a new one then.
    tried: Option<Span>,
    /// Number of segments that were given up.
    pub skipped: usize,
}

impl Progress {
    fn apply(&mut self, line: Line) {
        let done = match line {
            Line::Journal(_) => return,
            Line::Trying(span) => {
                let again = self.tried.replace(span) == Some(span);
                self.attempts = if again { self.attempts + 1 } else { 1 };
                return;
            }
            Line::Segment { span, words } => {
                if !words.is_empty() {
                    self.segments.push(Segment { words });
                }
                span.to
            }
            Line::Skipped(span) => {
                self.skipped += 1;
                span.to
            }
            Line::Quiet { to } => to,
        };
        self.done = self.done.max(done);
        self.attempts = 0;
    }

    /// Whether this segment has killed the process too often and must be left out.
    #[must_use]
    pub fn must_skip(&self, span: Span) -> bool {
        self.attempts >= MAX_ATTEMPTS && self.tried == Some(span)
    }

    /// Reads the usable part of a journal and its length in bytes.
    fn read(content: &[u8]) -> (Self, usize) {
        let (mut progress, mut length) = (Self::default(), 0);
        for line in content.split_inclusive(|b| *b == b'\n') {
            let Some(text) = line.strip_suffix(b"\n") else { break };
            let Ok(parsed) = serde_json::from_slice::<Line>(text) else { break };
            let is_head = matches!(&parsed, Line::Journal(head) if head.format == FORMAT);
            if is_head != (length == 0) {
                break;
            }
            progress.apply(parsed);
            length += line.len();
        }
        (progress, length)
    }
}

/// Writes finished segments to disk, one line each.
#[derive(Debug)]
pub struct Journal {
    file: File,
    progress: Progress,
}

impl Journal {
    /// Opens the journal of a source. An existing one is continued after its last complete line.
    ///
    /// # Errors
    ///
    /// Fails if the file cannot be read or written.
    pub fn open(path: &Path, source: Source, model: &str, language: &str) -> io::Result<Self> {
        let old = match fs::read(path) {
            Ok(content) => content,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e),
        };
        let (progress, length) = Progress::read(&old);
        let file = append_private(path)?;
        if length < old.len() {
            file.set_len(length as u64)?;
        }
        let mut journal = Self { file, progress };
        if length == 0 {
            journal.write(Line::Journal(Head {
                format: FORMAT,
                source,
                model: model.into(),
                language: language.into(),
            }))?;
        }
        Ok(journal)
    }

    /// The work done so far, including what was written through this value.
    #[must_use]
    pub fn progress(&self) -> &Progress {
        &self.progress
    }

    /// Gives up the segments that were read and written.
    #[must_use]
    pub fn into_progress(self) -> Progress {
        self.progress
    }

    /// Says that a segment is about to be recognised.
    ///
    /// # Errors
    ///
    /// Fails if the disk is full or gone.
    pub fn trying(&mut self, span: Span) -> io::Result<()> {
        self.write(Line::Trying(span))
    }

    /// Adds a finished segment.
    ///
    /// # Errors
    ///
    /// Fails if the disk is full or gone.
    pub fn segment(&mut self, span: Span, words: Vec<Word>) -> io::Result<()> {
        self.write(Line::Segment { span, words })
    }

    /// Leaves out a segment that cannot be recognised.
    ///
    /// # Errors
    ///
    /// Fails if the disk is full or gone.
    pub fn skipped(&mut self, span: Span) -> io::Result<()> {
        self.write(Line::Skipped(span))
    }

    /// Says that nobody speaks before sample `to`.
    ///
    /// # Errors
    ///
    /// Fails if the disk is full or gone.
    pub fn quiet(&mut self, to: u64) -> io::Result<()> {
        self.write(Line::Quiet { to })
    }

    fn write(&mut self, line: Line) -> io::Result<()> {
        let mut text = serde_json::to_vec(&line)?;
        text.push(b'\n');
        self.file.write_all(&text)?;
        self.file.sync_data()?;
        self.progress.apply(line);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn word(text: &str, start_ms: u64) -> Word {
        Word { text: text.into(), start_ms, end_ms: start_ms + 200 }
    }

    fn open(path: &Path) -> Journal {
        Journal::open(path, Source::System, "compact", "vi").unwrap()
    }

    fn sample(dir: &Path) -> (PathBuf, Progress) {
        let path = dir.join("system.jsonl");
        let mut j = open(&path);
        for (from, to, text) in [(0, 100, "một"), (150, 300, "\"hai\""), (400, 900, "ba")] {
            j.trying(Span { from, to }).unwrap();
            j.segment(Span { from, to }, vec![word(text, from), word("á|b\t", from + 200)])
                .unwrap();
        }
        j.quiet(2000).unwrap();
        j.trying(Span { from: 2100, to: 2200 }).unwrap();
        j.segment(Span { from: 2100, to: 2200 }, Vec::new()).unwrap();
        (path, j.into_progress())
    }

    #[test]
    fn continues_where_it_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let (path, before) = sample(dir.path());
        assert_eq!(before.segments.len(), 3, "a segment without words is not kept");
        assert_eq!(before.done, 2200);
        assert_eq!(open(&path).into_progress(), before);
    }

    #[test]
    fn a_segment_that_kills_the_process_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let (path, _) = sample(dir.path());
        let bad = Span { from: 2300, to: 2500 };
        // Cut in another way, so it says nothing about the other one.
        open(&path).trying(Span { from: 2290, to: 2500 }).unwrap();
        for attempt in 0..2 {
            let mut j = open(&path);
            assert_eq!(j.progress().attempts, attempt.max(1));
            assert!(!j.progress().must_skip(bad));
            j.trying(bad).unwrap();
        }
        let mut j = open(&path);
        assert!(j.progress().must_skip(bad));
        j.skipped(bad).unwrap();
        let p = open(&path).into_progress();
        assert_eq!((p.done, p.attempts, p.skipped), (2500, 0, 1));
        assert!(!p.must_skip(bad));
    }

    #[test]
    fn a_journal_cut_at_any_byte_is_repaired() {
        let dir = tempfile::tempdir().unwrap();
        let (path, full) = sample(dir.path());
        let content = fs::read(&path).unwrap();
        for cut in 0..content.len() {
            fs::write(&path, &content[..cut]).unwrap();
            let mut j = open(&path);
            let p = j.progress().clone();
            assert_eq!(p.segments, full.segments[..p.segments.len()], "cut at {cut}");
            assert!(p.done <= full.done);
            // Writing goes on with a complete line.
            j.segment(Span { from: 3000, to: 3100 }, vec![word("tiếp", 3000)]).unwrap();
            let after = open(&path).into_progress();
            assert_eq!(after.segments.len(), p.segments.len() + 1, "cut at {cut}");
            assert_eq!(after.done, 3100);
        }
    }

    #[test]
    fn a_file_that_is_no_journal_is_started_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.jsonl");
        for content in ["hello\n", "{\"quiet\":{\"to\":5}}\n", "{\"journal\":{\"format\":9}}\n"] {
            fs::write(&path, content).unwrap();
            assert_eq!(open(&path).into_progress(), Progress::default());
            assert!(fs::read_to_string(&path).unwrap().starts_with("{\"journal\":{\"format\":1,"));
        }
    }

    #[test]
    fn lines_look_as_documented() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.jsonl");
        let mut j = open(&path);
        j.trying(Span { from: 1, to: 2 }).unwrap();
        j.segment(Span { from: 1, to: 2 }, vec![word("Xin", 812)]).unwrap();
        j.quiet(3).unwrap();
        j.skipped(Span { from: 4, to: 5 }).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(
            text.lines().collect::<Vec<_>>(),
            [
                r#"{"journal":{"format":1,"source":"system","model":"compact","language":"vi"}}"#,
                r#"{"trying":{"from":1,"to":2}}"#,
                r#"{"segment":{"from":1,"to":2,"words":[{"w":"Xin","s":812,"e":1012}]}}"#,
                r#"{"quiet":{"to":3}}"#,
                r#"{"skipped":{"from":4,"to":5}}"#,
            ]
        );
    }
}

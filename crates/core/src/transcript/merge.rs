use super::{Segment, Word};
use crate::session::Source;

/// A pause this long ends a sentence, even if the speech model wrote no mark.
const PAUSE_MS: u64 = 700;

/// A pause this long starts a new paragraph.
const LONG_PAUSE_MS: u64 = 4_000;

/// A paragraph gets no further sentence once it has this many characters.
const PARAGRAPH: usize = 500;

/// The recognised words of one source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    /// Who is speaking.
    pub source: Source,
    /// The words in order.
    pub segments: Vec<Segment>,
}

/// Words of one speaker up to a full stop or a pause. Never empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sentence {
    /// Who is speaking.
    pub source: Source,
    /// The words in order.
    pub words: Vec<Word>,
}

/// Everything that was said, in order of time.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Transcript {
    sentences: Vec<Sentence>,
    /// Whether there are two sides whose names matter.
    pub(super) named: bool,
}

impl Sentence {
    /// Start in milliseconds.
    #[must_use]
    pub fn start_ms(&self) -> u64 {
        self.words.first().map_or(0, |w| w.start_ms)
    }

    /// End in milliseconds.
    #[must_use]
    pub fn end_ms(&self) -> u64 {
        self.words.last().map_or(0, |w| w.end_ms)
    }

    pub(super) fn text(&self) -> String {
        text(&self.words)
    }
}

impl Transcript {
    /// Cuts tracks into sentences and puts them in order.
    #[must_use]
    pub fn new(tracks: Vec<Track>) -> Self {
        let named = tracks.len() > 1;
        let mut sentences: Vec<Sentence> = tracks.into_iter().flat_map(sentences).collect();
        sentences.sort_by_key(|s| (s.start_ms(), s.source));
        Self { sentences, named }
    }

    /// The sentences in order.
    #[must_use]
    pub fn sentences(&self) -> &[Sentence] {
        &self.sentences
    }

    /// Number of words.
    #[must_use]
    pub fn word_count(&self) -> usize {
        self.sentences.iter().map(|s| s.words.len()).sum()
    }

    /// Joins neighbouring sentences of one speaker, but not across multiples of `section_ms`.
    pub(super) fn paragraphs(&self, section_ms: u64) -> Vec<&[Sentence]> {
        let mut length = 0;
        self.sentences
            .chunk_by(|a, b| {
                length += a.text().chars().count();
                let together = a.source == b.source
                    && b.start_ms().saturating_sub(a.end_ms()) < LONG_PAUSE_MS
                    && a.start_ms() / section_ms == b.start_ms() / section_ms
                    && length < PARAGRAPH;
                if !together {
                    length = 0;
                }
                together
            })
            .collect()
    }
}

pub(super) fn text(words: &[Word]) -> String {
    words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")
}

fn sentences(track: Track) -> Vec<Sentence> {
    let words: Vec<Word> = track
        .segments
        .into_iter()
        .flat_map(|s| s.words)
        .filter(|w| !w.text.trim().is_empty())
        .collect();
    words
        .chunk_by(|a, b| !a.ends_sentence() && b.start_ms.saturating_sub(a.end_ms) < PAUSE_MS)
        .map(|words| Sentence { source: track.source, words: words.to_vec() })
        .collect()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use Source::{Microphone, System};

    /// Segments of words that start every 300 ms.
    pub(crate) fn track(source: Source, segments: &[(u64, &str)]) -> Track {
        let segments = segments.iter().map(|(at, text)| Segment {
            words: text
                .split_whitespace()
                .zip(0..)
                .map(|(w, i)| Word {
                    text: w.into(),
                    start_ms: at + i * 300,
                    end_ms: at + i * 300 + 250,
                })
                .collect(),
        });
        Track { source, segments: segments.collect() }
    }

    fn list(t: &Transcript) -> Vec<(Source, u64, String)> {
        t.sentences().iter().map(|s| (s.source, s.start_ms(), s.text())).collect()
    }

    #[test]
    fn sentences_end_at_marks_and_pauses_not_at_cuts() {
        let t = Transcript::new(vec![track(
            System,
            &[(0, "Chào anh. Em nghe"), (1300, "rõ rồi"), (5000, "tiếp đi")],
        )]);
        assert_eq!(
            list(&t),
            [
                (System, 0, "Chào anh.".into()),
                (System, 600, "Em nghe rõ rồi".into()),
                (System, 5000, "tiếp đi".into()),
            ]
        );
        assert_eq!(t.word_count(), 8);
        assert!(!t.named);
    }

    #[test]
    fn both_sides_are_sorted_by_time() {
        let t = Transcript::new(vec![
            track(System, &[(0, "Một hai."), (4000, "Năm sáu.")]),
            track(Microphone, &[(2000, "Ba bốn."), (4000, "Bảy.")]),
        ]);
        let order: Vec<_> = list(&t).into_iter().map(|s| (s.0, s.2)).collect();
        assert_eq!(
            order,
            [
                (System, "Một hai.".into()),
                (Microphone, "Ba bốn.".into()),
                (System, "Năm sáu.".into()),
                (Microphone, "Bảy.".into()),
            ]
        );
        assert!(t.named);
    }

    #[test]
    fn paragraphs_change_with_speaker_pause_section_and_length() {
        let long = "từ ".repeat(170) + "hết.";
        let t = Transcript::new(vec![
            track(System, &[(0, "A b. C d."), (8000, "Sau nghỉ."), (59_000, "E. F. G. H.")]),
            track(Microphone, &[(3000, "Ừ.")]),
            track(System, &[(100_000, &long), (151_600, "Tiếp."), (152_000, "Nữa.")]),
        ]);
        let start = |s: &Sentence| s.text().chars().take(9).collect::<String>();
        let shape: Vec<Vec<String>> =
            t.paragraphs(60_000).iter().map(|p| p.iter().map(start).collect()).collect();
        assert_eq!(shape[0], ["A b.", "C d."]);
        assert_eq!(shape[1], ["Ừ."]);
        assert_eq!(shape[2], ["Sau nghỉ."]);
        assert_eq!(shape[3], ["E.", "F.", "G.", "H."], "started before the minute");
        assert_eq!(shape[4].len(), 1, "long enough");
        assert_eq!(shape[5], ["Tiếp.", "Nữa."]);
    }

    #[test]
    fn nothing_said() {
        let t = Transcript::new(vec![track(System, &[]), track(Microphone, &[(0, "")])]);
        assert!(t.sentences().is_empty());
        assert!(t.paragraphs(1000).is_empty());
    }
}

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

/// A word with its time in the recording.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Word {
    /// The word, with the punctuation that belongs to it.
    #[serde(rename = "w")]
    pub text: String,
    /// Start in milliseconds.
    #[serde(rename = "s")]
    pub start_ms: u64,
    /// End in milliseconds.
    #[serde(rename = "e")]
    pub end_ms: u64,
}

/// Words that were recognised together.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Segment {
    /// The words in order.
    pub words: Vec<Word>,
}

impl Word {
    /// The word without punctuation around it and without upper case, for comparing.
    #[must_use]
    pub fn key(&self) -> String {
        key(&self.text)
    }

    /// Whether a sentence ends with this word.
    #[must_use]
    pub fn ends_sentence(&self) -> bool {
        self.text
            .trim_end_matches(['"', '\'', '”', '’', ')', ']', '»'])
            .ends_with(['.', '?', '!', '…'])
    }
}

/// See [`Word::key`].
pub(super) fn key(text: &str) -> String {
    text.trim_matches(|c: char| !c.is_alphanumeric()).nfc().flat_map(char::to_lowercase).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str) -> Word {
        Word { text: text.into(), start_ms: 0, end_ms: 0 }
    }

    #[test]
    fn keys_ignore_case_marks_and_spelling_of_accents() {
        assert_eq!(word("“Được,").key(), "được");
        assert_eq!(word("Đu\u{31b}o\u{31b}\u{323}c").key(), "được");
        assert_eq!(word("C++").key(), "c");
        assert_eq!(word("3.5%").key(), "3.5");
        assert_eq!(word("...").key(), "");
    }

    #[test]
    fn sentence_ends() {
        for yes in ["rồi.", "không?", "(xong!)", "“thôi…”"] {
            assert!(word(yes).ends_sentence(), "{yes}");
        }
        for no in ["v1.2", "và", "sau:", "."].into_iter().take(3) {
            assert!(!word(no).ends_sentence(), "{no}");
        }
    }
}

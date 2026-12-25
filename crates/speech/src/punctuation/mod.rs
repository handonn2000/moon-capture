//! Adds the punctuation that the speech model leaves out.

mod cun_capu;

use mooncapture_core::transcript::Segment;
use unicode_normalization::UnicodeNormalization;

pub use cun_capu::CunCapu;

use crate::engine::EngineError;

/// The marks that can follow a word, in the order of their scores.
const MARKS: [&str; 6] = ["", ",", ".", ":", "?", "!"];
const COMMA: usize = 1;
const COLON: usize = 3;

/// A comma must fit better than no mark by this much. The model likes commas too much.
const COMMA_MARGIN: f32 = 1.0;

/// What can stand before and after a word.
const LEAD: &str = "\"'([`{«‘‚“„‹《「『【〝";
const TAIL: &str = "!\"%),.:;?]}»’”›》」』】〞";

/// Knows which mark fits after a word.
pub trait Punctuation {
    /// For each word how well no mark, `,`, `.`, `:`, `?` and `!` fit after it. The words come
    /// without marks, for the whole recording at once.
    ///
    /// # Errors
    ///
    /// Fails if the model does.
    fn scores(&self, words: &[String]) -> Result<Vec<[f32; 6]>, EngineError>;
}

/// Adds marks where there are none, and a capital letter after the end of a sentence. Words
/// and marks of the speech model are kept.
///
/// # Errors
///
/// Fails if the model does. The segments are unchanged then.
pub fn punctuate(segments: &mut [Segment], model: &dyn Punctuation) -> Result<(), EngineError> {
    let place = |(s, segment): (usize, &Segment)| -> Vec<(usize, usize, String)> {
        let words = segment.words.iter().enumerate();
        words.map(|(w, word)| (s, w, bare(&word.text))).collect()
    };
    let mut places: Vec<_> = segments.iter().enumerate().flat_map(place).collect();
    places.retain(|(_, _, word)| word.chars().any(char::is_alphanumeric));
    let words: Vec<String> = places.iter().map(|(_, _, word)| word.clone()).collect();
    let scores = model.scores(&words)?;

    let mut new_sentence = false;
    for ((segment, index, word), scores) in places.iter().zip(&scores) {
        let words = &mut segments[*segment].words;
        let last = index + 1 == words.len();
        let text = &mut words[*index].text;
        if new_sentence && !word.chars().any(char::is_uppercase) {
            *text = text.nfc().collect::<String>().replacen(word, &capital(word), 1);
        }
        if !text.ends_with(['.', '?', '!', ',', ';', ':', '…']) {
            text.push_str(mark(scores, last));
        }
        new_sentence = text.ends_with(['.', '?', '!']);
    }
    Ok(())
}

/// The mark with the best score. A colon before a pause is wrong, there a sentence ends.
fn mark(scores: &[f32; 6], before_pause: bool) -> &'static str {
    let best = (0..MARKS.len()).max_by(|a, b| scores[*a].total_cmp(&scores[*b])).unwrap_or(0);
    match best {
        COMMA if scores[COMMA] - scores[0] < COMMA_MARGIN => "",
        COLON if before_pause => ".",
        _ => MARKS[best],
    }
}

fn bare(word: &str) -> String {
    let word = word.trim_start_matches(|c| LEAD.contains(c));
    word.trim_end_matches(|c| TAIL.contains(c)).nfc().collect()
}

fn capital(word: &str) -> String {
    let mut letters = word.chars();
    letters.next().map_or_else(String::new, |c| c.to_uppercase().chain(letters).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use mooncapture_core::transcript::Word;

    /// Gives the words of a list a mark.
    struct Fixed(Vec<(&'static str, usize, f32)>);

    impl Punctuation for Fixed {
        fn scores(&self, words: &[String]) -> Result<Vec<[f32; 6]>, EngineError> {
            let score = |word: &String| {
                let mut scores = [2.0, 0.0, 0.0, 0.0, 0.0, 0.0];
                if let Some((_, mark, by)) = self.0.iter().find(|(w, ..)| w == word) {
                    scores[*mark] = 2.0 + by;
                }
                scores
            };
            Ok(words.iter().map(score).collect())
        }
    }

    fn run(segments: &[&str], marks: Vec<(&'static str, usize, f32)>) -> Vec<String> {
        let word = |w: &str| Word { text: w.into(), start_ms: 5, end_ms: 6 };
        let words = |s: &&str| Segment { words: s.split(' ').map(word).collect() };
        let mut segments: Vec<Segment> = segments.iter().map(words).collect();
        punctuate(&mut segments, &Fixed(marks)).unwrap();
        let text = |w: &Word| w.text.clone();
        segments.iter().map(|s| s.words.iter().map(text).collect::<Vec<_>>().join(" ")).collect()
    }

    #[test]
    fn missing_marks_and_capitals_are_added() {
        assert_eq!(
            run(&["mình họp xong rồi", "bạn gửi file nhé"], vec![("rồi", 2, 3.0), ("nhé", 5, 1.0)]),
            ["mình họp xong rồi.", "Bạn gửi file nhé!"]
        );
        assert_eq!(run(&["được à “thế thì” ok"], vec![("à", 4, 1.0)]), ["được à? “Thế thì” ok"]);
    }

    #[test]
    fn marks_of_the_speech_model_are_kept() {
        assert_eq!(
            run(&["một, hai… ba"], vec![("một", 2, 9.0), ("hai", 2, 9.0)]),
            ["một, hai… ba"]
        );
        assert_eq!(run(&["iPhone. iPad"], vec![]), ["iPhone. iPad"], "capitals inside are kept");
    }

    #[test]
    fn weak_commas_and_colons_before_a_pause_are_avoided() {
        let marks = || vec![("một", 1, 0.9), ("hai", 1, 1.1), ("ba", 3, 1.0), ("là", 3, 1.0)];
        assert_eq!(run(&["một hai ba", "là bốn"], marks()), ["một hai, ba.", "Là: bốn"]);
    }

    #[test]
    fn signs_without_letters_are_left_alone() {
        assert_eq!(run(&["- a -"], vec![("a", 2, 1.0)]), ["- a. -"]);
        assert!(run(&[], vec![]).is_empty());
    }

    #[test]
    fn letters_with_separate_accents_are_understood() {
        assert_eq!(run(&["xong. đu\u{31b}o\u{31b}\u{323}c"], vec![]), ["xong. Được"]);
    }
}

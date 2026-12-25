use std::fmt::Write;

use jiff::ZonedDateTime;

use super::{Sentence, Transcript, Word, merge::text};
use crate::{locale::Locale, session::Source};

/// Longest subtitle, in characters and in time of speech.
const CUE: usize = 84;
const CUE_MS: u64 = 6_000;

/// A subtitle stays at least this long, if nothing follows.
const SHORTEST_CUE_MS: u64 = 1_000;

/// Distance between two headings in the Markdown file.
const SECTION_MS: u64 = 600_000;

/// What stands above the transcript.
#[derive(Clone, Debug)]
pub struct Heading<'a> {
    /// What was recorded.
    pub title: &'a str,
    /// Start of the recording.
    pub started_at: Option<&'a ZonedDateTime>,
    /// Length of the recording in milliseconds.
    pub duration_ms: u64,
    /// File name of the recording.
    pub movie: &'a str,
    /// Language of the headings.
    pub locale: Locale,
}

impl Transcript {
    /// Subtitles in the `SubRip` format. The speaker is named whenever it changes.
    #[must_use]
    pub fn to_srt(&self, locale: Locale) -> String {
        let (mut out, mut number, mut speaker) = (String::new(), 0, None);
        for (i, sentence) in self.sentences().iter().enumerate() {
            let following = self.sentences()[i + 1..].iter().find(|s| s.source == sentence.source);
            let mut end_of_all = following.map_or(u64::MAX, Sentence::start_ms);
            let mut cues: Vec<(u64, u64, String)> = Vec::new();
            for words in cues_of(&sentence.words).into_iter().rev() {
                let (start, end) = (words[0].start_ms, words[words.len() - 1].end_ms);
                let end = (end + 200).max(start + SHORTEST_CUE_MS).min(end_of_all).max(start + 1);
                cues.push((start, end, text(words)));
                end_of_all = start;
            }
            for (start, end, text) in cues.into_iter().rev() {
                number += 1;
                let _ = write!(out, "{number}\n{} --> {}\n", clock(start, ','), clock(end, ','));
                if self.named && speaker != Some(sentence.source) {
                    speaker = Some(sentence.source);
                    let _ = write!(out, "{}: ", name(sentence.source, locale));
                }
                let _ = write!(out, "{text}\n\n");
            }
        }
        out
    }

    /// A document with a heading every ten minutes, and the time and speaker of each paragraph.
    #[must_use]
    pub fn to_markdown(&self, heading: &Heading) -> String {
        let l = heading.locale;
        let mut out = format!("# {}\n\n", heading.title.replace(['\n', '\r'], " ").trim());
        if let Some(start) = heading.started_at {
            let format = l.pick("%Y-%m-%d %H:%M", "%d/%m/%Y %H:%M");
            let _ =
                writeln!(out, "- {}: {}", l.pick("Recorded", "Ghi lúc"), start.strftime(format));
        }
        let _ = writeln!(
            out,
            "- {}: {}",
            l.pick("Length", "Thời lượng"),
            length(heading.duration_ms, l)
        );
        let _ = writeln!(out, "- {}: {}", l.pick("Recording", "Bản ghi"), heading.movie);
        let _ = writeln!(
            out,
            "- {}",
            l.pick(
                "Written by speech recognition on this Mac. It can contain mistakes.",
                "Máy tự nhận giọng nói ngay trên máy này, nên có thể có chỗ sai."
            )
        );
        if self.sentences().is_empty() {
            let _ = writeln!(out, "\n{}", l.pick("Nobody spoke.", "Không có ai nói."));
        }

        let mut section = u64::MAX;
        for paragraph in self.paragraphs(SECTION_MS) {
            let start = paragraph[0].start_ms();
            if start / SECTION_MS != section {
                section = start / SECTION_MS;
                let _ = write!(out, "\n## {}\n", &clock(section * SECTION_MS, '.')[..8]);
            }
            let text: Vec<String> = paragraph.iter().map(Sentence::text).collect();
            let time = &clock(start, '.')[..8];
            let label = match self.named {
                true => format!("{time} {}:", name(paragraph[0].source, l)),
                false => time.to_owned(),
            };
            let _ = write!(out, "\n**{label}** {}\n", text.join(" "));
        }
        out
    }
}

/// How a speaker is called in the transcript.
fn name(source: Source, locale: Locale) -> &'static str {
    match source {
        Source::Microphone => locale.pick("Me", "Tôi"),
        Source::System => locale.pick("Others", "Người khác"),
    }
}

/// Cuts a sentence into as few subtitles as possible, of similar length, so that no word is left
/// alone.
fn cues_of(words: &[Word]) -> Vec<&[Word]> {
    let time = |w: &[Word]| w[w.len() - 1].end_ms.saturating_sub(w[0].start_ms);
    let fits = |cue: &&[Word]| cue.len() == 1 || (size(cue) <= CUE && time(cue) <= CUE_MS);
    if words.is_empty() {
        return Vec::new();
    }
    let by_time = usize::try_from(time(words).div_ceil(CUE_MS)).unwrap_or(1);
    let mut parts = size(words).div_ceil(CUE).max(by_time).max(1);
    loop {
        let cues = split(words, parts);
        if parts >= words.len() || cues.iter().all(fits) {
            return cues;
        }
        parts += 1;
    }
}

/// Cuts words into parts of similar length. There can be fewer parts, but no empty ones.
fn split(words: &[Word], parts: usize) -> Vec<&[Word]> {
    let (total, mut cues, mut at) = (size(words), Vec::new(), 0);
    for part in 1..=parts {
        let mut end = at + 1;
        while end < words.len() && (part == parts || size(&words[..end]) * parts < total * part) {
            end += 1;
        }
        if at < words.len() {
            cues.push(&words[at..end]);
        }
        at = end;
    }
    cues
}

/// Characters of a text, with the spaces between its words.
fn size(words: &[Word]) -> usize {
    (words.iter().map(|word| word.text.chars().count() + 1).sum::<usize>()).saturating_sub(1)
}

fn clock(ms: u64, separator: char) -> String {
    let (h, m, s) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60);
    format!("{h:02}:{m:02}:{s:02}{separator}{:03}", ms % 1000)
}

fn length(ms: u64, locale: Locale) -> String {
    let (hours, minutes, seconds) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60);
    let (h, m, s) = locale.pick(("h", "min", "s"), ("giờ", "phút", "giây"));
    match (hours, minutes) {
        (0, 0) => format!("{seconds} {s}"),
        (0, _) => format!("{minutes} {m}"),
        _ => format!("{hours} {h} {minutes} {m}"),
    }
}

#[cfg(test)]
mod tests {
    use super::super::merge::tests::track;
    use super::*;
    use proptest::prelude::*;

    fn meeting() -> Transcript {
        Transcript::new(vec![
            track(Source::System, &[(500, "Chào em. Em nghe rõ không?"), (601_000, "Ok, bye.")]),
            track(Source::Microphone, &[(3200, "Dạ rõ ạ.")]),
        ])
    }

    #[test]
    fn subtitles() {
        assert_eq!(
            meeting().to_srt(Locale::Vi),
            "1\n00:00:00,500 --> 00:00:01,100\nNgười khác: Chào em.\n\n\
             2\n00:00:01,100 --> 00:00:02,450\nEm nghe rõ không?\n\n\
             3\n00:00:03,200 --> 00:00:04,250\nTôi: Dạ rõ ạ.\n\n\
             4\n00:10:01,000 --> 00:10:02,000\nNgười khác: Ok, bye.\n\n"
        );
    }

    #[test]
    fn markdown() {
        let start: ZonedDateTime = "2026-12-25T14:03:11+07:00[Asia/Ho_Chi_Minh]".parse().unwrap();
        let heading = Heading {
            title: "Họp\ntuần",
            started_at: Some(&start),
            duration_ms: 5_025_000,
            movie: "a.mp4",
            locale: Locale::Vi,
        };
        assert_eq!(
            meeting().to_markdown(&heading),
            "# Họp tuần\n\n\
             - Ghi lúc: 25/12/2026 14:03\n\
             - Thời lượng: 1 giờ 23 phút\n\
             - Bản ghi: a.mp4\n\
             - Máy tự nhận giọng nói ngay trên máy này, nên có thể có chỗ sai.\n\n\
             ## 00:00:00\n\n\
             **00:00:00 Người khác:** Chào em. Em nghe rõ không?\n\n\
             **00:00:03 Tôi:** Dạ rõ ạ.\n\n\
             ## 00:10:00\n\n\
             **00:10:01 Người khác:** Ok, bye.\n"
        );
    }

    #[test]
    fn one_source_has_no_names() {
        let t = Transcript::new(vec![track(Source::System, &[(0, "Hello.")])]);
        let heading = Heading {
            title: "Talk",
            started_at: None,
            duration_ms: 45_000,
            movie: "talk.mp3",
            locale: Locale::En,
        };
        assert_eq!(t.to_srt(Locale::En), "1\n00:00:00,000 --> 00:00:01,000\nHello.\n\n");
        let md = t.to_markdown(&heading);
        assert!(md.contains("- Length: 45 s\n") && md.ends_with("\n**00:00:00** Hello.\n"), "{md}");
        let nothing = Transcript::default().to_markdown(&heading);
        assert!(nothing.ends_with("\nNobody spoke.\n"), "{nothing}");
    }

    proptest! {
        /// Every word is in a subtitle once and in order, and subtitles are not too long.
        #[test]
        fn cues_keep_every_word(lengths in proptest::collection::vec((1_usize..12, 50_u64..900), 1..120)) {
            let mut at = 0;
            let words: Vec<Word> = lengths.iter().map(|(chars, ms)| {
                let word = Word { text: "a".repeat(*chars), start_ms: at, end_ms: at + ms };
                at += ms;
                word
            }).collect();
            let cues = cues_of(&words);
            prop_assert_eq!(&cues.concat(), &words);
            for cue in cues {
                let time = cue[cue.len() - 1].end_ms - cue[0].start_ms;
                prop_assert!(text(cue).chars().count() <= CUE && time <= CUE_MS);
            }
        }
    }
}

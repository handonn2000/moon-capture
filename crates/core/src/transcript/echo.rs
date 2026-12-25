use super::{Segment, Word};

/// How far apart the same word may be on both tracks. Sound needs only milliseconds from the
/// loudspeaker to the microphone. The rest is the uncertainty of word times.
const WINDOW_MS: u64 = 700;

/// The same for one or two words alone, where chance is more likely.
const NARROW_WINDOW_MS: u64 = 400;

/// So many equal words in a row are no coincidence.
const RUN: usize = 3;

/// So many different words inside an echo are taken for recognition errors.
const BRIDGE: usize = 2;

/// Removes from the microphone what it heard from the loudspeakers, and returns how many words
/// that were.
///
/// Without headphones, the other side is on both tracks. Runs of words that the system track
/// has at the same time are dropped. Words that the user said over them stay.
pub fn remove_echo(microphone: &mut Vec<Segment>, system: &[Segment]) -> usize {
    let system: Vec<(String, &Word)> = system
        .iter()
        .flat_map(|s| &s.words)
        .map(|w| (w.key(), w))
        .filter(|(key, _)| !key.is_empty())
        .collect();
    let mut removed = 0;
    for segment in microphone.iter_mut() {
        let echo = find_echo(&segment.words, &system);
        let mut flags = echo.iter();
        segment.words.retain(|_| !flags.next().copied().unwrap_or(false));
        removed += echo.iter().filter(|e| **e).count();
    }
    microphone.retain(|s| !s.words.is_empty());
    removed
}

/// Says for every word of a microphone segment whether it is echo.
fn find_echo(words: &[Word], system: &[(String, &Word)]) -> Vec<bool> {
    let (Some(first), Some(last)) = (words.first(), words.last()) else { return Vec::new() };
    let from = system.partition_point(|(_, w)| w.start_ms + WINDOW_MS < first.start_ms);
    let to = system.partition_point(|(_, w)| w.start_ms <= last.start_ms + WINDOW_MS);
    let near = &system[from.min(to)..to];
    if near.is_empty() {
        return vec![false; words.len()];
    }

    let short = words.len() < RUN;
    let same = matches(words, near, if short { NARROW_WINDOW_MS } else { WINDOW_MS });
    if short {
        let all = same.iter().all(|s| *s);
        return vec![all; words.len()];
    }

    // Group equal words over small differences. A group is echo if some words in a row are
    // equal, or almost all of them.
    let mut echo = vec![false; words.len()];
    let mut start = 0;
    while let Some(offset) = same[start..].iter().position(|s| *s) {
        let begin = start + offset;
        let mut end = begin + 1;
        while let Some(next) = same[end..].iter().take(BRIDGE + 1).position(|s| *s) {
            end += next + 1;
        }
        let group = &same[begin..end];
        let count = group.iter().filter(|s| **s).count();
        let row = group.split(|s| !*s).map(<[bool]>::len).max().unwrap_or(0);
        if (row >= RUN && count * 2 >= group.len())
            || (count >= RUN && count * 4 >= group.len() * 3)
        {
            echo[begin..end].fill(true);
        }
        start = end;
    }

    // One or two words that are left while the other side speaks are badly heard echo too.
    let left: Vec<usize> = (0..words.len()).filter(|i| !echo[*i]).collect();
    let covered = |i: &usize| {
        near.iter().any(|(_, s)| {
            s.start_ms <= words[*i].end_ms + 200 && words[*i].start_ms <= s.end_ms + 200
        })
    };
    if left.len() < RUN && words.len() - left.len() > 2 * left.len() && left.iter().all(covered) {
        echo.fill(true);
    }
    echo
}

/// Finds the longest common sequence of words that are at most `window` apart, and says for
/// every word of `a` whether it is part of it.
fn matches(a: &[Word], b: &[(String, &Word)], window: u64) -> Vec<bool> {
    let keys: Vec<String> = a.iter().map(Word::key).collect();
    let same =
        |i: usize, j: usize| keys[i] == b[j].0 && a[i].start_ms.abs_diff(b[j].1.start_ms) <= window;
    let width = b.len() + 1;
    let mut best = vec![0_u32; (a.len() + 1) * width];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            best[i * width + j] = if same(i, j) {
                best[(i + 1) * width + j + 1] + 1
            } else {
                best[(i + 1) * width + j].max(best[i * width + j + 1])
            };
        }
    }
    let (mut found, mut i, mut j) = (vec![false; a.len()], 0, 0);
    while i < a.len() && j < b.len() {
        if same(i, j) {
            found[i] = true;
            (i, j) = (i + 1, j + 1);
        } else if best[(i + 1) * width + j] >= best[i * width + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Words that start every 250 ms from `at` on.
    fn segment(at: u64, text: &str) -> Segment {
        let words = text.split_whitespace().zip(0..).map(|(w, i)| Word {
            text: w.into(),
            start_ms: at + i * 250,
            end_ms: at + i * 250 + 200,
        });
        Segment { words: words.collect() }
    }

    fn run(microphone: &[Segment], system: &[Segment]) -> (String, usize) {
        let mut m = microphone.to_vec();
        let removed = remove_echo(&mut m, system);
        let words = m.iter().flat_map(|s| &s.words).map(|w| w.text.as_str());
        (words.collect::<Vec<_>>().join(" "), removed)
    }

    #[test]
    fn echo_is_removed_and_speech_stays() {
        let system = [segment(1000, "Chào mọi người, hôm nay mình họp về sprint mới.")];
        let microphone = [
            segment(1080, "chào mọi người hôm nay mình họp về sprint mới"),
            segment(6000, "Dạ vâng, em chia sẻ màn hình nhé."),
        ];
        assert_eq!(run(&microphone, &system), ("Dạ vâng, em chia sẻ màn hình nhé.".into(), 10));
    }

    #[test]
    fn badly_heard_echo_is_removed() {
        let system = [segment(1000, "Phần backend thì anh Minh sẽ deploy vào thứ sáu tuần này")];
        let microphone =
            [segment(1100, "phần bách en thì anh mình sẽ deploy vào thứ sáu tuần này")];
        // "backend" became two words, so everything after it is one word later.
        assert_eq!(run(&microphone, &system), (String::new(), 13));
    }

    #[test]
    fn an_answer_after_the_echo_stays() {
        let system = [segment(1000, "Em gửi file cho anh chưa?")];
        let microphone = [segment(1100, "em gửi file cho anh chưa Rồi ạ em gửi lúc sáng")];
        assert_eq!(run(&microphone, &system), ("Rồi ạ em gửi lúc sáng".into(), 6));
        let microphone = [segment(1100, "em gửi file cho anh chưa"), segment(3400, "Rồi ạ.")];
        assert_eq!(run(&microphone, &system).0, "Rồi ạ.");
    }

    #[test]
    fn the_same_words_at_another_time_are_no_echo() {
        let system = [segment(1000, "Mình họp lúc ba giờ chiều")];
        let microphone = [segment(9000, "mình họp lúc ba giờ chiều đúng không")];
        assert_eq!(run(&microphone, &system).1, 0);
    }

    #[test]
    fn single_words_in_common_are_no_echo() {
        let system = [segment(1000, "Anh nghĩ là mình nên làm cái này trước")];
        let microphone = [segment(1000, "Em thì là muốn nên thêm cái khác")];
        assert_eq!(run(&microphone, &system).1, 0);
    }

    #[test]
    fn a_short_word_is_echo_only_at_the_same_moment() {
        let system = [segment(1000, "Ok.")];
        assert_eq!(run(&[segment(1150, "ok")], &system).1, 1);
        assert_eq!(run(&[segment(1600, "ok")], &system).1, 0);
        assert_eq!(run(&[segment(1150, "ok em")], &system).1, 0);
    }

    #[test]
    fn with_headphones_nothing_happens() {
        let microphone = [segment(0, "một hai ba"), segment(5000, "bốn")];
        assert_eq!(run(&microphone, &[]), ("một hai ba bốn".into(), 0));
        assert_eq!(run(&[], &[segment(0, "một")]), (String::new(), 0));
    }
}

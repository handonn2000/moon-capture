use super::{Word, word::key};
use crate::settings::Replacement;

/// Writes words the way the user wants them. The longest match counts.
///
/// Case and punctuation do not matter for a match. A replacement keeps the time of the words
/// it stands for, and the punctuation around them.
pub fn replace(words: &mut Vec<Word>, list: &[Replacement]) {
    let mut list: Vec<(Vec<String>, &str)> = list
        .iter()
        .map(|r| (r.heard.split_whitespace().map(key).collect(), r.written.trim()))
        .filter(|(heard, written): &(Vec<String>, &str)| {
            heard.iter().any(|k| !k.is_empty()) && !written.is_empty()
        })
        .collect();
    if list.is_empty() {
        return;
    }
    list.sort_by_key(|(heard, _)| std::cmp::Reverse(heard.len()));

    let keys: Vec<String> = words.iter().map(Word::key).collect();
    let mut out: Vec<Word> = Vec::with_capacity(words.len());
    let mut at = 0;
    while at < words.len() {
        let found = list.iter().find(|(heard, _)| keys[at..].starts_with(heard));
        let Some((heard, written)) = found else {
            out.push(words[at].clone());
            at += 1;
            continue;
        };
        let (first, last) = (&words[at], &words[at + heard.len() - 1]);
        let is_mark = |c: char| !c.is_alphanumeric();
        let before = &first.text[..first.text.len() - first.text.trim_start_matches(is_mark).len()];
        let after = &last.text[last.text.trim_end_matches(is_mark).len()..];
        out.push(Word {
            text: format!("{before}{written}{after}"),
            start_ms: first.start_ms,
            end_ms: last.end_ms,
        });
        at += heard.len();
    }
    *words = out;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, list: &[(&str, &str)]) -> Vec<(String, u64, u64)> {
        let mut words: Vec<Word> = text
            .split(' ')
            .zip(0..)
            .map(|(w, i)| Word { text: w.into(), start_ms: i * 100, end_ms: i * 100 + 90 })
            .collect();
        let list: Vec<_> = list
            .iter()
            .map(|(h, w)| Replacement { heard: (*h).into(), written: (*w).into() })
            .collect();
        replace(&mut words, &list);
        words.into_iter().map(|w| (w.text, w.start_ms, w.end_ms)).collect()
    }

    fn text(result: &[(String, u64, u64)]) -> String {
        result.iter().map(|w| w.0.as_str()).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn several_words_become_one_and_keep_their_time() {
        let out = run("Dùng Cu bơ nét, nhé", &[("cu bơ nét", "Kubernetes")]);
        assert_eq!(text(&out), "Dùng Kubernetes, nhé");
        assert_eq!(out[1], ("Kubernetes,".into(), 100, 390));
    }

    #[test]
    fn the_longest_match_counts() {
        let list = [("post", "bài"), ("post gres", "Postgres"), ("gres", "x")];
        assert_eq!(text(&run("post gres và post", &list)), "Postgres và bài");
    }

    #[test]
    fn marks_around_stay() {
        assert_eq!(text(&run("(anh tuan).", &[("Anh Tuan", "anh Tuấn")])), "(anh Tuấn).");
    }

    #[test]
    fn useless_entries_do_nothing() {
        assert_eq!(text(&run("a - b", &[("", "x"), ("-", "y"), ("a", " ")])), "a - b");
    }
}

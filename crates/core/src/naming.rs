//! Names of the files that the user gets.

use std::path::{Path, PathBuf};

use jiff::ZonedDateTime;

/// Longest title in a file name, in characters.
const LONGEST: usize = 60;

/// Files that belong together and share a name.
const EXTENSIONS: [&str; 3] = ["mp4", "srt", "md"];

/// Path for a new movie in `folder`, such as `2026-12-25 14.03 Zoom.mp4`. Neither the movie
/// nor a transcript with that name exists.
#[must_use]
pub fn movie_path(folder: &Path, start: &ZonedDateTime, title: &str) -> PathBuf {
    let stem = format!("{} {}", start.strftime("%Y-%m-%d %H.%M"), clean(title));
    let stem = stem.trim_end();
    let mut name = stem.to_owned();
    let mut number = 1;
    while EXTENSIONS.iter().any(|e| folder.join(format!("{name}.{e}")).exists()) {
        number += 1;
        name = format!("{stem} {number}");
    }
    folder.join(format!("{name}.mp4"))
}

/// The transcript file with `extension` that belongs to a movie.
#[must_use]
pub fn beside(movie: &Path, extension: &str) -> PathBuf {
    // Not `with_extension`: a name such as `v1.2` without an extension must stay whole.
    let stem = movie.file_stem().unwrap_or_default().to_string_lossy();
    movie.with_file_name(format!("{stem}.{extension}"))
}

/// Makes a title that every file system accepts.
fn clean(title: &str) -> String {
    let safe: String = title
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let words = safe.split_whitespace().collect::<Vec<_>>().join(" ");
    words.chars().take(LONGEST).collect::<String>().trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start() -> ZonedDateTime {
        "2026-12-25T14:03:11+07:00[Asia/Ho_Chi_Minh]".parse().unwrap()
    }

    fn name(folder: &Path, title: &str) -> String {
        let path = movie_path(folder, &start(), title);
        path.file_name().unwrap().to_str().unwrap().to_owned()
    }

    #[test]
    fn names_are_readable_and_safe() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(name(dir.path(), "Zoom"), "2026-12-25 14.03 Zoom.mp4");
        assert_eq!(name(dir.path(), " Họp: a/b\n*x* "), "2026-12-25 14.03 Họp a b x.mp4");
        assert_eq!(name(dir.path(), ""), "2026-12-25 14.03.mp4");
        assert_eq!(name(dir.path(), &"ă".repeat(500)).chars().count(), 17 + 60 + 4);
    }

    #[test]
    fn nothing_is_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("2026-12-25 14.03 Zoom.srt"), "").unwrap();
        assert_eq!(name(dir.path(), "Zoom"), "2026-12-25 14.03 Zoom 2.mp4");
        std::fs::write(dir.path().join("2026-12-25 14.03 Zoom 2.mp4"), "").unwrap();
        assert_eq!(name(dir.path(), "Zoom"), "2026-12-25 14.03 Zoom 3.mp4");
    }

    #[test]
    fn transcripts_are_next_to_the_movie() {
        let movie = Path::new("/a/2026-12-25 14.03 Zoom.mp4");
        assert_eq!(beside(movie, "srt"), Path::new("/a/2026-12-25 14.03 Zoom.srt"));
        assert_eq!(beside(Path::new("/a/talk.v2.mp3"), "md"), Path::new("/a/talk.v2.md"));
    }
}

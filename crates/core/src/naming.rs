//! Names of the files that the user gets.

use std::path::{Path, PathBuf};

use jiff::ZonedDateTime;

/// Longest title in a file name, in characters.
const LONGEST: usize = 60;

/// Path for a new movie. Each recording has a folder of its own in `folder`, and the files in it
/// have the same name, so that they can still be told apart when they are sent to somebody:
/// `2026-12-25_14.03_Zoom/2026-12-25_14.03_Zoom.mp4`. The folder of the recording does not exist.
#[must_use]
pub fn movie_path(folder: &Path, start: &ZonedDateTime, title: &str) -> PathBuf {
    let stem = format!("{}_{}", start.strftime("%Y-%m-%d_%H.%M"), clean(title));
    let stem = stem.trim_end_matches('_');
    let mut name = stem.to_owned();
    let mut number = 1;
    while folder.join(&name).exists() {
        number += 1;
        name = format!("{stem}_{number}");
    }
    folder.join(&name).join(format!("{name}.mp4"))
}

/// The transcript file with `extension` that belongs to a movie.
#[must_use]
pub fn beside(movie: &Path, extension: &str) -> PathBuf {
    // Not `with_extension`: a name such as `v1.2` without an extension must stay whole.
    let stem = movie.file_stem().unwrap_or_default().to_string_lossy();
    movie.with_file_name(format!("{stem}.{extension}"))
}

/// Makes a title that every file system accepts, without spaces.
fn clean(title: &str) -> String {
    let safe: String = title
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let words = safe.split_whitespace().collect::<Vec<_>>().join("_");
    words.chars().take(LONGEST).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start() -> ZonedDateTime {
        "2026-12-25T14:03:11+07:00[Asia/Ho_Chi_Minh]".parse().unwrap()
    }

    /// Name of the folder of a recording, and of the files in it.
    fn name(folder: &Path, title: &str) -> String {
        let path = movie_path(folder, &start(), title);
        let name = path.file_stem().unwrap().to_str().unwrap();
        assert_eq!(path, folder.join(name).join(format!("{name}.mp4")));
        name.to_owned()
    }

    #[test]
    fn names_are_readable_and_safe() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(name(dir.path(), "Zoom"), "2026-12-25_14.03_Zoom");
        assert_eq!(name(dir.path(), " Họp: a/b\n*x* "), "2026-12-25_14.03_Họp_a_b_x");
        assert_eq!(name(dir.path(), "Google Chrome"), "2026-12-25_14.03_Google_Chrome");
        assert_eq!(name(dir.path(), ""), "2026-12-25_14.03");
        assert_eq!(name(dir.path(), ".."), "2026-12-25_14.03_..", "stays in the folder");
        assert_eq!(name(dir.path(), &"ă".repeat(500)).chars().count(), 17 + 60);
    }

    #[test]
    fn nothing_is_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("2026-12-25_14.03_Zoom")).unwrap();
        assert_eq!(name(dir.path(), "Zoom"), "2026-12-25_14.03_Zoom_2");
        std::fs::create_dir(dir.path().join("2026-12-25_14.03_Zoom_2")).unwrap();
        assert_eq!(name(dir.path(), "Zoom"), "2026-12-25_14.03_Zoom_3");
    }

    #[test]
    fn transcripts_are_next_to_the_movie() {
        let movie = Path::new("/a/2026-12-25 14.03 Zoom.mp4");
        assert_eq!(beside(movie, "srt"), Path::new("/a/2026-12-25 14.03 Zoom.srt"));
        assert_eq!(beside(Path::new("/a/talk.v2.mp3"), "md"), Path::new("/a/talk.v2.md"));
    }
}

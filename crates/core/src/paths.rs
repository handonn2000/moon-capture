//! Where the program keeps its own files.

use std::{env, path::PathBuf};

/// The folder for settings, speech models and unfinished recordings. `None` if the user has no
/// home folder.
///
/// This is `~/Library/Application Support/MoonCapture` on a Mac. Other systems follow the XDG
/// rules, so that the transcriber can be developed there.
#[must_use]
pub fn data_dir() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        return Some(env::home_dir()?.join("Library/Application Support/MoonCapture"));
    }
    let data = env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|path| path.is_absolute());
    let data = data.or_else(|| Some(env::home_dir()?.join(".local/share")))?;
    Some(data.join("mooncapture"))
}

/// The folder for recordings, if the user has not chosen one. `None` if the user has no home
/// folder.
#[must_use]
pub fn movies_dir() -> Option<PathBuf> {
    let folder = if cfg!(target_os = "macos") { "Movies" } else { "Videos" };
    Some(env::home_dir()?.join(folder).join("MoonCapture"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_belongs_to_this_program() {
        let dir = data_dir().unwrap();
        assert!(dir.is_absolute());
        assert_eq!(dir.file_name().unwrap().to_ascii_lowercase(), "mooncapture");
    }
}

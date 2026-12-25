//! Log files, for the case that something does not work.
//!
//! They never contain what was said, or titles of windows.

use std::{fs, panic, path::Path, sync::Mutex};

use mooncapture_core::files::append_private;
use tracing_subscriber::filter::LevelFilter;

/// A file that is larger than this begins anew when the app starts.
const LARGEST: u64 = 1 << 20;

/// Writes everything that is logged to a file.
pub(super) fn start(file: &Path) {
    make_room(file);
    // Without a log, the app still works.
    let Ok(file) = append_private(file) else { return };
    tracing_subscriber::fmt()
        .with_max_level(LevelFilter::INFO)
        .with_ansi(false)
        .with_writer(Mutex::new(file))
        .init();
    let usual = panic::take_hook();
    panic::set_hook(Box::new(move |panic| {
        tracing::error!("{panic}");
        usual(panic);
    }));
}

/// Keeps the last file when it has become too large.
pub(super) fn make_room(file: &Path) {
    if fs::metadata(file).is_ok_and(|file| file.len() > LARGEST) {
        // If this fails, the file grows a little more.
        let _ = fs::rename(file, file.with_extension("old.log"));
    }
}

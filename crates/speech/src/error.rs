use std::{
    io,
    path::{Path, PathBuf},
};

use mooncapture_core::session::SessionError;
use thiserror::Error;

use crate::engine::EngineError;

/// Why a transcript cannot be written.
#[derive(Debug, Error)]
pub enum TranscribeError {
    /// The session folder cannot be used.
    #[error(transparent)]
    Session(#[from] SessionError),
    /// The speech library failed. Trying again may help.
    #[error("speech recognition failed: {0}")]
    Engine(#[from] EngineError),
    /// A file cannot be read or written.
    #[error("{path}: {source}")]
    File {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        source: io::Error,
    },
}

/// Adds the name of a file to its errors.
pub(crate) fn at(path: &Path) -> impl FnOnce(io::Error) -> TranscribeError {
    move |source| TranscribeError::File { path: path.to_owned(), source }
}

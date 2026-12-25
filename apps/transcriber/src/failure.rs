use std::{io, path::PathBuf};

use mooncapture_core::{
    event::{Event, Reason},
    session::{Role, SessionError},
    settings::Model,
};
use mooncapture_speech::{DecodeError, EngineError, ModelError, TranscribeError};
use thiserror::Error;

/// Why a command failed.
#[derive(Debug, Error)]
pub(crate) enum Failure {
    #[error("the speech model is not here. Download it with `models pull {}`", .0.id())]
    ModelMissing(Model),
    #[error("this version does not know the speech model {0:?}")]
    UnknownModel(String),
    #[error("{0} exists. Use --force to replace it")]
    Exists(PathBuf),
    #[error("{0}: {1}")]
    File(PathBuf, io::Error),
    #[error("{0}: {1}")]
    Decode(PathBuf, DecodeError),
    #[error("there is no home folder. Name a folder with --data-dir")]
    NoHome,
    #[error(transparent)]
    Transcribe(#[from] TranscribeError),
    #[error(transparent)]
    Model(#[from] ModelError),
}

impl Failure {
    pub(crate) fn reason(&self) -> Reason {
        match self {
            Self::ModelMissing(_) => Reason::ModelMissing,
            Self::Transcribe(TranscribeError::Session(SessionError::Busy(Role::Transcriber)))
            | Self::Model(ModelError::Busy) => Reason::Busy,
            Self::Model(ModelError::Connection(_)) => Reason::Offline,
            _ => Reason::Other,
        }
    }

    pub(crate) fn event(&self) -> Event {
        Event::Failed { reason: self.reason(), message: self.to_string() }
    }
}

impl From<SessionError> for Failure {
    fn from(error: SessionError) -> Self {
        Self::Transcribe(error.into())
    }
}

impl From<EngineError> for Failure {
    fn from(error: EngineError) -> Self {
        Self::Transcribe(error.into())
    }
}

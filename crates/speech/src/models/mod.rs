//! The speech models on this machine.
//!
//! A file gets its final name only after its content was checked. A file with that name and
//! the right size is therefore complete, and need not be read again to know it.

mod catalog;
mod download;
#[cfg(test)]
mod tests;

use std::{
    fs::{self, File, TryLockError},
    io::{self, Read},
    path::{Path, PathBuf},
};

use mooncapture_core::{files::append_private, settings::Model};
use sha2::{Digest, Sha256};
use thiserror::Error;
use ureq::Agent;

use catalog::{Asset, Parts};

/// Where the models come from.
const HOST: &str = "https://huggingface.co";

/// Why a model cannot be downloaded, checked or removed.
#[derive(Debug, Error)]
pub enum ModelError {
    /// A file cannot be read or written.
    #[error("{path}: {source}")]
    File {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        source: io::Error,
    },
    /// The connection failed several times in a row. A later download continues from there.
    #[error("the connection failed: {0}")]
    Connection(String),
    /// The server does not give the file.
    #[error("the server answered with status {0}")]
    Refused(u16),
    /// The server sent something else. It was deleted.
    #[error("{0} has the wrong content")]
    WrongContent(String),
    /// Another process changes the models.
    #[error("another process downloads or removes models")]
    Busy,
}

/// What recognises speech: the files of one family of models.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recognizer<F> {
    /// Cohere Transcribe, one file for all languages.
    Cohere(F),
    /// tinyASR. Its files are packed with gzip.
    Tiny {
        /// Recognises Vietnamese.
        vietnamese: F,
        /// Recognises English.
        english: F,
        /// Tells speech from other sound, for tinyASR itself.
        detector: F,
    },
}

impl<F> Recognizer<F> {
    fn map<T>(self, f: impl Fn(F) -> T) -> Recognizer<T> {
        match self {
            Self::Cohere(model) => Recognizer::Cohere(f(model)),
            Self::Tiny { vietnamese, english, detector } => Recognizer::Tiny {
                vietnamese: f(vietnamese),
                english: f(english),
                detector: f(detector),
            },
        }
    }
}

/// The files of a complete model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelFiles {
    /// Recognises speech.
    pub recognizer: Recognizer<PathBuf>,
    /// Tells speech from other sound.
    pub detector: PathBuf,
    /// Predicts punctuation.
    pub punctuation: PathBuf,
    /// The words that the punctuation model knows.
    pub vocabulary: PathBuf,
}

/// A folder with speech models.
#[derive(Debug)]
pub struct Models {
    dir: PathBuf,
    host: String,
    agent: Agent,
}

impl Models {
    /// The models in `dir`, which need not exist yet.
    #[must_use]
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into(), host: HOST.into(), agent: download::agent() }
    }

    /// Bytes that a model takes on disk.
    #[must_use]
    pub fn size(model: Model) -> u64 {
        Parts::of(model).all().iter().map(|asset| asset.size).sum()
    }

    /// Bytes that are not downloaded yet. Zero if the model can be used.
    #[must_use]
    pub fn missing(&self, model: Model) -> u64 {
        let missing = Parts::of(model).all().into_iter().filter(|asset| !self.has(asset));
        missing.map(|asset| asset.size - length(&self.part(&asset)).min(asset.size)).sum()
    }

    /// The files of a model, if all of them are there.
    #[must_use]
    pub fn find(&self, model: Model) -> Option<ModelFiles> {
        let parts = Parts::of(model);
        parts.all().iter().all(|asset| self.has(asset)).then(|| ModelFiles {
            recognizer: parts.recognizer.map(|asset| self.path(&asset)),
            detector: self.path(&parts.detector),
            punctuation: self.path(&parts.punctuation),
            vocabulary: self.path(&parts.vocabulary),
        })
    }

    /// Downloads what is missing. Reports the bytes that are there and the bytes that the
    /// model needs, a few times per second.
    ///
    /// # Errors
    ///
    /// Fails if the server or the disk does. What was downloaded is kept for the next time.
    pub fn pull(&self, model: Model, report: &mut dyn FnMut(u64, u64)) -> Result<(), ModelError> {
        let _lock = self.lock()?;
        let total = Self::size(model);
        let mut done = 0;
        for asset in Parts::of(model).all() {
            self.get(&asset, &mut |bytes| report(done + bytes, total))?;
            done += asset.size;
        }
        report(total, total);
        Ok(())
    }

    /// Reads a model completely and deletes files with wrong content. Returns their names.
    ///
    /// # Errors
    ///
    /// Fails if a file cannot be read or deleted.
    pub fn verify(&self, model: Model) -> Result<Vec<String>, ModelError> {
        let _lock = self.lock()?;
        let mut damaged = Vec::new();
        for asset in Parts::of(model).all() {
            let path = self.path(&asset);
            if path.exists() && !is_right(&path, &asset)? {
                fs::remove_file(&path).map_err(at(&path))?;
                damaged.push(asset.file.to_owned());
            }
        }
        Ok(damaged)
    }

    /// Deletes a model, except for files that another complete model needs.
    ///
    /// # Errors
    ///
    /// Fails if a file cannot be deleted.
    pub fn remove(&self, model: Model) -> Result<(), ModelError> {
        let _lock = self.lock()?;
        let others = Model::ALL.into_iter().filter(|m| *m != model && self.find(*m).is_some());
        let needed: Vec<Asset> = others.flat_map(|m| Parts::of(m).all()).collect();
        for asset in Parts::of(model).all().iter().filter(|asset| !needed.contains(asset)) {
            for path in [self.path(asset), self.part(asset)] {
                match fs::remove_file(&path) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(at(&path)(e)),
                    _ => {}
                }
            }
        }
        Ok(())
    }

    fn get(&self, asset: &Asset, report: &mut dyn FnMut(u64)) -> Result<(), ModelError> {
        if self.has(asset) {
            return Ok(());
        }
        let (part, path) = (self.part(asset), self.path(asset));
        download::fetch(&self.agent, &asset.url(&self.host), &part, asset.size, report)?;
        if !is_right(&part, asset)? {
            fs::remove_file(&part).map_err(at(&part))?;
            return Err(ModelError::WrongContent(asset.file.to_owned()));
        }
        File::open(&part).and_then(|file| file.sync_all()).map_err(at(&part))?;
        fs::rename(&part, &path).map_err(at(&path))
    }

    fn has(&self, asset: &Asset) -> bool {
        length(&self.path(asset)) == asset.size
    }

    fn path(&self, asset: &Asset) -> PathBuf {
        self.dir.join(asset.name())
    }

    fn part(&self, asset: &Asset) -> PathBuf {
        self.dir.join(asset.name() + ".part")
    }

    /// Keeps other processes from changing the folder.
    fn lock(&self) -> Result<File, ModelError> {
        fs::create_dir_all(&self.dir).map_err(at(&self.dir))?;
        let path = self.dir.join("models.lock");
        let file = append_private(&path).map_err(at(&path))?;
        match file.try_lock() {
            Ok(()) => Ok(file),
            Err(TryLockError::WouldBlock) => Err(ModelError::Busy),
            Err(TryLockError::Error(e)) => Err(at(&path)(e)),
        }
    }
}

/// Length of a file, zero if there is none.
fn length(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |file| file.len())
}

fn is_right(path: &Path, asset: &Asset) -> Result<bool, ModelError> {
    let mut file = File::open(path).map_err(at(path))?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => hash.update(&buffer[..count]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(at(path)(e)),
        }
    }
    let hex: String = hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(hex == asset.sha256)
}

fn at(path: &Path) -> impl FnOnce(io::Error) -> ModelError {
    move |source| ModelError::File { path: path.to_owned(), source }
}

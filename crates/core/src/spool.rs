//! Sound files that grow while they are read.

use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
};

use crate::files::append_private;

const BYTES: usize = size_of::<i16>();

/// Appends 16-bit samples to a sound file.
#[derive(Debug)]
pub struct SpoolWriter {
    file: File,
    buffer: Vec<u8>,
}

impl SpoolWriter {
    /// Creates the file.
    ///
    /// # Errors
    ///
    /// Fails if the file cannot be created.
    pub fn create(path: &Path) -> io::Result<Self> {
        let file = append_private(path)?;
        file.set_len(0)?;
        Ok(Self { file, buffer: Vec::new() })
    }

    /// Adds samples to the end.
    ///
    /// # Errors
    ///
    /// Fails if the disk is full or gone.
    pub fn push(&mut self, samples: &[i16]) -> io::Result<()> {
        self.buffer.clear();
        self.buffer.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
        self.file.write_all(&self.buffer)
    }
}

/// Reads a sound file that may still grow.
#[derive(Debug)]
pub struct SpoolReader {
    file: File,
}

impl SpoolReader {
    /// Opens the file.
    ///
    /// # Errors
    ///
    /// Fails if the file does not exist.
    pub fn open(path: &Path) -> io::Result<Self> {
        Ok(Self { file: File::open(path)? })
    }

    /// Number of samples that are there now.
    ///
    /// # Errors
    ///
    /// Fails if the file is gone.
    pub fn len(&self) -> io::Result<u64> {
        Ok(self.file.metadata()?.len() / BYTES as u64)
    }

    /// Whether there is no sample yet.
    ///
    /// # Errors
    ///
    /// Fails if the file is gone.
    pub fn is_empty(&self) -> io::Result<bool> {
        Ok(self.len()? == 0)
    }

    /// Reads up to `count` samples from sample `from` on, as float from -1 to 1. Returns fewer
    /// if the file ends before that.
    ///
    /// # Errors
    ///
    /// Fails if the file cannot be read.
    pub fn read(&mut self, from: u64, count: usize) -> io::Result<Vec<f32>> {
        self.file.seek(SeekFrom::Start(from * BYTES as u64))?;
        let mut bytes = Vec::with_capacity(count * BYTES);
        (&mut self.file).take((count * BYTES) as u64).read_to_end(&mut bytes)?;
        let (samples, _) = bytes.as_chunks::<BYTES>();
        Ok(samples.iter().map(|s| f32::from(i16::from_le_bytes(*s)) / 32_768.0).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reader_follows_the_writer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.pcm");
        assert!(SpoolReader::open(&path).is_err());
        let mut w = SpoolWriter::create(&path).unwrap();
        let mut r = SpoolReader::open(&path).unwrap();
        assert!(r.is_empty().unwrap());
        w.push(&[0, 16_384, -32_768]).unwrap();
        assert_eq!(r.len().unwrap(), 3);
        assert_eq!(r.read(1, 10).unwrap(), [0.5, -1.0]);
        w.push(&[8_192]).unwrap();
        assert_eq!(r.read(3, 1).unwrap(), [0.25]);
        assert!(r.read(4, 5).unwrap().is_empty());
    }

    #[test]
    fn half_a_sample_at_the_end_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.pcm");
        std::fs::write(&path, [0, 64, 7]).unwrap();
        let mut r = SpoolReader::open(&path).unwrap();
        assert_eq!(r.len().unwrap(), 1);
        assert_eq!(r.read(0, 5).unwrap(), [0.5]);
    }
}

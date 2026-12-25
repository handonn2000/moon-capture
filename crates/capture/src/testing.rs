//! Reads movies back, for tests.

use std::{path::Path, ptr, slice};

use objc2::{AnyThread, rc::Retained, runtime::AnyObject};
use objc2_av_foundation::{
    AVAssetReader, AVAssetReaderStatus, AVAssetReaderTrackOutput, AVAssetTrack, AVMediaType,
    AVMediaTypeVideo, AVURLAsset,
};
use objc2_avf_audio::{
    AVFormatIDKey, AVLinearPCMBitDepthKey, AVLinearPCMIsBigEndianKey, AVLinearPCMIsFloatKey,
    AVLinearPCMIsNonInterleaved,
};
use objc2_core_audio_types::kAudioFormatLinearPCM;
use objc2_core_foundation::CFString;
use objc2_core_video::{
    CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight,
    CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
    CVPixelBufferUnlockBaseAddress, kCVPixelBufferPixelFormatTypeKey, kCVPixelFormatType_32BGRA,
};
use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};

use crate::{
    permission::sound,
    sample::{Picture, Sample},
};

/// What is in a movie.
pub(crate) struct Probe {
    /// Length in seconds.
    pub(crate) length: f64,
    /// Width and height.
    pub(crate) size: (f64, f64),
    pub(crate) pictures: Vec<Shown>,
    pub(crate) sounds: Vec<SoundTrack>,
}

/// A picture of a movie.
pub(crate) struct Shown {
    /// When it is shown, in seconds.
    pub(crate) at: f64,
    /// Blue, green, red and alpha in the middle.
    pub(crate) colour: [u8; 4],
}

impl std::fmt::Debug for Probe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Probe")
            .field("length", &self.length)
            .field("size", &self.size)
            .field("pictures", &self.pictures.len())
            .field("first", &self.pictures.first().map(|picture| picture.at))
            .field("last", &self.pictures.last().map(|picture| picture.at))
            .field("sounds", &self.sounds)
            .finish()
    }
}

/// Samples of a channel for which the highest one is kept. This is 10 ms.
const STEP: usize = 480;

/// A sound track. The samples themselves would take gigabytes for a long movie.
pub(crate) struct SoundTrack {
    /// Whether players play it.
    pub(crate) enabled: bool,
    pub(crate) channels: usize,
    /// Samples of a channel.
    frames: usize,
    /// The highest peak in every 10 ms.
    peaks: Vec<f32>,
}

impl std::fmt::Debug for SoundTrack {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SoundTrack")
            .field("enabled", &self.enabled)
            .field("channels", &self.channels)
            .field("length", &self.length())
            .field("loudest", &self.loudest(0.0, f64::INFINITY))
            .finish()
    }
}

impl SoundTrack {
    /// Length in seconds.
    pub(crate) fn length(&self) -> f64 {
        self.frames as f64 / 48_000.0
    }

    /// The highest peak between two moments.
    pub(crate) fn loudest(&self, from: f64, to: f64) -> f32 {
        let at = |seconds: f64| ((seconds * 100.0) as usize).min(self.peaks.len());
        self.peaks[at(from)..at(to)].iter().copied().fold(0.0, f32::max)
    }

    /// The first moment after `from` with a peak above this.
    pub(crate) fn first_above(&self, limit: f32, from: f64) -> Option<f64> {
        let from = ((from * 100.0) as usize).min(self.peaks.len());
        let found = self.peaks[from..].iter().position(|peak| *peak > limit)?;
        Some((from + found) as f64 / 100.0)
    }

    fn add(&mut self, channels: usize, samples: &[f32]) {
        self.channels = channels;
        for frame in samples.chunks_exact(channels) {
            if self.frames.is_multiple_of(STEP) {
                self.peaks.push(0.0);
            }
            self.frames += 1;
            if let Some(peak) = self.peaks.last_mut() {
                *peak = frame.iter().fold(*peak, |peak, sample| peak.max(sample.abs()));
            }
        }
    }
}

/// Reads a whole movie, and with it checks that it can be played.
pub(crate) fn probe(path: &Path) -> Probe {
    let url = NSURL::from_file_path(path).expect("a path");
    // SAFETY: only reads. The kinds of media are constants of AVFoundation.
    unsafe {
        let asset = AVURLAsset::URLAssetWithURL_options(&url, None);
        let video = tracks(&asset, AVMediaTypeVideo.expect("a constant"));
        let video = video.first().expect("a picture track");
        // Only a decoder gives the times at which players show the pictures.
        let format: &NSString =
            &*ptr::from_ref::<CFString>(kCVPixelBufferPixelFormatTypeKey).cast::<NSString>();
        let settings =
            NSDictionary::from_retained_objects(&[format], &[number(kCVPixelFormatType_32BGRA)]);
        let mut pictures = Vec::new();
        read(&asset, video, &settings, |sample| {
            let at = sample.time().expect("a time").0 as f64 / 1e9;
            pictures.push(Shown { at, colour: colour(&sample.picture().expect("a picture")) });
        });

        let keys: [&NSString; 5] = [
            AVFormatIDKey.expect("a constant"),
            AVLinearPCMBitDepthKey.expect("a constant"),
            AVLinearPCMIsFloatKey.expect("a constant"),
            AVLinearPCMIsBigEndianKey.expect("a constant"),
            AVLinearPCMIsNonInterleaved.expect("a constant"),
        ];
        let values = [number(kAudioFormatLinearPCM), number(32), number(1), number(0), number(0)];
        let settings = NSDictionary::from_retained_objects(&keys, &values);
        let sounds = tracks(&asset, sound()).into_iter().map(|track| {
            let enabled = track.isEnabled();
            let mut result = SoundTrack { enabled, channels: 0, frames: 0, peaks: Vec::new() };
            read(&asset, &track, &settings, |sample| {
                let sound = sample.sound().expect("samples");
                assert_eq!(sound.rate, 48_000);
                result.add(sound.channels, &sound.samples);
            });
            result
        });
        let size = video.naturalSize();
        Probe {
            length: asset.duration().seconds(),
            size: (size.width, size.height),
            pictures,
            sounds: sounds.collect(),
        }
    }
}

#[allow(deprecated, reason = "the new functions answer later, which a test does not need")]
fn tracks(asset: &AVURLAsset, kind: &AVMediaType) -> Vec<Retained<AVAssetTrack>> {
    // SAFETY: only reads.
    unsafe { asset.tracksWithMediaType(kind) }.to_vec()
}

fn read(
    asset: &AVURLAsset,
    track: &AVAssetTrack,
    settings: &NSDictionary<NSString, AnyObject>,
    mut take: impl FnMut(Sample),
) {
    // SAFETY: reader and output are new, and used by nobody else.
    unsafe {
        let reader = AVAssetReader::initWithAsset_error(AVAssetReader::alloc(), asset)
            .expect("a movie that can be read");
        let output = AVAssetReaderTrackOutput::initWithTrack_outputSettings(
            AVAssetReaderTrackOutput::alloc(),
            track,
            Some(settings),
        );
        assert!(reader.canAddOutput(&output));
        reader.addOutput(&output);
        assert!(reader.startReading(), "{:?}", reader.error());
        while let Some(buffer) = output.copyNextSampleBuffer() {
            if buffer.num_samples() > 0 {
                take(Sample::new(&buffer));
            }
        }
        assert_eq!(reader.status(), AVAssetReaderStatus::Completed, "{:?}", reader.error());
    }
}

fn number(value: u32) -> Retained<AnyObject> {
    Retained::into_super(Retained::into_super(Retained::into_super(NSNumber::new_u32(value))))
}

/// The pixel in the middle.
fn colour(picture: &Picture) -> [u8; 4] {
    let buffer = picture.pixels();
    let flags = CVPixelBufferLockFlags::ReadOnly;
    // SAFETY: the buffer is locked while we read four bytes in the middle of it. The reader was
    // asked for pixels of four bytes.
    unsafe {
        assert_eq!(CVPixelBufferLockBaseAddress(buffer, flags), 0);
        let (x, y) = (CVPixelBufferGetWidth(buffer) / 2, CVPixelBufferGetHeight(buffer) / 2);
        let at = y * CVPixelBufferGetBytesPerRow(buffer) + x * 4;
        let pixel = CVPixelBufferGetBaseAddress(buffer).cast::<u8>().add(at);
        let colour = slice::from_raw_parts(pixel, 4).try_into().expect("four bytes");
        CVPixelBufferUnlockBaseAddress(buffer, flags);
        colour
    }
}

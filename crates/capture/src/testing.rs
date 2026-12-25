//! Reads movies back, for tests.

use std::path::Path;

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
use objc2_core_media::CMSampleBuffer;
use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};

use crate::{permission::sound, sample::Sample};

/// What is in a movie.
#[derive(Debug)]
pub(crate) struct Probe {
    /// Length in seconds.
    pub(crate) length: f64,
    /// Width and height.
    pub(crate) size: (f64, f64),
    /// When each picture is shown, in seconds.
    pub(crate) pictures: Vec<f64>,
    pub(crate) sounds: Vec<SoundTrack>,
}

/// A sound track.
pub(crate) struct SoundTrack {
    /// Whether players play it.
    pub(crate) enabled: bool,
    pub(crate) channels: usize,
    /// Interleaved samples at 48 kHz.
    pub(crate) samples: Vec<f32>,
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
        self.samples.len() as f64 / self.channels as f64 / 48_000.0
    }

    /// The highest peak between two moments.
    pub(crate) fn loudest(&self, from: f64, to: f64) -> f32 {
        let at = |seconds: f64| {
            let frame = (seconds * 48_000.0) as usize;
            frame.saturating_mul(self.channels).min(self.samples.len())
        };
        self.samples[at(from)..at(to)].iter().fold(0.0, |peak, sample| peak.max(sample.abs()))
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
        let mut pictures = Vec::new();
        read(&asset, video, None, |sample, _| {
            pictures.push(sample.time().expect("a time").0 as f64 / 1e9);
        });
        // Encoders may store pictures in another order than they are shown.
        pictures.sort_by(f64::total_cmp);

        let number = |value: u32| -> Retained<AnyObject> {
            Retained::into_super(Retained::into_super(Retained::into_super(NSNumber::new_u32(
                value,
            ))))
        };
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
            let mut result =
                SoundTrack { enabled: track.isEnabled(), channels: 0, samples: Vec::new() };
            read(&asset, &track, Some(&settings), |sample, _| {
                let sound = sample.sound().expect("samples");
                assert_eq!(sound.rate, 48_000);
                result.channels = sound.channels;
                result.samples.extend(sound.samples);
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
    settings: Option<&NSDictionary<NSString, AnyObject>>,
    mut take: impl FnMut(Sample, &CMSampleBuffer),
) {
    // SAFETY: reader and output are new, and used by nobody else.
    unsafe {
        let reader = AVAssetReader::initWithAsset_error(AVAssetReader::alloc(), asset)
            .expect("a movie that can be read");
        let output = AVAssetReaderTrackOutput::initWithTrack_outputSettings(
            AVAssetReaderTrackOutput::alloc(),
            track,
            settings,
        );
        assert!(reader.canAddOutput(&output));
        reader.addOutput(&output);
        assert!(reader.startReading(), "{:?}", reader.error());
        while let Some(buffer) = output.copyNextSampleBuffer() {
            if buffer.num_samples() > 0 {
                take(Sample::new(&buffer), &buffer);
            }
        }
        assert_eq!(reader.status(), AVAssetReaderStatus::Completed, "{:?}", reader.error());
    }
}

//! Reads the sound of audio and video files.

use std::{ffi::OsStr, fs::File, io, path::Path};

use mooncapture_core::{
    audio::{AudioLane, SpeechTap},
    time::RecordingTime,
};
use symphonia::{
    core::{
        codecs::audio::AudioDecoderOptions,
        errors::Error,
        formats::{FormatOptions, TrackType, probe::Hint},
        io::{MediaSourceStream, MediaSourceStreamOptions},
        meta::MetadataOptions,
    },
    default,
};
use thiserror::Error as ThisError;

/// Why a file cannot be used.
#[derive(Debug, ThisError)]
pub enum DecodeError {
    /// The file cannot be read, or the sound cannot be written.
    #[error(transparent)]
    File(#[from] io::Error),
    /// There is no sound in it that we understand.
    #[error("no sound that this program understands")]
    NoSound,
    /// The content is damaged or has an unknown format.
    #[error("{0}")]
    Media(Error),
}

/// Passes the sound of the first audio track on, as 16 kHz mono. A file that ends too early,
/// such as a recording that was cut off by a crash, is used as far as it goes.
///
/// # Errors
///
/// Fails if the file has no usable sound, or if `write` fails.
pub fn decode(
    path: &Path,
    write: &mut dyn FnMut(&[i16]) -> io::Result<()>,
) -> Result<(), DecodeError> {
    let file = File::open(path)?;
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(OsStr::to_str) {
        hint.with_extension(extension);
    }
    let stream = MediaSourceStream::new(Box::new(file), MediaSourceStreamOptions::default());
    let mut media = default::get_probe()
        .probe(&hint, stream, FormatOptions::default(), MetadataOptions::default())
        .map_err(DecodeError::Media)?;
    let track = media.default_track(TrackType::Audio).ok_or(DecodeError::NoSound)?;
    let (id, time_base) = (track.id, track.time_base);
    let codec = track.codec_params.as_ref().and_then(|c| c.audio()).ok_or(DecodeError::NoSound)?;
    let mut decoder = default::get_codecs()
        .make_audio_decoder(codec, &AudioDecoderOptions::default())
        .map_err(DecodeError::Media)?;

    let (mut lane, mut tap) = (AudioLane::new(1), SpeechTap::new(1));
    let mut samples: Vec<f32> = Vec::new();
    loop {
        let packet = match media.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(Error::IoError(e)) if e.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(DecodeError::Media(e)),
        };
        if packet.track_id != id {
            continue;
        }
        let sound = match decoder.decode(&packet) {
            Ok(sound) => sound,
            // One damaged packet. The lane fills its place with silence.
            Err(Error::DecodeError(_) | Error::IoError(_)) => continue,
            Err(e) => return Err(DecodeError::Media(e)),
        };
        let time = time_base.and_then(|base| base.calc_time(packet.pts));
        let at = time.map_or(lane.position(), |time| {
            RecordingTime(time.as_nanos().try_into().unwrap_or(i64::MAX))
        });
        let (rate, channels) = (sound.spec().rate(), sound.spec().channels().count());
        sound.copy_to_vec_interleaved(&mut samples);
        write(&tap.push(&lane.push(at, rate, channels, &samples)))?;
    }
    let end = lane.position();
    write(&tap.push(&lane.finish(end)))?;
    write(&tap.finish())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::*;

    /// A WAV file with a 440 Hz tone in both channels.
    fn tone(path: &Path, rate: u32, seconds: u32) {
        let sample = |i: u32| ((TAU * 440.0 * i as f32 / rate as f32).sin() * 16_000.0) as i16;
        let sound: Vec<u8> =
            (0..rate * seconds).flat_map(|i| [sample(i); 2]).flat_map(i16::to_le_bytes).collect();
        let size = sound.len() as u32;
        let mut file = Vec::new();
        file.extend(b"RIFF");
        file.extend((36 + size).to_le_bytes());
        file.extend(b"WAVEfmt ");
        file.extend(16_u32.to_le_bytes());
        file.extend([1, 0, 2, 0]);
        file.extend(rate.to_le_bytes());
        file.extend((rate * 4).to_le_bytes());
        file.extend([4, 0, 16, 0]);
        file.extend(b"data");
        file.extend(size.to_le_bytes());
        file.extend(sound);
        std::fs::write(path, file).unwrap();
    }

    fn sound(path: &Path) -> Result<Vec<i16>, DecodeError> {
        let mut sound = Vec::new();
        decode(path, &mut |s| {
            sound.extend_from_slice(s);
            Ok(())
        })?;
        Ok(sound)
    }

    #[test]
    fn makes_16_khz_mono() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wav");
        tone(&path, 44_100, 2);
        let sound = sound(&path).unwrap();
        assert!(sound.len().abs_diff(32_000) <= 1, "{}", sound.len());
        let middle = &sound[4_000..20_000];
        let rises = middle.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count();
        assert!((439..=441).contains(&rises), "{rises} waves in a second");
        assert!(middle.iter().max().unwrap().abs_diff(16_000) < 200);
    }

    #[test]
    fn a_file_that_was_cut_off_is_used_as_far_as_it_goes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wav");
        tone(&path, 16_000, 2);
        let whole = std::fs::read(&path).unwrap();
        std::fs::write(&path, &whole[..whole.len() / 2]).unwrap();
        let length = sound(&path).unwrap().len();
        assert!((14_000..=16_000).contains(&length), "{length}");
    }

    #[test]
    fn other_files_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mp4");
        assert!(matches!(sound(&path), Err(DecodeError::File(_))));
        std::fs::write(&path, "not a movie").unwrap();
        assert!(matches!(sound(&path), Err(DecodeError::Media(_))));
    }

    #[test]
    fn a_full_disk_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wav");
        tone(&path, 16_000, 1);
        let full = &mut |_: &[i16]| Err(io::ErrorKind::StorageFull.into());
        assert!(matches!(decode(&path, full), Err(DecodeError::File(_))));
    }
}

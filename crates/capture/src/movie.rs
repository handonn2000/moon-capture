//! The movie file.

use std::{
    ffi::c_void,
    fs,
    path::{Path, PathBuf},
    ptr::{self, NonNull},
    time::Duration,
};

use mooncapture_core::{
    assembler::{Piece, Track},
    audio::OUTPUT_RATE,
    recording::CaptureError,
    settings::Codec,
    time::RecordingTime,
    video::PixelSize,
};
use objc2::{AnyThread, Message, rc::Retained, runtime::AnyObject};
use objc2_av_foundation::{
    AVAssetWriter, AVAssetWriterInput, AVAssetWriterInputPixelBufferAdaptor, AVAssetWriterStatus,
    AVFileTypeMPEG4, AVMediaType, AVMediaTypeAudio, AVMediaTypeVideo, AVVideoAverageBitRateKey,
    AVVideoCodecKey, AVVideoCodecTypeH264, AVVideoCodecTypeHEVC, AVVideoColorPrimaries_ITU_R_709_2,
    AVVideoColorPrimariesKey, AVVideoColorPropertiesKey, AVVideoCompressionPropertiesKey,
    AVVideoExpectedSourceFrameRateKey, AVVideoHeightKey, AVVideoMaxKeyFrameIntervalDurationKey,
    AVVideoTransferFunction_ITU_R_709_2, AVVideoTransferFunctionKey, AVVideoWidthKey,
    AVVideoYCbCrMatrix_ITU_R_709_2, AVVideoYCbCrMatrixKey,
};
use objc2_avf_audio::{AVEncoderBitRateKey, AVFormatIDKey, AVNumberOfChannelsKey, AVSampleRateKey};
use objc2_core_audio_types::{
    AudioStreamBasicDescription, kAudioFormatFlagIsFloat, kAudioFormatFlagIsPacked,
    kAudioFormatLinearPCM, kAudioFormatMPEG4AAC,
};
use objc2_core_foundation::CFRetained;
use objc2_core_media::{
    CMAudioFormatDescriptionCreate, CMAudioSampleBufferCreateReadyWithPacketDescriptions,
    CMBlockBuffer, CMFormatDescription, CMSampleBuffer, kCMBlockBufferAssureMemoryNowFlag,
};
use objc2_core_video::{
    kCVPixelBufferHeightKey, kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey,
    kCVPixelFormatType_32BGRA,
};
use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};

use crate::{
    error::{check, failure},
    sample::Picture,
    system::{created, media_time, wait},
};

/// A key and its value in the settings of an encoder.
type Setting = (&'static NSString, Retained<AnyObject>);

/// Every frame rate that we use divides this number.
const VIDEO_TIMESCALE: u32 = 600;

/// How the picture is encoded.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Video {
    pub(crate) size: PixelSize,
    pub(crate) frame_rate: u32,
    pub(crate) codec: Codec,
    pub(crate) bit_rate: u32,
}

/// An MP4 file that is being written.
///
/// What is on disk can be played at any time: the file is written in fragments of ten seconds.
/// Not for use on several threads.
pub(crate) struct Movie {
    path: PathBuf,
    writer: Retained<AVAssetWriter>,
    pictures: Retained<AVAssetWriterInput>,
    adaptor: Retained<AVAssetWriterInputPixelBufferAdaptor>,
    frame_rate: u32,
    sounds: Vec<SoundTrack>,
}

struct SoundTrack {
    track: Track,
    input: Retained<AVAssetWriterInput>,
    format: CFRetained<CMFormatDescription>,
}

impl Movie {
    /// Creates the file and its folder. The first sound track is the one that players play.
    pub(crate) fn create(
        path: &Path,
        video: Video,
        tracks: &[Track],
    ) -> Result<Self, CaptureError> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(|error| CaptureError::File(error.to_string()))?;
        }
        let url = NSURL::from_file_path(path)
            .ok_or_else(|| CaptureError::File("the path is not valid".into()))?;
        // SAFETY: MPEG-4 is one of the file types that the writer knows.
        let writer = unsafe {
            AVAssetWriter::assetWriterWithURL_fileType_error(
                &url,
                AVFileTypeMPEG4.expect("exists since macOS 10.7"),
            )
        }
        .map_err(|error| failure("creating the movie", &error))?;
        // SAFETY: allowed until writing starts.
        unsafe {
            writer.setInitialMovieFragmentInterval(media_time(1, 1));
            writer.setMovieFragmentInterval(media_time(10, 1));
        }

        // SAFETY: a constant of AVFoundation.
        let kind = unsafe { AVMediaTypeVideo }.expect("exists since macOS 10.7");
        let pictures = add_input(&writer, kind, &video_settings(video))?;
        // SAFETY: the values are numbers, as the keys ask for. The input is new.
        let adaptor = unsafe {
            pictures.setMediaTimeScale(i32::try_from(VIDEO_TIMESCALE).unwrap_or(600));
            AVAssetWriterInputPixelBufferAdaptor::initWithAssetWriterInput_sourcePixelBufferAttributes(
                AVAssetWriterInputPixelBufferAdaptor::alloc(),
                &pictures,
                Some(&dictionary(&[
                    (as_ns(kCVPixelBufferPixelFormatTypeKey), number(kCVPixelFormatType_32BGRA)),
                    (as_ns(kCVPixelBufferWidthKey), number(video.size.width)),
                    (as_ns(kCVPixelBufferHeightKey), number(video.size.height)),
                ])),
            )
        };

        // SAFETY: a constant of AVFoundation.
        let kind = unsafe { AVMediaTypeAudio }.expect("exists since macOS 10.7");
        let mut sounds = Vec::new();
        for track in tracks {
            let input = add_input(&writer, kind, &sound_settings(*track))?;
            // SAFETY: allowed until writing starts.
            unsafe { input.setMarksOutputTrackAsEnabled(sounds.is_empty()) };
            sounds.push(SoundTrack { track: *track, input, format: sound_format(*track)? });
        }

        let movie = Self {
            path: path.to_path_buf(),
            writer,
            pictures,
            adaptor,
            frame_rate: video.frame_rate,
            sounds,
        };
        // SAFETY: all inputs were added, and this happens once. All times that follow are times
        // in the recording, so the movie starts at zero.
        unsafe {
            if !movie.writer.startWriting() {
                return Err(movie.failure("starting the movie"));
            }
            movie.writer.startSessionAtSourceTime(media_time(0, 1));
        }
        Ok(movie)
    }

    /// How fast such a file grows at most, when the picture changes all the time.
    pub(crate) fn bytes_per_second(video: Video, tracks: &[Track]) -> u64 {
        let sound: u32 = tracks.iter().map(|track| sound_bit_rate(*track)).sum();
        u64::from(video.bit_rate + sound) / 8
    }

    /// Whether the encoder can take a picture now.
    pub(crate) fn takes_picture(&self) -> bool {
        // SAFETY: only reads.
        self.is_writing() && unsafe { self.pictures.isReadyForMoreMediaData() }
    }

    /// Writes a picture into a slot. Only allowed when [`Self::takes_picture`] says so.
    pub(crate) fn add_picture(&self, slot: i64, picture: &Picture) -> Result<(), CaptureError> {
        let ticks = VIDEO_TIMESCALE / self.frame_rate.max(1);
        let at = media_time(slot * i64::from(ticks), VIDEO_TIMESCALE);
        // SAFETY: the caller has asked whether the input is ready, and slots only go up.
        if unsafe { self.adaptor.appendPixelBuffer_withPresentationTime(picture.pixels(), at) } {
            Ok(())
        } else {
            Err(self.failure("writing the picture"))
        }
    }

    /// Whether the encoder can take sound for a track now.
    pub(crate) fn takes_sound(&self, track: Track) -> bool {
        // SAFETY: only reads.
        let ready = |sound: &SoundTrack| unsafe { sound.input.isReadyForMoreMediaData() };
        self.is_writing() && self.sound(track).is_some_and(ready)
    }

    /// Writes a piece of sound. Only allowed when [`Self::takes_sound`] says so.
    pub(crate) fn add_sound(&self, track: Track, piece: &Piece) -> Result<(), CaptureError> {
        let Some(sound) = self.sound(track) else { return Ok(()) };
        let buffer = sound_buffer(&sound.format, piece, track.channels())?;
        // SAFETY: the caller has asked whether the input is ready, and pieces follow each other.
        if unsafe { sound.input.appendSampleBuffer(&buffer) } {
            Ok(())
        } else {
            Err(self.failure("writing the sound"))
        }
    }

    /// Says that no more pictures come, so that the sound does not wait for them.
    pub(crate) fn close_picture(&self) {
        if self.is_writing() {
            // SAFETY: the writer is writing. Nothing is added after this.
            unsafe { self.pictures.markAsFinished() };
        }
    }

    /// Says that a sound track is complete, so that the others do not wait for it.
    pub(crate) fn close_sound(&self, track: Track) {
        if let Some(sound) = self.sound(track).filter(|_| self.is_writing()) {
            // SAFETY: as above.
            unsafe { sound.input.markAsFinished() };
        }
    }

    /// Fails if the writer has given up, for example because the disk is full.
    pub(crate) fn check(&self) -> Result<(), CaptureError> {
        if self.is_writing() { Ok(()) } else { Err(self.failure("writing the movie")) }
    }

    /// Completes the file. All tracks end at `end`.
    pub(crate) fn finish(self, end: RecordingTime) -> Result<(), CaptureError> {
        self.check()?;
        // SAFETY: the writer is writing and all samples have been added.
        unsafe { self.writer.endSessionAtSourceTime(media_time(end.0, 1_000_000_000)) };
        wait("closing the movie", Duration::from_secs(60), |done| {
            let done = done.copy();
            let handler = block2::RcBlock::new(move || done.call((ptr::null_mut(),)));
            // SAFETY: as above. The handler only sends a message.
            unsafe { self.writer.finishWritingWithCompletionHandler(&handler) };
        })?;
        // SAFETY: only reads.
        if unsafe { self.writer.status() } == AVAssetWriterStatus::Completed {
            Ok(())
        } else {
            Err(self.failure("closing the movie"))
        }
    }

    /// Deletes the file.
    pub(crate) fn discard(self) {
        if self.is_writing() {
            // SAFETY: the writer is writing, and nobody adds anything after this.
            unsafe { self.writer.cancelWriting() };
        }
        let _ = fs::remove_file(&self.path);
        remove_folder(&self.path);
    }

    fn sound(&self, track: Track) -> Option<&SoundTrack> {
        self.sounds.iter().find(|sound| sound.track == track)
    }

    fn is_writing(&self) -> bool {
        // SAFETY: only reads.
        unsafe { self.writer.status() == AVAssetWriterStatus::Writing }
    }

    fn failure(&self, doing: &'static str) -> CaptureError {
        // SAFETY: only reads.
        match unsafe { self.writer.error() } {
            Some(error) => failure(doing, &error),
            None => CaptureError::NoAnswer(doing),
        }
    }
}

/// Adds an input to a writer that has not started.
/// Removes the folder of a movie that does not exist, unless there is something else in it.
pub(crate) fn remove_folder(movie: &Path) {
    if let Some(folder) = movie.parent() {
        let _ = fs::remove_dir(folder);
    }
}

fn add_input(
    writer: &AVAssetWriter,
    kind: &AVMediaType,
    settings: &NSDictionary<NSString, AnyObject>,
) -> Result<Retained<AVAssetWriterInput>, CaptureError> {
    let refused = CaptureError::NoAnswer("setting up an encoder");
    // SAFETY: every key has a value of the type that it asks for. The writer is asked first
    // whether it accepts settings and input, because it would throw an exception otherwise.
    unsafe {
        if !writer.canApplyOutputSettings_forMediaType(Some(settings), kind) {
            return Err(refused);
        }
        let input = AVAssetWriterInput::initWithMediaType_outputSettings(
            AVAssetWriterInput::alloc(),
            kind,
            Some(settings),
        );
        input.setExpectsMediaDataInRealTime(true);
        if !writer.canAddInput(&input) {
            return Err(refused);
        }
        writer.addInput(&input);
        Ok(input)
    }
}

fn video_settings(video: Video) -> Retained<NSDictionary<NSString, AnyObject>> {
    // SAFETY: constants of AVFoundation.
    unsafe {
        let codec = match video.codec {
            Codec::Hevc => AVVideoCodecTypeHEVC,
            Codec::H264 => AVVideoCodecTypeH264,
        };
        let compression = dictionary(&[
            (key(AVVideoAverageBitRateKey), number(video.bit_rate)),
            (key(AVVideoExpectedSourceFrameRateKey), number(video.frame_rate)),
            (key(AVVideoMaxKeyFrameIntervalDurationKey), number(4)),
        ]);
        let colour = dictionary(&[
            (key(AVVideoColorPrimariesKey), text(AVVideoColorPrimaries_ITU_R_709_2)),
            (key(AVVideoTransferFunctionKey), text(AVVideoTransferFunction_ITU_R_709_2)),
            (key(AVVideoYCbCrMatrixKey), text(AVVideoYCbCrMatrix_ITU_R_709_2)),
        ]);
        dictionary(&[
            (key(AVVideoCodecKey), text(codec)),
            (key(AVVideoWidthKey), number(video.size.width)),
            (key(AVVideoHeightKey), number(video.size.height)),
            (
                key(AVVideoCompressionPropertiesKey),
                Retained::into_super(Retained::into_super(compression)),
            ),
            (key(AVVideoColorPropertiesKey), Retained::into_super(Retained::into_super(colour))),
        ])
    }
}

fn sound_bit_rate(track: Track) -> u32 {
    match track {
        Track::Mix => 160_000,
        Track::Only(_) if track.channels() == 2 => 128_000,
        Track::Only(_) => 96_000,
    }
}

fn sound_settings(track: Track) -> Retained<NSDictionary<NSString, AnyObject>> {
    let channels = u32::try_from(track.channels()).unwrap_or(1);
    // SAFETY: constants of AVFoundation.
    unsafe {
        dictionary(&[
            (key(AVFormatIDKey), number(kAudioFormatMPEG4AAC)),
            (key(AVSampleRateKey), number(OUTPUT_RATE)),
            (key(AVNumberOfChannelsKey), number(channels)),
            (key(AVEncoderBitRateKey), number(sound_bit_rate(track))),
        ])
    }
}

/// Describes the samples of [`Piece`].
fn sound_format(track: Track) -> Result<CFRetained<CMFormatDescription>, CaptureError> {
    let channels = u32::try_from(track.channels()).unwrap_or(1);
    let mut description = AudioStreamBasicDescription {
        mSampleRate: f64::from(OUTPUT_RATE),
        mFormatID: kAudioFormatLinearPCM,
        mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked,
        mBytesPerPacket: 4 * channels,
        mFramesPerPacket: 1,
        mBytesPerFrame: 4 * channels,
        mChannelsPerFrame: channels,
        mBitsPerChannel: 32,
        mReserved: 0,
    };
    let mut format: *const CMFormatDescription = ptr::null();
    // SAFETY: the description is copied, and `format` receives an object that we own.
    unsafe {
        let status = CMAudioFormatDescriptionCreate(
            None,
            NonNull::from(&mut description),
            0,
            ptr::null(),
            0,
            ptr::null(),
            None,
            NonNull::from(&mut format),
        );
        created("describing the sound", status, format.cast_mut())
    }
}

/// Copies samples into a buffer that the writer takes.
fn sound_buffer(
    format: &CMFormatDescription,
    piece: &Piece,
    channels: usize,
) -> Result<CFRetained<CMSampleBuffer>, CaptureError> {
    const DOING: &str = "copying sound";
    let frames = piece.samples.len() / channels;
    let bytes = frames * channels * size_of::<f32>();
    let source = NonNull::from(piece.samples.as_slice()).cast::<c_void>();
    // SAFETY: the block is made with room for `bytes` bytes, and `source` has as many. Both
    // objects are ours after they were created.
    unsafe {
        let mut block = ptr::null_mut();
        let status = CMBlockBuffer::create_with_memory_block(
            None,
            ptr::null_mut(),
            bytes,
            None,
            ptr::null(),
            0,
            bytes,
            kCMBlockBufferAssureMemoryNowFlag,
            NonNull::from(&mut block),
        );
        let block = created(DOING, status, block)?;
        check(DOING, CMBlockBuffer::replace_data_bytes(source, &block, 0, bytes))?;
        let mut buffer = ptr::null_mut();
        let status = CMAudioSampleBufferCreateReadyWithPacketDescriptions(
            None,
            &block,
            format,
            isize::try_from(frames).unwrap_or(0),
            media_time(piece.start, OUTPUT_RATE),
            ptr::null(),
            NonNull::from(&mut buffer),
        );
        created(DOING, status, buffer)
    }
}

fn dictionary(settings: &[Setting]) -> Retained<NSDictionary<NSString, AnyObject>> {
    let keys: Vec<&NSString> = settings.iter().map(|(key, _)| *key).collect();
    let values: Vec<&AnyObject> = settings.iter().map(|(_, value)| &**value).collect();
    NSDictionary::from_slices(&keys, &values)
}

/// A key of AVFoundation. They are missing only on systems that are older than ours.
fn key(constant: Option<&'static NSString>) -> &'static NSString {
    constant.expect("exists since macOS 10.13")
}

fn text(constant: Option<&'static NSString>) -> Retained<AnyObject> {
    Retained::into_super(Retained::into_super(key(constant).retain()))
}

fn number(value: u32) -> Retained<AnyObject> {
    let number = NSNumber::new_u32(value);
    Retained::into_super(Retained::into_super(Retained::into_super(number)))
}

/// Text objects of Core Foundation and Foundation are the same.
fn as_ns(constant: &'static objc2_core_foundation::CFString) -> &'static NSString {
    constant.as_ref()
}

#[cfg(test)]
mod tests {
    use std::{thread, time::Instant};

    use mooncapture_core::session::Source;

    use super::*;
    use crate::testing::{Shown, probe};

    /// The two pictures of the test movie.
    const COLOURS: [[u8; 4]; 2] = [[200, 60, 40, 255], [40, 120, 200, 255]];

    /// Writes three seconds: pictures that change every slot, and a tone for each track.
    fn write(path: &Path, codec: Codec, tracks: &[(Track, f32)]) -> Result<(), CaptureError> {
        const SLOTS: i64 = 90;
        const FRAMES: i64 = 3 * OUTPUT_RATE as i64;
        let size = PixelSize { width: 640, height: 360 };
        let video = Video { size, frame_rate: 30, codec, bit_rate: 1_000_000 };
        let kinds: Vec<Track> = tracks.iter().map(|(track, _)| *track).collect();
        let movie = Movie::create(path, video, &kinds)?;
        let colours = [
            Picture::plain(size.width, size.height, COLOURS[0])?,
            Picture::plain(size.width, size.height, COLOURS[1])?,
        ];
        let (mut slot, mut written) = (0, vec![0; tracks.len()]);
        let limit = Instant::now() + Duration::from_secs(30);
        while slot < SLOTS || written.iter().any(|frames| *frames < FRAMES) {
            assert!(Instant::now() < limit, "stuck at {slot} {written:?}");
            movie.check()?;
            if slot < SLOTS && movie.takes_picture() {
                movie.add_picture(slot, &colours[usize::from(slot % 2 == 1)])?;
                slot += 1;
                if slot == SLOTS {
                    movie.close_picture();
                }
            }
            for ((track, loudness), start) in tracks.iter().zip(&mut written) {
                if *start < FRAMES && movie.takes_sound(*track) {
                    let samples = (*start..*start + 960).flat_map(|frame| {
                        let sample =
                            (frame as f32 * 440.0 / 48_000.0 * std::f32::consts::TAU).sin();
                        vec![sample * loudness; track.channels()]
                    });
                    movie
                        .add_sound(*track, &Piece { start: *start, samples: samples.collect() })?;
                    *start += 960;
                    if *start == FRAMES {
                        movie.close_sound(*track);
                    }
                }
            }
            thread::sleep(Duration::from_micros(200));
        }
        movie.finish(RecordingTime(3_000_000_000))
    }

    #[test]
    fn all_tracks_can_be_read_back() {
        let folder = tempfile::tempdir().unwrap();
        let tracks = [
            (Track::Mix, 0.5),
            (Track::Only(Source::System), 0.25),
            (Track::Only(Source::Microphone), 0.1),
        ];
        for codec in [Codec::H264, Codec::Hevc] {
            let path = folder.path().join(format!("{codec:?}.mp4"));
            write(&path, codec, &tracks).unwrap();
            let movie = probe(&path);
            println!("{codec:?}: {movie:?}");
            assert_eq!(movie.size, (640.0, 360.0));
            assert!((movie.length - 3.0).abs() < 0.03);
            assert_eq!(movie.pictures.len(), 90);
            for (slot, picture) in movie.pictures.iter().enumerate() {
                let Shown { at, colour } = picture;
                assert!((at - slot as f64 / 30.0).abs() < 1e-6, "slot {slot} at {at}");
                let wanted = COLOURS[slot % 2];
                let same = colour.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) < 16);
                assert!(same, "slot {slot} is {colour:?}, not {wanted:?}");
            }
            assert_eq!(movie.sounds.len(), 3);
            for (i, (sound, (track, loudness))) in movie.sounds.iter().zip(tracks).enumerate() {
                assert_eq!((sound.enabled, sound.channels), (i == 0, track.channels()));
                assert!((sound.length() - 3.0).abs() < 0.03, "{track:?}: {}", sound.length());
                let heard = sound.loudest(1.0, 2.0);
                assert!((heard / loudness - 1.0).abs() < 0.1, "{track:?}: {heard}");
            }
        }
    }

    #[test]
    fn nothing_is_left_of_a_movie_that_is_discarded() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("new/a.mp4");
        let size = PixelSize { width: 640, height: 360 };
        let video = Video { size, frame_rate: 30, codec: Codec::Hevc, bit_rate: 1_000_000 };
        Movie::create(&path, video, &[Track::Mix]).unwrap().discard();
        assert!(!folder.path().join("new").exists());
        // What the user has put there stays.
        let movie = Movie::create(&path, video, &[Track::Mix]).unwrap();
        fs::write(folder.path().join("new/notes.txt"), "").unwrap();
        movie.discard();
        assert!(!path.exists() && folder.path().join("new/notes.txt").exists());
        assert!(Movie::create(Path::new("/dev/null/a.mp4"), video, &[]).is_err());
    }
}

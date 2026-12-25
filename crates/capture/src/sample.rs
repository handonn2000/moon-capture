//! Buffers that macOS captured.

use std::{
    ptr::{self, NonNull},
    slice,
};

use mooncapture_core::{
    audio::{PcmError, PcmLayout},
    time::CaptureTime,
};
use objc2::rc::Retained;
use objc2_core_audio_types::{
    AudioBuffer, AudioBufferList, AudioStreamBasicDescription, kAudioFormatFlagIsAlignedHigh,
    kAudioFormatFlagIsBigEndian, kAudioFormatFlagIsFloat, kAudioFormatFlagIsNonInterleaved,
    kAudioFormatFlagIsPacked, kAudioFormatLinearPCM,
};
use objc2_core_foundation::CFRetained;
use objc2_core_media::{
    CMAudioFormatDescriptionGetStreamBasicDescription, CMSampleBuffer,
    kCMSampleBufferFlag_AudioBufferList_Assure16ByteAlignment,
};
use objc2_core_video::{CVPixelBuffer, CVPixelBufferCreate, kCVPixelFormatType_32BGRA};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};
use objc2_screen_capture_kit::{SCFrameStatus, SCStreamFrameInfoStatus};
use thiserror::Error;

use crate::{
    error::CaptureError,
    system::{capture_time, created},
};

/// Why the sound in a buffer cannot be used.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub(crate) enum SoundError {
    /// The layout does not fit the data, or we do not know it.
    #[error(transparent)]
    Pcm(#[from] PcmError),
    /// The buffer has no sound, or not as samples.
    #[error("the buffer has no samples")]
    NoSamples,
}

/// Sound from a buffer, as interleaved 32-bit float.
pub(crate) struct Samples {
    pub(crate) rate: u32,
    pub(crate) channels: usize,
    pub(crate) samples: Vec<f32>,
}

/// A buffer with a picture or with sound.
#[derive(Debug)]
pub(crate) struct Sample(CFRetained<CMSampleBuffer>);

// SAFETY: Core Media objects are counted atomically, and nobody changes a buffer after it was
// delivered.
unsafe impl Send for Sample {}

impl Sample {
    pub(crate) fn new(buffer: &CMSampleBuffer) -> Self {
        // SAFETY: a reference is never null and the object lives while we count it.
        Self(unsafe { CFRetained::retain(NonNull::from(buffer)) })
    }

    /// When it was captured.
    pub(crate) fn time(&self) -> Option<CaptureTime> {
        // SAFETY: only reads from a living buffer.
        capture_time(unsafe { self.0.presentation_time_stamp() })
    }

    /// Whether the buffer has a new picture. macOS also sends buffers to say that nothing
    /// changed, or that the content is hidden.
    pub(crate) fn has_picture(&self) -> bool {
        // SAFETY: the array belongs to the buffer. We only read from it.
        let Some(attachments) = (unsafe { self.0.sample_attachments_array(false) }) else {
            return false;
        };
        // SAFETY: arrays of Core Foundation and Foundation are the same objects. This one holds a
        // dictionary with text keys for each picture.
        let attachments =
            unsafe { &*ptr::from_ref(&*attachments).cast::<NSArray<NSDictionary<NSString>>>() };
        let Some(attachments) = attachments.firstObject() else { return false };
        // SAFETY: a constant of ScreenCaptureKit.
        let status = attachments.objectForKey(unsafe { SCStreamFrameInfoStatus });
        let status = status.and_then(|status| status.downcast::<NSNumber>().ok());
        status.is_some_and(|status: Retained<NSNumber>| {
            status.integerValue() == SCFrameStatus::Complete.0
        })
    }

    /// The picture.
    pub(crate) fn picture(&self) -> Option<Picture> {
        // SAFETY: only reads from a living buffer.
        unsafe { self.0.image_buffer() }.map(Picture)
    }

    /// The sound, whatever layout it has.
    pub(crate) fn sound(&self) -> Result<Samples, SoundError> {
        // SAFETY: only reads from a living buffer.
        let format = unsafe { self.0.format_description() }.ok_or(SoundError::NoSamples)?;
        // SAFETY: null, or a description that lives as long as `format`.
        let description =
            unsafe { CMAudioFormatDescriptionGetStreamBasicDescription(&format).as_ref() };
        let description = description.ok_or(SoundError::NoSamples)?;
        if description.mFormatID != kAudioFormatLinearPCM {
            return Err(SoundError::NoSamples);
        }
        // SAFETY: only reads from a living buffer.
        let frames = usize::try_from(unsafe { self.0.num_samples() }).unwrap_or(0);
        let layout = layout(description);
        let samples = self.with_planes(|planes| layout.decode(planes, frames))??;
        Ok(Samples { rate: layout.rate, channels: usize::from(layout.channels), samples })
    }

    /// Lends the bytes: one slice for each channel, or one for all.
    fn with_planes<T>(&self, use_them: impl FnOnce(&[&[u8]]) -> T) -> Result<T, SoundError> {
        let mut size = 0;
        // SAFETY: asks only for the size of the list. All other pointers may be null.
        unsafe {
            self.0.audio_buffer_list_with_retained_block_buffer(
                &mut size,
                ptr::null_mut(),
                0,
                None,
                None,
                0,
                ptr::null_mut(),
            );
        }
        if size < size_of::<AudioBufferList>() {
            return Err(SoundError::NoSamples);
        }
        // The list holds pointers, so it needs the alignment of 64-bit numbers.
        let mut storage = vec![0_u64; size.div_ceil(size_of::<u64>())];
        let list = storage.as_mut_ptr().cast::<AudioBufferList>();
        let mut owner = ptr::null_mut();
        // SAFETY: `list` has room for `size` bytes, as asked for above.
        let status = unsafe {
            self.0.audio_buffer_list_with_retained_block_buffer(
                ptr::null_mut(),
                list,
                size,
                None,
                None,
                kCMSampleBufferFlag_AudioBufferList_Assure16ByteAlignment,
                &mut owner,
            )
        };
        // SAFETY: on success we own the block that holds the bytes. It lives until the end of
        // this function.
        let _owner = unsafe { created("reading sound", status, owner) }
            .map_err(|_| SoundError::NoSamples)?;
        // SAFETY: Core Media filled the list, which says itself how many buffers follow.
        let buffers = unsafe {
            let first = ptr::addr_of!((*list).mBuffers).cast::<AudioBuffer>();
            slice::from_raw_parts(first, (*list).mNumberBuffers as usize)
        };
        let planes: Vec<&[u8]> = buffers
            .iter()
            .map(|buffer| {
                if buffer.mData.is_null() {
                    return &[][..];
                }
                // SAFETY: Core Media says that so many bytes are there, and `_owner` holds them.
                unsafe { slice::from_raw_parts(buffer.mData.cast(), buffer.mDataByteSize as usize) }
            })
            .collect();
        Ok(use_them(&planes))
    }
}

/// Translates the description of Core Audio.
fn layout(d: &AudioStreamBasicDescription) -> PcmLayout {
    let has = |flag| d.mFormatFlags & flag != 0;
    let interleaved = !has(kAudioFormatFlagIsNonInterleaved);
    let channels = d.mChannelsPerFrame;
    let width = d.mBytesPerFrame / if interleaved { channels.max(1) } else { 1 };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "saturates")]
    let rate = d.mSampleRate.round() as u32;
    PcmLayout {
        rate,
        channels: u16::try_from(channels).unwrap_or(0),
        float: has(kAudioFormatFlagIsFloat),
        bits: u16::try_from(d.mBitsPerChannel).unwrap_or(0),
        width: u16::try_from(width).unwrap_or(0),
        interleaved,
        big_endian: has(kAudioFormatFlagIsBigEndian),
        aligned_high: has(kAudioFormatFlagIsAlignedHigh) && !has(kAudioFormatFlagIsPacked),
    }
}

/// A picture. Copies share the pixels.
#[derive(Clone, Debug)]
pub(crate) struct Picture(CFRetained<CVPixelBuffer>);

impl Picture {
    /// A picture in one colour, given as blue, green, red and alpha.
    pub(crate) fn plain(width: u32, height: u32, colour: [u8; 4]) -> Result<Self, CaptureError> {
        use objc2_core_video::{
            CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferLockBaseAddress,
            CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
        };
        const DOING: &str = "making a picture";
        let mut buffer = ptr::null_mut();
        // SAFETY: `buffer` receives an object that we own.
        let buffer = unsafe {
            let status = CVPixelBufferCreate(
                None,
                width as usize,
                height as usize,
                kCVPixelFormatType_32BGRA,
                None,
                NonNull::from(&mut buffer),
            );
            created(DOING, status, buffer)?
        };
        let unlocked = CVPixelBufferLockFlags(0);
        // SAFETY: nobody else has the new buffer. Its rows are as long as it says, and it stays
        // locked while we write.
        unsafe {
            CaptureError::check(DOING, CVPixelBufferLockBaseAddress(&buffer, unlocked))?;
            let pixels = CVPixelBufferGetBaseAddress(&buffer).cast::<u8>();
            let row = CVPixelBufferGetBytesPerRow(&buffer);
            let pixels = slice::from_raw_parts_mut(pixels, row * height as usize);
            let (pixels, _) = pixels.as_chunks_mut::<4>();
            pixels.fill(colour);
            CaptureError::check(DOING, CVPixelBufferUnlockBaseAddress(&buffer, unlocked))?;
        }
        Ok(Self(buffer))
    }

    pub(crate) fn pixels(&self) -> &CVPixelBuffer {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn description(
        flags: u32,
        bits: u32,
        bytes: u32,
        channels: u32,
    ) -> AudioStreamBasicDescription {
        AudioStreamBasicDescription {
            mSampleRate: 48_000.0,
            mFormatID: kAudioFormatLinearPCM,
            mFormatFlags: flags,
            mBytesPerPacket: bytes,
            mFramesPerPacket: 1,
            mBytesPerFrame: bytes,
            mChannelsPerFrame: channels,
            mBitsPerChannel: bits,
            mReserved: 0,
        }
    }

    #[test]
    fn layouts_of_core_audio_are_understood() {
        let float = kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked;
        let stereo = layout(&description(float, 32, 8, 2));
        assert_eq!((stereo.rate, stereo.width, stereo.interleaved), (48_000, 4, true));
        let split = layout(&description(float | kAudioFormatFlagIsNonInterleaved, 32, 4, 2));
        assert_eq!((split.width, split.interleaved, split.float), (4, false, true));
        let high = layout(&description(4 | kAudioFormatFlagIsAlignedHigh, 16, 4, 1));
        assert_eq!((high.bits, high.width, high.aligned_high), (16, 4, true));
    }
}

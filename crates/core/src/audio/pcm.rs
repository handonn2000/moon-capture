//! Decodes the PCM layouts that macOS may deliver.
//!
//! USB and Bluetooth headsets bring layouts that are easy to get wrong, such as 16-bit samples
//! in the high half of 32 bits. Reading them with the wrong layout gives loud noise or near
//! silence, so the layout is taken from every buffer and its size is checked.

use thiserror::Error;

/// How samples are laid out in memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PcmLayout {
    /// Frames per second.
    pub rate: u32,
    /// Number of channels.
    pub channels: u16,
    /// Floating point. Signed integer otherwise.
    pub float: bool,
    /// Bits of a sample that carry sound.
    pub bits: u16,
    /// Bytes that a sample takes up, with unused ones.
    pub width: u16,
    /// All channels in one buffer, frame by frame. One buffer for each channel otherwise.
    pub interleaved: bool,
    /// Most significant byte first.
    pub big_endian: bool,
    /// If there are unused bits, they are the low ones.
    pub aligned_high: bool,
}

/// Why a buffer cannot be used.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum PcmError {
    /// The layout itself is not one we can read.
    #[error("unsupported sound layout: {0:?}")]
    Unsupported(PcmLayout),
    /// There are more or fewer buffers than the layout says.
    #[error("expected {expected} sound buffers, got {actual}")]
    Buffers {
        /// Number that follows from the layout.
        expected: usize,
        /// Number that arrived.
        actual: usize,
    },
    /// A buffer is not as long as the layout says, so the layout is probably wrong.
    #[error("expected {expected} bytes of sound, got {actual}")]
    Length {
        /// Length that follows from the layout.
        expected: usize,
        /// Length that arrived.
        actual: usize,
    },
}

impl PcmLayout {
    /// Reads `frames` frames as interleaved 32-bit float.
    ///
    /// # Errors
    ///
    /// Fails if the layout is not supported or does not fit the data.
    pub fn decode(&self, buffers: &[&[u8]], frames: usize) -> Result<Vec<f32>, PcmError> {
        let channels = usize::from(self.channels);
        let width = usize::from(self.width);
        let known = match (self.float, width) {
            (true, 4 | 8) => usize::from(self.bits) == width * 8,
            (false, 2..=4) => (8..=width * 8).contains(&usize::from(self.bits)),
            _ => false,
        };
        if !known || channels == 0 || self.rate == 0 {
            return Err(PcmError::Unsupported(*self));
        }

        let (planes, per_plane) = if self.interleaved { (1, channels) } else { (channels, 1) };
        if buffers.len() != planes {
            return Err(PcmError::Buffers { expected: planes, actual: buffers.len() });
        }
        let expected = frames * per_plane * width;
        if let Some(wrong) = buffers.iter().find(|b| b.len() != expected) {
            return Err(PcmError::Length { expected, actual: wrong.len() });
        }

        let mut out = vec![0.0; frames * channels];
        for (first, plane) in buffers.iter().enumerate() {
            let samples = plane.chunks_exact(width).map(|bytes| self.sample(bytes));
            for (slot, sample) in out[first..].iter_mut().step_by(planes).zip(samples) {
                *slot = sample;
            }
        }
        Ok(out)
    }

    fn sample(&self, bytes: &[u8]) -> f32 {
        // The bytes, most significant first, at the top of 64 bits.
        let mut word = [0; 8];
        for (i, slot) in word[..bytes.len()].iter_mut().enumerate() {
            *slot = bytes[if self.big_endian { i } else { bytes.len() - 1 - i }];
        }
        if self.float {
            return match bytes.len() {
                4 => f32::from_be_bytes([word[0], word[1], word[2], word[3]]),
                #[allow(clippy::cast_possible_truncation, reason = "sound needs no 64 bits")]
                _ => f64::from_be_bytes(word) as f32,
            };
        }
        let mut value = i64::from_be_bytes(word);
        let unused = bytes.len() * 8 - usize::from(self.bits);
        if !self.aligned_high {
            value <<= unused;
        }
        #[allow(clippy::cast_precision_loss, reason = "24 bits of precision are plenty")]
        let value = value as f32;
        value / 9_223_372_036_854_775_808.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const F32: PcmLayout = PcmLayout {
        rate: 48_000,
        channels: 2,
        float: true,
        bits: 32,
        width: 4,
        interleaved: false,
        big_endian: false,
        aligned_high: false,
    };
    const I16: PcmLayout =
        PcmLayout { float: false, bits: 16, width: 2, interleaved: true, channels: 1, ..F32 };

    fn close(a: &[f32], b: &[f32]) {
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(b) {
            assert!((x - y).abs() < 1e-4, "{a:?} is not {b:?}");
        }
    }

    #[test]
    fn float_with_one_buffer_per_channel() {
        let left: Vec<u8> = [0.5_f32, -0.25].iter().flat_map(|v| v.to_le_bytes()).collect();
        let right: Vec<u8> = [1.0_f32, 0.0].iter().flat_map(|v| v.to_le_bytes()).collect();
        close(&F32.decode(&[&left, &right], 2).unwrap(), &[0.5, 1.0, -0.25, 0.0]);
    }

    #[test]
    fn integers_of_every_width() {
        let half = [0.5, -0.5];
        let i16s: Vec<u8> = [16384_i16, -16384].iter().flat_map(|v| v.to_le_bytes()).collect();
        close(&I16.decode(&[&i16s], 2).unwrap(), &half);

        let big: Vec<u8> = [16384_i16, -16384].iter().flat_map(|v| v.to_be_bytes()).collect();
        close(&PcmLayout { big_endian: true, ..I16 }.decode(&[&big], 2).unwrap(), &half);

        let packed = [0x00, 0x00, 0x40, 0x00, 0x00, 0xC0];
        let i24 = PcmLayout { bits: 24, width: 3, ..I16 };
        close(&i24.decode(&[&packed], 2).unwrap(), &half);

        let i32s: Vec<u8> =
            [1_i32 << 30, -(1 << 30)].iter().flat_map(|v| v.to_le_bytes()).collect();
        let i32 = PcmLayout { bits: 32, width: 4, ..I16 };
        close(&i32.decode(&[&i32s], 2).unwrap(), &half);
    }

    #[test]
    fn sixteen_bits_in_a_container_of_thirty_two() {
        let half = [0.5, -0.5];
        let layout = PcmLayout { width: 4, ..I16 };
        let low: Vec<u8> = [16384_i32, -16384].iter().flat_map(|v| v.to_le_bytes()).collect();
        close(&layout.decode(&[&low], 2).unwrap(), &half);

        let high: Vec<u8> =
            [16384_i32 << 16, -16384 << 16].iter().flat_map(|v| v.to_le_bytes()).collect();
        close(&PcmLayout { aligned_high: true, ..layout }.decode(&[&high], 2).unwrap(), &half);
    }

    #[test]
    fn a_buffer_that_does_not_fit_its_layout_is_refused() {
        // Seen with a USB headset: declared as 16-bit, delivered with four bytes per frame.
        let data = vec![0; 2048];
        assert_eq!(
            I16.decode(&[&data], 512),
            Err(PcmError::Length { expected: 1024, actual: 2048 })
        );
        assert_eq!(F32.decode(&[&data], 512), Err(PcmError::Buffers { expected: 2, actual: 1 }));
    }

    #[test]
    fn unknown_layouts_are_refused() {
        for layout in [
            PcmLayout { bits: 16, width: 2, ..F32 },
            PcmLayout { bits: 24, width: 2, ..I16 },
            PcmLayout { channels: 0, ..I16 },
            PcmLayout { rate: 0, ..I16 },
        ] {
            assert_eq!(layout.decode(&[&[]], 0), Err(PcmError::Unsupported(layout)));
        }
    }
}

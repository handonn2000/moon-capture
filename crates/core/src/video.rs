//! Size and bit rate of the picture.

use crate::settings::{Codec, Quality, VideoSize};

/// Size of the picture in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelSize {
    /// Width, always even.
    pub width: u32,
    /// Height, always even.
    pub height: u32,
}

/// Encoders refuse pictures that are smaller than this.
const SMALLEST: u32 = 64;

/// Size of the recording for content of `width` × `height` points on a screen with `scale`
/// pixels per point. Keeps the shape and never enlarges.
#[must_use]
pub fn picture_size(width: f64, height: f64, scale: f64, limit: VideoSize) -> PixelSize {
    let (width, height) = (width * scale, height * scale);
    let longest = match limit {
        VideoSize::FullHd => 1920.0,
        VideoSize::Large => 2560.0,
        VideoSize::Native => f64::INFINITY,
    };
    let factor = (longest / width.max(height)).min(1.0);
    PixelSize { width: even(width * factor), height: even(height * factor) }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "saturates")]
fn even(v: f64) -> u32 {
    ((v / 2.0).round() as u32 * 2).max(SMALLEST)
}

/// Average bits per second for the picture.
#[must_use]
pub fn bit_rate(size: PixelSize, frame_rate: u32, codec: Codec, quality: Quality) -> u32 {
    // Hundredths of a bit for each pixel. Screens are mostly still, so little is enough.
    let codec = match codec {
        Codec::Hevc => 45,
        Codec::H264 => 80,
    };
    let quality = match quality {
        Quality::Standard => 1,
        Quality::High => 2,
    };
    let pixels = u64::from(size.width) * u64::from(size.height) * u64::from(frame_rate);
    let bits = pixels * codec * quality / 1000;
    u32::try_from(bits).unwrap_or(u32::MAX).max(500_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_screens_are_scaled_down() {
        // A 14-inch MacBook Pro.
        let size = |limit| {
            let s = picture_size(1512.0, 982.0, 2.0, limit);
            (s.width, s.height)
        };
        assert_eq!(size(VideoSize::FullHd), (1920, 1246));
        assert_eq!(size(VideoSize::Large), (2560, 1662));
        assert_eq!(size(VideoSize::Native), (3024, 1964));
    }

    #[test]
    fn small_windows_keep_their_size() {
        let s = picture_size(801.0, 399.0, 1.0, VideoSize::FullHd);
        assert_eq!((s.width, s.height), (802, 400));
        let s = picture_size(1.0, 1.0, 1.0, VideoSize::FullHd);
        assert_eq!((s.width, s.height), (64, 64));
        let s = picture_size(500.0, 2000.0, 2.0, VideoSize::FullHd);
        assert_eq!((s.width, s.height), (480, 1920));
    }

    /// Requirement N6: about 1.5 GB per hour with the sound.
    #[test]
    fn full_hd_takes_about_three_megabits() {
        let size = PixelSize { width: 1920, height: 1080 };
        assert_eq!(bit_rate(size, 30, Codec::Hevc, Quality::Standard), 2_799_360);
        assert_eq!(bit_rate(size, 30, Codec::H264, Quality::High), 9_953_280);
        let tiny = PixelSize { width: 64, height: 64 };
        assert_eq!(bit_rate(tiny, 30, Codec::Hevc, Quality::Standard), 500_000);
    }
}

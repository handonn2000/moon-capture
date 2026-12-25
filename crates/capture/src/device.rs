//! Microphones.

use objc2::rc::Retained;
use objc2_av_foundation::{
    AVCaptureDevice, AVCaptureDeviceDiscoverySession, AVCaptureDevicePosition,
    AVCaptureDeviceTypeMicrophone,
};
use objc2_foundation::NSArray;

use crate::permission::sound;

/// A microphone that is connected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    /// Identifier that stays the same when the device is connected again.
    pub id: String,
    /// Name in the language of the user.
    pub name: String,
}

/// All microphones that are connected.
#[must_use]
pub fn microphones() -> Vec<Device> {
    // SAFETY: a constant of AVFoundation that exists since macOS 14, and we need macOS 15.
    let kinds = unsafe { NSArray::from_slice(&[AVCaptureDeviceTypeMicrophone]) };
    // SAFETY: device type and kind of media fit together.
    let devices = unsafe {
        AVCaptureDeviceDiscoverySession::discoverySessionWithDeviceTypes_mediaType_position(
            &kinds,
            Some(sound()),
            AVCaptureDevicePosition::Unspecified,
        )
        .devices()
    };
    devices.iter().map(|device| describe(&device)).collect()
}

/// The microphone that is chosen in System Settings.
#[must_use]
pub fn default_microphone() -> Option<Device> {
    // SAFETY: asks for one of the kinds of media that exist.
    let device = unsafe { AVCaptureDevice::defaultDeviceWithMediaType(sound()) };
    device.as_ref().map(describe)
}

fn describe(device: &Retained<AVCaptureDevice>) -> Device {
    // SAFETY: both can be read at any time.
    let (id, name) = unsafe { (device.uniqueID(), device.localizedName()) };
    Device { id: id.to_string(), name: name.to_string() }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    /// The recorder does this every two seconds, so it must not take long.
    #[test]
    fn microphones_are_listed_quickly() {
        let (connected, default) = (microphones(), default_microphone());
        println!("{connected:#?}\ndefault: {default:?}");
        assert!(default.as_ref().is_none_or(|default| connected.contains(default)));
        let start = Instant::now();
        for _ in 0..10 {
            assert_eq!(
                (microphones().len(), default_microphone()),
                (connected.len(), default.clone())
            );
        }
        let each = start.elapsed() / 10;
        println!("{each:?} each time");
        assert!(each.as_millis() < 100, "{each:?}");
    }
}

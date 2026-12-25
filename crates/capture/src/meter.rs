//! Listens to a microphone without recording it.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use mooncapture_core::{audio::LevelMeter, settings::Microphone};
use objc2::rc::{Retained, autoreleasepool};
use objc2_av_foundation::{
    AVCaptureAudioDataOutput, AVCaptureDevice, AVCaptureDeviceInput, AVCaptureSession,
};
use objc2_foundation::NSString;

use crate::device::{default_microphone, microphones};

/// How often the loudness is told.
const TICK: Duration = Duration::from_millis(60);

/// Tells how loud a microphone is, until it is dropped.
#[derive(Debug)]
pub struct Meter {
    stopped: Arc<AtomicBool>,
}

impl Meter {
    /// Starts to listen. `report` is called on another thread, with loudness from 0 to 1. Never
    /// if there is no such microphone, or if it is not allowed.
    pub fn start(microphone: Microphone, report: impl Fn(f32) + Send + 'static) -> Self {
        let stopped = Arc::new(AtomicBool::new(false));
        let meter = Self { stopped: stopped.clone() };
        // It takes a moment until a microphone is ready.
        thread::spawn(move || {
            let connected = microphones();
            let default = default_microphone();
            let id = microphone.pick(
                connected.iter().map(|device| &*device.id),
                default.as_ref().map(|device| &*device.id),
            );
            let Some((session, output)) = id.and_then(listen) else { return };
            let mut level = LevelMeter::default();
            while !stopped.load(Ordering::Relaxed) {
                autoreleasepool(|_| level.hold(peak(&output), TICK));
                report(level.value());
                thread::sleep(TICK);
            }
            // SAFETY: it was started on this thread.
            unsafe { session.stopRunning() };
        });
        meter
    }
}

impl Drop for Meter {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
    }
}

fn listen(id: &str) -> Option<(Retained<AVCaptureSession>, Retained<AVCaptureAudioDataOutput>)> {
    // SAFETY: every object is only added after the session has said that it fits.
    unsafe {
        let device = AVCaptureDevice::deviceWithUniqueID(&NSString::from_str(id))?;
        let input = AVCaptureDeviceInput::deviceInputWithDevice_error(&device).ok()?;
        let output = AVCaptureAudioDataOutput::new();
        let session = AVCaptureSession::new();
        if !session.canAddInput(&input) || !session.canAddOutput(&output) {
            return None;
        }
        session.addInput(&input);
        session.addOutput(&output);
        session.startRunning();
        Some((session, output))
    }
}

/// The loudest channel in decibels, of which 0 is as loud as possible.
fn peak(output: &AVCaptureAudioDataOutput) -> f32 {
    // SAFETY: only reads.
    unsafe {
        let connections = output.connections();
        let channels = connections.iter().flat_map(|connection| connection.audioChannels());
        channels.map(|channel| channel.peakHoldLevel()).fold(-100.0, f32::max)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::*;

    /// Needs a microphone and the permission to use it. The one of a virtual Mac is silent.
    #[test]
    #[ignore = "uses the microphone"]
    fn a_microphone_has_a_level() {
        let (sender, receiver) = channel();
        let report = move |level| {
            let _ = sender.send(level);
        };
        let meter = Meter::start(Microphone::Default, report);
        let levels: Vec<f32> = (0..20)
            .map(|_| receiver.recv_timeout(Duration::from_secs(10)).expect("a level"))
            .collect();
        println!("{levels:?}");
        assert!(levels.iter().all(|level| (0.0..=1.0).contains(level)));
        drop(meter);
        while receiver.recv_timeout(Duration::from_secs(2)).is_ok() {}
        assert!(receiver.recv().is_err(), "it has stopped");
    }
}

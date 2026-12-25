//! Small services of macOS.

use std::{path::Path, ptr::NonNull, sync::mpsc, time::Duration};

use block2::{DynBlock, RcBlock};
use mooncapture_core::{recording::CaptureError, time::CaptureTime};
use objc2::{
    rc::Retained,
    runtime::{NSObjectProtocol, ProtocolObject},
};
use objc2_core_media::{CMClock, CMTime, CMTimeFlags};
use objc2_foundation::{
    NSActivityOptions, NSError, NSNumber, NSProcessInfo, NSString, NSURL, NSURLResourceKey,
    NSURLVolumeAvailableCapacityForImportantUsageKey, NSURLVolumeAvailableCapacityKey,
};

use crate::error::{check, failure};

/// The current time on the clock that stamps captured samples.
pub(crate) fn now() -> CaptureTime {
    // SAFETY: the host clock always exists and can be read on any thread.
    capture_time(unsafe { CMClock::host_time_clock().time() }).unwrap_or(CaptureTime(0))
}

/// Translates a time of Core Media. Nothing if it is not a real time.
pub(crate) fn capture_time(time: CMTime) -> Option<CaptureTime> {
    let CMTime { value, timescale, flags, .. } = time;
    let real = flags & (CMTimeFlags::Valid | CMTimeFlags::ImpliedValueFlagsMask);
    if real != CMTimeFlags::Valid || timescale <= 0 {
        return None;
    }
    let nanos = i128::from(value) * 1_000_000_000 / i128::from(timescale);
    i64::try_from(nanos).ok().map(CaptureTime)
}

/// `value` parts of a second, of which there are `timescale`.
pub(crate) fn media_time(value: i64, timescale: u32) -> CMTime {
    // SAFETY: this only fills a structure.
    unsafe { CMTime::new(value, i32::try_from(timescale).unwrap_or(i32::MAX)) }
}

/// Calls something that answers later with an error or nothing, and waits for the answer.
pub(crate) fn wait(
    doing: &'static str,
    limit: Duration,
    call: impl FnOnce(&DynBlock<dyn Fn(*mut NSError)>),
) -> Result<(), CaptureError> {
    let (sender, receiver) = mpsc::sync_channel(1);
    let handler = RcBlock::new(move |error: *mut NSError| {
        // SAFETY: we get a living object or null.
        let error = unsafe { error.as_ref() }.map(|error| failure(doing, error));
        // Nobody listens any more if the answer took too long.
        let _ = sender.try_send(error);
    });
    call(&handler);
    match receiver.recv_timeout(limit) {
        Ok(None) => Ok(()),
        Ok(Some(error)) => Err(error),
        Err(_) => Err(CaptureError::NoAnswer(doing)),
    }
}

/// Free bytes on the disk with `path`, if it can be asked.
pub(crate) fn free_space(path: &Path) -> Option<u64> {
    /// Below this we ask for the exact number, which takes longer: it counts files that macOS
    /// deletes by itself when the room is needed.
    const PLENTY: u64 = 10_000_000_000;

    let url = NSURL::from_directory_path(path)?;
    let ask = |key: &NSURLResourceKey| {
        let mut value = None;
        // SAFETY: both keys give a number or nothing.
        unsafe { url.getResourceValue_forKey_error(&mut value, key) }.ok()?;
        let number = value?.downcast::<NSNumber>().ok()?;
        u64::try_from(number.longLongValue()).ok()
    };
    // SAFETY: constants of Foundation.
    let (quick, exact) = unsafe {
        (NSURLVolumeAvailableCapacityKey, NSURLVolumeAvailableCapacityForImportantUsageKey)
    };
    let free = ask(quick)?;
    if free > PLENTY {
        return Some(free);
    }
    Some(ask(exact).unwrap_or(0).max(free))
}

/// Keeps the Mac and its display awake until it is dropped.
#[derive(Debug)]
pub(crate) struct Awake {
    process: Retained<NSProcessInfo>,
    activity: Retained<ProtocolObject<dyn NSObjectProtocol>>,
}

impl Awake {
    pub(crate) fn new() -> Self {
        let process = NSProcessInfo::processInfo();
        let activity = process.beginActivityWithOptions_reason(
            NSActivityOptions::UserInitiated | NSActivityOptions::IdleDisplaySleepDisabled,
            &NSString::from_str("Recording a meeting"),
        );
        Self { process, activity }
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        // SAFETY: this is the object that we got for the activity, and it ends only once.
        unsafe { self.process.endActivity(&self.activity) };
    }
}

/// Turns the result of a `Create` function into an owner of the new object.
///
/// # Safety
///
/// `object` must be null or an object that the caller owns.
pub(crate) unsafe fn created<T: objc2_core_foundation::Type>(
    doing: &'static str,
    status: i32,
    object: *mut T,
) -> Result<objc2_core_foundation::CFRetained<T>, CaptureError> {
    check(doing, status)?;
    let object = NonNull::new(object).ok_or(CaptureError::NoAnswer(doing))?;
    // SAFETY: the caller says that the object is theirs to give away.
    Ok(unsafe { objc2_core_foundation::CFRetained::from_raw(object) })
}

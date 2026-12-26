//! Keeps the sound of an app away from the loudspeakers.
//!
//! macOS has "taps" for the sound of a program. A program can be silent for as long as somebody
//! reads its tap, so we read it and throw the sound away. ScreenCaptureKit gets the sound all the
//! same. The tap belongs to us, so the program can be heard again when we remove it, and also when
//! we crash.

use std::{
    ffi::{CStr, c_char, c_void},
    mem,
    ptr::{self, NonNull},
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread,
    time::Duration,
};

use mooncapture_core::recording::CaptureError;
use objc2::{AnyThread, Message as _, rc::Retained, runtime::AnyObject};
use objc2_core_audio::{
    AudioDeviceCreateIOProcID, AudioDeviceDestroyIOProcID, AudioDeviceIOProcID, AudioDeviceStart,
    AudioDeviceStop, AudioHardwareCreateAggregateDevice, AudioHardwareCreateProcessTap,
    AudioHardwareDestroyAggregateDevice, AudioHardwareDestroyProcessTap,
    AudioObjectGetPropertyData, AudioObjectGetPropertyDataSize, AudioObjectID,
    AudioObjectPropertyAddress, AudioObjectPropertySelector, CATapDescription, CATapMuteBehavior,
    kAudioAggregateDeviceIsPrivateKey, kAudioAggregateDeviceMainSubDeviceKey,
    kAudioAggregateDeviceNameKey, kAudioAggregateDeviceSubDeviceListKey,
    kAudioAggregateDeviceTapListKey, kAudioAggregateDeviceUIDKey, kAudioDevicePropertyDeviceUID,
    kAudioHardwarePropertyDefaultOutputDevice, kAudioHardwarePropertyProcessObjectList,
    kAudioObjectPropertyElementMain, kAudioObjectPropertyScopeGlobal, kAudioObjectSystemObject,
    kAudioProcessPropertyPID, kAudioSubDeviceUIDKey, kAudioSubTapUIDKey,
};
use objc2_core_audio_types::{AudioBufferList, AudioTimeStamp};
use objc2_core_foundation::CFDictionary;
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, NSUUID, ns_string};

use crate::{
    error::check,
    stream::{Inbox, Message},
};

/// How often to look for new programs of the app. A browser starts one when a page begins to play.
const LOOK: Duration = Duration::from_millis(500);

/// Mutes an app on this Mac whenever the user wants it.
///
/// This has a thread of its own, because macOS may ask the user for a permission and does not
/// answer until then. The recording must not wait for that.
pub(crate) struct Muter(Sender<bool>);

impl Muter {
    /// `app` is the number of the process of the app.
    pub(crate) fn new(app: i32, inbox: Inbox) -> Self {
        let (sender, wishes) = mpsc::channel();
        let run = move || look_after(app, &wishes, &inbox);
        if let Err(error) = thread::Builder::new().name("mute".into()).spawn(run) {
            tracing::error!(%error, "no thread for muting");
        }
        Self(sender)
    }

    /// Mutes the app, or lets the user hear it again. If that fails, the recorder gets a
    /// [`Message::CannotMute`]. When this is dropped, the app can be heard again.
    pub(crate) fn mute(&self, muted: bool) {
        // The thread ends only when we are dropped.
        let _ = self.0.send(muted);
    }
}

fn look_after(app: i32, wishes: &Receiver<bool>, inbox: &Inbox) {
    let mut taps = Taps::default();
    let mut muted = false;
    loop {
        // Without a limit, a thread for an app that is never muted does nothing at all.
        let wish = match muted {
            true => wishes.recv_timeout(LOOK),
            false => wishes.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match wish {
            Ok(wish) => muted = wish,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if !muted {
            taps.rest();
        } else if let Some(output) = output()
            && let Err(error) = taps.mute(&players_of(app), &output)
        {
            tracing::warn!(%error, "the app cannot be muted");
            muted = false;
            taps.rest();
            inbox.send(Message::CannotMute(error));
        }
    }
}

/// All taps of a recording.
///
/// None is removed before the recording ends. macOS 26 sometimes forgets a program that it records
/// when a tap for that program goes away: ScreenCaptureKit then delivers silence for it until the
/// stream is started again. So a tap that is not needed now only rests.
#[derive(Default)]
struct Taps(Vec<Tap>);

impl Taps {
    /// Mutes these programs on this loudspeaker.
    fn mute(&mut self, players: &[AudioObjectID], output: &NSString) -> Result<(), CaptureError> {
        // The user has changed to other headphones, for example.
        for tap in self.0.iter_mut().filter(|tap| *tap.output != *output) {
            tap.read(false)?;
        }
        let mut missing = players.to_vec();
        for tap in self.0.iter_mut().filter(|tap| *tap.output == *output) {
            tap.read(true)?;
            missing.retain(|player| !tap.players.contains(player));
        }
        if !missing.is_empty() {
            let programs = missing.len();
            let mut tap = Tap::new(missing, output)?;
            tap.read(true)?;
            tracing::info!(programs, "muted");
            self.0.push(tap);
        }
        Ok(())
    }

    /// Lets the user hear the app again.
    fn rest(&mut self) {
        // The user must hear the app, so a tap that cannot rest has to go.
        self.0.retain_mut(|tap| tap.read(false).is_ok());
    }
}

/// The programs of an app that play sound, or could. The sound of a browser comes from a helper.
fn players_of(app: i32) -> Vec<AudioObjectID> {
    let responsible = responsible();
    let belongs = |pid| {
        pid == app
            || responsible.is_some_and(|find| {
                // SAFETY: takes any number.
                unsafe { find(pid) == app }
            })
    };
    players().into_iter().filter(|(_, pid)| belongs(*pid)).map(|(player, _)| player).collect()
}

type Responsible = unsafe extern "C" fn(i32) -> i32;

/// The function of macOS that finds the app to which a helper belongs. It is not in the headers
/// of Apple, and the helpers of Safari cannot be found in any other way. If it is gone one day,
/// only the main program of an app is muted.
fn responsible() -> Option<Responsible> {
    unsafe extern "C" {
        fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    /// Looks into all libraries of this program.
    const ANY: *mut c_void = ptr::without_provenance_mut(-2_isize as usize);
    // SAFETY: the name ends with zero, and the function takes and gives a process number.
    unsafe {
        let function = dlsym(ANY, c"responsibility_get_pid_responsible_for_pid".as_ptr());
        mem::transmute::<*mut c_void, Option<Responsible>>(function)
    }
}

/// Programs that are silent while this is read. They can be heard again when it is dropped.
struct Tap {
    players: Vec<AudioObjectID>,
    output: Retained<NSString>,
    tap: AudioObjectID,
    /// Only a device can be read, so the tap is a part of this one.
    device: AudioObjectID,
    reader: AudioDeviceIOProcID,
    is_read: bool,
}

impl Tap {
    /// `output` is the loudspeaker, which gives the device its clock.
    fn new(players: Vec<AudioObjectID>, output: &NSString) -> Result<Self, CaptureError> {
        let numbers: Vec<_> = players.iter().map(|player| NSNumber::new_u32(*player)).collect();
        let output = output.retain();
        // From here on, whatever exists is removed if the next step fails.
        let mut this = Self { players, output, tap: 0, device: 0, reader: None, is_read: false };
        // SAFETY: the description is complete, and there is room for the number of the tap.
        let id = unsafe {
            let description = CATapDescription::initStereoMixdownOfProcesses(
                CATapDescription::alloc(),
                &NSArray::from_retained_slice(&numbers),
            );
            description.setName(ns_string!("MoonCapture"));
            description.setPrivate(true);
            description.setMuteBehavior(CATapMuteBehavior::MutedWhenTapped);
            let status = AudioHardwareCreateProcessTap(Some(&description), &mut this.tap);
            check("making a tap", status)?;
            description.UUID()
        };
        let description = device_with(&id.UUIDString(), &this.output);
        // SAFETY: NSDictionary and CFDictionary are the same. The numbers are those that macOS has
        // just given us, and the reader touches nothing.
        unsafe {
            let description = &*Retained::as_ptr(&description).cast::<CFDictionary>();
            let device = NonNull::from(&mut this.device);
            check("making a device", AudioHardwareCreateAggregateDevice(description, device))?;
            let reader = NonNull::from(&mut this.reader);
            let status =
                AudioDeviceCreateIOProcID(this.device, Some(read), ptr::null_mut(), reader);
            check("preparing to read a tap", status)?;
        }
        Ok(this)
    }

    /// Starts or stops reading. If the user has not been asked for the permission yet, macOS does
    /// that when this starts, and this waits for the answer.
    fn read(&mut self, yes: bool) -> Result<(), CaptureError> {
        if self.is_read == yes {
            return Ok(());
        }
        // SAFETY: the device and its reader are ours.
        unsafe {
            if yes {
                check("reading a tap", AudioDeviceStart(self.device, self.reader))?;
            } else {
                check("leaving a tap", AudioDeviceStop(self.device, self.reader))?;
            }
        }
        self.is_read = yes;
        Ok(())
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        // SAFETY: these are ours, and nobody uses them after this. The order is the reverse of the
        // one in which they were made. An error means that there is nothing to remove.
        unsafe {
            if self.reader.is_some() {
                AudioDeviceStop(self.device, self.reader);
                AudioDeviceDestroyIOProcID(self.device, self.reader);
            }
            if self.device != 0 {
                AudioHardwareDestroyAggregateDevice(self.device);
            }
            if self.tap != 0 {
                AudioHardwareDestroyProcessTap(self.tap);
            }
        }
    }
}

/// Describes a device that only we can see, with a tap and a loudspeaker.
fn device_with(tap: &NSString, output: &NSString) -> Retained<NSDictionary<NSString, AnyObject>> {
    let text = |text: &NSString| -> Retained<AnyObject> { text.retain().into_super().into_super() };
    // Both kinds of parts are lists with one entry that has an identifier.
    let part = |key: &CStr, id: &NSString| -> Retained<AnyObject> {
        let part = NSDictionary::from_retained_objects(&[&*name(key)], &[text(id)]);
        NSArray::from_retained_slice(&[part]).into_super().into_super()
    };
    let entries = [
        (kAudioAggregateDeviceUIDKey, text(&NSUUID::new().UUIDString())),
        (kAudioAggregateDeviceNameKey, text(ns_string!("MoonCapture"))),
        (
            kAudioAggregateDeviceIsPrivateKey,
            NSNumber::new_bool(true).into_super().into_super().into_super(),
        ),
        (kAudioAggregateDeviceMainSubDeviceKey, text(output)),
        (kAudioAggregateDeviceSubDeviceListKey, part(kAudioSubDeviceUIDKey, output)),
        (kAudioAggregateDeviceTapListKey, part(kAudioSubTapUIDKey, tap)),
    ];
    let (keys, values): (Vec<_>, Vec<_>) =
        entries.into_iter().map(|(key, value)| (name(key), value)).unzip();
    let keys: Vec<&NSString> = keys.iter().map(|key| &**key).collect();
    NSDictionary::from_retained_objects(&keys, &values)
}

fn name(key: &CStr) -> Retained<NSString> {
    NSString::from_str(key.to_str().unwrap_or_default())
}

/// Takes the sound of a tap and does nothing with it.
unsafe extern "C-unwind" fn read(
    _device: AudioObjectID,
    _now: NonNull<AudioTimeStamp>,
    _input: NonNull<AudioBufferList>,
    _input_time: NonNull<AudioTimeStamp>,
    _output: NonNull<AudioBufferList>,
    _output_time: NonNull<AudioTimeStamp>,
    _data: *mut c_void,
) -> i32 {
    0
}

/// Identifier of the loudspeaker or the headphones that macOS uses now.
fn output() -> Option<Retained<NSString>> {
    let system = kAudioObjectSystemObject as AudioObjectID;
    let device = list::<AudioObjectID>(system, kAudioHardwarePropertyDefaultOutputDevice).pop()?;
    let name = list::<usize>(device, kAudioDevicePropertyDeviceUID).pop()?;
    // SAFETY: macOS gives us a string that we have to release. CFString and NSString are the same.
    unsafe { Retained::from_raw(ptr::with_exposed_provenance_mut(name)) }
}

/// Programs that macOS knows as players of sound, with the number of their process.
fn players() -> Vec<(AudioObjectID, i32)> {
    let system = kAudioObjectSystemObject as AudioObjectID;
    let players: Vec<AudioObjectID> = list(system, kAudioHardwarePropertyProcessObjectList);
    let pid = |player: AudioObjectID| list::<i32>(player, kAudioProcessPropertyPID).pop();
    players.into_iter().filter_map(|player| Some((player, pid(player)?))).collect()
}

fn list<T: Copy + Default>(object: AudioObjectID, selector: AudioObjectPropertySelector) -> Vec<T> {
    let address = AudioObjectPropertyAddress {
        mSelector: selector,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain,
    };
    let address = NonNull::from(&address);
    let mut size = 0;
    // SAFETY: the pointers are valid during the call.
    let status = unsafe {
        AudioObjectGetPropertyDataSize(object, address, 0, ptr::null(), NonNull::from(&mut size))
    };
    let count = size as usize / mem::size_of::<T>();
    if status != 0 || count == 0 {
        return Vec::new();
    }
    let mut values = vec![T::default(); count];
    // SAFETY: there is room for as many bytes as we say.
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            address,
            0,
            ptr::null(),
            NonNull::from(&mut size),
            NonNull::from(values.as_mut_slice()).cast(),
        )
    };
    if status != 0 {
        return Vec::new();
    }
    values.truncate(size as usize / mem::size_of::<T>());
    values
}

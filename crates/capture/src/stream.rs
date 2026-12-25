//! Streams of ScreenCaptureKit.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    time::{Duration, Instant},
};

use block2::RcBlock;
use dispatch2::{DispatchQoS, DispatchQueue, DispatchQueueAttr, DispatchRetained};
use mooncapture_core::{
    recording::CaptureError, session::Source, settings::Microphone, time::CaptureTime,
    video::PixelSize,
};
use objc2::{
    AnyThread, DefinedClass, define_class, msg_send,
    rc::Retained,
    runtime::{NSObject, NSObjectProtocol, ProtocolObject},
};
use objc2_core_media::CMSampleBuffer;
use objc2_core_video::kCVPixelFormatType_32BGRA;
use objc2_foundation::{NSError, NSString};
use objc2_screen_capture_kit::{
    SCContentFilter, SCStream, SCStreamConfiguration, SCStreamDelegate, SCStreamOutput,
    SCStreamOutputType,
};

use crate::{
    error::failure,
    sample::Sample,
    system::{media_time, now, wait},
};

/// Samples that may wait for the recorder. This is about ten seconds of sound. Pictures are
/// never more than [`FRAMES`], because macOS has no more buffers for them.
const WAITING: usize = 1000;

/// Pictures that macOS may hand out at the same time. Two are kept to be shown again.
const FRAMES: isize = 8;

/// How long macOS may take to start or stop a stream.
const PATIENCE: Duration = Duration::from_secs(10);

/// The same if a microphone is part of it. macOS usually needs less than half a second. When it
/// does not answer, the recording should begin without the microphone, and soon.
const PATIENCE_WITH_MICROPHONE: Duration = Duration::from_secs(4);

/// The two streams of a recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    /// Picture and microphone, and the sound of what is recorded.
    Main,
    /// Everything that the Mac plays.
    SystemSound,
}

/// What the user wants from a running recording.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Pause,
    Resume,
    Mute(bool),
    /// Goes on with another microphone.
    Use(Microphone),
    Stop,
}

/// What arrives at the recorder.
#[derive(Debug)]
pub(crate) enum Message {
    Picture(Sample),
    Sound(Source, Sample),
    Command(Command, CaptureTime),
    /// A stream has ended by itself.
    Ended(Role, CaptureError),
    /// The windows that are recorded were closed, or one of them was opened again.
    HasWindow(bool),
    /// macOS has changed the microphone to this device, or could not.
    Microphone(String, Result<(), CaptureError>),
}

/// Sends messages to the recorder from any thread, without waiting.
#[derive(Clone, Debug)]
pub(crate) struct Inbox {
    sender: Sender<Message>,
    waiting: Arc<AtomicUsize>,
}

/// The messages for the recorder.
#[derive(Debug)]
pub(crate) struct Messages {
    receiver: Receiver<Message>,
    waiting: Arc<AtomicUsize>,
}

/// Connects the recorder with the rest.
pub(crate) fn inbox() -> (Inbox, Messages) {
    let (sender, receiver) = mpsc::channel();
    let waiting = Arc::new(AtomicUsize::new(0));
    (Inbox { sender, waiting: waiting.clone() }, Messages { receiver, waiting })
}

impl Inbox {
    /// Says what the user wants, from now on.
    pub(crate) fn command(&self, command: Command) {
        self.send(Message::Command(command, now()));
    }

    fn send(&self, message: Message) {
        // The recorder may have ended already.
        let _ = self.sender.send(message);
    }

    /// Passes a sample on. If the recorder is far behind, the sample is dropped, because memory
    /// would fill up otherwise. The gap becomes silence.
    fn sample(&self, message: Message) {
        if self.waiting.fetch_add(1, Ordering::Relaxed) < WAITING {
            self.send(message);
        } else {
            self.waiting.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

impl Messages {
    /// The next message. Nothing if none comes in time.
    pub(crate) fn next(&self, limit: Duration) -> Option<Message> {
        let message = match self.receiver.recv_timeout(limit) {
            Ok(message) => message,
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return None,
        };
        if matches!(message, Message::Picture(_) | Message::Sound(..)) {
            self.waiting.fetch_sub(1, Ordering::Relaxed);
        }
        Some(message)
    }
}

/// What a stream delivers.
#[derive(Clone, Debug)]
pub(crate) struct Plan {
    pub(crate) role: Role,
    pub(crate) size: PixelSize,
    pub(crate) frame_rate: u32,
    pub(crate) show_pointer: bool,
    /// Whether to deliver the sound of the content.
    pub(crate) sound: bool,
    /// Whether to deliver a microphone.
    pub(crate) microphone: bool,
}

impl Plan {
    /// A stream for all sound of the Mac. A stream always has a picture, so this one is as small
    /// and as slow as possible.
    pub(crate) fn system_sound() -> Self {
        Self {
            role: Role::SystemSound,
            size: PixelSize { width: 2, height: 2 },
            frame_rate: 1,
            show_pointer: false,
            sound: true,
            microphone: false,
        }
    }
}

struct Target {
    inbox: Inbox,
    role: Role,
    /// False if the recorder has given up this stream. It must not hear from it again.
    wanted: AtomicBool,
}

define_class!(
    // SAFETY: NSObject can be subclassed freely, and this class does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[ivars = Target]
    struct Output;

    // SAFETY: there are no conditions.
    unsafe impl NSObjectProtocol for Output {}

    // SAFETY: the method has the types that the protocol asks for.
    unsafe impl SCStreamOutput for Output {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn sample(&self, _stream: &SCStream, buffer: &CMSampleBuffer, kind: SCStreamOutputType) {
            let Some((inbox, role)) = self.target() else { return };
            match (kind, role) {
                (SCStreamOutputType::Screen, Role::Main) => {
                    let sample = Sample::new(buffer);
                    if sample.has_picture() {
                        inbox.sample(Message::Picture(sample));
                    }
                }
                (SCStreamOutputType::Audio, _) => {
                    inbox.sample(Message::Sound(Source::System, Sample::new(buffer)));
                }
                (SCStreamOutputType::Microphone, _) => {
                    inbox.sample(Message::Sound(Source::Microphone, Sample::new(buffer)));
                }
                _ => {}
            }
        }
    }

    // SAFETY: the methods have the types that the protocol asks for.
    unsafe impl SCStreamDelegate for Output {
        #[unsafe(method(stream:didStopWithError:))]
        fn ended(&self, _stream: &SCStream, error: &NSError) {
            if let Some((inbox, role)) = self.target() {
                inbox.send(Message::Ended(role, failure("recording", error)));
            }
        }

        #[unsafe(method(streamDidBecomeInactive:))]
        fn inactive(&self, _stream: &SCStream) {
            self.has_window(false);
        }

        #[unsafe(method(streamDidBecomeActive:))]
        fn active(&self, _stream: &SCStream) {
            self.has_window(true);
        }
    }
);

impl Output {
    fn new(inbox: Inbox, role: Role) -> Retained<Self> {
        let wanted = AtomicBool::new(true);
        let this = Self::alloc().set_ivars(Target { inbox, role, wanted });
        // SAFETY: `init` of NSObject takes nothing and gives the object back.
        unsafe { msg_send![super(this), init] }
    }

    /// Where to send messages, if the recorder still wants them.
    fn target(&self) -> Option<(&Inbox, Role)> {
        let Target { inbox, role, wanted } = self.ivars();
        wanted.load(Ordering::Relaxed).then_some((inbox, *role))
    }

    fn has_window(&self, open: bool) {
        if let Some((inbox, Role::Main)) = self.target() {
            inbox.send(Message::HasWindow(open));
        }
    }
}

/// A stream that is running. Dropping it stops it, without waiting.
pub(crate) struct Stream {
    stream: Retained<SCStream>,
    configuration: Retained<SCStreamConfiguration>,
    /// The stream does not keep these alive.
    _output: Retained<Output>,
    _queues: Vec<DispatchRetained<DispatchQueue>>,
    running: bool,
}

impl Stream {
    /// Starts to capture and waits until macOS says that it does. `microphone` is the device to
    /// begin with.
    pub(crate) fn start(
        filter: &SCContentFilter,
        plan: &Plan,
        microphone: Option<&str>,
        inbox: &Inbox,
    ) -> Result<Self, CaptureError> {
        let configuration = configuration(plan, microphone);
        let output = Output::new(inbox.clone(), plan.role);
        // SAFETY: filter and configuration are complete.
        let stream = unsafe {
            SCStream::initWithFilter_configuration_delegate(
                SCStream::alloc(),
                filter,
                &configuration,
                Some(ProtocolObject::from_ref(&*output)),
            )
        };
        let kinds = [
            // Without somebody who takes the pictures, macOS logs an error for each of them.
            (true, SCStreamOutputType::Screen, "mooncapture.picture"),
            (plan.sound, SCStreamOutputType::Audio, "mooncapture.system"),
            (plan.microphone, SCStreamOutputType::Microphone, "mooncapture.microphone"),
        ];
        let mut queues = Vec::new();
        for (_, kind, name) in kinds.into_iter().filter(|(wanted, ..)| *wanted) {
            let urgent = DispatchQueueAttr::with_qos_class(
                DispatchQueueAttr::SERIAL,
                DispatchQoS::UserInteractive,
                0,
            );
            let queue = DispatchQueue::new(name, Some(&urgent));
            // SAFETY: the output can be called on any thread, and the queue is serial.
            unsafe {
                stream.addStreamOutput_type_sampleHandlerQueue_error(
                    ProtocolObject::from_ref(&*output),
                    kind,
                    Some(&queue),
                )
            }
            .map_err(|error| failure("preparing the recording", &error))?;
            queues.push(queue);
        }
        let asked = Instant::now();
        let patience = if microphone.is_some() { PATIENCE_WITH_MICROPHONE } else { PATIENCE };
        let started = wait("starting the recording", patience, |done| {
            // SAFETY: the handler can be called on any thread.
            unsafe { stream.startCaptureWithCompletionHandler(Some(done)) };
        });
        if let Err(error) = started {
            // It could still start later, and nobody would stop it then. Until it has stopped, it
            // needs the output and the queues.
            output.ivars().wanted.store(false, Ordering::Relaxed);
            let parts = (output, queues);
            let stopped = RcBlock::new(move |_: *mut NSError| {
                let _ = &parts;
            });
            // SAFETY: the handler can be called on any thread.
            unsafe { stream.stopCaptureWithCompletionHandler(Some(&stopped)) };
            return Err(error);
        }
        tracing::debug!(role = ?plan.role, waited = ?asked.elapsed(), "stream runs");
        Ok(Self { stream, configuration, _output: output, _queues: queues, running: true })
    }

    /// Asks for another microphone. Pictures and sound go on meanwhile, and the answer is a
    /// [`Message::Microphone`].
    pub(crate) fn use_microphone(&self, id: &str, inbox: &Inbox) {
        // The whole configuration has to be given again, or macOS forgets the rest.
        set_microphone(&self.configuration, Some(id));
        let (id, inbox) = (id.to_owned(), inbox.clone());
        let handler = RcBlock::new(move |error: *mut NSError| {
            // SAFETY: we get a living object or null.
            let error = unsafe { error.as_ref() };
            let result = error.map_or(Ok(()), |e| Err(failure("changing the microphone", e)));
            inbox.send(Message::Microphone(id.clone(), result));
        });
        // SAFETY: the handler can be called on any thread.
        unsafe {
            self.stream.updateConfiguration_completionHandler(&self.configuration, Some(&handler));
        }
    }

    /// Stops and waits until no more samples come.
    pub(crate) fn stop(mut self) {
        self.running = false;
        let result = wait("stopping the recording", PATIENCE, |done| {
            // SAFETY: the handler can be called on any thread.
            unsafe { self.stream.stopCaptureWithCompletionHandler(Some(done)) };
        });
        if let Err(error) = result {
            // It may have stopped by itself just before.
            tracing::debug!(%error, "stream did not stop");
        }
    }

    /// Forgets a stream that has ended by itself.
    pub(crate) fn has_ended(mut self) {
        self.running = false;
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        if self.running {
            // SAFETY: no handler is needed.
            unsafe { self.stream.stopCaptureWithCompletionHandler(None) };
        }
    }
}

fn configuration(plan: &Plan, microphone: Option<&str>) -> Retained<SCStreamConfiguration> {
    // SAFETY: the values are in the ranges that ScreenCaptureKit allows.
    unsafe {
        let c = SCStreamConfiguration::new();
        c.setWidth(plan.size.width as usize);
        c.setHeight(plan.size.height as usize);
        // Without this, a window that does not have the size of the picture is cut off.
        c.setScalesToFit(true);
        c.setPixelFormat(kCVPixelFormatType_32BGRA);
        c.setMinimumFrameInterval(media_time(1, plan.frame_rate));
        c.setQueueDepth(FRAMES);
        c.setShowsCursor(plan.show_pointer);
        c.setIgnoreShadowsSingleWindow(true);
        c.setCapturesAudio(plan.sound);
        c.setSampleRate(48_000);
        c.setChannelCount(2);
        c.setExcludesCurrentProcessAudio(true);
        if plan.microphone {
            set_microphone(&c, microphone);
        }
        c
    }
}

fn set_microphone(configuration: &SCStreamConfiguration, id: Option<&str>) {
    // SAFETY: the identifier comes from macOS. Without one, no microphone is opened.
    unsafe {
        configuration.setCaptureMicrophone(id.is_some());
        configuration.setMicrophoneCaptureDeviceID(id.map(NSString::from_str).as_deref());
    }
}

/// Like the tests of the recorder, this needs the permissions for the screen and the microphone.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{content::Content, device::default_microphone};

    #[test]
    #[ignore = "captures the real screen"]
    fn a_microphone_can_join_a_running_stream() {
        let Some(device) = default_microphone() else {
            println!("this Mac has no microphone");
            return;
        };
        let plan = Plan {
            role: Role::Main,
            size: PixelSize { width: 640, height: 480 },
            frame_rate: 30,
            show_pointer: false,
            sound: true,
            microphone: true,
        };
        let (inbox, messages) = inbox();
        let content = Content::main_display().unwrap();
        let stream = Stream::start(content.filter(), &plan, None, &inbox).unwrap();
        // Counts pictures, sound and microphone, until something comes that we wait for.
        let mut count = [0; 3];
        let mut listen = |limit: Duration, wanted: &dyn Fn(&Message) -> bool| {
            let start = Instant::now();
            while start.elapsed() < limit {
                let Some(message) = messages.next(Duration::from_millis(100)) else { continue };
                match &message {
                    Message::Picture(_) => count[0] += 1,
                    Message::Sound(Source::System, _) => count[1] += 1,
                    Message::Sound(Source::Microphone, _) => count[2] += 1,
                    _ => {}
                }
                if wanted(&message) {
                    return (Some((message, start.elapsed())), count);
                }
            }
            (None, count)
        };

        let (_, [pictures, sounds, microphone]) = listen(Duration::from_secs(1), &|_| false);
        println!("without: {pictures} pictures, {sounds} sounds");
        assert!(sounds > 10 && microphone == 0, "{sounds} {microphone}");

        stream.use_microphone(&device.id, &inbox);
        let limit = Duration::from_secs(15);
        let is_answer = |message: &Message| matches!(message, Message::Microphone(..));
        let (answer, _) = listen(limit, &is_answer);
        println!("answer: {answer:?}");
        assert!(matches!(answer, Some((Message::Microphone(id, Ok(())), _)) if id == device.id));
        let is_sound = |message: &Message| matches!(message, Message::Sound(Source::Microphone, _));
        let (first, [_, more, _]) = listen(limit, &is_sound);
        println!("first sound after {:?}, {more} sounds of the Mac", first.map(|(_, time)| time));
        let (_, [_, _, microphone]) = listen(Duration::from_secs(1), &|_| false);
        assert!(microphone > 10, "{microphone}");
        stream.stop();
    }
}

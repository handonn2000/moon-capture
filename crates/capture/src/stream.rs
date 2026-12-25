//! Streams of ScreenCaptureKit.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering},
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
    content::Content,
    error::failure,
    sample::Sample,
    system::{media_time, now},
};

/// Samples that may wait for the recorder. This is about ten seconds of sound. Pictures are
/// never more than [`FRAMES`], because macOS has no more buffers for them.
const WAITING: usize = 1000;

/// Pictures that macOS may hand out at the same time. Two are kept to be shown again.
const FRAMES: isize = 8;

/// How long macOS may take to stop. The user waits for the movie meanwhile.
const STOP: Duration = Duration::from_secs(3);

/// The two streams of a recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    /// Picture and microphone, and the sound of what is recorded.
    Main,
    /// Everything that the Mac plays.
    SystemSound,
}

/// One attempt to have a stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Attempt {
    pub(crate) role: Role,
    pub(crate) number: u32,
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
    /// The display whose sound is all sound of the Mac.
    Display(Attempt, Result<Content, CaptureError>),
    /// macOS has started a stream.
    Runs(Attempt),
    /// A stream has ended by itself, or macOS could not start it.
    Ended(Attempt, CaptureError),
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

    pub(crate) fn send(&self, message: Message) {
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
    pub(crate) size: PixelSize,
    pub(crate) frame_rate: u32,
    pub(crate) show_pointer: bool,
    /// Whether to deliver the sound of the content.
    pub(crate) sound: bool,
    /// Whether to be ready for a microphone.
    pub(crate) microphone: bool,
}

impl Plan {
    /// A stream for all sound of the Mac. A stream always has a picture, so this one is as small
    /// and as slow as possible.
    pub(crate) fn system_sound() -> Self {
        Self {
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
    attempt: Attempt,
    /// False if the recorder has given up this stream. It must not hear from it again.
    wanted: AtomicBool,
    /// When macOS has sent something for the last time. Zero if it never has.
    heard: AtomicI64,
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
            let Some((inbox, attempt)) = self.target() else { return };
            self.ivars().heard.store(now().0, Ordering::Relaxed);
            match (kind, attempt.role) {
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
            if let Some((inbox, attempt)) = self.target() {
                inbox.send(Message::Ended(attempt, failure("recording", error)));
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
    fn new(inbox: Inbox, attempt: Attempt) -> Retained<Self> {
        let (wanted, heard) = (AtomicBool::new(true), AtomicI64::new(0));
        let this = Self::alloc().set_ivars(Target { inbox, attempt, wanted, heard });
        // SAFETY: `init` of NSObject takes nothing and gives the object back.
        unsafe { msg_send![super(this), init] }
    }

    /// Where to send messages, if the recorder still wants them.
    fn target(&self) -> Option<(&Inbox, Attempt)> {
        let Target { inbox, attempt, wanted, .. } = self.ivars();
        wanted.load(Ordering::SeqCst).then_some((inbox, *attempt))
    }

    fn has_window(&self, open: bool) {
        if let Some((inbox, Attempt { role: Role::Main, .. })) = self.target() {
            inbox.send(Message::HasWindow(open));
        }
    }
}

/// A stream with everything that it needs but does not keep alive.
#[derive(Clone)]
struct Parts {
    stream: Retained<SCStream>,
    output: Retained<Output>,
    _queues: Vec<DispatchRetained<DispatchQueue>>,
}

impl Parts {
    /// Asks macOS to stop. After `done`, nothing comes any more.
    fn stop(&self, done: impl Fn() + 'static) {
        let parts = self.clone();
        let stopped = RcBlock::new(move |_: *mut NSError| {
            // An error means that it did not run.
            let _until_now = &parts;
            done();
        });
        // SAFETY: the handler can be called on any thread.
        unsafe { self.stream.stopCaptureWithCompletionHandler(Some(&stopped)) };
    }
}

/// A stream that macOS was asked for. Dropping it stops it, without waiting.
pub(crate) struct Stream {
    parts: Parts,
    configuration: Retained<SCStreamConfiguration>,
    /// Whether macOS was asked to stop it.
    stopping: bool,
}

impl Stream {
    /// Asks macOS to capture. The answer is [`Message::Runs`] or [`Message::Ended`], or there is
    /// none.
    ///
    /// The microphone always joins later with [`Self::use_microphone`]. When something is wrong
    /// with it, macOS may not answer for a long time, and nothing would be recorded until then.
    pub(crate) fn start(
        filter: &SCContentFilter,
        plan: &Plan,
        attempt: Attempt,
        inbox: &Inbox,
    ) -> Result<Self, CaptureError> {
        let configuration = configuration(plan);
        let output = Output::new(inbox.clone(), attempt);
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
        let parts = Parts { stream, output, _queues: queues };
        let (started, asked) = (parts.clone(), Instant::now());
        let answer = RcBlock::new(move |error: *mut NSError| {
            // SAFETY: we get a living object or null.
            let error = unsafe { error.as_ref() };
            match (started.output.target(), error) {
                (Some((inbox, attempt)), None) => {
                    tracing::debug!(?attempt, waited = ?asked.elapsed(), "stream runs");
                    inbox.send(Message::Runs(attempt));
                }
                (Some((inbox, attempt)), Some(error)) => {
                    let error = failure("starting the recording", error);
                    inbox.send(Message::Ended(attempt, error));
                }
                // It was given up before it ran, so nobody could stop it yet.
                (None, None) => started.stop(|| {}),
                (None, Some(_)) => {}
            }
        });
        // SAFETY: the handler can be called on any thread.
        unsafe { parts.stream.startCaptureWithCompletionHandler(Some(&answer)) };
        Ok(Self { parts, configuration, stopping: false })
    }

    /// When macOS has sent something for the last time, if it ever has. A picture that did not
    /// change counts as well.
    pub(crate) fn heard(&self) -> Option<CaptureTime> {
        let nanos = self.parts.output.ivars().heard.load(Ordering::Relaxed);
        (nanos != 0).then_some(CaptureTime(nanos))
    }

    /// Asks for a microphone, or for another one. Pictures and sound go on meanwhile, and the
    /// answer is a [`Message::Microphone`].
    pub(crate) fn use_microphone(&self, id: &str) {
        // The whole configuration has to be given again, or macOS forgets the rest.
        // SAFETY: the identifier comes from macOS.
        unsafe {
            self.configuration.setCaptureMicrophone(true);
            self.configuration.setMicrophoneCaptureDeviceID(Some(&NSString::from_str(id)));
        }
        let (id, output) = (id.to_owned(), self.parts.output.clone());
        let handler = RcBlock::new(move |error: *mut NSError| {
            // SAFETY: we get a living object or null.
            let error = unsafe { error.as_ref() };
            let result = error.map_or(Ok(()), |e| Err(failure("changing the microphone", e)));
            if let Some((inbox, _)) = output.target() {
                inbox.send(Message::Microphone(id.clone(), result));
            }
        });
        // SAFETY: the handler can be called on any thread.
        unsafe {
            self.parts
                .stream
                .updateConfiguration_completionHandler(&self.configuration, Some(&handler));
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.parts.output.ivars().wanted.store(false, Ordering::SeqCst);
        if !self.stopping {
            self.parts.stop(|| {});
        }
    }
}

/// Stops streams and waits until no more samples come.
pub(crate) fn stop(mut streams: Vec<Stream>) {
    let (sender, stopped) = mpsc::channel();
    let end = Instant::now() + STOP;
    for stream in &mut streams {
        let sender = sender.clone();
        stream.stopping = true;
        stream.parts.stop(move || {
            let _ = sender.send(());
        });
    }
    for _ in &streams {
        if stopped.recv_timeout(end.saturating_duration_since(Instant::now())).is_err() {
            tracing::warn!("macOS does not say that it has stopped");
            break;
        }
    }
}

fn configuration(plan: &Plan) -> Retained<SCStreamConfiguration> {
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
        c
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
            size: PixelSize { width: 640, height: 480 },
            frame_rate: 30,
            show_pointer: false,
            sound: true,
            microphone: true,
        };
        let (inbox, messages) = inbox();
        let content = Content::main_display().unwrap();
        let attempt = Attempt { role: Role::Main, number: 1 };
        let stream = Stream::start(content.filter(), &plan, attempt, &inbox).unwrap();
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
        let limit = Duration::from_secs(15);

        let runs = |message: &Message| matches!(message, Message::Runs(a) if *a == attempt);
        let (answer, _) = listen(limit, &runs);
        println!("runs: {answer:?}");
        assert!(answer.is_some());
        let (_, [pictures, sounds, microphone]) = listen(Duration::from_secs(1), &|_| false);
        println!("without: {pictures} pictures, {sounds} sounds");
        // The Mac is silent now, but that comes as well. The recorder relies on it.
        assert!(sounds > 10 && microphone == 0, "{sounds} {microphone}");
        assert!(stream.heard().is_some_and(|heard| now().since(heard) < 500_000_000));

        stream.use_microphone(&device.id);
        let is_answer = |message: &Message| matches!(message, Message::Microphone(..));
        let (answer, _) = listen(limit, &is_answer);
        println!("answer: {answer:?}");
        assert!(matches!(answer, Some((Message::Microphone(id, Ok(())), _)) if id == device.id));
        let is_sound = |message: &Message| matches!(message, Message::Sound(Source::Microphone, _));
        let (first, [_, more, _]) = listen(limit, &is_sound);
        println!("first sound after {:?}, {more} sounds of the Mac", first.map(|(_, time)| time));
        let (_, [_, _, microphone]) = listen(Duration::from_secs(1), &|_| false);
        assert!(microphone > 10, "{microphone}");

        let asked = Instant::now();
        stop(vec![stream]);
        println!("stopped after {:?}", asked.elapsed());
        assert!(asked.elapsed() < STOP, "no answer");
        // What was on its way before.
        while messages.next(Duration::ZERO).is_some() {}
        assert!(messages.next(Duration::from_millis(500)).is_none(), "it still sends something");
    }

    fn exp_plan() -> Plan {
        Plan {
            size: PixelSize { width: 640, height: 480 },
            frame_rate: 30,
            show_pointer: false,
            sound: true,
            microphone: false,
        }
    }

    fn time() -> String {
        jiff::Timestamp::now().to_string()
    }

    fn capture(who: &str, seconds: f64) -> bool {
        let patience = std::env::var("EXP_PATIENCE").ok().and_then(|p| p.parse().ok()).unwrap_or(10.0);
        let patience = Duration::from_secs_f64(patience);
        let (inbox, messages) = inbox();
        let asked = Instant::now();
        let content = Content::main_display().unwrap();
        println!("EXP {} {who}: content after {:?}", time(), asked.elapsed());
        let asked = Instant::now();
        let attempt = Attempt { role: Role::Main, number: 1 };
        let stream = Stream::start(content.filter(), &exp_plan(), attempt, &inbox).unwrap();
        loop {
            match messages.next(Duration::from_millis(50)) {
                Some(Message::Runs(_)) => break,
                Some(Message::Ended(_, error)) => {
                    println!("EXP {} {who}: {error} after {:?}", time(), asked.elapsed());
                    return false;
                }
                _ => {}
            }
            if asked.elapsed() > patience {
                println!("EXP {} {who}: no answer after {:?}", time(), asked.elapsed());
                return false;
            }
        }
        println!("EXP {} {who}: started after {:?}", time(), asked.elapsed());
        let end = Instant::now() + Duration::from_secs_f64(seconds);
        let mut count = 0;
        while Instant::now() < end {
            if messages.next(Duration::from_millis(50)).is_some() {
                count += 1;
            }
        }
        let asked = Instant::now();
        stop(vec![stream]);
        println!("EXP {} {who}: stopped in {:?}, {count} messages", time(), asked.elapsed());
        true
    }

    #[test]
    #[ignore = "experiment"]
    fn exp_child() {
        let Ok(name) = std::env::var("EXP_CHILD") else { return };
        let start = Instant::now();
        println!("EXP {} {name}: process {}", time(), std::process::id());
        while !capture(&name, 1.0) {
            if start.elapsed() > Duration::from_secs(30) {
                println!("EXP {} {name}: gave up", time());
                return;
            }
        }
        println!("EXP {} {name}: worked after {:?}", time(), start.elapsed());
        if std::env::var("EXP_HANG").is_ok() {
            // Captures until it is killed.
            capture(&name, 60.0);
        }
    }

    fn child(name: &str, patience: &str, program: &std::path::Path) -> std::process::Command {
        let mut command = std::process::Command::new(program);
        command
            .args(["--ignored", "--exact", "stream::tests::exp_child", "--nocapture", "--test-threads", "1"])
            .env("EXP_CHILD", name)
            .env("EXP_PATIENCE", patience);
        command
    }

    #[test]
    #[ignore = "experiment"]
    fn exp_scenarios() {
        let me = std::env::current_exe().unwrap();
        let run = |name: &str, patience: &str| {
            println!("EXP {} ---- {name}", time());
            child(name, patience, &me).status().unwrap();
        };
        run("A: first child, the parent has never captured", "3");
        run("B: next child right after the first has ended", "3");
        println!("EXP {} ---- parent captures", time());
        capture("parent", 2.0);
        run("C: child right after the parent has stopped", "3");
        run("C2: another one right after it", "3");
        capture("parent", 2.0);
        std::thread::sleep(Duration::from_secs(12));
        run("D: child 12 s after the parent has stopped", "3");
        capture("parent", 2.0);
        run("E: child right after the parent has stopped, patient", "30");
        println!("EXP {} ---- F: a child is killed while it captures", time());
        let mut killed = child("F1: will be killed", "3", &me).env("EXP_HANG", "1").spawn().unwrap();
        std::thread::sleep(Duration::from_secs(8));
        killed.kill().unwrap();
        killed.wait().unwrap();
        run("F2: child right after another was killed", "3");
        capture("parent", 2.0);
        let copy = std::env::temp_dir().join("other-program");
        std::fs::copy(&me, &copy).unwrap();
        println!("EXP {} ---- G", time());
        child("G: child with another path right after the parent", "3", &copy).status().unwrap();
    }
}

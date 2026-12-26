//! Records.
//!
//! One thread owns everything: the streams, the movie, the sound for the transcriber and the
//! time line. macOS and the app only send it messages, so there is nothing to lock.

use std::{
    fmt, io, mem,
    panic::{self, AssertUnwindSafe},
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

use mooncapture_core::{
    assembler::{Assembler, Sound, Track},
    audio::SPEECH_RATE,
    disk::DiskSpace,
    recording::{CaptureError, Device, Ending, Event, Permission, Progress, Reason},
    session::{Manifest, Role as SessionRole, Session, SessionError, SessionLock, Source, State},
    settings::{Microphone, Settings, SystemSound},
    spool::SpoolWriter,
    supply::{Next, Silence, Supply},
    time::CaptureTime,
    video::bit_rate,
};
use objc2::rc::autoreleasepool;

use crate::{
    content::{Content, Kind},
    device,
    movie::{Movie, Video, remove_folder},
    mute::Muter,
    permission::microphone,
    sample::{Picture, Sample},
    stream::{self, Attempt, Command, Inbox, Message, Messages, Plan, Role, Stream, inbox},
    system::{Awake, free_space, now},
};

/// How often the recorder lets time pass, looks after its streams and reports.
const TICK: Duration = Duration::from_millis(100);

/// How long to wait before an encoder is asked again whether it has room.
const RETRY: Duration = Duration::from_millis(5);

/// How often to check whether another microphone has to be used.
const MICROPHONE: Duration = Duration::from_secs(2);

/// How long to try to get a main stream, at the start or after macOS has ended it. It does so when
/// a display is disconnected or the Mac wakes up, for example.
const WITHOUT_STREAM: Duration = Duration::from_secs(60);

/// How many errors at the start are enough to believe them.
const ERRORS: u64 = 2;

/// How often the free space on the disk is checked.
const DISK: Duration = Duration::from_secs(10);

/// How long macOS may take to change the microphone before it is asked again.
const CHANGE: Duration = Duration::from_secs(10);

/// How long an encoder may refuse to take anything.
const STUCK: Duration = Duration::from_secs(20);

/// How long the recording goes on after its window was closed and nothing is heard any more.
/// Meeting apps close and open windows while people talk, so this must not be short.
const WITHOUT_WINDOW: Duration = Duration::from_secs(300);

/// Sound for the transcriber in one second: 16 bits, 16,000 times.
const SPEECH_BYTES: u64 = 2 * SPEECH_RATE as u64;

/// Loudness from which the Mac is not silent. This is -48 dB.
const HEARD: f32 = 0.2;

/// If no picture comes in this time, the movie begins black.
const FIRST_PICTURE: Duration = Duration::from_secs(1);

/// What to record, how, and where to.
#[derive(Clone, Debug)]
pub struct Request {
    /// What the user chose.
    pub content: Content,
    /// The movie. No file has this name yet.
    pub movie: PathBuf,
    /// If there is to be a transcript: the folder for sessions, and what the transcriber has to
    /// know.
    pub session: Option<(PathBuf, Manifest)>,
    /// Sound, size and quality.
    pub settings: Settings,
}

/// A recording that runs in the background.
#[derive(Debug)]
pub struct Recorder {
    inbox: Inbox,
}

impl Recorder {
    /// Starts to record. All news come through `report`, also if this fails.
    pub fn start(request: Request, report: impl Fn(Event) + Send + 'static) -> Self {
        let (inbox, messages) = inbox();
        let recorder = Self { inbox: inbox.clone() };
        let run = move || {
            // If we made a mistake that stops this thread, the app must still hear about it.
            let ending = panic::catch_unwind(AssertUnwindSafe(|| {
                autoreleasepool(|_| match Recording::start(request, &inbox, messages, &report) {
                    Ok(recording) => recording.run(),
                    Err(error) => Ending::nothing(Reason::Failed(error)),
                })
            }));
            let ending = ending.unwrap_or_else(|_| {
                let error = CaptureError::NoAnswer("recording, because of a programming error");
                Ending::nothing(Reason::Failed(error))
            });
            report(Event::Finished(ending));
        };
        if let Err(error) = thread::Builder::new().name("recorder".into()).spawn(run) {
            // Out of memory or threads: nothing works any more.
            tracing::error!(%error, "no recorder thread");
        }
        recorder
    }

    /// Stops the clock. What happens until [`Self::resume`] is not recorded.
    pub fn pause(&self) {
        self.inbox.command(Command::Pause);
    }

    /// Goes on after a pause.
    pub fn resume(&self) {
        self.inbox.command(Command::Resume);
    }

    /// Goes on with another microphone. Only if the recording began with one.
    pub fn use_microphone(&self, microphone: Microphone) {
        self.inbox.command(Command::Use(microphone));
    }

    /// Records silence instead of the microphone, or the microphone again.
    pub fn mute_microphone(&self, muted: bool) {
        self.inbox.command(Command::Mute(muted));
    }

    /// Mutes the recorded app on this Mac, or lets the user hear it again. The recording has its
    /// sound either way. It can always be heard again after the recording.
    pub fn mute_app(&self, muted: bool) {
        self.inbox.command(Command::MuteApp(muted));
    }

    /// Ends the recording. [`Event::Finished`] says when the files are complete.
    pub fn stop(&self) {
        self.inbox.command(Command::Stop);
    }
}

/// The sound for the transcriber.
struct Speech {
    session: Session,
    manifest: Manifest,
    spools: Vec<(Source, SpoolWriter)>,
    /// Tells the transcriber that more is coming. Must go away after the last change.
    _lock: SessionLock,
}

impl Speech {
    fn start(
        root: PathBuf,
        mut manifest: Manifest,
        sources: &[Source],
    ) -> Result<Self, SessionError> {
        manifest.state = State::Recording;
        manifest.sources = sources.to_vec();
        let session = Session::create(&root, &manifest)?;
        let lock = session.lock(SessionRole::Recorder)?;
        let spools = sources.iter().map(|source| {
            let path = session.sound(*source);
            let spool = SpoolWriter::create(&path);
            spool
                .map(|spool| (*source, spool))
                .map_err(|error| SessionError::File { path, source: error })
        });
        let spools = spools.collect::<Result<_, _>>()?;
        Ok(Self { session, manifest, spools, _lock: lock })
    }
}

/// A stream of the recording. It is started again whenever macOS has ended or forgotten it.
struct Feed {
    supply: Supply,
    /// The last attempt. What comes from the ones before does not matter any more.
    attempt: Attempt,
    stream: Option<Stream>,
    errors: Count,
    /// Whether the app knows that there is no stream.
    told: bool,
    /// Whether we have ended the last stream because it was silent. That is no news for the user.
    renewed: bool,
}

impl Feed {
    fn new(role: Role) -> Self {
        Self {
            supply: Supply::new(now()),
            attempt: Attempt { role, number: 0 },
            stream: None,
            errors: Count::default(),
            told: false,
            renewed: false,
        }
    }

    /// Finds out what to do now. Forgets a stream that has to be replaced.
    fn look(&mut self, steady: bool) -> Next {
        let heard = self.stream.as_ref().and_then(Stream::heard);
        let next = self.supply.look(now(), heard, steady);
        if next == Next::Start {
            if self.stream.take().is_some() {
                tracing::warn!(attempt = ?self.attempt, ?heard, "macOS has forgotten a stream");
            }
            self.attempt.number += 1;
        }
        next
    }

    /// News for the app, unless it knows already.
    fn tell(&mut self, missing: bool) -> Option<Event> {
        if self.told == missing {
            return None;
        }
        self.told = missing;
        Some(match self.attempt.role {
            Role::Main => Event::Interrupted(missing),
            Role::SystemSound => Event::SystemSound(!missing),
        })
    }
}

/// Counts something that can happen very often, so that it does not fill the log.
#[derive(Debug, Default)]
struct Count(u64);

impl Count {
    /// One more. True for the first, the second, the fourth, the eighth and so on.
    fn is_news(&mut self) -> bool {
        self.0 += 1;
        self.0.is_power_of_two()
    }
}

/// Everything that belongs to a running recording.
struct Recording<'a, R: Fn(Event)> {
    report: &'a R,
    inbox: &'a Inbox,
    messages: Messages,
    content: Content,
    plan: Plan,
    settings: Settings,
    assembler: Assembler<Picture>,
    movie: Movie,
    movie_path: PathBuf,
    /// Tracks of the movie, and whether they are complete.
    tracks: Vec<(Track, bool)>,
    picture_size: (u32, u32),
    speech: Option<Speech>,
    bytes_per_second: u64,
    /// Whether macOS has begun to record.
    started: bool,
    main: Feed,
    /// Why there is no main stream.
    lost: Option<CaptureError>,
    /// The stream for the sound of the Mac or of the app.
    system_sound: Option<Feed>,
    silence: Silence,
    microphone: Option<Device>,
    /// The microphone that macOS was asked to change to, and when.
    asked_microphone: Option<(Device, Instant)>,
    /// Free bytes on the disk with the movie.
    free: Option<u64>,
    bad_buffers: Count,
    bad_microphones: Count,
    /// Mutes the recorded app, from the first time that the user wants it.
    muter: Option<Muter>,
    /// Since when there is neither a window nor sound.
    window_closed: Option<Instant>,
    /// A picture after this moment means that there is a window.
    window_changed: CaptureTime,
    /// The last time that an encoder took something, or had nothing to do.
    moved: Instant,
    ticked: Instant,
    looked_at_microphone: Instant,
    looked_at_disk: Instant,
    _awake: Awake,
}

impl<'a, R: Fn(Event)> Recording<'a, R> {
    /// Prepares everything and asks macOS to begin.
    fn start(
        request: Request,
        inbox: &'a Inbox,
        messages: Messages,
        report: &'a R,
    ) -> Result<Self, CaptureError> {
        let Request { content, movie: movie_path, session, settings } = request;
        let asked = now();
        let sources = Source::wanted(&settings);
        let tracks = Track::all(&sources);
        let size = content.picture_size(settings.video_size);
        let video = Video {
            size,
            frame_rate: settings.frame_rate,
            codec: settings.codec,
            bit_rate: bit_rate(size, settings.frame_rate, settings.codec, settings.quality),
        };
        let spools = if session.is_some() { sources.len() as u64 * SPEECH_BYTES } else { 0 };
        let bytes_per_second = Movie::bytes_per_second(video, &tracks) + spools;

        // The sound has a stream of its own, so that it can be replaced alone. See `Silence`.
        let needs_system_sound = sources.contains(&Source::System);
        let plan = Plan {
            size,
            frame_rate: settings.frame_rate,
            show_pointer: settings.show_pointer,
            sound: false,
            microphone: sources.contains(&Source::Microphone),
        };

        // Files first, so that no sample has to wait for them. If anything fails after this, they
        // are deleted again.
        let movie = Movie::create(&movie_path, video, &tracks)
            .inspect_err(|_| remove_folder(&movie_path))?;
        let speech = match session.map(|(root, m)| Speech::start(root, m, &sources)).transpose() {
            Ok(speech) => speech,
            Err(error) => {
                movie.discard();
                return Err(CaptureError::File(error.to_string()));
            }
        };

        tracing::info!(?size, ?needs_system_sound, "asking macOS to record");
        let start = Instant::now();
        let mut recording = Self {
            report,
            inbox,
            messages,
            content,
            plan,
            assembler: Assembler::new(asked, settings.frame_rate, &sources),
            free: None,
            settings,
            movie,
            movie_path,
            tracks: tracks.into_iter().map(|track| (track, false)).collect(),
            picture_size: (size.width, size.height),
            speech,
            bytes_per_second,
            started: false,
            main: Feed::new(Role::Main),
            lost: None,
            system_sound: needs_system_sound.then(|| Feed::new(Role::SystemSound)),
            silence: Silence::new(asked),
            microphone: None,
            asked_microphone: None,
            bad_buffers: Count::default(),
            bad_microphones: Count::default(),
            muter: None,
            window_closed: None,
            window_changed: asked,
            moved: start,
            ticked: start,
            looked_at_microphone: start,
            looked_at_disk: start,
            _awake: Awake::new(),
        };
        recording.look_after(Role::Main);
        recording.look_at_disk();
        Ok(recording)
    }

    /// Records until something ends it.
    fn run(mut self) -> Ending {
        let (reason, at) = loop {
            // The objects of macOS that one round leaves behind go away with it.
            if let Some(end) = autoreleasepool(|_| self.round()) {
                break end;
            }
        };
        self.finish(reason, at)
    }

    /// Handles a message, writes what is ready and looks around. Gives the reason and the time if
    /// the recording is over.
    fn round(&mut self) -> Option<(Reason, CaptureTime)> {
        let limit = if self.has_more() { RETRY } else { TICK };
        if let Some(message) = self.messages.next(limit)
            && let Some(end) = self.handle(message)
        {
            return Some(end);
        }
        let reason = match self.write() {
            Ok(()) => self.look_around(),
            Err(error) => Some(Reason::Failed(error)),
        };
        reason.map(|reason| (reason, now()))
    }

    fn handle(&mut self, message: Message) -> Option<(Reason, CaptureTime)> {
        match message {
            Message::Picture(sample) => {
                if let (Some(at), Some(picture)) = (sample.time(), sample.picture()) {
                    // macOS does not always say that a window is there again.
                    if self.window_closed.is_some() && at > self.window_changed {
                        self.has_window(true);
                    }
                    self.assembler.frame(at, picture);
                }
            }
            Message::Sound(source, sample) => self.take_sound(source, &sample),
            Message::Command(Command::Pause, at) => self.assembler.pause(at),
            Message::Command(Command::Resume, at) => self.assembler.resume(at),
            Message::Command(Command::Mute(muted), _) => {
                self.assembler.mute(Source::Microphone, muted);
            }
            Message::Command(Command::MuteApp(muted), _) => {
                if let Some(app) = self.content.process() {
                    let muter =
                        self.muter.get_or_insert_with(|| Muter::new(app, self.inbox.clone()));
                    muter.mute(muted);
                }
            }
            Message::CannotMute(error) => (self.report)(Event::CannotMute(error)),
            Message::Command(Command::Use(microphone), _) => {
                self.settings.microphone = microphone;
                self.follow_microphone();
            }
            Message::Command(Command::Stop, at) => return Some((Reason::Asked, at)),
            Message::Display(attempt, display) => {
                if self.is_current(attempt) {
                    let stream = display.and_then(|display| {
                        Stream::start(display.filter(), &Plan::system_sound(), attempt, self.inbox)
                    });
                    self.asked(attempt.role, stream);
                }
            }
            Message::Runs(attempt) => {
                if self.is_current(attempt) {
                    self.runs(attempt.role);
                }
            }
            Message::Ended(attempt, error) => {
                if self.is_current(attempt) {
                    if attempt.role == Role::Main && error.is_refusal() {
                        return Some((Reason::Failed(error), now()));
                    }
                    self.ended(attempt.role, error);
                }
            }
            Message::Microphone(id, result) => self.microphone_changed(&id, result),
            Message::HasWindow(open) => self.has_window(open),
        }
        None
    }

    fn has_window(&mut self, open: bool) {
        tracing::info!(open, "the window has changed");
        self.window_closed = (!open).then(Instant::now);
        // Pictures from before may still be on their way.
        self.window_changed = CaptureTime(now().0 + nanos(FIRST_PICTURE));
        (self.report)(Event::Window(open));
    }

    fn take_sound(&mut self, source: Source, sample: &Sample) {
        let Some(at) = sample.time() else { return };
        match sample.sound() {
            Ok(s) => {
                if source == Source::System && s.samples.iter().any(|sample| *sample != 0.0) {
                    self.silence.ends(now());
                }
                let sound = Sound { rate: s.rate, channels: s.channels, samples: &s.samples };
                self.assembler.sound(source, at, sound);
            }
            Err(error) => {
                // The gap becomes silence.
                if self.bad_buffers.is_news() {
                    let (source, count) = (source.name(), self.bad_buffers.0);
                    tracing::warn!(source, count, %error, "sound that cannot be read");
                }
            }
        }
    }

    /// Gives the movie and the transcriber everything that they can take now.
    fn write(&mut self) -> Result<(), CaptureError> {
        self.movie.check()?;
        let mut moved = !self.has_more();
        while self.assembler.has_frames() && self.movie.takes_picture() {
            let Some((slot, picture)) = self.assembler.next_frame() else { break };
            self.movie.add_picture(slot, &picture)?;
            moved = true;
        }
        for (track, _) in &self.tracks {
            while self.assembler.has_pieces(*track) && self.movie.takes_sound(*track) {
                let Some(piece) = self.assembler.next_piece(*track) else { break };
                self.movie.add_sound(*track, &piece)?;
                moved = true;
            }
        }
        if moved {
            self.moved = Instant::now();
        } else if self.moved.elapsed() > STUCK {
            return Err(CaptureError::TooSlow);
        }
        if let Some(speech) = &mut self.speech {
            for (source, spool) in &mut speech.spools {
                let samples = self.assembler.take_speech(*source);
                spool.push(&samples).map_err(|error| file_error(&error))?;
            }
        }
        Ok(())
    }

    /// Does what has to be done from time to time. Gives a reason if the recording must end.
    fn look_around(&mut self) -> Option<Reason> {
        if self.ticked.elapsed() >= TICK {
            self.ticked = Instant::now();
            self.tick();
            self.look_after(Role::Main);
            // macOS can get stuck when two streams start at the same time.
            if self.main.supply.is_running() {
                self.look_at_silence();
                self.look_after(Role::SystemSound);
            }
            if self.is_hopeless() {
                let error = self.lost.take();
                let error = error.unwrap_or(CaptureError::NoAnswer("starting the recording"));
                return Some(Reason::Failed(error));
            }
        }
        if self.looked_at_microphone.elapsed() >= MICROPHONE {
            self.looked_at_microphone = Instant::now();
            self.follow_microphone();
        }
        if self.looked_at_disk.elapsed() >= DISK {
            self.look_at_disk();
        }
        if self.free.is_some_and(|free| DiskSpace::of(free) == DiskSpace::Full) {
            return Some(Reason::DiskFull);
        }
        let closed = self.window_closed.is_some_and(|since| since.elapsed() >= WITHOUT_WINDOW);
        closed.then_some(Reason::WindowClosed)
    }

    fn feed(&mut self, role: Role) -> Option<&mut Feed> {
        match role {
            Role::Main => Some(&mut self.main),
            Role::SystemSound => self.system_sound.as_mut(),
        }
    }

    fn is_current(&mut self, attempt: Attempt) -> bool {
        self.feed(attempt.role).is_some_and(|feed| feed.attempt == attempt)
    }

    /// Asks macOS for a stream if there is none, or if macOS has forgotten it.
    fn look_after(&mut self, role: Role) {
        // Silence is sent as well.
        let steady = role == Role::SystemSound || self.plan.sound || self.microphone.is_some();
        let Some(feed) = self.feed(role) else { return };
        match feed.look(steady) {
            Next::Wait => {}
            Next::Runs => self.runs(role),
            Next::Start => {
                let attempt = feed.attempt;
                if attempt.number > 1 && !mem::take(&mut feed.renewed) {
                    let news = feed.tell(true);
                    news.into_iter().for_each(self.report);
                }
                match role {
                    Role::Main => {
                        let filter = self.content.filter();
                        let stream = Stream::start(filter, &self.plan, attempt, self.inbox);
                        self.asked(role, stream);
                    }
                    // The sound of a stream is that of its picture.
                    Role::SystemSound
                        if self.content.kind() == Kind::Display
                            || self.settings.system_sound != SystemSound::Everything =>
                    {
                        let filter = self.content.filter();
                        let plan = Plan::system_sound();
                        let stream = Stream::start(filter, &plan, attempt, self.inbox);
                        self.asked(role, stream);
                    }
                    Role::SystemSound => {
                        let inbox = self.inbox.clone();
                        Content::find_main_display(move |display| {
                            inbox.send(Message::Display(attempt, display));
                        });
                    }
                }
            }
        }
    }

    /// Replaces the stream for the sound if it has been silent for long.
    fn look_at_silence(&mut self) {
        let Some(feed) = &mut self.system_sound else { return };
        if feed.supply.is_running() && self.silence.is_too_long(now()) {
            tracing::debug!(attempt = ?feed.attempt, "a new stream, because this one is silent");
            (feed.stream, feed.renewed) = (None, true);
            feed.supply.ended(now());
        }
    }

    /// Keeps a stream that macOS was asked for.
    fn asked(&mut self, role: Role, stream: Result<Stream, CaptureError>) {
        match (self.feed(role), stream) {
            (Some(feed), Ok(stream)) => feed.stream = Some(stream),
            (_, Err(error)) => self.ended(role, error),
            (None, Ok(_)) => {}
        }
    }

    fn runs(&mut self, role: Role) {
        let Some(feed) = self.feed(role) else { return };
        feed.supply.runs(now());
        let news = feed.tell(false);
        if role == Role::Main {
            self.lost = None;
            if !self.started {
                self.started = true;
                let session = self.speech.as_ref().map(|s| s.session.dir().to_path_buf());
                let bytes_per_second = self.bytes_per_second;
                (self.report)(Event::Started { session, bytes_per_second });
            }
            (self.microphone, self.asked_microphone) = (None, None);
            self.follow_microphone();
        }
        news.into_iter().for_each(self.report);
    }

    fn ended(&mut self, role: Role, error: CaptureError) {
        let Some(feed) = self.feed(role) else { return };
        feed.stream = None;
        feed.supply.ended(now());
        if feed.errors.is_news() {
            tracing::warn!(%error, attempt = ?feed.attempt, "no stream");
        }
        let news = feed.tell(true);
        news.into_iter().for_each(self.report);
        if role == Role::Main {
            self.lost.get_or_insert(error);
        }
    }

    /// Whether to stop trying to get a main stream.
    fn is_hopeless(&self) -> bool {
        self.main.supply.missing(now()) >= WITHOUT_STREAM
            || !self.started && self.main.errors.0 >= ERRORS
    }

    fn tick(&mut self) {
        if !self.started {
            return;
        }
        let now = now();
        let timeline = self.assembler.timeline();
        let (length, paused) = (timeline.elapsed(now), timeline.is_paused());
        if !self.assembler.has_picture() && length.0 > nanos(FIRST_PICTURE) {
            // A window that is hidden has no picture. The sound would wait for one forever.
            let (width, height) = self.picture_size;
            if let Ok(black) = Picture::plain(width, height, [0, 0, 0, 255]) {
                self.assembler.first_frame(black);
            }
        }
        self.assembler.advance(now);
        let system = self.assembler.level(Source::System);
        if let Some(since) = &mut self.window_closed
            && system.is_some_and(|level| level > HEARD)
        {
            // People go on talking while the window of a meeting is closed.
            *since = Instant::now();
        }
        let asked = self.asked_microphone.as_ref().map(|(device, _)| device);
        let microphone = asked.or(self.microphone.as_ref());
        (self.report)(Event::Progress(Progress {
            length,
            paused,
            system,
            microphone: self.assembler.level(Source::Microphone),
            microphone_works: self.assembler.take_works(Source::Microphone),
            microphone_name: microphone.map(|device| device.name.clone()),
            free: self.free,
        }));
    }

    /// Asks for the microphone that should be recorded now. That is another one if the user has
    /// changed it, or if ours is gone, because macOS does not follow by itself. The recording
    /// does not wait for the answer.
    fn follow_microphone(&mut self) {
        let asked = |(_, since): &(Device, Instant)| since.elapsed() < CHANGE;
        if !self.plan.microphone || self.asked_microphone.as_ref().is_some_and(asked) {
            return;
        }
        let current = self.microphone.as_ref();
        let wanted = choose_microphone(&self.settings, current);
        if wanted.as_ref() == current {
            return;
        }
        let Some(wanted) = wanted else {
            // It was unplugged. It has to be asked for again if it comes back.
            self.microphone = None;
            return;
        };
        if let Some(main) = self.main.stream.as_ref().filter(|_| self.main.supply.is_running()) {
            main.use_microphone(&wanted.id);
            self.asked_microphone = Some((wanted, Instant::now()));
        }
    }

    fn microphone_changed(&mut self, id: &str, result: Result<(), CaptureError>) {
        let Some((device, since)) = self.asked_microphone.take_if(|(device, _)| device.id == id)
        else {
            return;
        };
        match result {
            Ok(()) => {
                tracing::info!(waited = ?since.elapsed(), "the microphone has joined");
                self.microphone = Some(device);
            }
            // Tried again the next time.
            Err(error) if self.bad_microphones.is_news() => {
                tracing::warn!(%error, "the microphone cannot be used");
            }
            Err(_) => {}
        }
    }

    fn look_at_disk(&mut self) {
        self.looked_at_disk = Instant::now();
        let folder = self.movie_path.parent().unwrap_or(&self.movie_path);
        self.free = free_space(folder);
    }

    fn has_more(&self) -> bool {
        self.assembler.has_frames()
            || self.tracks.iter().any(|(track, _)| self.assembler.has_pieces(*track))
    }

    /// Stops the streams, takes what is still on the way and completes the files.
    fn finish(mut self, mut reason: Reason, at: CaptureTime) -> Ending {
        let feeds = [Some(&mut self.main), self.system_sound.as_mut()];
        let streams = feeds.into_iter().flatten().filter_map(|feed| feed.stream.take()).collect();
        if self.started {
            stream::stop(streams);
        }
        // Only now, so that nothing changes for the streams before they have ended.
        self.muter = None;
        while let Some(message) = self.messages.next(Duration::ZERO) {
            match message {
                Message::Picture(ref sample) | Message::Sound(_, ref sample)
                    if sample.time().is_some_and(|time| time < at) =>
                {
                    self.handle(message);
                }
                _ => {}
            }
        }
        if !self.started || !self.assembler.timeline().has_started() {
            self.movie.discard();
            if let Some(speech) = self.speech {
                let _ = speech.session.delete();
            }
            return Ending::nothing(match reason {
                Reason::Asked | Reason::WindowClosed if self.started => {
                    Reason::Failed(CaptureError::NothingCaptured)
                }
                _ => reason,
            });
        }

        let length = self.assembler.finish(at);
        self.moved = Instant::now();
        let written = self.write_rest();
        let Self { movie, movie_path, speech, bad_buffers: Count(bad_buffers), .. } = self;
        // The last fragments are lost if this fails. The rest of the movie can be played.
        if let Err(error) = written.and_then(|()| movie.finish(length)) {
            tracing::error!(%error, "the movie is not complete");
            if !matches!(reason, Reason::Failed(_)) {
                reason = Reason::Failed(error);
            }
        }
        let session = speech.map(|mut speech| {
            speech.manifest.state = State::Stopped;
            if let Err(error) = speech.session.save_manifest(&speech.manifest) {
                // The transcriber sees that nobody holds the lock, and takes what is there.
                tracing::error!(%error, "the session is not closed");
            }
            speech.session.dir().to_path_buf()
        });
        tracing::info!(length_ms = length.millis(), bad_buffers, "recorded");
        Ending { reason, movie: Some(movie_path), session, length }
    }

    /// Waits until the encoders have taken everything.
    fn write_rest(&mut self) -> Result<(), CaptureError> {
        let mut picture_open = true;
        loop {
            self.write()?;
            // A track that is complete is closed at once, because the others wait for it.
            if picture_open && !self.assembler.has_frames() {
                self.movie.close_picture();
                picture_open = false;
            }
            for (track, complete) in &mut self.tracks {
                if !*complete && !self.assembler.has_pieces(*track) {
                    self.movie.close_sound(*track);
                    *complete = true;
                }
            }
            if !picture_open && self.tracks.iter().all(|(_, complete)| *complete) {
                return Ok(());
            }
            thread::sleep(RETRY);
        }
    }
}

impl<R: Fn(Event)> fmt::Debug for Recording<'_, R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Recording").finish_non_exhaustive()
    }
}

/// The microphone that should be recorded now. Nothing if there is none, or if we may not.
fn choose_microphone(settings: &Settings, current: Option<&Device>) -> Option<Device> {
    if settings.microphone == Microphone::Off {
        return None;
    }
    // macOS is not asked all the time: whoever records a microphone may do so.
    if current.is_none() && microphone() != Permission::Granted {
        return None;
    }
    let (connected, default) = (device::microphones(), device::default_microphone());
    let ids = connected.iter().map(|device| device.id.as_str());
    let id = settings.microphone.pick(ids, default.as_ref().map(|device| device.id.as_str()))?;
    connected.iter().chain(&default).find(|device| device.id == id).cloned()
}

fn file_error(error: &io::Error) -> CaptureError {
    CaptureError::File(error.to_string())
}

fn nanos(d: Duration) -> i64 {
    i64::try_from(d.as_nanos()).unwrap_or(i64::MAX)
}

/// These record the real screen. The program that runs them needs the permissions for the screen
/// and the microphone: `cargo test -p mooncapture-capture -- --ignored --test-threads 1`.
/// They also end the service of macOS that captures, so do not run them while you share a screen.
#[cfg(test)]
mod tests {
    use std::{
        env, fs,
        path::Path,
        process,
        sync::mpsc::{self, Receiver},
    };

    use jiff::ZonedDateTime;
    use mooncapture_core::{
        locale::Locale,
        session::{FORMAT, TranscriptRequest},
        settings::{Codec, VideoSize},
    };

    use super::*;
    use crate::testing::{Probe, probe};

    /// Folder for the recordings. `MOONCAPTURE_KEEP` names one that stays.
    fn folder(name: &str) -> (PathBuf, Option<tempfile::TempDir>) {
        if let Some(keep) = env::var_os("MOONCAPTURE_KEEP") {
            let folder = Path::new(&keep).join(name);
            let _ = fs::remove_dir_all(&folder);
            return (folder, None);
        }
        let folder = tempfile::tempdir().unwrap();
        (folder.path().to_path_buf(), Some(folder))
    }

    fn start(content: Content, folder: &Path, settings: Settings) -> (Recorder, Receiver<Event>) {
        let _ = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::DEBUG)
            .with_ansi(false)
            .try_init();
        let movie = folder.join("movie.mp4");
        let manifest = Manifest {
            format: FORMAT,
            title: "Test".into(),
            started_at: Some(ZonedDateTime::now()),
            movie: movie.clone(),
            state: State::Recording,
            sources: Vec::new(),
            transcript: TranscriptRequest::new(&settings, Locale::En),
        };
        let session = Some((folder.join("Sessions"), manifest));
        let (sender, events) = mpsc::channel();
        let recorder = Recorder::start(Request { content, movie, session, settings }, move |e| {
            let _ = sender.send(e);
        });
        loop {
            match events.recv_timeout(Duration::from_secs(40)).unwrap() {
                Event::Started { session: Some(_), .. } => return (recorder, events),
                Event::Interrupted(true) => println!("macOS does not answer at once"),
                event => panic!("{event:?}"),
            }
        }
    }

    /// Waits for the end. Prints everything that is not usual.
    fn finish(events: &Receiver<Event>) -> (Ending, Vec<Progress>) {
        let mut progress = Vec::new();
        loop {
            match events.recv_timeout(Duration::from_secs(60)).unwrap() {
                Event::Progress(p) => progress.push(p),
                Event::Finished(ending) => {
                    println!("{ending:?}\n{:?}", progress.last());
                    return (ending, progress);
                }
                event => println!("{event:?}"),
            }
        }
    }

    /// No hole in the picture, and everything has the same length.
    fn check(movie: &Probe, length: f64, frame_rate: f64) {
        println!("{movie:?}");
        assert!((movie.length - length).abs() < 0.04, "{} instead of {length}", movie.length);
        let slots: Vec<i64> =
            movie.pictures.iter().map(|shown| (shown.at * frame_rate).round() as i64).collect();
        let holes = slots.windows(2).filter(|pair| pair[1] != pair[0] + 1).count();
        assert_eq!((slots[0], holes), (0, 0), "holes in the picture");
        assert!((slots.len() as f64 / frame_rate - length).abs() < 0.07);
        for sound in &movie.sounds {
            assert!((sound.length() - length).abs() < 0.04, "{sound:?}");
        }
    }

    #[test]
    #[ignore = "records the screen"]
    fn a_display_with_a_pause() {
        let (folder, _keep) = folder("display");
        let content = Content::main_display().unwrap();
        let (recorder, events) = start(content, &folder, Settings::default());
        thread::sleep(Duration::from_secs(4));
        recorder.pause();
        thread::sleep(Duration::from_secs(2));
        recorder.resume();
        thread::sleep(Duration::from_secs(3));
        recorder.stop();
        let (ending, progress) = finish(&events);
        assert_eq!(ending.reason, Reason::Asked);
        assert!(progress.iter().any(|p| p.paused));

        // The clock starts with the first sample, which comes before macOS says that it records.
        let length = ending.length.0 as f64 / 1e9;
        assert!((6.8..=9.0).contains(&length), "{length} s");
        let movie = probe(&ending.movie.unwrap());
        check(&movie, length, 30.0);
        assert_eq!(movie.sounds.len(), 3);

        let session = Session::at(ending.session.unwrap());
        let manifest = session.manifest().unwrap();
        assert_eq!(manifest.state, State::Stopped);
        assert!(!session.is_locked(SessionRole::Recorder));
        for source in manifest.sources {
            let bytes = fs::metadata(session.sound(source)).unwrap().len();
            assert!((bytes as f64 / 32_000.0 - length).abs() < 0.04, "{source:?}: {bytes}");
        }
    }

    /// Only means something on a Mac on which nobody has allowed or refused the recording of
    /// sound. The workflow `Muted app` has one.
    #[test]
    #[ignore = "records the screen and plays a tone"]
    fn an_app_is_recorded_while_macos_asks_for_the_permission_to_mute() {
        let (folder, _keep) = folder("mute-asks");
        let (recorder, events) =
            start(Content::main_display().unwrap(), &folder, Settings::default());
        let tone = folder.join("tone.wav");
        write_tone(&tone, 20);
        thread::sleep(Duration::from_secs(3));
        let mut player = process::Command::new("afplay").arg(&tone).spawn().unwrap();
        thread::sleep(Duration::from_millis(1500));
        let (inbox, messages) = inbox();
        let muter = Muter::new(i32::try_from(player.id()).unwrap(), inbox);
        muter.mute(true);
        thread::sleep(Duration::from_secs(5));
        println!("macOS has answered: {:?}", messages.next(Duration::ZERO));
        recorder.stop();
        player.kill().unwrap();
        player.wait().unwrap();
        let (ending, _) = finish(&events);
        let movie = probe(&ending.movie.unwrap());
        // All of this was recorded after the question.
        for second in 1..=3 {
            let to = movie.length - f64::from(second);
            let loudest = movie.sounds[1].loudest(to - 0.5, to);
            println!("{second} s before the end: {loudest:.3}");
            assert!(loudest > 0.1);
        }
    }

    /// 440 Hz at a quarter of the full loudness.
    fn write_tone(path: &Path, seconds: u32) {
        const RATE: u32 = 48_000;
        let samples = (0..seconds * RATE).flat_map(|frame| {
            let phase = frame as f32 * 440.0 / RATE as f32 * std::f32::consts::TAU;
            ((phase.sin() * 8192.0) as i16).to_le_bytes()
        });
        let samples: Vec<u8> = samples.collect();
        let length = u32::try_from(samples.len()).unwrap();
        let mut file = Vec::new();
        file.extend(b"RIFF");
        file.extend((length + 36).to_le_bytes());
        file.extend(b"WAVEfmt ");
        file.extend(16_u32.to_le_bytes());
        file.extend([1, 0, 1, 0]);
        file.extend(RATE.to_le_bytes());
        file.extend((RATE * 2).to_le_bytes());
        file.extend([2, 0, 16, 0]);
        file.extend(b"data");
        file.extend(length.to_le_bytes());
        file.extend(samples);
        fs::write(path, file).unwrap();
    }

    #[test]
    #[ignore = "records the screen and plays a tone"]
    fn a_tone_of_another_program_is_heard() {
        let (folder, _keep) = folder("tone");
        let (recorder, events) =
            start(Content::main_display().unwrap(), &folder, Settings::default());
        let tone = folder.join("tone.wav");
        write_tone(&tone, 3);
        thread::sleep(Duration::from_secs(1));
        let played = process::Command::new("afplay").arg(&tone).status().unwrap();
        thread::sleep(Duration::from_millis(500));
        recorder.stop();
        let (ending, progress) = finish(&events);
        assert_eq!(ending.reason, Reason::Asked);
        let movie = probe(&ending.movie.unwrap());
        check(&movie, ending.length.0 as f64 / 1e9, 30.0);
        if !played.success() {
            println!("not tested: this Mac has no loudspeaker");
            return;
        }
        let [mix, system, _] = &movie.sounds[..] else { panic!("{movie:?}") };
        assert!(progress.iter().any(|p| p.system > Some(0.5)), "the meter does not move");
        for sound in [mix, system] {
            assert!(sound.loudest(0.0, 0.8) < 0.01, "{sound:?}");
            assert!(sound.loudest(1.0, 5.0) > 0.1, "{sound:?}");
        }
        let speech = fs::read(Session::at(ending.session.unwrap()).sound(Source::System)).unwrap();
        let (speech, _) = speech.as_chunks::<2>();
        let loudest = speech.iter().map(|bytes| i16::from_le_bytes(*bytes).unsigned_abs()).max();
        assert!(loudest > Some(3000), "{loudest:?} in the sound for the transcriber");
    }

    /// Runs in a process of its own, see below.
    #[test]
    #[ignore = "helper"]
    fn mute_until_killed() {
        let app = env::var("MOONCAPTURE_MUTE").ok().and_then(|text| text.parse().ok());
        let Some(app) = app else { return };
        let (inbox, messages) = inbox();
        let muter = Muter::new(app, inbox);
        muter.mute(true);
        panic!("{:?}", messages.next(Duration::from_secs(60)));
    }

    /// Needs a loudspeaker that is a microphone as well, and the permission to record sound. The
    /// workflow `Muted app` has both.
    #[test]
    #[ignore = "records the screen and plays a tone"]
    fn a_muted_app_is_recorded_but_not_heard() {
        let Ok(name) = env::var("MOONCAPTURE_LOUDSPEAKER") else {
            println!(
                "not tested: MOONCAPTURE_LOUDSPEAKER names a loudspeaker that can be recorded"
            );
            return;
        };
        let (folder, _keep) = folder("mute");
        let mut settings = Settings::default();
        let devices = device::microphones();
        let Device { id, name } = devices.into_iter().find(|device| device.name == name).unwrap();
        settings.microphone = Microphone::Device { id, name };
        let (recorder, events) = start(Content::main_display().unwrap(), &folder, settings);
        let tone = folder.join("tone.wav");
        write_tone(&tone, 120);
        thread::sleep(Duration::from_secs(3));
        let mut player = process::Command::new("afplay").arg(&tone).spawn().unwrap();
        let app = i32::try_from(player.id()).unwrap();

        // What is heard while it stays like this, without the moment of the change.
        let begin = Instant::now();
        let mut parts = Vec::new();
        let mut part = |name, heard| {
            thread::sleep(Duration::from_millis(700));
            let from = begin.elapsed().as_secs_f64();
            thread::sleep(Duration::from_millis(500));
            parts.push((name, heard, from, begin.elapsed().as_secs_f64()));
        };
        let (inbox, messages) = inbox();
        let muter = Muter::new(app, inbox);
        part("before", true);
        for _ in 0..3 {
            muter.mute(true);
            part("muted", false);
            muter.mute(false);
            part("not muted any more", true);
        }
        let mut other = process::Command::new(env::current_exe().unwrap())
            .args(["--ignored", "--exact", "recorder::tests::mute_until_killed", "--nocapture"])
            .env("MOONCAPTURE_MUTE", app.to_string())
            .spawn()
            .unwrap();
        thread::sleep(Duration::from_secs(1));
        part("muted by another process", false);
        other.kill().unwrap();
        other.wait().unwrap();
        part("after that was killed", true);
        // On macOS 26, this is enough to lose a program that plays all the time.
        thread::sleep(Duration::from_secs(95));
        assert!(messages.next(Duration::ZERO).is_none(), "macOS refuses to mute");
        player.kill().unwrap();
        player.wait().unwrap();
        recorder.stop();
        let end = begin.elapsed().as_secs_f64();

        let (ending, _) = finish(&events);
        let movie = probe(&ending.movie.unwrap());
        check(&movie, ending.length.0 as f64 / 1e9, 30.0);
        let start = movie.length - end;
        for (name, heard, from, to) in parts {
            let loudspeaker = movie.sounds[2].loudest(start + from, start + to);
            println!("{name}: loudspeaker {loudspeaker:.3}");
            assert!(if heard { loudspeaker > 0.1 } else { loudspeaker < 0.01 }, "{name}");
        }
        let seconds = 0..end as u32;
        let line = seconds.map(|second| {
            let from = start + f64::from(second);
            if movie.sounds[1].loudest(from, from + 1.0) > 0.1 { '#' } else { '.' }
        });
        let line: String = line.collect();
        println!("recorded: {line}");
        assert!(!line.contains("........"), "the sound of the app is lost");
    }

    #[test]
    #[ignore = "records the screen"]
    fn a_window_with_all_sound_of_the_mac() {
        let (folder, _keep) = folder("window");
        let windows = Content::windows().unwrap();
        let size = |window: &Content| window.picture_size(VideoSize::Native);
        println!("{:?}", windows.iter().map(|w| (w.app(), size(w))).collect::<Vec<_>>());
        let window = windows.into_iter().max_by_key(|window| size(window).width);
        let window = window.expect("a window on the screen");
        let mut settings = Settings::default();
        settings.codec = Codec::H264;
        settings.frame_rate = 60;
        let (recorder, events) = start(window, &folder, settings);
        thread::sleep(Duration::from_secs(5));
        recorder.stop();
        let (ending, _) = finish(&events);
        assert_eq!(ending.reason, Reason::Asked);
        check(&probe(&ending.movie.unwrap()), ending.length.0 as f64 / 1e9, 60.0);
    }

    /// Memory in megabytes and processor time of this program.
    fn usage() -> (f64, String) {
        let id = process::id().to_string();
        let output = process::Command::new("ps").args(["-o", "rss=,time=", "-p", &id]).output();
        let output = String::from_utf8(output.unwrap().stdout).unwrap();
        let mut values = output.split_whitespace();
        let kilobytes: f64 = values.next().unwrap().parse().unwrap();
        (kilobytes / 1000.0, values.next().unwrap().to_owned())
    }

    /// Records for as many minutes as `MOONCAPTURE_MINUTES` says, with a tone in each of them.
    #[test]
    #[ignore = "takes long"]
    fn a_long_recording_stays_in_step() {
        let minutes = env::var("MOONCAPTURE_MINUTES").ok().and_then(|text| text.parse().ok());
        let Some(minutes) = minutes.filter(|minutes: &u32| *minutes > 0) else {
            println!("not tested: MOONCAPTURE_MINUTES says how long this takes");
            return;
        };
        let (folder, _keep) = folder("long");
        let content = Content::main_display().unwrap();
        let (recorder, events) = start(content, &folder, Settings::default());
        let tone = folder.join("tone.wav");
        write_tone(&tone, 3);
        let begin = Instant::now();
        let until = |seconds: u32| {
            let end = begin + Duration::from_secs(seconds.into());
            thread::sleep(end.saturating_duration_since(Instant::now()));
        };
        let (mut tones, mut memory) = (Vec::new(), Vec::new());
        for minute in 0..minutes {
            until(minute * 60 + 20);
            let length = events.try_iter().filter_map(|event| match event {
                Event::Progress(progress) => Some(progress.length),
                event => {
                    println!("{event:?}");
                    None
                }
            });
            tones.push(length.last().unwrap().0 as f64 / 1e9);
            process::Command::new("afplay").arg(&tone).status().unwrap();
            until(minute * 60 + 60);
            let (megabytes, time) = usage();
            println!("minute {}: {megabytes:.0} MB, {time} of processor time", minute + 1);
            memory.push(megabytes);
        }
        recorder.stop();
        let (ending, _) = finish(&events);
        assert_eq!(ending.reason, Reason::Asked);
        let movie = ending.movie.unwrap();
        let length = ending.length.0 as f64 / 1e9;
        println!("{} bytes per second", fs::metadata(&movie).unwrap().len() as f64 / length);
        let movie = probe(&movie);
        check(&movie, length, 30.0);

        // Starting the player takes a moment, but always the same.
        let delays = tones.iter().map(|at| movie.sounds[1].first_above(0.1, *at).unwrap() - at);
        let delays: Vec<f64> = delays.collect();
        let least = delays.iter().copied().fold(f64::INFINITY, f64::min);
        let most = delays.iter().copied().fold(0.0, f64::max);
        println!("the tones came after {least:.2} to {most:.2} s: {delays:.2?}");
        assert!(most - least < 0.5, "the sound does not stay in step");
        let grown = memory[memory.len() - 1] - memory[0];
        assert!(grown < 50.0, "{grown} MB more than after the first minute");
    }

    /// The service of macOS that captures.
    struct Service;

    impl Service {
        fn signal(signal: &str) {
            let status = process::Command::new("killall").args([signal, "replayd"]).status();
            assert!(status.unwrap().success());
        }
    }

    impl Drop for Service {
        fn drop(&mut self) {
            Self::signal("-CONT");
        }
    }

    fn wait_for(events: &Receiver<Event>, wanted: &Event) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(40) {
            match events.recv_timeout(Duration::from_secs(10)).unwrap() {
                event if event == *wanted => {
                    println!("{event:?} after {:?}", start.elapsed());
                    return;
                }
                Event::Progress(_) => {}
                event => println!("{event:?}"),
            }
        }
        panic!("no {wanted:?}");
    }

    #[test]
    #[ignore = "ends the service of macOS that captures"]
    fn a_recording_goes_on_after_the_service_has_ended() {
        let (folder, _keep) = folder("ended");
        let content = Content::main_display().unwrap();
        let (recorder, events) = start(content, &folder, Settings::default());
        thread::sleep(Duration::from_secs(3));
        Service::signal("-KILL");
        wait_for(&events, &Event::Interrupted(true));
        wait_for(&events, &Event::Interrupted(false));
        thread::sleep(Duration::from_secs(3));
        recorder.stop();
        let (ending, _) = finish(&events);
        assert_eq!(ending.reason, Reason::Asked);
        check(&probe(&ending.movie.unwrap()), ending.length.0 as f64 / 1e9, 30.0);
    }

    #[test]
    #[ignore = "holds up the service of macOS that captures"]
    fn a_recording_goes_on_after_the_service_did_not_answer() {
        let (folder, _keep) = folder("forgotten");
        let content = Content::main_display().unwrap();
        let (recorder, events) = start(content, &folder, Settings::default());
        thread::sleep(Duration::from_secs(3));
        let service = Service;
        Service::signal("-STOP");
        wait_for(&events, &Event::Interrupted(true));
        // One attempt gets no answer.
        thread::sleep(Duration::from_secs(5));
        drop(service);
        wait_for(&events, &Event::Interrupted(false));
        thread::sleep(Duration::from_secs(3));
        recorder.stop();
        let (ending, _) = finish(&events);
        assert_eq!(ending.reason, Reason::Asked);
        check(&probe(&ending.movie.unwrap()), ending.length.0 as f64 / 1e9, 30.0);
    }

    /// Runs in a process of its own, see below.
    #[test]
    #[ignore = "helper"]
    fn record_until_killed() {
        let Some(folder) = env::var_os("MOONCAPTURE_KILLED") else { return };
        let content = Content::main_display().unwrap();
        let (_recorder, events) = start(content, Path::new(&folder), Settings::default());
        finish(&events);
    }

    #[test]
    #[ignore = "records the screen"]
    fn a_killed_recording_can_be_played() {
        let (folder, _keep) = folder("killed");
        // macOS keeps one connection for each program and knows a program by its path. Another
        // process of this one would take it away, and this one would take it back, all the time.
        let place = tempfile::tempdir().unwrap();
        let copy = place.path().join("recorder");
        fs::copy(env::current_exe().unwrap(), &copy).unwrap();
        let mut child = process::Command::new(copy)
            .args(["--ignored", "--exact", "recorder::tests::record_until_killed", "--nocapture"])
            .env("MOONCAPTURE_KILLED", &folder)
            .spawn()
            .unwrap();
        let limit = Instant::now() + Duration::from_secs(40);
        let session = loop {
            // The sound is 1.5 s behind. The second part of the movie is complete after 11 s.
            let session = Session::all(&folder.join("Sessions")).pop();
            let sound = session.as_ref().and_then(|s| fs::metadata(s.sound(Source::System)).ok());
            if sound.is_some_and(|sound| sound.len() > 12 * 32_000) {
                break session.unwrap();
            }
            assert!(Instant::now() < limit, "the recording did not start");
            thread::sleep(Duration::from_millis(50));
        };
        child.kill().unwrap();
        child.wait().unwrap();

        assert_eq!(session.manifest().unwrap().state, State::Recording);
        assert!(!session.is_locked(SessionRole::Recorder), "the lock tells that it crashed");
        let sound = fs::metadata(session.sound(Source::System)).unwrap().len() as f64 / 32_000.0;
        let movie = probe(&folder.join("movie.mp4"));
        println!("killed: {sound:.2} s of sound, movie {movie:?}");
        assert!(sound > 10.0, "only {sound} s of sound for the transcriber");
        assert!(movie.length > 10.0, "only {} s can be played", movie.length);
    }
}

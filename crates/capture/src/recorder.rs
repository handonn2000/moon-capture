//! Records.
//!
//! One thread owns everything: the streams, the movie, the sound for the transcriber and the
//! time line. macOS and the app only send it messages, so there is nothing to lock.

use std::{
    fmt, io,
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
    time::CaptureTime,
    video::bit_rate,
};
use objc2::rc::autoreleasepool;

use crate::{
    content::{Content, Kind, everything},
    device,
    movie::{Movie, Video},
    permission::microphone,
    sample::{Picture, Sample},
    stream::{Command, Inbox, Message, Messages, Plan, Role, Stream, inbox},
    system::{Awake, free_space, now},
};

/// How often the recorder lets time pass and reports.
const TICK: Duration = Duration::from_millis(100);

/// How long to wait before an encoder is asked again whether it has room.
const RETRY: Duration = Duration::from_millis(5);

/// How often the microphone and streams that macOS has ended are looked after.
const STREAMS: Duration = Duration::from_secs(2);

/// How long to try again after macOS has ended the main stream. It does so when a display is
/// disconnected or the Mac wakes up, for example.
const WITHOUT_STREAM: Duration = Duration::from_secs(60);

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
    main: Option<Stream>,
    /// Since when there is no main stream, and why.
    lost: Option<(Instant, CaptureError)>,
    /// The stream for all sound of the Mac, if it needs one of its own.
    system_sound: Option<Stream>,
    needs_system_sound: bool,
    microphone: Option<Device>,
    /// The microphone that macOS was asked to change to, and when.
    asked_microphone: Option<(Device, Instant)>,
    /// Free bytes on the disk with the movie.
    free: Option<u64>,
    bad_buffers: Count,
    bad_microphones: Count,
    bad_streams: Count,
    /// Since when there is neither a window nor sound.
    window_closed: Option<Instant>,
    /// The last time that an encoder took something, or had nothing to do.
    moved: Instant,
    ticked: Instant,
    looked_at_streams: Instant,
    looked_at_disk: Instant,
    _awake: Awake,
}

impl<'a, R: Fn(Event)> Recording<'a, R> {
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
        let mut microphone = choose_microphone(&settings, None);

        // The sound of a stream is that of its picture. If all sound is wanted together with one
        // window, it needs a stream of its own.
        let all_sound = settings.system_sound == SystemSound::Everything;
        let needs_system_sound = all_sound && content.kind() != Kind::Display;
        let plan = Plan {
            role: Role::Main,
            size,
            frame_rate: settings.frame_rate,
            show_pointer: settings.show_pointer,
            sound: settings.system_sound != SystemSound::Off && !needs_system_sound,
            microphone: sources.contains(&Source::Microphone),
        };

        // Files first, so that no sample has to wait for them. If anything fails after this, they
        // are deleted again.
        let movie = Movie::create(&movie_path, video, &tracks)?;
        let speech = match session.map(|(root, m)| Speech::start(root, m, &sources)).transpose() {
            Ok(speech) => speech,
            Err(error) => {
                movie.discard();
                return Err(CaptureError::File(error.to_string()));
            }
        };
        let main = match start_main(&content, &plan, &mut microphone, inbox) {
            Ok(main) => main,
            Err(error) => {
                movie.discard();
                if let Some(speech) = speech {
                    let _ = speech.session.delete();
                }
                return Err(error);
            }
        };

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
            main: Some(main),
            lost: None,
            system_sound: None,
            needs_system_sound,
            microphone,
            asked_microphone: None,
            bad_buffers: Count::default(),
            bad_microphones: Count::default(),
            bad_streams: Count::default(),
            window_closed: None,
            moved: start,
            ticked: start,
            looked_at_streams: start,
            looked_at_disk: start,
            _awake: Awake::new(),
        };
        let session = recording.speech.as_ref().map(|s| s.session.dir().to_path_buf());
        (recording.report)(Event::Started { session, bytes_per_second });
        if needs_system_sound && !recording.start_system_sound() {
            (recording.report)(Event::SystemSound(false));
        }
        recording.look_at_disk();
        tracing::info!(?size, ?needs_system_sound, "recording");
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
                    self.assembler.frame(at, picture);
                }
            }
            Message::Sound(source, sample) => self.take_sound(source, &sample),
            Message::Command(Command::Pause, at) => self.assembler.pause(at),
            Message::Command(Command::Resume, at) => self.assembler.resume(at),
            Message::Command(Command::Mute(muted), _) => {
                self.assembler.mute(Source::Microphone, muted);
            }
            Message::Command(Command::Use(microphone), _) => {
                self.settings.microphone = microphone;
                self.follow_microphone();
            }
            Message::Command(Command::Stop, at) => return Some((Reason::Asked, at)),
            Message::Ended(Role::Main, error) => {
                tracing::warn!(%error, "the stream ended");
                if let Some(main) = self.main.take() {
                    main.has_ended();
                }
                if error.is_refusal() {
                    return Some((Reason::Failed(error), now()));
                }
                self.lost = Some((Instant::now(), error));
                (self.report)(Event::Interrupted(true));
            }
            Message::Ended(Role::SystemSound, error) => {
                tracing::warn!(%error, "the sound stream ended");
                if let Some(stream) = self.system_sound.take() {
                    stream.has_ended();
                    (self.report)(Event::SystemSound(false));
                }
            }
            Message::Microphone(id, result) => self.microphone_changed(&id, result),
            Message::HasWindow(open) => {
                self.window_closed = (!open).then(Instant::now);
                (self.report)(Event::Window(open));
            }
        }
        None
    }

    fn take_sound(&mut self, source: Source, sample: &Sample) {
        let Some(at) = sample.time() else { return };
        match sample.sound() {
            Ok(s) => {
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
        }
        if self.looked_at_streams.elapsed() >= STREAMS {
            let end = self.look_after_streams();
            self.looked_at_streams = Instant::now();
            if end.is_some() {
                return end;
            }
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

    /// Starts streams again that macOS has ended, and goes on with the microphone that the user
    /// wants.
    fn look_after_streams(&mut self) -> Option<Reason> {
        if let Some((since, reason)) = &self.lost {
            match start_main(&self.content, &self.plan, &mut self.microphone, self.inbox) {
                Ok(main) => {
                    self.main = Some(main);
                    (self.lost, self.asked_microphone) = (None, None);
                    (self.report)(Event::Interrupted(false));
                }
                Err(error) => {
                    let end = (error.is_refusal() || since.elapsed() >= WITHOUT_STREAM)
                        .then(|| Reason::Failed(reason.clone()));
                    if self.bad_streams.is_news() {
                        tracing::warn!(%error, "the recording does not start again");
                    }
                    return end;
                }
            }
        }
        self.follow_microphone();
        if self.needs_system_sound && self.system_sound.is_none() && self.start_system_sound() {
            (self.report)(Event::SystemSound(true));
        }
        None
    }

    fn tick(&mut self) {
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
        (self.report)(Event::Progress(Progress {
            length,
            paused,
            system,
            microphone: self.assembler.level(Source::Microphone),
            microphone_works: self.assembler.take_works(Source::Microphone),
            microphone_name: self.microphone.as_ref().map(|device| device.name.clone()),
            free: self.free,
        }));
    }

    /// Goes on with another microphone if the user changed it, or if ours is gone. macOS does
    /// not do that by itself. The recording does not wait for the answer.
    fn follow_microphone(&mut self) {
        let asked = |(_, since): &(Device, Instant)| since.elapsed() < CHANGE;
        if !self.plan.microphone || self.asked_microphone.as_ref().is_some_and(asked) {
            return;
        }
        let current = self.microphone.as_ref();
        let wanted = choose_microphone(&self.settings, current);
        let Some(wanted) = wanted.filter(|wanted| Some(wanted) != current) else { return };
        if let Some(main) = &self.main {
            main.use_microphone(&wanted.id, self.inbox);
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
                tracing::info!(waited = ?since.elapsed(), "the microphone was changed");
                self.microphone = Some(device);
            }
            // Tried again the next time.
            Err(error) if self.bad_microphones.is_news() => {
                tracing::warn!(%error, "the microphone was not changed");
            }
            Err(_) => {}
        }
    }

    fn start_system_sound(&mut self) -> bool {
        let stream = everything()
            .and_then(|filter| Stream::start(&filter, &Plan::system_sound(), None, self.inbox));
        match stream {
            Ok(stream) => self.system_sound = Some(stream),
            Err(error) if self.bad_streams.is_news() => {
                tracing::warn!(%error, "no sound of the Mac");
            }
            Err(_) => {}
        }
        self.system_sound.is_some()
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
        for stream in [self.main.take(), self.system_sound.take()].into_iter().flatten() {
            stream.stop();
        }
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
        if !self.assembler.timeline().has_started() {
            self.movie.discard();
            if let Some(speech) = self.speech {
                let _ = speech.session.delete();
            }
            return Ending::nothing(match reason {
                Reason::Asked | Reason::WindowClosed => {
                    Reason::Failed(CaptureError::NothingCaptured)
                }
                Reason::DiskFull | Reason::Failed(_) => reason,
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

/// Starts the stream with the picture. Goes on without the microphone if that does not work.
fn start_main(
    content: &Content,
    plan: &Plan,
    microphone: &mut Option<Device>,
    inbox: &Inbox,
) -> Result<Stream, CaptureError> {
    let start = |id| Stream::start(content.filter(), plan, id, inbox);
    let Some(Device { id, .. }) = microphone else { return start(None) };
    let error = match start(Some(id)) {
        Ok(stream) => return Ok(stream),
        Err(error) if error.is_refusal() => return Err(error),
        Err(error) => error,
    };
    let stream = start(None)?;
    tracing::warn!(%error, "the microphone cannot be used");
    *microphone = None;
    Ok(stream)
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
        let first = events.recv_timeout(Duration::from_secs(30)).unwrap();
        assert!(matches!(first, Event::Started { session: Some(_), .. }), "{first:?}");
        (recorder, events)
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

    /// Three seconds of 440 Hz at a quarter of the full loudness.
    fn write_tone(path: &Path) {
        const RATE: u32 = 48_000;
        let samples = (0..3 * RATE).flat_map(|frame| {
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
        write_tone(&tone);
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
        let mut child = process::Command::new(env::current_exe().unwrap())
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

//! The app at typical moments, for tests and for pictures of its windows.
//!
//! Every moment is reached with the events that the program would send, so whatever is shown can
//! really happen.

use std::path::{Path, PathBuf};

use jiff::{ToSpan, ZonedDateTime};

use super::{Action, App, Change, Effect, Event, History, Places, System};
use crate::{
    event::Event as TranscriberEvent,
    locale::Locale,
    naming::beside,
    recording::{
        CaptureError, Device, Ending, Event as RecorderEvent, Permission, Progress, Reason,
    },
    session::{FORMAT, Outcome},
    settings::{Model, Replacement, Settings},
    time::RecordingTime,
    update::News as UpdaterNews,
    video::PixelSize,
};

/// Bytes of the speech models.
const SIZES: [(Model, u64); 3] =
    [(Model::Compact, 557_000_000), (Model::Accurate, 1_434_000_000), (Model::Tiny, 102_000_000)];

/// How long the recording runs in the pictures, in milliseconds.
const LENGTH: u64 = (42 * 60 + 10) * 1000;

/// An app that is told what the program would tell it.
#[derive(Clone, Debug)]
pub struct Driver {
    /// The app.
    pub app: App,
    /// The time of the day.
    pub now: ZonedDateTime,
    places: Places,
    movie: PathBuf,
}

impl Driver {
    /// An app that is ready: every permission is given, and the usual model is there.
    #[must_use]
    pub fn new(places: Places, locale: Locale, now: ZonedDateTime) -> Self {
        let mut driver = Self::with_settings(places, welcomed(), locale, now);
        driver.models([0, SIZES[1].1, SIZES[2].1]);
        driver
    }

    /// An app that starts with these settings.
    #[must_use]
    pub fn with_settings(
        places: Places,
        settings: Settings,
        locale: Locale,
        now: ZonedDateTime,
    ) -> Self {
        let system = Self::system();
        let history = History::default();
        let (app, _) = App::new(places.clone(), settings, history, locale, system, &now);
        Self { app, now, places, movie: PathBuf::new() }
    }

    /// What macOS says on a Mac where everything is allowed.
    #[must_use]
    pub fn system() -> System {
        let device = |id: &str, name: &str| Device { id: id.into(), name: name.into() };
        let devices =
            vec![device("built-in", "MacBook Pro Microphone"), device("air", "AirPods Pro")];
        System {
            screen: true,
            microphone: Permission::Granted,
            default_device: devices.first().cloned(),
            devices,
            display: Some(PixelSize { width: 3024, height: 1964 }),
            login_item: false,
            icon_hidden: false,
        }
    }

    /// Something happens.
    pub fn send(&mut self, event: Event) -> Vec<Effect> {
        let effects = self.app.handle(event, &self.now);
        for effect in &effects {
            if let Effect::Record(order) = effect {
                self.movie.clone_from(&order.movie);
            }
        }
        effects
    }

    /// The user clicks something.
    pub fn click(&mut self, action: Action) -> Vec<Effect> {
        self.send(Event::Clicked(action))
    }

    /// The transcriber lists the models, with the bytes that are missing.
    pub fn models(&mut self, missing: [u64; 3]) -> Vec<Effect> {
        let lines = SIZES.into_iter().zip(missing).map(|((model, size), missing)| {
            Event::Models(TranscriberEvent::Model { id: model.id().into(), size, missing })
        });
        lines.flat_map(|line| self.send(line)).collect()
    }

    /// The user chooses an app and the recording starts. Gives its session folder.
    pub fn start(&mut self, app: &str) -> (PathBuf, Vec<Effect>) {
        self.click(Action::Choose);
        self.send(Event::Chosen(Some(app.into())));
        let session = self.places.sessions.join(self.now.strftime("%Y%m%dT%H%M%S").to_string());
        let started =
            RecorderEvent::Started { session: Some(session.clone()), bytes_per_second: 430_000 };
        let effects = self.send(Event::Recorder(started));
        (session, effects)
    }

    /// The recorder says how it goes.
    pub fn progress(&mut self, ms: u64, change: impl FnOnce(&mut Progress)) -> Vec<Effect> {
        let mut progress = Progress {
            length: length(ms),
            paused: false,
            system: Some(0.68),
            microphone: Some(0.34),
            microphone_works: true,
            microphone_name: Some("MacBook Pro Microphone".into()),
            free: Some(215_000_000_000),
        };
        change(&mut progress);
        self.send(Event::Recorder(RecorderEvent::Progress(progress)))
    }

    /// The recording is over.
    pub fn finish(&mut self, reason: Reason, ms: u64, session: Option<PathBuf>) -> Vec<Effect> {
        let movie = Some(self.movie.clone());
        let ending = Ending { reason, movie, session, length: length(ms) };
        self.send(Event::Recorder(RecorderEvent::Finished(ending)))
    }

    /// The transcriber says how far it is.
    pub fn written(&mut self, session: &Path, done_ms: u64, total_ms: u64) {
        let event = TranscriberEvent::Progress { done_ms, total_ms };
        self.send(Event::Transcriber(session.to_path_buf(), event));
    }

    /// The transcriber has finished.
    pub fn transcribed(&mut self, session: &Path, words: usize) -> Vec<Effect> {
        let files = ["srt", "md"].map(|extension| beside(&self.movie, extension));
        let outcome = Outcome {
            format: FORMAT,
            files: if words == 0 { Vec::new() } else { files.into() },
            words,
            echo_words: 0,
            skipped_segments: 0,
        };
        self.send(Event::Transcriber(session.to_path_buf(), TranscriberEvent::Finished(outcome)));
        self.send(Event::TranscriberEnded(session.to_path_buf(), Some(0)))
    }

    /// A whole meeting some time ago.
    fn past(&mut self, app: &str, before: jiff::Span, minutes: u64) {
        let now = self.now.clone();
        self.now = now.checked_sub(before).unwrap_or(now.clone());
        let (session, _) = self.start(app);
        self.finish(Reason::Asked, minutes * 60_000, Some(session.clone()));
        self.transcribed(&session, 9213);
        self.click(Action::Dismiss(super::News::Transcript));
        self.now = now;
    }
}

/// The settings after the first start.
#[must_use]
pub fn welcomed() -> Settings {
    let mut settings = Settings::default();
    settings.welcomed = true;
    settings
}

fn length(ms: u64) -> RecordingTime {
    RecordingTime(i64::try_from(ms).unwrap_or(0) * 1_000_000)
}

/// The app at every moment that looks different. The names are file names.
#[must_use]
pub fn moments(places: &Places, locale: Locale, now: &ZonedDateTime) -> Vec<(&'static str, App)> {
    let mut all = Vec::new();
    let mut keep = |name, driver: &Driver| all.push((name, driver.app.clone()));

    let mut ready = Driver::new(places.clone(), locale, now.clone());
    ready.past("Google Chrome", 2.days().hours(4), 47);
    ready.past("Zoom", 1.days(), 72);
    keep("ready", &ready);

    let mut d = ready.clone();
    d.click(Action::Choose);
    d.send(Event::Chosen(Some("Zoom".into())));
    keep("starting", &d);
    d.send(Event::Recorder(RecorderEvent::Interrupted(true)));
    keep("starting-slowly", &d);

    let mut recording = ready.clone();
    let (session, _) = recording.start("Zoom");
    recording.progress(LENGTH, |_| {});
    recording.written(&session, LENGTH - 15_000, LENGTH);
    keep("recording", &recording);

    let mut d = recording.clone();
    d.progress(LENGTH, |p| (p.paused, p.system, p.microphone) = (true, Some(0.0), Some(0.0)));
    keep("paused", &d);

    let mut d = recording.clone();
    d.click(Action::Mute(true));
    d.progress(LENGTH, |p| p.microphone = Some(0.0));
    keep("muted", &d);

    let mut d = recording.clone();
    d.click(Action::MuteApp(true));
    keep("app-muted", &d);
    d.send(Event::Recorder(RecorderEvent::CannotMute(CaptureError::NoAnswer("muting an app"))));
    keep("cannot-mute", &d);

    // A headset that was just connected and sends nothing.
    let mut d = recording.clone();
    for ms in [LENGTH, LENGTH + 31_000] {
        d.progress(ms, |p| {
            p.microphone_name = Some("AirPods Pro".into());
            (p.microphone, p.microphone_works) = (Some(0.0), false);
        });
    }
    keep("quiet", &d);

    let mut d = recording.clone();
    d.progress(LENGTH, |p| p.free = Some(1_800_000_000));
    keep("disk", &d);

    let mut d = recording.clone();
    d.send(Event::Recorder(RecorderEvent::Interrupted(true)));
    d.send(Event::Recorder(RecorderEvent::SystemSound(false)));
    d.send(Event::Recorder(RecorderEvent::Window(false)));
    keep("interrupted", &d);

    let mut d = recording.clone();
    d.click(Action::Stop);
    keep("saving", &d);

    let mut writing = recording.clone();
    writing.finish(Reason::Asked, LENGTH, Some(session.clone()));
    writing.written(&session, LENGTH / 100 * 62, LENGTH);
    keep("writing", &writing);

    let mut d = writing.clone();
    d.transcribed(&session, 9213);
    keep("done", &d);

    let mut d = writing.clone();
    for _ in 0..5 {
        d.send(Event::TranscriberEnded(session.clone(), None));
        d.send(Event::Timer(super::Timer::Job(session.clone())));
    }
    keep("failed", &d);

    let mut d = recording.clone();
    let error = CaptureError::File("No such file or directory".into());
    d.finish(Reason::Failed(error), LENGTH, Some(session));
    keep("problem", &d);

    let mut d = ready.clone();
    d.send(Event::System(System { screen: false, ..Driver::system() }));
    keep("permission", &d);

    let mut d = ready.clone();
    d.send(Event::System(System { microphone: Permission::Denied, ..Driver::system() }));
    keep("no-microphone", &d);

    let mut d = recording.clone();
    d.send(Event::System(System { icon_hidden: true, ..Driver::system() }));
    keep("hidden-icon", &d);

    let mut missing = ready.clone();
    missing.models(SIZES.map(|(_, size)| size));
    keep("model", &missing);

    let mut d = missing.clone();
    d.click(Action::Download(Model::Compact));
    let line = TranscriberEvent::Downloading { done: 214_000_000, total: SIZES[0].1 };
    d.send(Event::Downloader(Model::Compact, line.clone()));
    keep("download", &d);
    d.send(Event::DownloaderEnded(Model::Compact, Some(5)));
    keep("offline", &d);

    let mut d = missing;
    d.click(Action::Download(Model::Compact));
    d.send(Event::DownloaderEnded(Model::Compact, Some(1)));
    keep("broken", &d);

    let mut d = ready.clone();
    if let Ok(version) = "9.9.9".parse() {
        d.send(Event::Updater(UpdaterNews::Newest(Some(version))));
    }
    keep("update", &d);
    d.click(Action::Update);
    keep("updating", &d);
    d.send(Event::Updater(UpdaterNews::Failed));
    keep("update-failed", &d);
    d.click(Action::Update);
    d.click(Action::Choose);
    d.send(Event::Updater(UpdaterNews::Ready));
    keep("update-ready", &d);

    let mut d = Driver::with_settings(places.clone(), Settings::default(), locale, now.clone());
    d.send(Event::System(System {
        screen: false,
        microphone: Permission::NotAsked,
        ..Driver::system()
    }));
    d.models(SIZES.map(|(_, size)| size));
    keep("first-start", &d);
    d.send(Event::System(System { screen: false, ..Driver::system() }));
    d.click(Action::Download(Model::Compact));
    d.send(Event::Downloader(Model::Compact, line));
    keep("first-start-download", &d);

    let words =
        [("cu bơ nét", "Kubernetes"), ("đép lói", "deploy"), ("mun cáp chờ", "MoonCapture")];
    let replacements =
        words.map(|(h, w)| Replacement { heard: h.into(), written: w.into() }).into();
    let mut settings = welcomed();
    settings.replacements = replacements;
    let mut d = Driver::with_settings(places.clone(), settings, locale, now.clone());
    d.models([0, SIZES[1].1, SIZES[2].1]);
    d.click(Action::Set(Change::Model(Model::Compact)));
    keep("settings", &d);

    all
}

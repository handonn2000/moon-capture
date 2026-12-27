//! The app without macOS: what it shows, and what it does next.
//!
//! [`App`] is told everything that happens as an [`Event`] and answers with [`Effect`]s, which
//! the program carries out. What is on the screen is described by [`App::status`],
//! [`App::panel`], [`App::menu`], [`App::page`] and [`App::welcome`]. Nothing here calls macOS,
//! so all of it can be tested anywhere.

mod history;
mod jobs;
mod models;
mod pages;
mod panel;
mod strings;
#[cfg(test)]
mod tests;
#[cfg(any(test, feature = "tour"))]
pub mod tour;
mod updates;
mod view;

use std::{
    mem,
    path::{Path, PathBuf},
    time::Duration,
};

use jiff::ZonedDateTime;

use crate::{
    disk::DiskSpace,
    event::Event as TranscriberEvent,
    format::day,
    locale::Locale,
    naming::{beside, movie_path},
    recording::{
        CaptureError, Device, Ending, Event as RecorderEvent, Permission, Progress, Reason,
    },
    session::{FORMAT, Manifest, Outcome, Role, Session, Source, State, TranscriptRequest},
    settings::{Microphone, Model, Replacement, Settings, SystemSound},
    time::RecordingTime,
    update::{News as UpdaterNews, Version},
    video::PixelSize,
};

pub use history::{History, Recording};
use jobs::{Job, Jobs, Next};
use models::Models;
pub use strings::Text;
use updates::Updates;
pub use view::*;

/// How long a microphone may send nothing at the start before the user is told.
const QUIET: i64 = 30_000_000_000;

/// How often to look for a new version.
const LOOK: Duration = Duration::from_secs(6 * 60 * 60);

/// Notices that only matter while something is recorded.
const DISK: &str = "disk";
const WINDOW: &str = "window";
const WHILE_RECORDING: &[&str] = &[DISK, WINDOW];

/// The page of the project.
const WEBSITE: &str = "https://github.com/handonn2000/moon-capture";

/// Something that happened.
#[derive(Clone, Debug)]
pub enum Event {
    /// The user clicked something.
    Clicked(Action),
    /// What macOS says now. Comes when the app starts and whenever something of it is shown.
    System(System),
    /// The user has answered the question about the microphone.
    MicrophoneAnswer(bool),
    /// The user chose what to record: an app with this name, or the screen.
    Chosen(Option<String>),
    /// The user closed the picker.
    NotChosen,
    /// There was nothing to choose from.
    ChoosingFailed(CaptureError),
    /// News from the recorder.
    Recorder(RecorderEvent),
    /// A line from the transcriber that works on a session.
    Transcriber(PathBuf, TranscriberEvent),
    /// This transcriber has ended, with its exit code. A signal gives none.
    TranscriberEnded(PathBuf, Option<i32>),
    /// A line from a transcriber that looks after the models.
    Models(TranscriberEvent),
    /// A line from the transcriber that downloads a model.
    Downloader(Model, TranscriberEvent),
    /// This transcriber has ended.
    DownloaderEnded(Model, Option<i32>),
    /// What came of [`Effect::LookForUpdate`] or [`Effect::Update`].
    Updater(UpdaterNews),
    /// The time of an [`Effect::Later`] has come.
    Timer(Timer),
}

/// What macOS says about the user and the Mac.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct System {
    /// Whether the screen may be recorded.
    pub screen: bool,
    /// Whether the microphone may be recorded.
    pub microphone: Permission,
    /// The microphones that are connected.
    pub devices: Vec<Device>,
    /// The microphone that is chosen in System Settings.
    pub default_device: Option<Device>,
    /// Pixels of the main display.
    pub display: Option<PixelSize>,
    /// Whether the app opens at login.
    pub login_item: bool,
    /// Whether macOS hides the icon in the menu bar.
    pub icon_hidden: bool,
}

/// What to do later.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Timer {
    /// Look after a transcript.
    Job(PathBuf),
    /// Go on with a download.
    Download(Model),
    /// Look for a new version.
    Update,
}

/// Something that the program has to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Close the panel.
    ClosePanel,
    /// Let macOS ask for permission to record the screen.
    AskScreen,
    /// Let macOS ask for the microphone. The answer is an [`Event::MicrophoneAnswer`].
    AskMicrophone,
    /// Open the page of System Settings about recording the screen.
    OpenScreenSettings,
    /// Open the page of System Settings about the microphone.
    OpenMicrophoneSettings,
    /// Open the picker.
    OpenPicker,
    /// Take the screen on which the panel is.
    TakeScreen,
    /// Record what was chosen.
    Record(Box<Order>),
    /// Tell the recorder what the user wants.
    Pause,
    /// As above.
    Resume,
    /// As above.
    Mute(bool),
    /// As above.
    MuteApp(bool),
    /// As above.
    UseMicrophone(Microphone),
    /// As above.
    Stop,
    /// Start a transcriber for a session.
    Transcribe {
        /// The session folder.
        session: PathBuf,
        /// The speech model.
        model: Model,
        /// Whether to leave the graphics processor alone.
        without_graphics: bool,
    },
    /// End a transcriber.
    StopTranscriber(PathBuf),
    /// Delete a session folder.
    DeleteSession(PathBuf),
    /// Ask which models are there.
    ListModels,
    /// Start a transcriber that downloads a model.
    Download(Model),
    /// End it.
    StopDownload(Model),
    /// Delete a model.
    RemoveModel(Model),
    /// Write the settings.
    SaveSettings,
    /// Write the list of recordings.
    SaveHistory,
    /// Open a file with its program.
    Open(PathBuf),
    /// Open a folder. Create it if necessary.
    OpenFolder(PathBuf),
    /// Show a file in the Finder.
    Reveal(PathBuf),
    /// Open an address in the browser.
    OpenAddress(&'static str),
    /// Ask for a folder. The answer is a [`Change::Folder`].
    ChooseFolder,
    /// Open the panel.
    ShowPanel,
    /// Open the settings window.
    ShowSettings(Page),
    /// Open the window of the first start.
    ShowWelcome,
    /// Close it.
    CloseWelcome,
    /// Let macOS ask whether the app may send notices.
    AskNotices,
    /// Open the app at login, or not.
    SetLoginItem(bool),
    /// Tell the user something in the notification centre.
    Notify(Notice),
    /// Take back notices of these kinds, because they are not true any more.
    ForgetNotices(&'static [&'static str]),
    /// Send a [`Event::Timer`] after a while.
    Later(Duration, Timer),
    /// Ask for the newest version. The answer is an [`Event::Updater`].
    LookForUpdate,
    /// Download this version and check it. It is installed later.
    Update(Version),
    /// Install it and open the app again as soon as the program has ended, which is next.
    FinishUpdate,
    /// End the program.
    Quit,
}

/// Everything that the recorder needs, except for what was chosen.
#[derive(Clone, Debug, PartialEq)]
pub struct Order {
    /// The movie.
    pub movie: PathBuf,
    /// The folder for sessions and what the transcriber has to know, if there is to be a
    /// transcript.
    pub session: Option<(PathBuf, Manifest)>,
    /// Sound, size and quality.
    pub settings: Settings,
}

/// Folders of the app.
#[derive(Clone, Debug)]
pub struct Places {
    /// Unfinished transcripts.
    pub sessions: PathBuf,
    /// Recordings, if the user has not chosen another folder.
    pub movies: PathBuf,
}

/// What the recorder is doing.
#[derive(Clone, Debug, PartialEq)]
enum Phase {
    Idle,
    /// The picker may be open. macOS does not always say when it is closed.
    Choosing,
    Starting(Live),
    Recording(Live),
    Stopping(Live),
}

/// A recording that runs.
#[derive(Clone, Debug, PartialEq)]
struct Live {
    title: String,
    /// Whether an app is recorded and not a screen.
    is_app: bool,
    started_at: ZonedDateTime,
    movie: PathBuf,
    session: Option<PathBuf>,
    bytes_per_second: u64,
    progress: Progress,
    muted: bool,
    /// Whether it is muted because the user has chosen no microphone.
    switched_off: bool,
    /// Whether the microphone has ever sent anything, and since when we wait for it.
    works: bool,
    quiet_since: RecordingTime,
    /// Whether the user does not hear the recorded app, and whether macOS has refused that.
    app_muted: bool,
    cannot_mute: bool,
    interrupted: bool,
    window_closed: bool,
    no_system_sound: bool,
    warned_about_disk: bool,
}

impl Live {
    /// Takes the progress and looks whether the microphone works.
    ///
    /// Only a microphone that has never sent anything is suspicious. Many headsets send
    /// nothing while nobody speaks.
    fn follow(&mut self, progress: Progress) {
        let changed = progress.microphone_name != self.progress.microphone_name;
        if changed || progress.paused {
            self.quiet_since = progress.length;
        }
        self.works = (self.works && !changed) || progress.microphone_works;
        self.progress = progress;
    }

    fn microphone_is_dead(&self) -> bool {
        let waited = self.progress.length.0 - self.quiet_since.0;
        self.progress.microphone.is_some() && !self.muted && !self.works && waited >= QUIET
    }

    /// How long the disk lasts in milliseconds, once it is nearly full.
    fn disk_left(&self) -> Option<(u64, u64)> {
        let free = self.progress.free?;
        let left = free.saturating_sub(DiskSpace::FULL) * 1000 / self.bytes_per_second.max(1);
        (DiskSpace::of(free) != DiskSpace::Fine).then_some((free, left))
    }
}

/// A transcript that is finished.
#[derive(Clone, Debug, PartialEq)]
struct Done {
    title: String,
    length_ms: u64,
    words: usize,
    movie: PathBuf,
    transcript: Option<PathBuf>,
}

/// A recording that ended in a way that the user should know about.
#[derive(Clone, Debug, PartialEq)]
struct Problem {
    reason: Reason,
    length_ms: u64,
    movie: Option<PathBuf>,
}

/// The app.
#[derive(Clone, Debug)]
pub struct App {
    places: Places,
    settings: Settings,
    system_locale: Locale,
    history: History,
    system: System,
    phase: Phase,
    jobs: Jobs,
    models: Models,
    updates: Updates,
    done: Option<Done>,
    problem: Option<Problem>,
    /// What the user wanted when macOS asked about the microphone.
    after_answer: Option<Action>,
    /// What the switches in the panel go back to.
    last_system_sound: SystemSound,
    last_microphone: Microphone,
    quitting: bool,
}

impl App {
    /// The app after a start. Looks for transcripts that are not finished.
    #[must_use]
    pub fn new(
        places: Places,
        settings: Settings,
        history: History,
        system_locale: Locale,
        system: System,
        now: &ZonedDateTime,
    ) -> (Self, Vec<Effect>) {
        let mut app = Self {
            places,
            last_system_sound: match settings.system_sound {
                SystemSound::Off => SystemSound::default(),
                sound => sound,
            },
            last_microphone: match &settings.microphone {
                Microphone::Off => Microphone::default(),
                microphone => microphone.clone(),
            },
            settings,
            system_locale,
            history,
            system,
            phase: Phase::Idle,
            jobs: Jobs::default(),
            models: Models::default(),
            updates: Updates::default(),
            done: None,
            problem: None,
            after_answer: None,
            quitting: false,
        };
        app.history.look();
        // After a crash, their buttons are still there. They would stop the next recording.
        let mut effects = vec![Effect::ListModels, Effect::ForgetNotices(WHILE_RECORDING)];
        if !app.settings.welcomed {
            effects.push(Effect::ShowWelcome);
        }
        effects.extend(app.look_for_update());
        effects.extend(app.recover(now));
        effects.extend(app.start_job());
        (app, effects)
    }

    /// The settings, to be saved.
    #[must_use]
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// The recordings, to be saved.
    #[must_use]
    pub fn history(&self) -> &History {
        &self.history
    }

    /// Whether something is recorded or about to be.
    #[must_use]
    pub fn is_recording(&self) -> bool {
        matches!(self.phase, Phase::Starting(_) | Phase::Recording(_) | Phase::Stopping(_))
    }

    /// Language of the interface.
    #[must_use]
    pub fn locale(&self) -> Locale {
        self.settings.locale.unwrap_or(self.system_locale)
    }

    fn text(&self) -> Text {
        Text(self.locale())
    }

    fn folder(&self) -> PathBuf {
        self.settings.folder.clone().unwrap_or_else(|| self.places.movies.clone())
    }

    /// Takes what happened, and says what to do.
    pub fn handle(&mut self, event: Event, now: &ZonedDateTime) -> Vec<Effect> {
        match event {
            Event::Clicked(action) => self.click(action),
            Event::System(system) => {
                self.system = system;
                self.history.look();
                Vec::new()
            }
            Event::MicrophoneAnswer(allowed) => {
                self.system.microphone =
                    if allowed { Permission::Granted } else { Permission::Denied };
                self.after_answer.take().map_or_else(Vec::new, |action| self.click(action))
            }
            Event::Chosen(app) => self.begin(app, now),
            Event::NotChosen => {
                if self.phase == Phase::Choosing {
                    self.phase = Phase::Idle;
                }
                Vec::new()
            }
            Event::ChoosingFailed(error) => {
                if self.phase == Phase::Choosing {
                    self.phase = Phase::Idle;
                    self.set_problem(Reason::Failed(error), 0, None);
                }
                Vec::new()
            }
            Event::Recorder(event) => self.hear_recorder(event),
            Event::Transcriber(session, event) => {
                self.jobs.hear(&session, event);
                Vec::new()
            }
            Event::TranscriberEnded(session, code) => self.transcriber_ended(&session, code),
            Event::Models(event) => {
                self.models.hear(event);
                self.models_changed()
            }
            Event::Downloader(model, event) => {
                self.models.hear_download(model, event);
                Vec::new()
            }
            Event::DownloaderEnded(model, code) => {
                let mut effects = self.models.download_ended(model, code);
                effects.extend(self.models_changed());
                effects
            }
            Event::Timer(Timer::Job(session)) => {
                self.jobs.wake(&session);
                self.start_job()
            }
            Event::Timer(Timer::Download(model)) => self.models.go_on(model),
            Event::Timer(Timer::Update) => self.look_for_update(),
            Event::Updater(news) => {
                self.updates.hear(news);
                // Whoever has begun something else in the meantime decides when.
                let now = news == UpdaterNews::Ready && self.phase == Phase::Idle;
                if now { self.update() } else { Vec::new() }
            }
        }
    }

    fn click(&mut self, action: Action) -> Vec<Effect> {
        match action {
            Action::Choose | Action::RecordScreen => self.choose(action),
            Action::Pause
            | Action::Resume
            | Action::Mute(_)
            | Action::MuteApp(_)
            | Action::Stop => self.steer(action),
            Action::Set(change) => self.change(change),
            Action::Open(path) => {
                self.done = None;
                vec![Effect::ClosePanel, Effect::Open(path)]
            }
            Action::Reveal(path) => vec![Effect::ClosePanel, Effect::Reveal(path)],
            Action::OpenFolder => vec![Effect::ClosePanel, Effect::OpenFolder(self.folder())],
            Action::ChooseFolder => vec![Effect::ClosePanel, Effect::ChooseFolder],
            Action::AllowScreen => self.allow_screen(),
            Action::AllowMicrophone => self.allow_microphone(),
            Action::Download(model) => self.models.download(model),
            Action::CancelDownload(model) => self.models.cancel(model),
            Action::RemoveModel(model) => vec![Effect::RemoveModel(model)],
            Action::Retry(session) => {
                self.jobs.try_again(&session);
                self.start_job()
            }
            Action::Skip(session) => {
                self.jobs.remove(&session);
                vec![Effect::DeleteSession(session)]
            }
            Action::AddWord => {
                let empty = Replacement { heard: String::new(), written: String::new() };
                self.settings.replacements.push(empty);
                Vec::new()
            }
            Action::EditWord { index, heard, text } => {
                let Some(word) = self.settings.replacements.get_mut(index) else {
                    return Vec::new();
                };
                *(if heard { &mut word.heard } else { &mut word.written }) = text;
                vec![Effect::SaveSettings]
            }
            Action::RemoveWord(index) => {
                if index < self.settings.replacements.len() {
                    self.settings.replacements.remove(index);
                }
                vec![Effect::SaveSettings]
            }
            Action::ShowPanel => vec![Effect::ShowPanel],
            Action::ShowSettings(page) => vec![Effect::ClosePanel, Effect::ShowSettings(page)],
            Action::Begin => {
                self.settings.welcomed = true;
                vec![Effect::SaveSettings, Effect::CloseWelcome, Effect::AskNotices]
            }
            Action::LoginItem(on) => {
                self.system.login_item = on;
                vec![Effect::SetLoginItem(on)]
            }
            Action::Website => vec![Effect::OpenAddress(WEBSITE)],
            Action::Dismiss(news) => {
                match news {
                    News::Transcript => self.done = None,
                    News::Problem => self.problem = None,
                    News::Update => self.updates.hide(),
                }
                Vec::new()
            }
            Action::Update => self.update(),
            Action::Quit => self.quit(),
        }
    }

    /// Looks now and again later. The timer also runs while the user does not want it, so that
    /// there is always exactly one.
    fn look_for_update(&self) -> Vec<Effect> {
        let look = self.settings.updates.then_some(Effect::LookForUpdate);
        look.into_iter().chain([Effect::Later(LOOK, Timer::Update)]).collect()
    }

    /// Takes the next step to the new version, but never while something is recorded.
    fn update(&mut self) -> Vec<Effect> {
        if self.is_recording() {
            return Vec::new();
        }
        if self.updates.is_ready() {
            self.quitting = true;
            let mut effects = vec![Effect::FinishUpdate];
            effects.extend(self.leave());
            return effects;
        }
        self.updates.begin().map(Effect::Update).into_iter().collect()
    }

    /// macOS shows its question only once, and it has a button for System Settings. After that,
    /// asking only puts the app into the list there.
    fn allow_screen(&mut self) -> Vec<Effect> {
        if self.settings.asked_for_screen {
            return vec![Effect::ClosePanel, Effect::AskScreen, Effect::OpenScreenSettings];
        }
        self.settings.asked_for_screen = true;
        vec![Effect::ClosePanel, Effect::SaveSettings, Effect::AskScreen]
    }

    /// Whoever allows the microphone wants to record it.
    fn allow_microphone(&mut self) -> Vec<Effect> {
        let mut effects = Vec::new();
        if self.settings.microphone == Microphone::Off {
            effects.extend(self.change(Change::MicrophoneOn(true)));
        }
        effects.push(match self.system.microphone {
            Permission::NotAsked => Effect::AskMicrophone,
            _ => Effect::OpenMicrophoneSettings,
        });
        effects
    }

    /// The settings for a recording that starts now. A microphone that the user has refused does
    /// not get a track, because it would stay silent.
    fn effective_settings(&self) -> Settings {
        let mut settings = self.settings.clone();
        if self.system.microphone == Permission::Denied {
            settings.microphone = Microphone::Off;
        }
        settings
    }

    /// The user wants to record. Everything that is missing is asked for first.
    fn choose(&mut self, action: Action) -> Vec<Effect> {
        if self.is_recording() || self.quitting {
            return Vec::new();
        }
        if !self.system.screen {
            return self.allow_screen();
        }
        if self.settings.microphone != Microphone::Off
            && self.system.microphone == Permission::NotAsked
        {
            self.after_answer = Some(action);
            return vec![Effect::AskMicrophone];
        }
        self.problem = None;
        self.phase = Phase::Choosing;
        let way =
            if action == Action::RecordScreen { Effect::TakeScreen } else { Effect::OpenPicker };
        vec![Effect::ClosePanel, way]
    }

    /// Something was chosen, so the recording begins. That counts even if macOS has said before
    /// that the picker was closed.
    fn begin(&mut self, app: Option<String>, now: &ZonedDateTime) -> Vec<Effect> {
        if self.is_recording() || self.quitting {
            return Vec::new();
        }
        let is_app = app.is_some();
        let title = app.unwrap_or_else(|| self.text().whole_screen().to_owned());
        let movie = movie_path(&self.folder(), now, &title);
        let settings = self.effective_settings();
        let sound = !Source::wanted(&settings).is_empty();
        let session = (settings.transcript && sound).then(|| {
            let manifest = Manifest {
                format: FORMAT,
                title: title.clone(),
                started_at: Some(now.clone()),
                movie: movie.clone(),
                state: State::Recording,
                sources: Vec::new(),
                transcript: TranscriptRequest::new(&settings, self.locale()),
            };
            (self.places.sessions.clone(), manifest)
        });
        self.done = None;
        self.phase = Phase::Starting(Live {
            title,
            is_app,
            started_at: now.clone(),
            movie: movie.clone(),
            session: None,
            bytes_per_second: 0,
            progress: Progress::default(),
            muted: false,
            switched_off: false,
            works: false,
            quiet_since: RecordingTime::ZERO,
            app_muted: false,
            cannot_mute: false,
            interrupted: false,
            window_closed: false,
            no_system_sound: false,
            warned_about_disk: false,
        });
        vec![Effect::Record(Box::new(Order { movie, session, settings }))]
    }

    /// Commands for a recording that runs. One that is about to start can only be cancelled.
    fn steer(&mut self, action: Action) -> Vec<Effect> {
        let live = match &mut self.phase {
            Phase::Recording(live) => live,
            Phase::Starting(live) if action == Action::Stop => live,
            _ => return Vec::new(),
        };
        match action {
            Action::Pause => {
                live.progress.paused = true;
                vec![Effect::Pause]
            }
            Action::Resume => {
                live.progress.paused = false;
                vec![Effect::Resume]
            }
            Action::Mute(muted) => {
                live.muted = muted;
                live.switched_off = false;
                vec![Effect::Mute(muted)]
            }
            Action::MuteApp(muted) if live.is_app => {
                live.app_muted = muted;
                live.cannot_mute = false;
                vec![Effect::MuteApp(muted)]
            }
            Action::MuteApp(_) => Vec::new(),
            _ => {
                self.phase = Phase::Stopping(live.clone());
                vec![Effect::Stop]
            }
        }
    }

    fn change(&mut self, change: Change) -> Vec<Effect> {
        let mut effects = vec![Effect::SaveSettings];
        let s = &mut self.settings;
        match change {
            Change::Folder(folder) => s.folder = Some(folder),
            Change::SystemSound(sound) => s.system_sound = sound,
            Change::SystemSoundOn(on) => {
                s.system_sound = if on { self.last_system_sound } else { SystemSound::Off };
            }
            Change::Microphone(microphone) => {
                s.microphone = microphone.clone();
                effects.extend(self.change_live_microphone(microphone));
            }
            Change::MicrophoneOn(on) => {
                s.microphone = if on { self.last_microphone.clone() } else { Microphone::Off };
            }
            Change::VideoSize(size) => s.video_size = size,
            Change::FrameRate(rate) => s.frame_rate = rate,
            Change::Codec(codec) => s.codec = codec,
            Change::Quality(quality) => s.quality = quality,
            Change::ShowPointer(show) => s.show_pointer = show,
            Change::Transcript(on) => s.transcript = on,
            Change::Model(model) => {
                s.model = model;
                self.jobs.use_model(model);
                effects.extend(self.start_job());
            }
            Change::Language(language) => s.language = language,
            Change::Punctuation(on) => s.punctuation = on,
            Change::Locale(locale) => s.locale = locale,
            Change::Appearance(appearance) => s.appearance = appearance,
            Change::Updates(on) => {
                s.updates = on;
                effects.extend(on.then_some(Effect::LookForUpdate));
            }
        }
        let s = &self.settings;
        if s.system_sound != SystemSound::Off {
            self.last_system_sound = s.system_sound;
        }
        if s.microphone != Microphone::Off {
            self.last_microphone = s.microphone.clone();
        }
        effects
    }

    /// The microphone of a recording that runs. Its track is there until the end, so without a
    /// microphone it is silent. Whoever has muted it stays muted with another one.
    fn change_live_microphone(&mut self, microphone: Microphone) -> Vec<Effect> {
        let Phase::Recording(live) = &mut self.phase else { return Vec::new() };
        if live.progress.microphone.is_none() {
            return Vec::new();
        }
        if microphone == Microphone::Off {
            live.switched_off |= !live.muted;
            live.muted = true;
            return vec![Effect::Mute(true)];
        }
        let mut effects = vec![Effect::UseMicrophone(microphone)];
        if mem::take(&mut live.switched_off) {
            live.muted = false;
            effects.push(Effect::Mute(false));
        }
        effects
    }

    /// Ends the program, but not before a recording is saved.
    fn quit(&mut self) -> Vec<Effect> {
        self.quitting = true;
        match &self.phase {
            Phase::Starting(_) | Phase::Recording(_) => self.steer(Action::Stop),
            Phase::Stopping(_) => Vec::new(),
            Phase::Idle | Phase::Choosing => self.leave(),
        }
    }

    /// Transcribers go on without the app. Downloads would, too, but nobody could see them.
    fn leave(&mut self) -> Vec<Effect> {
        let mut effects = self.models.cancel_all();
        effects.push(Effect::Quit);
        effects
    }

    fn hear_recorder(&mut self, event: RecorderEvent) -> Vec<Effect> {
        let text = self.text();
        match event {
            RecorderEvent::Started { session, bytes_per_second } => {
                // The user may have cancelled it a moment too late. Then it is saved like any other.
                let (Phase::Starting(live) | Phase::Stopping(live)) = &mut self.phase else {
                    return Vec::new();
                };
                live.session.clone_from(&session);
                live.bytes_per_second = bytes_per_second;
                if let Some(session) = session {
                    let (title, movie) = (live.title.clone(), live.movie.clone());
                    let mut job = Job::new(session, title, movie, self.settings.model);
                    job.live = true;
                    self.jobs.add(job);
                }
                if let Phase::Starting(live) = &self.phase {
                    self.phase = Phase::Recording(live.clone());
                }
                self.start_job()
            }
            RecorderEvent::Progress(progress) => {
                let Phase::Recording(live) = &mut self.phase else { return Vec::new() };
                live.follow(progress);
                match live.disk_left() {
                    Some((_, left)) if !live.warned_about_disk => {
                        live.warned_about_disk = true;
                        vec![Effect::Notify(Notice {
                            kind: DISK,
                            title: text.disk_low().into(),
                            text: text.disk_notice(left),
                            click: Action::ShowPanel,
                            buttons: vec![button(text.stop(), Action::Stop)],
                        })]
                    }
                    _ => Vec::new(),
                }
            }
            RecorderEvent::SystemSound(works) => {
                self.with_live(|live| live.no_system_sound = !works);
                Vec::new()
            }
            RecorderEvent::Interrupted(interrupted) => {
                self.with_live(|live| live.interrupted = interrupted);
                Vec::new()
            }
            RecorderEvent::CannotMute(_) => {
                self.with_live(|live| (live.app_muted, live.cannot_mute) = (false, true));
                Vec::new()
            }
            RecorderEvent::Window(open) => {
                self.with_live(|live| live.window_closed = !open);
                let Phase::Recording(live) = &self.phase else { return Vec::new() };
                if open {
                    return vec![Effect::ForgetNotices(&[WINDOW])];
                }
                let (title, note) = text.window_closed_notice(&live.title);
                vec![Effect::Notify(Notice {
                    kind: WINDOW,
                    title,
                    text: note.into(),
                    click: Action::ShowPanel,
                    buttons: vec![button(text.stop(), Action::Stop)],
                })]
            }
            RecorderEvent::Finished(ending) => self.recorder_finished(ending),
        }
    }

    fn with_live(&mut self, change: impl FnOnce(&mut Live)) {
        if let Phase::Starting(live) | Phase::Recording(live) = &mut self.phase {
            change(live);
        }
    }

    fn recorder_finished(&mut self, ending: Ending) -> Vec<Effect> {
        let phase = mem::replace(&mut self.phase, Phase::Idle);
        let (Phase::Starting(live) | Phase::Recording(live) | Phase::Stopping(live)) = phase else {
            return Vec::new();
        };
        let Ending { reason, movie, session, length } = ending;
        let length_ms = u64::try_from(length.0 / 1_000_000).unwrap_or(0);
        // Their buttons would stop the next recording.
        let mut effects = vec![Effect::ForgetNotices(WHILE_RECORDING)];

        match (&live.session, &session) {
            (Some(started), None) => {
                // Nothing was captured, and the recorder has deleted the session.
                effects.push(Effect::StopTranscriber(started.clone()));
                self.jobs.remove(started);
            }
            (_, Some(session)) => {
                if let Some(job) = self.jobs.get(session) {
                    job.live = false;
                    job.total_ms = length_ms;
                }
            }
            (None, None) => {}
        }
        if let Some(movie) = &movie {
            self.history.add(Recording {
                title: live.title.clone(),
                started_at: live.started_at.clone(),
                length_ms,
                movie: movie.clone(),
                there: true,
            });
            effects.push(Effect::SaveHistory);
        }
        effects.extend(self.tell_about_ending(&live, &reason, length_ms, movie.as_deref()));
        self.set_problem(reason, length_ms, movie);
        effects.extend(self.start_job());
        if self.quitting {
            effects.extend(self.leave());
        }
        effects
    }

    /// A recording that the user did not end is worth a notification.
    fn tell_about_ending(
        &self,
        live: &Live,
        reason: &Reason,
        length_ms: u64,
        movie: Option<&Path>,
    ) -> Option<Effect> {
        let text = self.text();
        let title = match reason {
            Reason::Asked | Reason::Failed(CaptureError::StoppedByUser) => return None,
            Reason::WindowClosed => text.stopped_window(&live.title),
            Reason::DiskFull => text.stopped_disk().into(),
            Reason::Failed(_) if movie.is_none() => text.not_started().into(),
            Reason::Failed(_) => text.has_stopped().into(),
        };
        let mut lines = Vec::new();
        if let Reason::Failed(error) = reason {
            lines.push(self.explain(error));
        }
        if movie.is_some() {
            lines.push(text.saved_notice(length_ms, live.session.is_some()));
        }
        let reveal = movie.map(|movie| Action::Reveal(movie.into()));
        Some(Effect::Notify(Notice {
            kind: "ended",
            title,
            text: lines.join(" "),
            click: reveal.clone().unwrap_or(Action::ShowPanel),
            buttons: reveal.map(|r| button(text.show_in_finder(), r)).into_iter().collect(),
        }))
    }

    /// Remembers why a recording has ended, if the user should know.
    fn set_problem(&mut self, reason: Reason, length_ms: u64, movie: Option<PathBuf>) {
        match reason {
            Reason::Asked | Reason::WindowClosed | Reason::Failed(CaptureError::StoppedByUser) => {}
            // The panel asks for the permission.
            Reason::Failed(CaptureError::ScreenNotAllowed) => self.system.screen = false,
            _ => self.problem = Some(Problem { reason, length_ms, movie }),
        }
    }

    /// An error in words that help.
    fn explain(&self, error: &CaptureError) -> String {
        let text = self.text();
        match error {
            CaptureError::ScreenNotAllowed => text.screen_missing_note().into(),
            CaptureError::NoDisplay => text.no_display().into(),
            CaptureError::StoppedByUser | CaptureError::NothingCaptured => {
                text.nothing_captured().into()
            }
            CaptureError::TooSlow => text.too_slow().into(),
            CaptureError::NoAnswer(_) => text.no_answer().into(),
            CaptureError::File(error) => text.file_error(error),
            CaptureError::System { message, code, .. } => format!("{message} ({code})"),
        }
    }

    /// Starts the next transcriber if there is something to do.
    fn start_job(&mut self) -> Vec<Effect> {
        let start = |(job, without_graphics): (&Job, bool)| Effect::Transcribe {
            session: job.session.clone(),
            model: job.model,
            without_graphics,
        };
        self.jobs.start_next().map(start).into_iter().collect()
    }

    fn transcriber_ended(&mut self, session: &Path, code: Option<i32>) -> Vec<Effect> {
        let mut effects = match self.jobs.ended(session, code) {
            None => Vec::new(),
            Some(Next::Finished(job, outcome)) => self.transcript_done(&job, &outcome),
            Some(Next::Rest(pause)) => {
                vec![Effect::Later(pause, Timer::Job(session.to_path_buf()))]
            }
            // The panel says it, and the download is one click away.
            Some(Next::NoModel) => {
                self.jobs.use_model(self.settings.model);
                vec![Effect::ListModels]
            }
            Some(Next::GivenUp) => {
                let text = self.text();
                vec![Effect::Notify(Notice {
                    kind: "transcript",
                    title: text.transcript_failed().into(),
                    text: text.transcript_failed_note().into(),
                    click: Action::ShowPanel,
                    buttons: vec![button(text.try_again(), Action::Retry(session.to_path_buf()))],
                })]
            }
        };
        effects.extend(self.start_job());
        effects
    }

    fn transcript_done(&mut self, job: &Job, outcome: &Outcome) -> Vec<Effect> {
        let text = self.text();
        let transcript = beside(&job.movie, "md");
        let transcript = outcome.files.contains(&transcript).then_some(transcript);
        let done = Done {
            title: job.title.clone(),
            length_ms: job.total_ms,
            words: outcome.words,
            movie: job.movie.clone(),
            transcript,
        };
        let open = done.transcript.clone().map(Action::Open);
        let reveal = Action::Reveal(done.movie.clone());
        let buttons = open.clone().map(|open| button(text.open_transcript(), open));
        let notice = Notice {
            kind: "transcript",
            title: text.transcript_done().into(),
            text: text.done_notice(&done.title, done.length_ms),
            click: open.unwrap_or_else(|| reveal.clone()),
            buttons: buttons.into_iter().chain([button(text.show_in_finder(), reveal)]).collect(),
        };
        self.done = Some(done);
        vec![Effect::DeleteSession(job.session.clone()), Effect::Notify(notice)]
    }

    /// A model may have been downloaded or deleted.
    fn models_changed(&mut self) -> Vec<Effect> {
        for model in Model::ALL {
            if self.models.is_ready(model) {
                self.jobs.model_is_there(model);
            }
        }
        self.start_job()
    }

    /// Takes up the sessions that an earlier run of the app has left behind.
    fn recover(&mut self, now: &ZonedDateTime) -> Vec<Effect> {
        let text = self.text();
        let mut effects = Vec::new();
        for session in Session::all(&self.places.sessions) {
            // Another copy of the app records it.
            if session.is_locked(Role::Recorder) {
                continue;
            }
            let dir = session.dir().to_path_buf();
            let Ok(manifest) = session.manifest() else { continue };
            let model = Model::with_id(&manifest.transcript.model).unwrap_or_default();
            // 16 bits, 16,000 times per second.
            let sounds = manifest.sources.iter().map(|source| session.sound(*source));
            let longest = sounds.filter_map(|path| path.metadata().ok()).map(|m| m.len()).max();
            let length_ms = longest.unwrap_or(0) / 32;
            let mut job =
                Job::new(dir.clone(), manifest.title.clone(), manifest.movie.clone(), model);
            job.total_ms = length_ms;
            if let Some(outcome) = session.outcome() {
                effects.extend(self.transcript_done(&job, &outcome));
                continue;
            }
            self.jobs.add(job);
            let started_at = manifest.started_at.unwrap_or_else(|| now.clone());
            let movie = manifest.movie;
            // Told already, if an earlier run did not get further than this.
            let told = manifest.state == State::Stopped || self.history.has(&movie);
            if told || !movie.is_file() {
                continue;
            }
            let reveal = Action::Reveal(movie.clone());
            effects.push(Effect::Notify(Notice {
                kind: "recovered",
                title: text.recovered(&day(&started_at, now, text.0)),
                text: text.recovered_note(length_ms),
                click: reveal.clone(),
                buttons: vec![button(text.show_in_finder(), reveal)],
            }));
            self.history.add(Recording {
                title: manifest.title,
                started_at,
                length_ms,
                movie,
                there: true,
            });
            effects.push(Effect::SaveHistory);
        }
        effects
    }
}

fn button(title: &str, action: Action) -> Button {
    Button { title: title.to_owned(), action }
}

//! Carries out what the core decides, and tells it what has happened.
//!
//! Everything here runs on the main thread. Whoever is on another thread uses [`post`].

use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::VecDeque,
    env, fs,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchTime};
use jiff::ZonedDateTime;
use mooncapture_capture::{
    content::{self, Content},
    device,
    meter::Meter,
    permission,
    picker::{Choice, Picker},
    recorder::{Recorder, Request},
};
use mooncapture_core::{
    files::create_private_dir,
    helper::{Helper, Task},
    locale::Locale,
    paths,
    recording::{CaptureError, Ending, Event as RecorderEvent, Reason},
    session::Session,
    settings::{Appearance, Microphone, Settings},
    ui::{Action, App, Change, Control, Effect, Event, History, Order, Page, Places, System},
    update::{News as UpdaterNews, Updater, Version, Waiting},
};
use objc2::{MainThreadMarker, rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{
    NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication,
    NSApplicationTerminateReply, NSModalResponseOK, NSOpenPanel, NSWindow, NSWorkspace,
    NSWorkspaceOpenConfiguration,
};
use objc2_foundation::{NSArray, NSLocale, NSString, NSURL, ns_string};
use objc2_service_management::{SMAppService, SMAppServiceStatus};

use super::{
    children::Children, delegate::Delegate, log, notices::Notices, rows, settings::SettingsWindow,
    status::StatusItem, welcome::WelcomeWindow,
};

/// How often macOS is asked about permissions while the first window is open.
const WATCH: Duration = Duration::from_secs(1);

/// Where everything is.
#[derive(Clone, Debug)]
pub(super) struct Folders {
    data: PathBuf,
    movies: PathBuf,
    logs: PathBuf,
}

impl Folders {
    /// The usual places. `MOONCAPTURE_HOME` puts everything into one folder, for tests.
    pub(super) fn find() -> Option<Self> {
        if let Some(home) = env::var_os("MOONCAPTURE_HOME").map(PathBuf::from) {
            let folder = |name| home.join(name);
            return Some(Self {
                data: folder("data"),
                movies: folder("movies"),
                logs: folder("logs"),
            });
        }
        Some(Self {
            data: paths::data_dir()?,
            movies: paths::movies_dir()?,
            logs: env::home_dir()?.join("Library/Logs/MoonCapture"),
        })
    }

    /// Makes the folders that are missing. The one for recordings is made when it is needed.
    pub(super) fn prepare(&self) -> std::io::Result<()> {
        if !self.data.is_dir() {
            create_private_dir(&self.data)?;
        }
        fs::create_dir_all(&self.logs)
    }

    pub(super) fn log(&self) -> PathBuf {
        self.logs.join("app.log")
    }

    pub(super) fn lock(&self) -> PathBuf {
        self.data.join("app.lock")
    }

    fn settings(&self) -> PathBuf {
        self.data.join("settings.json")
    }

    fn history(&self) -> PathBuf {
        self.data.join("history.json")
    }
}

/// How far the end of the program is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Quitting {
    No,
    /// macOS waits until the recording is saved.
    Asked,
    Now,
}

/// The program.
pub(super) struct Program {
    folders: Folders,
    app: RefCell<App>,
    events: RefCell<VecDeque<Event>>,
    busy: Cell<bool>,
    will_draw: Cell<bool>,
    looking: Cell<bool>,
    watching: Cell<bool>,
    choosing_folder: Cell<bool>,
    /// Whether the picker of macOS may be open.
    picking: Cell<bool>,
    quitting: Cell<Quitting>,
    delegate: Retained<Delegate>,
    icon: StatusItem,
    settings: OnceCell<SettingsWindow>,
    welcome: OnceCell<WelcomeWindow>,
    notices: Notices,
    picker: OnceCell<Picker>,
    content: RefCell<Option<Content>>,
    recorder: RefCell<Option<Recorder>>,
    pub(super) children: Children,
    updater: Option<Updater>,
    update: RefCell<Option<Waiting>>,
    meter: RefCell<Option<(Microphone, Meter)>>,
    appearance: Cell<Appearance>,
    mtm: MainThreadMarker,
}

thread_local! {
    /// Nothing before the start, and on other threads.
    static PROGRAM: Cell<Option<&'static Program>> = const { Cell::new(None) };
}

fn with(act: impl FnOnce(&'static Program)) {
    if let Some(program) = PROGRAM.get() {
        act(program);
    }
}

/// Does something on the main thread, as soon as it has time.
pub(super) fn post(act: impl FnOnce(&'static Program) + Send + 'static) {
    DispatchQueue::main().exec_async(move || with(act));
}

/// Tells the core what has happened. Only on the main thread.
pub(super) fn send(event: Event) {
    with(|program| program.send(event));
}

/// The user has clicked the icon.
pub(super) fn icon_clicked() {
    with(|program| {
        if program.icon.wants_menu() {
            let items = program.app.borrow().menu();
            program.icon.open_menu(&items);
        } else {
            program.icon.toggle(&program.app.borrow());
            program.look();
        }
    });
}

pub(super) fn close_panel() {
    with(|program| program.icon.close());
}

/// The user has chosen a page of the settings.
pub(super) fn turn_to(page: Page) {
    with(|program| {
        if let Some(settings) = program.settings.get() {
            settings.set_page(page);
            program.draw_soon();
        }
    });
}

/// The panel is about to open.
pub(super) fn panel_opening() {
    // macOS does not always say that the picker was closed.
    with(|program| program.picking.set(false));
}

/// The panel begins to close.
pub(super) fn panel_closing() {
    with(|program| program.icon.closing());
}

/// The panel is closed.
pub(super) fn panel_closed() {
    with(Program::step_back);
}

/// A window begins to close.
pub(super) fn window_closing(window: &NSWindow) {
    // What the user has written so far counts.
    window.makeFirstResponder(None);
    with(Program::draw_soon);
}

/// Something of the app is in front again, so permissions may have changed.
pub(super) fn became_active() {
    with(Program::look);
}

/// The user has opened the app although it runs.
pub(super) fn reopened() {
    with(|program| program.carry_out(Effect::ShowPanel));
}

/// macOS wants to end the program.
pub(super) fn may_quit() -> NSApplicationTerminateReply {
    let mut answer = NSApplicationTerminateReply::TerminateNow;
    with(|program| {
        program.send(Event::Clicked(Action::Quit));
        // Whoever asks a second time has to wait as well.
        if program.quitting.get() != Quitting::Now {
            program.quitting.set(Quitting::Asked);
            answer = NSApplicationTerminateReply::TerminateLater;
        }
    });
    answer
}

/// What macOS says now. Takes a moment.
fn system(icon_hidden: bool) -> System {
    // SAFETY: only asks.
    let login = unsafe { SMAppService::mainAppService().status() };
    System {
        screen: permission::screen(),
        microphone: permission::microphone(),
        devices: device::microphones(),
        default_device: device::default_microphone(),
        display: content::main_display_size(),
        login_item: login == SMAppServiceStatus::Enabled,
        icon_hidden,
    }
}

impl Program {
    /// Starts the app. It is never dropped, because macOS ends the process when it is over.
    pub(super) fn start(folders: Folders, delegate: Retained<Delegate>, mtm: MainThreadMarker) {
        let settings = Settings::load(&folders.settings());
        let history = History::load(&folders.history());
        let places =
            Places { sessions: folders.data.join("Sessions"), movies: folders.movies.clone() };
        let languages = NSLocale::preferredLanguages();
        let locale = Locale::best(languages.iter().map(|language| language.to_string()));
        let (app, effects) =
            App::new(places, settings, history, locale, system(false), &ZonedDateTime::now());

        let log = folders.logs.join("transcriber.log");
        log::make_room(&log);
        let program = env::current_exe().unwrap_or_default();
        let updater = Updater::new(&program, folders.logs.join("update.log"));
        let program = program.with_file_name("mooncapture-transcriber");
        let helper = Helper { program, data: folders.data.clone(), log };
        let program = Self {
            folders,
            app: RefCell::new(app),
            events: RefCell::default(),
            busy: Cell::new(false),
            will_draw: Cell::new(false),
            looking: Cell::new(false),
            watching: Cell::new(false),
            choosing_folder: Cell::new(false),
            picking: Cell::new(false),
            quitting: Cell::new(Quitting::No),
            icon: StatusItem::new(ProtocolObject::from_ref(&*delegate), mtm),
            delegate,
            settings: OnceCell::new(),
            welcome: OnceCell::new(),
            notices: Notices::new(),
            picker: OnceCell::new(),
            content: RefCell::default(),
            recorder: RefCell::default(),
            children: Children::new(helper),
            updater,
            update: RefCell::default(),
            meter: RefCell::default(),
            appearance: Cell::default(),
            mtm,
        };
        let program: &'static Self = Box::leak(Box::new(program));
        PROGRAM.set(Some(program));
        program.draw();
        effects.into_iter().for_each(|effect| program.carry_out(effect));
    }

    /// Tells the core what has happened and does what it wants. Something that happens in between
    /// has to wait.
    pub(super) fn send(&'static self, event: Event) {
        self.events.borrow_mut().push_back(event);
        if self.busy.replace(true) {
            return;
        }
        loop {
            let event = self.events.borrow_mut().pop_front();
            let Some(event) = event else { break };
            let finished = matches!(event, Event::Recorder(RecorderEvent::Finished(_)));
            let effects = self.app.borrow_mut().handle(event, &ZonedDateTime::now());
            if finished {
                self.recorder.take();
            }
            effects.into_iter().for_each(|effect| self.carry_out(effect));
        }
        self.busy.set(false);
        self.draw_soon();
    }

    /// Shows what has changed, but only after the current click is over. Until then its button
    /// has to stay.
    fn draw_soon(&'static self) {
        if !self.will_draw.replace(true) {
            post(|program| {
                program.will_draw.set(false);
                program.draw();
            });
        }
    }

    fn draw(&'static self) {
        let app = self.app.borrow();
        self.icon.update(&app);
        self.set_appearance(app.settings().appearance);
        let settings = self.settings.get().filter(|settings| settings.window.isVisible());
        if let Some(settings) = settings {
            settings.update(&app);
        }
        if let Some(welcome) = self.welcome.get().filter(|welcome| welcome.window.isVisible()) {
            welcome.update(&app);
        }
        // The microphone is only used while somebody looks at its level.
        let shows_level = settings.is_some_and(|settings| {
            let page = app.page(settings.page());
            page.iter().any(|group| group.rows.iter().any(|row| row.control == Control::Level))
        });
        self.measure(shows_level.then(|| app.settings().microphone.clone()));
    }

    fn measure(&self, microphone: Option<Microphone>) {
        let mut meter = self.meter.borrow_mut();
        if meter.as_ref().map(|(microphone, _)| microphone) != microphone.as_ref() {
            *meter = microphone.map(|microphone| {
                let report = |level| post(move |_| rows::show_level(level));
                (microphone.clone(), Meter::start(microphone, report))
            });
        }
    }

    fn set_appearance(&self, appearance: Appearance) {
        if self.appearance.replace(appearance) == appearance {
            return;
        }
        // SAFETY: constants of AppKit.
        let name = unsafe {
            match appearance {
                Appearance::Automatic => None,
                Appearance::Light => Some(NSAppearanceNameAqua),
                Appearance::Dark => Some(NSAppearanceNameDarkAqua),
            }
        };
        let appearance = name.and_then(NSAppearance::appearanceNamed);
        NSApplication::sharedApplication(self.mtm).setAppearance(appearance.as_deref());
    }

    /// Asks macOS about permissions and microphones, without holding up the panel.
    fn look(&'static self) {
        if self.looking.replace(true) {
            return;
        }
        let icon_hidden = self.icon.is_hidden();
        thread::spawn(move || {
            let system = system(icon_hidden);
            post(move |program| {
                program.looking.set(false);
                program.send(Event::System(system));
            });
        });
    }

    /// Looks again and again while the first window waits for permissions.
    fn watch(&'static self) {
        let visible = self.welcome.get().is_some_and(|welcome| welcome.window.isVisible());
        self.watching.set(visible);
        if visible {
            self.look();
            later(WATCH, Self::watch);
        }
    }

    /// Opens the panel as soon as the icon has its place.
    fn show_panel(&'static self) {
        if self.icon.open(&self.app.borrow()) {
            self.look();
        } else {
            later(Duration::from_millis(100), Self::show_panel);
        }
    }

    /// Gives the keyboard back to the app that was in front before, unless we still need it. The
    /// picker belongs to us as long as it is open, so the app must not hide then.
    fn step_back(&'static self) {
        let needed = self.has_window()
            || self.icon.is_open()
            || self.choosing_folder.get()
            || self.picking.get();
        if !needed {
            NSApplication::sharedApplication(self.mtm).hide(None);
        }
    }

    fn has_window(&self) -> bool {
        self.settings.get().is_some_and(|settings| settings.window.isVisible())
            || self.welcome.get().is_some_and(|welcome| welcome.window.isVisible())
    }

    fn carry_out(&'static self, effect: Effect) {
        match effect {
            Effect::ClosePanel => self.icon.close(),
            Effect::ShowPanel => self.show_panel(),
            Effect::ShowSettings(page) => self.show_settings(page),
            Effect::ShowWelcome => self.show_welcome(),
            Effect::CloseWelcome => {
                if let Some(welcome) = self.welcome.get() {
                    welcome.window.close();
                }
            }

            Effect::AskScreen => permission::ask_for_screen(),
            Effect::AskMicrophone => permission::ask_for_microphone(|allowed| {
                post(move |program| program.send(Event::MicrophoneAnswer(allowed)));
            }),
            Effect::OpenScreenSettings => open_privacy("Privacy_ScreenCapture"),
            Effect::OpenMicrophoneSettings => open_privacy("Privacy_Microphone"),
            Effect::AskNotices => self.notices.ask(),
            Effect::SetLoginItem(on) => self.set_login_item(on),

            Effect::OpenPicker => {
                self.picking.set(true);
                self.picker().open();
            }
            Effect::TakeScreen => {
                let display = self.icon.display();
                thread::spawn(move || {
                    let content = Content::display(display);
                    post(move |program| program.chosen(content));
                });
            }
            Effect::Record(order) => self.record(*order),
            Effect::Pause => self.with_recorder(Recorder::pause),
            Effect::Resume => self.with_recorder(Recorder::resume),
            Effect::Mute(muted) => self.with_recorder(|r| r.mute_microphone(muted)),
            Effect::MuteApp(muted) => self.with_recorder(|r| r.mute_app(muted)),
            Effect::UseMicrophone(device) => self.with_recorder(|r| r.use_microphone(device)),
            Effect::Stop => self.with_recorder(Recorder::stop),

            Effect::Transcribe { session, model, without_graphics } => {
                self.children.start(Task::Transcribe { session, model, without_graphics });
            }
            Effect::StopTranscriber(session) => self.children.stop_transcript(&session),
            Effect::DeleteSession(folder) => delete_session(folder),
            Effect::ListModels => self.children.start(Task::List),
            Effect::Download(model) => self.children.start(Task::Download(model)),
            Effect::StopDownload(model) => self.children.stop_download(model),
            Effect::RemoveModel(model) => self.children.start(Task::Remove(model)),

            Effect::SaveSettings => {
                report("settings", self.app.borrow().settings().save(&self.folders.settings()));
            }
            Effect::SaveHistory => {
                report("history", self.app.borrow().history().save(&self.folders.history()));
            }
            Effect::Open(path) => open(&path),
            Effect::OpenFolder(path) => {
                report("folder", fs::create_dir_all(&path));
                open(&path);
            }
            Effect::Reveal(path) => {
                if let Some(url) = NSURL::from_file_path(&path) {
                    let urls = NSArray::from_retained_slice(&[url]);
                    NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&urls);
                }
            }
            Effect::OpenAddress(address) => open_address(address),
            Effect::ChooseFolder => self.choose_folder(),

            Effect::Notify(notice) => self.notices.show(&notice),
            Effect::ForgetNotices(kinds) => self.notices.forget(kinds),
            Effect::Later(pause, timer) => {
                later(pause, move |program| program.send(Event::Timer(timer)));
            }
            Effect::LookForUpdate => {
                if let Some(updater) = &self.updater {
                    updater.look(updater_said);
                }
            }
            Effect::Update(version) => self.update(version),
            Effect::FinishUpdate => {
                if let Some(update) = &mut *self.update.borrow_mut() {
                    report("answer to the update", update.go());
                }
            }
            Effect::Quit => self.quit(),
        }
    }

    fn update(&self, version: Version) {
        let Some(updater) = &self.updater else { return };
        match updater.install(version, updater_said) {
            // The script notices the end of the app because this stays open until then.
            Ok(update) => drop(self.update.replace(Some(update))),
            Err(error) => {
                tracing::error!(%error, "the update does not start");
                updater_said(UpdaterNews::Failed);
            }
        }
    }

    fn with_recorder(&self, act: impl FnOnce(&Recorder)) {
        if let Some(recorder) = &*self.recorder.borrow() {
            act(recorder);
        }
    }

    fn picker(&'static self) -> &'static Picker {
        self.picker.get_or_init(|| {
            Picker::new(self.mtm, |choice| {
                post(move |program| {
                    program.picker().close();
                    match choice {
                        Choice::Content(content) => program.chosen(Ok(content)),
                        Choice::Nothing => program.send(Event::NotChosen),
                        Choice::Failed(error) => program.chosen(Err(error)),
                    }
                    program.picking.set(false);
                    program.step_back();
                });
            })
        })
    }

    /// The user knows what to record.
    fn chosen(&'static self, content: Result<Content, CaptureError>) {
        match content {
            Ok(content) => {
                let app = content.app().map(str::to_owned);
                self.content.replace(Some(content));
                self.send(Event::Chosen(app));
            }
            Err(error) => self.send(Event::ChoosingFailed(error)),
        }
    }

    fn record(&'static self, order: Order) {
        let report = |event| post(move |program| program.send(Event::Recorder(event)));
        let Some(content) = self.content.take() else {
            // Never happens, but the core waits for an end.
            let reason = Reason::Failed(CaptureError::NothingCaptured);
            report(RecorderEvent::Finished(Ending::nothing(reason)));
            return;
        };
        let Order { movie, session, settings } = order;
        let request = Request { content, movie, session, settings };
        self.recorder.replace(Some(Recorder::start(request, report)));
    }

    fn show_settings(&'static self, page: Page) {
        let delegate = ProtocolObject::from_ref(&*self.delegate);
        let settings = self.settings.get_or_init(|| SettingsWindow::new(delegate, self.mtm));
        settings.set_page(page);
        settings.update(&self.app.borrow());
        self.show(&settings.window);
        self.look();
        self.draw_soon();
    }

    fn show_welcome(&'static self) {
        let delegate = ProtocolObject::from_ref(&*self.delegate);
        let new = self.welcome.get().is_none();
        let welcome = self.welcome.get_or_init(|| WelcomeWindow::new(delegate, self.mtm));
        welcome.update(&self.app.borrow());
        if new {
            welcome.window.center();
        }
        self.show(&welcome.window);
        if !self.watching.get() {
            self.watch();
        }
    }

    fn show(&self, window: &NSWindow) {
        NSApplication::sharedApplication(self.mtm).activate();
        window.makeKeyAndOrderFront(None);
        window.orderFrontRegardless();
    }

    fn choose_folder(&'static self) {
        let panel = NSOpenPanel::openPanel(self.mtm);
        panel.setCanChooseFiles(false);
        panel.setCanChooseDirectories(true);
        panel.setCanCreateDirectories(true);
        let answer = {
            let panel = panel.clone();
            RcBlock::new(move |response| {
                self.choosing_folder.set(false);
                let folder = panel.URL().and_then(|url| url.to_file_path());
                if let Some(folder) = folder.filter(|_| response == NSModalResponseOK) {
                    self.send(Event::Clicked(Action::Set(Change::Folder(folder))));
                }
            })
        };
        self.choosing_folder.set(true);
        NSApplication::sharedApplication(self.mtm).activate();
        panel.beginWithCompletionHandler(&answer);
    }

    fn set_login_item(&'static self, on: bool) {
        // SAFETY: the app itself is always known to macOS.
        let changed = unsafe {
            let item = SMAppService::mainAppService();
            if on { item.registerAndReturnError() } else { item.unregisterAndReturnError() }
        };
        if let Err(error) = changed {
            tracing::warn!(error = %error.localizedDescription(), "the login item stays");
        }
        // The switch shows what is true.
        self.look();
    }

    fn quit(&'static self) {
        let app = NSApplication::sharedApplication(self.mtm);
        match self.quitting.replace(Quitting::Now) {
            // Not from within the current event, so that its button is still there.
            Quitting::No => post(|program| {
                NSApplication::sharedApplication(program.mtm).terminate(None);
            }),
            Quitting::Asked => app.replyToApplicationShouldTerminate(true),
            Quitting::Now => {}
        }
    }
}

/// For a rehearsal, which has to see what the user sees.
#[cfg(feature = "tour")]
impl Program {
    pub(super) fn app(&self) -> std::cell::Ref<'_, App> {
        self.app.borrow()
    }

    /// The windows on the screen.
    pub(super) fn windows(&self) -> Vec<Retained<NSWindow>> {
        let settings = self.settings.get().map(|settings| settings.window.clone());
        let welcome = self.welcome.get().map(|welcome| welcome.window.clone());
        let mut all: Vec<_> = settings.into_iter().chain(welcome).collect();
        all.retain(|window| window.isVisible());
        if self.icon.is_open() {
            all.extend(self.icon.windows());
        }
        all
    }

    pub(super) fn shows_icon(&'static self) -> bool {
        self.icon.is_visible()
    }

    pub(super) fn hide_icon(&'static self) {
        self.icon.hide();
    }
}

fn updater_said(news: UpdaterNews) {
    post(move |program| program.send(Event::Updater(news)));
}

/// Does something on the main thread after a while.
fn later(pause: Duration, act: impl FnOnce(&'static Program) + Send + 'static) {
    let nanos = i64::try_from(pause.as_nanos()).unwrap_or(i64::MAX);
    let time = DispatchTime::NOW.time(nanos);
    if DispatchQueue::main().after(time, move || with(act)).is_err() {
        tracing::error!(?pause, "a timer was not set");
    }
}

fn report(what: &str, result: std::io::Result<()>) {
    if let Err(error) = result {
        tracing::error!(%error, "the {what} cannot be written");
    }
}

/// Deletes the sound of a session. This can take a moment.
fn delete_session(folder: PathBuf) {
    thread::spawn(move || report("session", Session::at(folder).delete()));
}

fn open(path: &Path) {
    let Some(url) = NSURL::from_file_path(path) else { return };
    let workspace = NSWorkspace::sharedWorkspace();
    // Not every Mac has a program for Markdown.
    let editor = ns_string!("com.apple.TextEdit");
    if workspace.URLForApplicationToOpenURL(&url).is_none()
        && let Some(editor) = workspace.URLForApplicationWithBundleIdentifier(editor)
    {
        workspace.openURLs_withApplicationAtURL_configuration_completionHandler(
            &NSArray::from_retained_slice(&[url]),
            &editor,
            &NSWorkspaceOpenConfiguration::configuration(),
            None,
        );
        return;
    }
    workspace.openURL(&url);
}

fn open_address(address: &str) {
    if let Some(url) = NSURL::URLWithString(&NSString::from_str(address)) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}

fn open_privacy(page: &str) {
    open_address(&format!("x-apple.systempreferences:com.apple.preference.security?{page}"));
}

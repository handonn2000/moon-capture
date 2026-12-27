//! Uses the app like a person: `mooncapture --rehearse SCENE FOLDER`.
//!
//! The scenes click the real buttons, record the real screen and let the voice of macOS speak, so
//! that the transcript can be checked. Pictures of what the user sees go into the folder. Set
//! `MOONCAPTURE_HOME`, or this uses your own settings and recordings.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{self, Command},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use block2::RcBlock;
use jiff::ZonedDateTime;
use mooncapture_core::ui::{Action, Block, Button, Event};
use objc2::{MainThreadMarker, Message, rc::Retained};
use objc2_app_kit::{NSApplication, NSButton, NSView};
use objc2_foundation::NSRunLoop;

use super::{
    program::{self, Program},
    tour::take,
};

/// What is said before, during and after a pause, and words that have to be heard.
const BEFORE: &str = "Chào mọi người. Hôm nay chúng ta họp về kế hoạch ra mắt sản phẩm mới.";
const PAUSED: &str = "Mọi người nghỉ ăn trưa một chút nhé.";
const AFTER: &str = "Chúng ta tiếp tục. Việc đầu tiên là kiểm tra chất lượng.";
const HEARD: [&str; 4] = ["kế hoạch", "sản phẩm", "kiểm tra", "chất lượng"];
const NOT_HEARD: &str = "ăn trưa";

/// How long macOS may take for something, how long for the start of a recording, and how long a
/// transcript of a minute may take.
const SOON: Duration = Duration::from_secs(20);
const START: Duration = Duration::from_secs(60);
const TRANSCRIPT: Duration = Duration::from_secs(600);

type Result<T = ()> = std::result::Result<T, String>;

/// Starts a scene if the user has asked for one. The app runs as usual next to it.
pub(super) fn begin() {
    let mut arguments = env::args_os().skip(1);
    let asked = arguments.next().is_some_and(|first| first == "--rehearse");
    let (Some(scene), Some(folder), true) = (arguments.next(), arguments.next(), asked) else {
        return;
    };
    thread::spawn(move || {
        let result = fs::create_dir_all(&folder).map_err(|error| error.to_string());
        let result = result.and_then(|()| match scene.to_str() {
            Some("first-start") => first_start(folder.as_ref()),
            Some("quit") => quit(folder.as_ref()),
            Some("crash") => crash(folder.as_ref()),
            Some("next-start") => next_start(folder.as_ref()),
            Some("hidden-icon") => hidden_icon(folder.as_ref()),
            Some("update") => update(),
            _ => {
                Err("The scenes are first-start, quit, crash, next-start, hidden-icon, update."
                    .into())
            }
        });
        if let Err(error) = result {
            eprintln!("{error}");
            process::exit(1);
        }
    });
}

/// From the first window to the transcript.
fn first_start(folder: &Path) -> Result {
    wait("the first window", SOON, |program| !program.windows().is_empty())?;
    picture(folder, "1-first-start")?;
    press(Action::Begin)?;
    wait("no window", SOON, |program| program.windows().is_empty())?;
    // The app hides now, and a panel that opens at the same moment would go with it. Nobody clicks
    // that fast.
    thread::sleep(Duration::from_secs(1));

    record(folder)?;
    say(BEFORE)?;
    press(Action::Pause)?;
    wait("a pause", SOON, |program| has_button(program, &Action::Resume))?;
    say(PAUSED)?;
    press(Action::Resume)?;
    wait("the end of the pause", SOON, |program| has_button(program, &Action::Pause))?;
    say(AFTER)?;
    // The last words are still on their way.
    thread::sleep(Duration::from_secs(1));
    press(Action::Stop)?;
    wait("a saved recording", SOON, |program| has_button(program, &Action::RecordScreen))?;
    picture(folder, "4-saved")?;
    let text = transcript(folder, "5-done")?;
    check(&text, &HEARD)?;
    on_main(|program| program.send(Event::Clicked(Action::Quit)))
}

/// Ends the app while it records. The recording has to be saved first.
fn quit(folder: &Path) -> Result {
    record(folder)?;
    say(BEFORE)?;
    on_main(|_| {
        // As ⌘Q does. While something from the main queue runs, nothing else from it does, and the
        // app waits for the recorder here. So this has to come from the run loop.
        let end = RcBlock::new(|| {
            if let Some(mtm) = MainThreadMarker::new() {
                NSApplication::sharedApplication(mtm).terminate(None);
            }
        });
        // SAFETY: the block only does what is allowed on the main thread, and it runs there.
        unsafe { NSRunLoop::mainRunLoop().performBlock(&end) };
    })?;
    thread::sleep(SOON);
    Err("The app does not quit.".into())
}

/// Ends the process without any warning.
fn crash(folder: &Path) -> Result {
    record(folder)?;
    say(BEFORE)?;
    // Sound may come up to 1.5 s late, and what waits for it is lost with the process.
    thread::sleep(Duration::from_secs(2));
    let status = Command::new("/bin/kill").args(["-9", &process::id().to_string()]).status();
    Err(format!("The app is still alive: {status:?}"))
}

/// What an earlier run has left is finished.
fn next_start(folder: &Path) -> Result {
    open_panel()?;
    picture(folder, "1-next-start")?;
    let text = transcript(folder, "2-next-done")?;
    check(&text, &HEARD[..2])?;
    on_main(|program| program.send(Event::Clicked(Action::Quit)))
}

/// The menu bar has no room for the icon, and the user opens the app again to reach the panel.
fn hidden_icon(folder: &Path) -> Result {
    wait("an icon", SOON, Program::shows_icon)?;
    on_main(Program::hide_icon)?;
    wait("no icon", SOON, |program| !program.shows_icon())?;
    on_main(|_| program::reopened())?;
    wait("the panel", SOON, |program| !program.windows().is_empty())?;
    thread::sleep(Duration::from_secs(1));
    picture(folder, "1-hidden-icon")?;
    let explained = on_main(|program| {
        let last = program.app().panel(&ZonedDateTime::now()).pop();
        matches!(last, Some(Block::Warning { remedy: None, .. }))
    })?;
    if !explained {
        return Err("The panel does not say that the icon is hidden.".into());
    }
    on_main(|program| program.send(Event::Clicked(Action::Quit)))
}

/// Installs a new version, which ends the app. Without pictures, because macOS has opened this app
/// and it may not record the screen.
fn update() -> Result {
    wait("a new version", SOON, |program| has_button(program, &Action::Update))?;
    open_panel()?;
    press(Action::Update)?;
    thread::sleep(START);
    let seen = on_main(|program| format!("{:?}", program.app().panel(&ZonedDateTime::now())))?;
    Err(format!("The app was not updated: {seen}"))
}

/// Begins to record the screen.
fn record(folder: &Path) -> Result {
    open_panel()?;
    picture(folder, "2-ready")?;
    press(Action::RecordScreen)?;
    wait("a recording", START, |program| has_button(program, &Action::Pause))?;
    open_panel()?;
    picture(folder, "3-recording")
}

/// Waits for the card with the transcript, and reads the file.
fn transcript(folder: &Path, name: &str) -> Result<String> {
    wait("a transcript", TRANSCRIPT, |program| finished(program).is_some())?;
    picture(folder, name)?;
    let file = on_main(finished)?.ok_or("The card has gone.")?;
    let text = fs::read_to_string(&file).map_err(|error| error.to_string())?;
    println!("{}\n{text}", file.display());
    for name in ["mp4", "srt"] {
        let file = file.with_extension(name);
        let size = fs::metadata(&file).map_or(0, |file| file.len());
        println!("{}: {size} bytes", file.display());
        if size == 0 {
            return Err(format!("There is no {name} file."));
        }
    }
    Ok(text)
}

fn check(text: &str, words: &[&str]) -> Result {
    let text = text.to_lowercase();
    let missing: Vec<_> = words.iter().filter(|words| !text.contains(**words)).collect();
    if !missing.is_empty() {
        return Err(format!("The transcript does not have {missing:?}."));
    }
    if text.contains(NOT_HEARD) {
        return Err("The transcript has words from the pause.".into());
    }
    Ok(())
}

/// The file that the card of a finished transcript opens.
fn finished(program: &Program) -> Option<PathBuf> {
    buttons(program).into_iter().find_map(|button| match button.action {
        Action::Open(file) => Some(file),
        _ => None,
    })
}

/// The buttons that the core wants in the panel and in the first window.
fn buttons(program: &Program) -> Vec<Button> {
    let app = program.app();
    let mut all = vec![app.welcome().begin];
    for block in app.panel(&ZonedDateTime::now()) {
        match block {
            Block::Start { main: first, other: second } | Block::Pair(first, second) => {
                all.extend([first, second]);
            }
            Block::Card { buttons, .. } => all.extend(buttons),
            _ => {}
        }
    }
    all
}

fn has_button(program: &Program, action: &Action) -> bool {
    buttons(program).iter().any(|button| button.action == *action)
}

/// Opens the panel with a click on the icon, unless it is open.
fn open_panel() -> Result {
    wait("an icon", SOON, Program::shows_icon)?;
    on_main(|program| {
        if program.windows().is_empty() {
            program::icon_clicked();
        }
    })?;
    wait("the panel", SOON, |program| !program.windows().is_empty())?;
    // It moves into its place.
    thread::sleep(Duration::from_millis(600));
    Ok(())
}

/// Clicks the button that does this. It has to be on the screen.
fn press(action: Action) -> Result {
    println!("click: {action:?}");
    let name = format!("{action:?}");
    let clicked = on_main(move |program| {
        let button = buttons(program).into_iter().find(|button| button.action == action)?;
        let windows = program.windows();
        let views = windows.iter().filter_map(|window| window.contentView());
        let button = views.into_iter().find_map(|view| find(&view, &button.title))?;
        // SAFETY: there is no sender.
        unsafe { button.performClick(None) };
        Some(())
    })?;
    clicked.ok_or_else(|| format!("There is no button for {name}."))
}

/// A button with these words that can be seen and clicked.
fn find(view: &NSView, title: &str) -> Option<Retained<NSButton>> {
    if view.isHidden() {
        return None;
    }
    if let Some(button) = view.downcast_ref::<NSButton>()
        && button.isEnabled()
        && button.title().to_string() == title
    {
        return Some(button.retain());
    }
    view.subviews().iter().find_map(|view| find(&view, title))
}

/// Lets the voice of macOS speak, and waits until it has finished.
fn say(words: &str) -> Result {
    println!("say: {words}");
    let status = Command::new("/usr/bin/say").args(["-v", "Linh", words]).status();
    match status {
        Ok(status) if status.success() => Ok(()),
        _ => Err("macOS has no Vietnamese voice.".into()),
    }
}

fn picture(folder: &Path, name: &str) -> Result {
    let file = folder.join(name).with_extension("png");
    let taken = on_main(move |program| {
        let windows = program.windows();
        let windows: Vec<_> = windows.iter().map(|window| &**window).collect();
        take(&file, &windows, MainThreadMarker::new()?).then_some(())
    })?;
    taken.ok_or_else(|| format!("There is no picture of {name}."))
}

/// Waits until something is true.
fn wait(
    what: &str,
    limit: Duration,
    test: impl Fn(&'static Program) -> bool + Copy + Send + 'static,
) -> Result {
    let start = Instant::now();
    while start.elapsed() < limit {
        // The program needs a moment until it is there.
        if on_main(test) == Ok(true) {
            println!("{:.1} s until {what}", start.elapsed().as_secs_f64());
            return Ok(());
        }
        thread::sleep(Duration::from_millis(100));
    }
    let seen = on_main(|program| format!("{:?}", program.app().panel(&ZonedDateTime::now())))?;
    Err(format!("There was not {what} within {limit:?}, but {seen}"))
}

/// Does something on the main thread and waits for the result.
fn on_main<T: Send + 'static>(
    act: impl FnOnce(&'static Program) -> T + Send + 'static,
) -> Result<T> {
    let (sender, receiver) = mpsc::channel();
    program::post(move |program| {
        let _ = sender.send(act(program));
    });
    receiver.recv().map_err(|_| "The program is not there.".into())
}

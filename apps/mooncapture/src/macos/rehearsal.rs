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
            Some("place") => place(folder.as_ref()),
            Some("choose") => choose(folder.as_ref()),
            _ => Err("The scenes are first-start, quit, crash, next-start, hidden-icon.".into()),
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

fn watch(start: Instant, seconds: f64) -> Result {
    let end = Instant::now() + Duration::from_secs_f64(seconds);
    let mut last = String::new();
    while Instant::now() < end {
        let now = on_main(|program| program.icon().facts())?;
        if now != last {
            println!("{:6.0} ms  {now}", start.elapsed().as_secs_f64() * 1000.0);
            last = now;
        }
        thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

fn screens() -> Result {
    let text = on_main(|_| {
        let mtm = MainThreadMarker::new().unwrap();
        objc2_app_kit::NSScreen::screens(mtm).iter().map(|s| format!("screen {} visible {} left {} right {}",
            super::status::rect(s.frame()), super::status::rect(s.visibleFrame()),
            super::status::rect(s.auxiliaryTopLeftArea()), super::status::rect(s.auxiliaryTopRightArea()))).collect::<Vec<_>>().join("; ")
    })?;
    println!("{text}");
    Ok(())
}

fn place(folder: &Path) -> Result {
    while on_main(|_| true) != Ok(true) { thread::sleep(Duration::from_millis(5)); }
    let start = Instant::now();
    screens()?;
    println!("---- click at once");
    on_main(|_| program::icon_clicked())?;
    watch(start, 4.0)?;
    let _ = picture(folder, "1-click-at-once");
    for n in 0..3 {
        if on_main(|program| program.icon().is_open())? { break; }
        println!("---- click again {n}");
        on_main(|_| program::icon_clicked())?;
        watch(start, 1.0)?;
    }
    let _ = picture(folder, "2-click-later");
    on_main(|program| program.icon().close())?;
    println!("---- icon hidden by the app");
    on_main(|program| program.icon().exp_hide(true))?;
    watch(start, 1.5)?;
    println!("---- show the panel while the icon is hidden");
    on_main(|program| program.carry_out(mooncapture_core::ui::Effect::ShowPanel))?;
    watch(start, 1.5)?;
    let _ = whole(folder, "3-hidden");
    on_main(|program| program.icon().close())?;
    watch(start, 0.5)?;
    println!("---- show the panel at a window of its own");
    on_main(|program| {
        let mtm = MainThreadMarker::new().unwrap();
        let screen = objc2_app_kit::NSScreen::mainScreen(mtm).unwrap().visibleFrame();
        let frame = objc2_foundation::NSRect::new(
            objc2_foundation::NSPoint::new(screen.origin.x + screen.size.width / 2.0, screen.origin.y + screen.size.height - 1.0),
            objc2_foundation::NSSize::new(1.0, 1.0));
        let window = unsafe { objc2_app_kit::NSWindow::initWithContentRect_styleMask_backing_defer(
            objc2::MainThreadOnly::alloc(mtm), frame, objc2_app_kit::NSWindowStyleMask::Borderless, objc2_app_kit::NSBackingStoreType::Buffered, false) };
        unsafe { window.setReleasedWhenClosed(false) };
        window.setOpaque(false);
        window.setBackgroundColor(Some(&objc2_app_kit::NSColor::clearColor()));
        window.setIgnoresMouseEvents(true);
        window.orderFrontRegardless();
        program.icon().exp_open_at(&program.app(), &window.contentView().unwrap());
        std::mem::forget(window);
    })?;
    watch(start, 1.5)?;
    let _ = whole(folder, "4-anchor");
    on_main(|program| program.icon().close())?;
    println!("---- many items");
    on_main(|program| program.icon().exp_hide(false))?;
    let list = on_main(|_| {
        let mtm = MainThreadMarker::new().unwrap();
        let bar = objc2_app_kit::NSStatusBar::systemStatusBar();
        let items: Vec<_> = (0..24).map(|n| {
            let item = bar.statusItemWithLength(-1.0);
            if let Some(button) = item.button(mtm) { button.setTitle(&objc2_foundation::NSString::from_str(&format!("Item {n:02}"))); }
            item
        }).collect();
        ITEMS.with(|all| all.replace(items));
    });
    list?;
    watch(start, 2.0)?;
    let text = on_main(|_| {
        let mtm = MainThreadMarker::new().unwrap();
        ITEMS.with(|all| all.borrow().iter().enumerate().map(|(n, item)| format!("{n:02} {}", super::status::place(item, mtm))).collect::<Vec<_>>().join("\n"))
    })?;
    println!("{text}");
    println!("---- show the panel at the last item, which has no room");
    on_main(|program| {
        let mtm = MainThreadMarker::new().unwrap();
        ITEMS.with(|all| {
            let all = all.borrow();
            let button = all.last().unwrap().button(mtm).unwrap();
            program.icon().exp_open_at(&program.app(), &button);
        });
    })?;
    watch(start, 1.5)?;
    let _ = whole(folder, "5-many");
    process::exit(0);
}

fn whole(folder: &Path, name: &str) -> Result {
    let file = folder.join(name).with_extension("png");
    let _ = Command::new("/usr/sbin/screencapture").arg("-x").arg(&file).status();
    Ok(())
}

thread_local! {
    static ITEMS: std::cell::RefCell<Vec<Retained<objc2_app_kit::NSStatusItem>>> = const { std::cell::RefCell::new(Vec::new()) };
}

struct Seen { owner: String, layer: i64, x: f64, y: f64, width: f64, height: f64 }

fn seen() -> Vec<Seen> {
    use objc2::runtime::AnyObject;
    use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};
    let Some(list) = objc2_core_graphics::CGWindowListCopyWindowInfo(objc2_core_graphics::CGWindowListOption::OptionOnScreenOnly, 0) else { return vec![] };
    let list: &NSArray<NSDictionary<NSString, AnyObject>> = unsafe { &*(&raw const *list).cast() };
    list.iter().map(|window| {
        let get = |key: &str| window.objectForKey(&NSString::from_str(key));
        let bounds = get("kCGWindowBounds").and_then(|o| o.downcast::<NSDictionary>().ok());
        let part = |key: &str| bounds.as_ref().and_then(|b| b.objectForKey(&NSString::from_str(key))).and_then(|o| o.downcast::<NSNumber>().ok()).map_or(0.0, |n| n.as_f64());
        Seen {
            owner: get("kCGWindowOwnerName").and_then(|o| o.downcast::<NSString>().ok()).map(|s| s.to_string()).unwrap_or_default(),
            layer: get("kCGWindowLayer").and_then(|o| o.downcast::<NSNumber>().ok()).map_or(0, |n| n.as_i64()),
            x: part("X"), y: part("Y"), width: part("Width"), height: part("Height"),
        }
    }).collect()
}

fn list_windows() {
    for s in seen() { println!("  window of {:?} layer {} at {:.0},{:.0} {:.0}x{:.0}", s.owner, s.layer, s.x, s.y, s.width, s.height); }
}

const ELEMENTS: &str = r#"
on run argv
  set out to ""
  tell application "System Events"
    tell process (item 1 of argv)
      repeat with w in windows
        set out to out & "WINDOW " & (name of w as text) & linefeed
        repeat with e in (entire contents of w)
          try
            set p to position of e
            set s to size of e
            set out to out & (role of e as text) & " | " & (name of e as text) & " | " & (description of e as text) & " | " & (item 1 of p) & "," & (item 2 of p) & "," & (item 1 of s) & "," & (item 2 of s) & linefeed
          end try
        end repeat
      end repeat
    end tell
  end tell
  return out
end run"#;

fn elements() -> String {
    let mut owners: Vec<_> = seen().into_iter().filter(|s| s.layer != 0 && s.width * s.height > 2000.0).map(|s| s.owner).collect();
    owners.sort(); owners.dedup();
    let mut all = String::new();
    for owner in owners {
        if ["Window Server", "Dock", "SystemUIServer", "Finder", "MoonCapture"].contains(&owner.as_str()) { continue; }
        let mut child = match Command::new("/usr/bin/osascript").args(["-e", ELEMENTS, &owner]).stdout(process::Stdio::piped()).stderr(process::Stdio::piped()).spawn() { Ok(c) => c, Err(e) => { println!("{e}"); continue } };
        let limit = Instant::now() + Duration::from_secs(20);
        while child.try_wait().is_ok_and(|s| s.is_none()) && Instant::now() < limit { thread::sleep(Duration::from_millis(50)); }
        let _ = child.kill();
        if let Ok(output) = child.wait_with_output() {
            let text = String::from_utf8_lossy(&output.stdout);
            println!("---- elements of {owner:?}: {}\n{}", String::from_utf8_lossy(&output.stderr).trim(), text);
            all.push_str(&text);
        }
    }
    all
}

fn post(kind: objc2_core_graphics::CGEventType, x: f64, y: f64) {
    use objc2_core_graphics::{CGEvent, CGEventTapLocation, CGMouseButton};
    let event = CGEvent::new_mouse_event(None, kind, objc2_foundation::NSPoint::new(x, y), CGMouseButton::Left);
    CGEvent::post(CGEventTapLocation::HIDEventTap, event.as_deref());
}

fn point(x: f64, y: f64) {
    println!("pointer to {x:.0},{y:.0}");
    for n in 0..10 { post(objc2_core_graphics::CGEventType::MouseMoved, x - 9.0 + f64::from(n), y); thread::sleep(Duration::from_millis(30)); }
}

fn click(x: f64, y: f64) {
    println!("click at {x:.0},{y:.0}");
    post(objc2_core_graphics::CGEventType::LeftMouseDown, x, y);
    thread::sleep(Duration::from_millis(80));
    post(objc2_core_graphics::CGEventType::LeftMouseUp, x, y);
}

fn key(code: u16) {
    use objc2_core_graphics::{CGEvent, CGEventTapLocation};
    println!("key {code}");
    for down in [true, false] {
        let event = CGEvent::new_keyboard_event(None, code, down);
        CGEvent::post(CGEventTapLocation::HIDEventTap, event.as_deref());
        thread::sleep(Duration::from_millis(50));
    }
}

fn state() -> String {
    on_main(|program| format!("{:?}", program.app().panel(&ZonedDateTime::now()))).unwrap_or_default().chars().take(700).collect()
}

fn records(limit: u64) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(limit) {
        if on_main(|program| has_button(program, &Action::Pause)) == Ok(true) { println!("RECORDS after {:.1} s", start.elapsed().as_secs_f64()); return true; }
        thread::sleep(Duration::from_millis(100));
    }
    println!("does not record");
    false
}

fn end_recording(folder: &Path, name: &str) -> Result {
    thread::sleep(Duration::from_secs(3));
    whole(folder, name)?;
    open_panel()?;
    println!("{}", state());
    press(Action::Stop)?;
    wait("a saved recording", SOON, |program| has_button(program, &Action::Choose))?;
    println!("{}", state());
    on_main(|program| program.icon().close())
}

/// Clicks the first element whose line has one of the words.
fn click_element(all: &str, words: &[&str]) -> bool {
    for word in words {
        for line in all.lines() {
            let parts: Vec<_> = line.split(" | ").collect();
            if parts.len() < 4 || !(parts[1].contains(word) || parts[2].contains(word)) { continue; }
            let n: Vec<f64> = parts[3].split(',').filter_map(|n| n.trim().parse().ok()).collect();
            if n.len() == 4 && n[2] > 0.0 {
                println!("element: {line}");
                point(n[0] + n[2] / 2.0, n[1] + n[3] / 2.0);
                thread::sleep(Duration::from_millis(500));
                click(n[0] + n[2] / 2.0, n[1] + n[3] / 2.0);
                return true;
            }
        }
    }
    println!("no element with {words:?}");
    false
}

fn choose(folder: &Path) -> Result {
    let note = folder.join("Note.txt");
    fs::write(&note, "This window is recorded.\n".repeat(20)).unwrap();
    println!("may post events: {}", objc2_core_graphics::CGPreflightPostEventAccess());
    let _ = Command::new("/usr/bin/open").args(["-a", "TextEdit"]).arg(&note).status();
    thread::sleep(Duration::from_secs(6));
    list_windows();
    let window = seen().into_iter().find(|s| s.owner == "TextEdit" && s.layer == 0 && s.height > 100.0);
    let (x, y) = window.map_or((512.0, 400.0), |s| (s.x + s.width / 2.0, s.y + s.height / 2.0));

    println!("==== open the picker");
    open_panel()?;
    press(Action::Choose)?;
    thread::sleep(Duration::from_secs(1));
    whole(folder, "01-open-1s")?;
    thread::sleep(Duration::from_secs(3));
    whole(folder, "02-open-4s")?;
    list_windows();
    println!("{}", state());
    let all = elements();

    println!("==== over the window");
    point(x, y);
    thread::sleep(Duration::from_secs(2));
    whole(folder, "03-over-window")?;
    let over = elements();
    click(x, y);
    thread::sleep(Duration::from_secs(2));
    whole(folder, "04-clicked-window")?;
    if records(8) {
        end_recording(folder, "05-records-window")?;
    } else {
        list_windows();
        let now = elements();
        let mut done = false;
        for all in [&now, &over, &all] {
            if click_element(all, &["Share This", "Share", "Chia sẻ"]) && records(8) { done = true; break; }
            whole(folder, "06-clicked-element")?;
        }
        if done { end_recording(folder, "07-records-element")?; }
    }

    println!("==== open the picker and close it with Escape");
    let choosing = on_main(|program| has_button(program, &Action::Choose))?;
    println!("may choose: {choosing}");
    open_panel()?;
    press(Action::Choose)?;
    thread::sleep(Duration::from_secs(4));
    whole(folder, "08-open-again")?;
    key(53);
    thread::sleep(Duration::from_secs(3));
    whole(folder, "09-escape")?;
    list_windows();
    println!("{}", state());

    println!("==== open the picker and choose the screen");
    open_panel()?;
    press(Action::Choose)?;
    thread::sleep(Duration::from_secs(4));
    let all = elements();
    click_element(&all, &["Entire Screen", "Screen", "Display", "Màn hình", "màn hình"]);
    thread::sleep(Duration::from_secs(2));
    whole(folder, "10-screen")?;
    let all = elements();
    if !records(3) {
        click(512.0, 300.0);
        thread::sleep(Duration::from_secs(2));
        whole(folder, "11-screen-clicked")?;
        if !records(5) { click_element(&all, &["Share This", "Share", "Chia sẻ"]); }
    }
    if records(8) { end_recording(folder, "12-records-screen")?; }
    process::exit(0);
}

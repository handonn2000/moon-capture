//! Shows the app at every moment that looks different and takes pictures of it:
//! `mooncapture --tour FOLDER`.
//!
//! This is for looking at the app without a meeting. Nothing is recorded, and everything that can
//! be read in the pictures is invented. The program that runs this needs the permission to record
//! the screen.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

use jiff::ZonedDateTime;
use mooncapture_core::{
    locale::Locale,
    paths,
    ui::{Page, Places, tour::moments},
};
use objc2::{MainThreadMarker, runtime::ProtocolObject};
use objc2_app_kit::{
    NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication, NSEventMask,
    NSScreen, NSWindow,
};
use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSRect, NSUnionRect};

use super::{
    delegate::Delegate, rows, settings::SettingsWindow, status::StatusItem, welcome::WelcomeWindow,
};

/// Room around a window in a picture.
const MARGIN: f64 = 16.0;

/// Takes the pictures if the user has asked for them.
pub(super) fn run(mtm: MainThreadMarker) -> Option<ExitCode> {
    let mut arguments = env::args_os().skip(1);
    let folder = arguments.next().filter(|first| first == "--tour").and(arguments.next())?;
    let result = fs::create_dir_all(&folder).map(|()| tour(&PathBuf::from(folder), mtm));
    Some(match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    })
}

fn tour(folder: &Path, mtm: MainThreadMarker) -> bool {
    let app = NSApplication::sharedApplication(mtm);
    app.finishLaunching();
    #[allow(deprecated, reason = "the user has not clicked anything, so nothing else works")]
    app.activateIgnoringOtherApps(true);
    let delegate = Delegate::new(None, mtm);
    let icon = StatusItem::new(ProtocolObject::from_ref(&*delegate), mtm);
    icon.stay_open();
    let settings = SettingsWindow::new(ProtocolObject::from_ref(&*delegate), mtm);
    let welcome = WelcomeWindow::new(ProtocolObject::from_ref(&*delegate), mtm);
    let movies = paths::movies_dir().unwrap_or_else(|| "/Movies".into());
    let places = Places { sessions: "/nowhere".into(), movies };
    let now = ZonedDateTime::now();
    let mut complete = true;
    // The menu bar needs a moment to make room for a new icon.
    rest(&app, 1.5);

    // SAFETY: constants of AppKit.
    let looks = unsafe { [("light", NSAppearanceNameAqua), ("dark", NSAppearanceNameDarkAqua)] };
    for (look, appearance) in looks {
        app.setAppearance(NSAppearance::appearanceNamed(appearance).as_deref());
        for (language, locale) in [("vi", Locale::Vi), ("en", Locale::En)] {
            let mut picture = |name: &str, windows: &[&NSWindow]| {
                let file = folder.join(format!("{name}-{language}-{look}.png"));
                complete &= take(&file, windows, mtm);
            };
            for (name, moment) in moments(&places, locale, &now) {
                // English and dark windows have the same structure, so a few of them are enough.
                let few = ["ready", "recording", "done", "first-start", "settings"];
                if (locale, look) != (Locale::Vi, "light") && !few.contains(&name) {
                    continue;
                }
                icon.update(&moment);
                match name {
                    "first-start" | "first-start-download" => {
                        welcome.update(&moment);
                        welcome.window.center();
                        welcome.window.makeKeyAndOrderFront(None);
                        rest(&app, 0.5);
                        picture(name, &[&welcome.window]);
                        welcome.window.orderOut(None);
                    }
                    "settings" => {
                        settings.window.makeKeyAndOrderFront(None);
                        for page in Page::ALL {
                            settings.set_page(page);
                            settings.update(&moment);
                            rows::show_level(0.4);
                            rest(&app, 0.4);
                            let name = format!("settings-{page:?}").to_lowercase();
                            picture(&name, &[&settings.window]);
                        }
                        settings.window.orderOut(None);
                    }
                    _ => {
                        icon.open(&moment);
                        rest(&app, 0.6);
                        let windows = icon.windows();
                        picture(name, &windows.iter().map(|window| &**window).collect::<Vec<_>>());
                        icon.close();
                        rest(&app, 0.3);
                    }
                }
            }
        }
    }
    complete
}

/// Lets macOS draw and move things for a while.
fn rest(app: &NSApplication, seconds: f64) {
    let end = NSDate::dateWithTimeIntervalSinceNow(seconds);
    // SAFETY: a constant of Foundation.
    let mode = unsafe { NSDefaultRunLoopMode };
    while let Some(event) =
        app.nextEventMatchingMask_untilDate_inMode_dequeue(NSEventMask::Any, Some(&end), mode, true)
    {
        app.sendEvent(&event);
    }
}

/// Takes a picture of the part of the screen with these windows.
pub(super) fn take(file: &Path, windows: &[&NSWindow], mtm: MainThreadMarker) -> bool {
    let frames = windows.iter().map(|window| window.frame());
    let Some(area) = frames.reduce(|a, b| NSUnionRect(a, b)) else {
        eprintln!("{} has no window", file.display());
        return false;
    };
    // The first screen has the menu bar. AppKit counts from its bottom, everybody else from its
    // top.
    let height = NSScreen::screens(mtm).firstObject().map_or(0.0, |s| s.frame().size.height);
    let NSRect { origin, size } = area;
    let (left, top) = (origin.x - MARGIN, height - origin.y - size.height - MARGIN);
    let rect = format!(
        "{},{},{},{}",
        left.max(0.0),
        top.max(0.0),
        size.width + 2.0 * MARGIN,
        size.height + 2.0 * MARGIN + top.min(0.0),
    );
    let status =
        Command::new("/usr/sbin/screencapture").args(["-x", "-R", &rect]).arg(file).status();
    let taken = status.is_ok_and(|status| status.success()) && file.is_file();
    println!("{} {rect} {taken}", file.display());
    taken
}

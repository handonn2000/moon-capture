//! The app on a Mac.
//!
//! - [`program`] carries out what the core decides. It is the only part that knows the others.
//! - [`status`], [`panel`], [`settings`] and [`welcome`] draw what the core describes, with
//!   [`controls`], [`rows`] and [`draw`].
//! - [`children`] runs the transcribers, [`notices`] sends messages.

mod children;
mod controls;
mod delegate;
mod draw;
mod keys;
mod log;
mod notices;
mod panel;
mod program;
#[cfg(feature = "tour")]
mod rehearsal;
mod rows;
mod settings;
mod status;
#[cfg(feature = "tour")]
mod tour;
mod welcome;

use std::{fs::File, process::ExitCode};

use objc2::{MainThreadMarker, runtime::ProtocolObject};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSRunningApplication, NSWorkspace,
};
use objc2_foundation::NSBundle;

use delegate::Delegate;
use program::Folders;

/// Runs the app until the user ends it.
pub(crate) fn run() -> ExitCode {
    let Some(mtm) = MainThreadMarker::new() else { return ExitCode::FAILURE };
    let app = NSApplication::sharedApplication(mtm);
    // An app in the menu bar has no icon in the Dock.
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    app.setMainMenu(Some(&keys::menu(mtm)));

    #[cfg(feature = "tour")]
    if let Some(code) = tour::run(mtm) {
        return code;
    }

    let Some(folders) = Folders::find() else {
        eprintln!("There is no home folder.");
        return ExitCode::FAILURE;
    };
    if let Err(error) = folders.prepare() {
        eprintln!("The folders of the app cannot be made: {error}");
        return ExitCode::FAILURE;
    }
    log::start(&folders.log());
    // Two of them would write the same files. macOS prevents that only for the same bundle, not
    // for one on a disk image and one in the folder for apps.
    let lock = File::create(folders.lock());
    if lock.as_ref().is_ok_and(|lock| lock.try_lock().is_err()) {
        eprintln!("MoonCapture is running already.");
        show_the_other();
        return ExitCode::FAILURE;
    }
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "started");
    #[cfg(feature = "tour")]
    rehearsal::begin();
    let delegate = Delegate::new(Some(folders), mtm);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    app.run();
    ExitCode::SUCCESS
}

/// Asks the MoonCapture that runs already to open its panel.
fn show_the_other() {
    let Some(identifier) = NSBundle::mainBundle().bundleIdentifier() else { return };
    let this = NSRunningApplication::currentApplication();
    let all = NSRunningApplication::runningApplicationsWithBundleIdentifier(&identifier);
    let other = all.iter().find(|app| *app != this);
    if let Some(url) = other.and_then(|other| other.bundleURL()) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}

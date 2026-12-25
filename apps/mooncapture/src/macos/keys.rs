//! The usual keys. An app without an icon in the Dock never shows its main menu, but the keys in
//! it work.

use mooncapture_core::ui::{Action, Page};
use objc2::{MainThreadMarker, rc::Retained, runtime::Sel, sel};
use objc2_app_kit::{NSMenu, NSMenuItem};
use objc2_foundation::NSString;

use super::controls::menu_item;

/// The main menu.
pub(super) fn menu(mtm: MainThreadMarker) -> Retained<NSMenu> {
    let app = NSMenu::new(mtm);
    let settings = menu_item("Settings…", &Action::ShowSettings(Page::Video), mtm);
    settings.setKeyEquivalent(&NSString::from_str(","));
    app.addItem(&settings);
    for (title, action, key) in [
        ("Close", sel!(performClose:), "w"),
        ("Minimize", sel!(performMiniaturize:), "m"),
        ("Quit", sel!(terminate:), "q"),
    ] {
        app.addItem(&item(title, action, key, mtm));
    }
    let edit = NSMenu::new(mtm);
    for (title, action, key) in [
        ("Undo", sel!(undo:), "z"),
        // A capital letter means that Shift is held, too.
        ("Redo", sel!(redo:), "Z"),
        ("Cut", sel!(cut:), "x"),
        ("Copy", sel!(copy:), "c"),
        ("Paste", sel!(paste:), "v"),
        ("Select All", sel!(selectAll:), "a"),
    ] {
        edit.addItem(&item(title, action, key, mtm));
    }
    let main = NSMenu::new(mtm);
    for part in [app, edit] {
        let line = NSMenuItem::new(mtm);
        line.setSubmenu(Some(&part));
        main.addItem(&line);
    }
    main
}

/// A command for whatever is in front.
fn item(title: &str, action: Sel, key: &str, mtm: MainThreadMarker) -> Retained<NSMenuItem> {
    let item = NSMenuItem::new(mtm);
    item.setTitle(&NSString::from_str(title));
    item.setKeyEquivalent(&NSString::from_str(key));
    // SAFETY: these methods belong to AppKit, and take the sender.
    unsafe { item.setAction(Some(action)) };
    item
}

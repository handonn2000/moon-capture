//! The icon in the menu bar, with the panel and the menu below it.

use std::{
    cell::{Cell, RefCell},
    time::{Duration, Instant},
};

use jiff::ZonedDateTime;
use mooncapture_core::ui::{App, MenuItem, Status};
use objc2::{MainThreadMarker, rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{
    NSAccessibility, NSApplication, NSCellImagePosition, NSEvent, NSEventMask,
    NSEventModifierFlags, NSEventType, NSFont, NSFontWeightRegular, NSMenu, NSMenuItem, NSPopover,
    NSPopoverBehavior, NSPopoverDelegate, NSScreen, NSStatusBar, NSStatusItem,
    NSVariableStatusItemLength,
};
use objc2_foundation::{NSNumber, NSPointInRect, NSRectEdge, NSString, ns_string};

use super::{
    controls::{add_choices, menu_item, menu_title, on_use},
    draw::moon,
    panel::Panel,
    program,
    settings::controller,
};

/// Size of the icon. The menu bar is at least 24 points high.
const ICON: f64 = 18.0;

/// A click on the icon closes the panel before we hear of it. A panel that was closed this short
/// time ago stays closed.
const SAME_CLICK: Duration = Duration::from_millis(250);

/// The icon and what belongs to it.
#[derive(Debug)]
pub(super) struct StatusItem {
    item: Retained<NSStatusItem>,
    popover: Retained<NSPopover>,
    panel: Panel,
    shown: RefCell<Option<Status>>,
    closed: Cell<Option<Instant>>,
    /// The last menu. Its items send their actions after it was closed.
    menu: RefCell<Option<Retained<NSMenu>>>,
    display: Cell<Option<u32>>,
    mtm: MainThreadMarker,
}

impl StatusItem {
    pub(super) fn new(
        delegate: &ProtocolObject<dyn NSPopoverDelegate>,
        mtm: MainThreadMarker,
    ) -> Self {
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        item.setAutosaveName(Some(ns_string!("MoonCapture")));
        if let Some(button) = item.button(mtm) {
            let size = NSFont::menuBarFontOfSize(0.0).pointSize();
            // SAFETY: a constant of AppKit.
            let weight = unsafe { NSFontWeightRegular };
            // The icon should not move every second.
            let font = NSFont::monospacedDigitSystemFontOfSize_weight(size, weight);
            button.setFont(Some(&font));
            button.setImagePosition(NSCellImagePosition::ImageLeading);
            button.sendActionOn(NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown);
            on_use(&button, |_| program::icon_clicked());
        }
        let panel = Panel::new(mtm);
        let popover = NSPopover::new(mtm);
        popover.setBehavior(NSPopoverBehavior::Transient);
        popover.setContentViewController(Some(&controller(&panel.view, mtm)));
        popover.setDelegate(Some(delegate));
        Self {
            item,
            popover,
            panel,
            shown: RefCell::default(),
            closed: Cell::default(),
            menu: RefCell::default(),
            display: Cell::default(),
            mtm,
        }
    }

    /// Shows what the core describes. The panel is drawn only while it is open.
    pub(super) fn update(&self, app: &App) {
        self.update_icon(app.status());
        if self.popover.isShown() {
            self.update_panel(app);
        }
    }

    fn update_icon(&self, status: Status) {
        let Some(button) = self.item.button(self.mtm) else { return };
        let mut shown = self.shown.borrow_mut();
        if shown.as_ref() == Some(&status) {
            return;
        }
        if shown.as_ref().map(|shown| shown.sign) != Some(status.sign) {
            button.setImage(Some(&moon(status.sign, ICON)));
        }
        button.setTitle(&NSString::from_str(status.text.as_deref().unwrap_or_default()));
        button.setAccessibilityLabel(Some(&NSString::from_str(&status.label)));
        *shown = Some(status);
    }

    fn update_panel(&self, app: &App) {
        // Otherwise it would look like the menu bar, which is dark above a dark wallpaper.
        let look = NSApplication::sharedApplication(self.mtm).effectiveAppearance();
        if self.popover.appearance().map(|shown| shown.name()) != Some(look.name()) {
            self.popover.setAppearance(Some(&look));
        }
        let size = self.panel.update(&app.panel(&ZonedDateTime::now()));
        if self.popover.contentSize() != size {
            self.popover.setContentSize(size);
        }
    }

    /// Opens or closes the panel.
    pub(super) fn toggle(&self, app: &App) {
        let just_closed = self.closed.get().is_some_and(|time| time.elapsed() < SAME_CLICK);
        if self.popover.isShown() {
            self.close();
        } else if !just_closed {
            self.open(app);
        }
    }

    /// Opens the panel below the icon.
    pub(super) fn open(&self, app: &App) {
        let Some(button) = self.item.button(self.mtm) else { return };
        self.update_panel(app);
        NSApplication::sharedApplication(self.mtm).activate();
        let popover = &self.popover;
        popover.showRelativeToRect_ofView_preferredEdge(button.bounds(), &button, NSRectEdge::MinY);
        button.highlight(true);
        if let Some(window) = self.panel.view.window() {
            window.makeKeyWindow();
            self.display.set(window.screen().as_deref().and_then(display_of));
        }
    }

    pub(super) fn close(&self) {
        if self.popover.isShown() {
            self.popover.close();
        }
    }

    pub(super) fn is_open(&self) -> bool {
        self.popover.isShown()
    }

    /// The panel begins to close, whoever wanted that.
    pub(super) fn closing(&self) {
        self.closed.set(Some(Instant::now()));
        if let Some(button) = self.item.button(self.mtm) {
            button.highlight(false);
        }
    }

    /// The display on which the panel or the menu was opened the last time.
    pub(super) fn display(&self) -> Option<u32> {
        self.display.get()
    }

    /// Whether the user wants the menu and not the panel.
    pub(super) fn wants_menu(&self) -> bool {
        let event = NSApplication::sharedApplication(self.mtm).currentEvent();
        event.is_some_and(|event| {
            let kind = event.r#type();
            kind == NSEventType::RightMouseDown
                || (kind == NSEventType::LeftMouseDown
                    && event.modifierFlags().contains(NSEventModifierFlags::Control))
        })
    }

    /// Opens the menu, and returns when it is closed.
    pub(super) fn open_menu(&self, items: &[MenuItem]) {
        self.close();
        self.display.set(display_at_pointer(self.mtm));
        let menu = menu(items, self.mtm);
        self.item.setMenu(Some(&menu));
        self.menu.replace(Some(menu));
        if let Some(button) = self.item.button(self.mtm) {
            // SAFETY: there is no sender.
            unsafe { button.performClick(None) };
        }
        // Otherwise the next click would open it again instead of the panel.
        self.item.setMenu(None);
    }
}

/// For pictures of the panel.
#[cfg(feature = "tour")]
impl StatusItem {
    /// Leaves the panel open when another app comes to the front.
    pub(super) fn stay_open(&self) {
        self.popover.setBehavior(NSPopoverBehavior::ApplicationDefined);
    }

    /// The windows with the icon and with the panel.
    pub(super) fn windows(&self) -> Vec<Retained<objc2_app_kit::NSWindow>> {
        let icon = self.item.button(self.mtm).and_then(|button| button.window());
        icon.into_iter().chain(self.panel.view.window()).collect()
    }
}

/// A menu with these lines.
pub(super) fn menu(items: &[MenuItem], mtm: MainThreadMarker) -> Retained<NSMenu> {
    let menu = NSMenu::new(mtm);
    menu.setAutoenablesItems(false);
    for item in items {
        let line = match item {
            MenuItem::Title(title) => menu_title(title, mtm),
            MenuItem::Command { title, action, key } => {
                let line = menu_item(title, action, mtm);
                if let Some(key) = key {
                    line.setKeyEquivalent(&NSString::from_str(&key.0.to_string()));
                }
                line
            }
            MenuItem::Choices { title, choices } => {
                let line = menu_title(title, mtm);
                line.setEnabled(true);
                let more = NSMenu::new(mtm);
                add_choices(&more, choices);
                line.setSubmenu(Some(&more));
                line
            }
            MenuItem::Separator => NSMenuItem::separatorItem(mtm),
        };
        menu.addItem(&line);
    }
    menu
}

/// The number that macOS has given to the display of a screen.
fn display_of(screen: &NSScreen) -> Option<u32> {
    let number = screen.deviceDescription().objectForKey(ns_string!("NSScreenNumber"))?;
    number.downcast_ref::<NSNumber>().map(NSNumber::as_u32)
}

fn display_at_pointer(mtm: MainThreadMarker) -> Option<u32> {
    let pointer = NSEvent::mouseLocation();
    let screens = NSScreen::screens(mtm);
    let screen = screens.iter().find(|screen| NSPointInRect(pointer, screen.frame()))?;
    display_of(&screen)
}

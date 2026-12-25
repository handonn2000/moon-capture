//! The icon in the menu bar, with the panel and the menu below it.

use std::{
    cell::{Cell, OnceCell, RefCell},
    time::{Duration, Instant},
};

use jiff::ZonedDateTime;
use mooncapture_core::ui::{App, MenuItem, Status};
use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{
    NSAccessibility, NSApplication, NSBackingStoreType, NSCellImagePosition, NSColor, NSEvent,
    NSEventMask, NSEventModifierFlags, NSEventType, NSFont, NSFontWeightRegular, NSMenu,
    NSMenuItem, NSPopover, NSPopoverBehavior, NSPopoverDelegate, NSScreen, NSStatusBar,
    NSStatusBarButton, NSStatusItem, NSVariableStatusItemLength, NSView, NSWindow,
    NSWindowCollectionBehavior, NSWindowOcclusionState, NSWindowStyleMask,
};
use objc2_foundation::{
    NSNumber, NSPoint, NSPointInRect, NSRect, NSRectEdge, NSSize, NSString, ns_string,
};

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

/// How long macOS may take to find a place for a new icon.
const SETTLING: Duration = Duration::from_secs(3);

/// The icon and what belongs to it.
#[derive(Debug)]
pub(super) struct StatusItem {
    item: Retained<NSStatusItem>,
    popover: Retained<NSPopover>,
    panel: Panel,
    shown: RefCell<Option<Status>>,
    since: Instant,
    /// The panel hangs on this window while macOS hides the icon.
    stand_in: OnceCell<Retained<NSWindow>>,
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
            since: Instant::now(),
            stand_in: OnceCell::new(),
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

    /// The icon was clicked: opens or closes the panel.
    pub(super) fn toggle(&self, app: &App) {
        let just_closed = self.closed.get().is_some_and(|time| time.elapsed() < SAME_CLICK);
        if self.popover.isShown() {
            self.close();
        } else if !just_closed && let Some(button) = self.item.button(self.mtm) {
            self.open_at_icon(app, &button);
        }
    }

    /// Opens the panel below the icon, or in the middle of the screen when macOS hides the icon.
    /// Does nothing and returns `false` as long as macOS has not found a place for a new icon.
    pub(super) fn open(&self, app: &App) -> bool {
        if let Some(button) = self.visible_button() {
            self.open_at_icon(app, &button);
        } else if self.since.elapsed() < SETTLING {
            return false;
        } else if let Some(view) = self.stand_in() {
            self.open_below(app, &view);
        }
        true
    }

    fn open_at_icon(&self, app: &App, button: &NSStatusBarButton) {
        self.open_below(app, button);
        button.highlight(true);
    }

    fn open_below(&self, app: &App, view: &NSView) {
        self.update_panel(app);
        NSApplication::sharedApplication(self.mtm).activate();
        let popover = &self.popover;
        popover.showRelativeToRect_ofView_preferredEdge(view.bounds(), view, NSRectEdge::MinY);
        if let Some(window) = self.panel.view.window() {
            window.makeKeyWindow();
            self.display.set(window.screen().as_deref().and_then(display_of));
        }
    }

    /// The icon, if the user can see it.
    fn visible_button(&self) -> Option<Retained<NSStatusBarButton>> {
        let button = self.item.button(self.mtm)?;
        let seen = button.window()?.occlusionState().contains(NSWindowOcclusionState::Visible);
        (seen && self.item.isVisible()).then_some(button)
    }

    /// Whether macOS shows a menu bar without the icon. The bar can be full, the camera of a
    /// MacBook can be in the way, or the user has switched the icon off in System Settings.
    pub(super) fn is_hidden(&self) -> bool {
        // An app in full screen or a setting can hide the whole bar.
        let bar = NSScreen::mainScreen(self.mtm)
            .is_some_and(|screen| screen.visibleFrame().max().y < screen.frame().max().y);
        bar && self.since.elapsed() > SETTLING && self.visible_button().is_none()
    }

    /// A point in the middle below the menu bar.
    fn stand_in(&self) -> Option<Retained<NSView>> {
        let window = self.stand_in.get_or_init(|| {
            // SAFETY: we own the window, so closing it must not release it as well.
            let window = unsafe {
                let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                    NSWindow::alloc(self.mtm),
                    NSRect::ZERO,
                    NSWindowStyleMask::Borderless,
                    NSBackingStoreType::Buffered,
                    false,
                );
                window.setReleasedWhenClosed(false);
                window
            };
            window.setOpaque(false);
            window.setBackgroundColor(Some(&NSColor::clearColor()));
            window.setIgnoresMouseEvents(true);
            window.setCollectionBehavior(
                NSWindowCollectionBehavior::MoveToActiveSpace
                    | NSWindowCollectionBehavior::FullScreenAuxiliary
                    | NSWindowCollectionBehavior::IgnoresCycle,
            );
            window
        });
        let area = NSScreen::mainScreen(self.mtm)?.visibleFrame();
        let point = NSPoint::new(area.mid().x, area.max().y - 1.0);
        window.setFrame_display(NSRect::new(point, NSSize::new(1.0, 1.0)), false);
        window.orderFrontRegardless();
        window.contentView()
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
    /// Whether the user can see the icon.
    pub(super) fn is_visible(&self) -> bool {
        self.visible_button().is_some()
    }

    /// Takes the icon away, as a full menu bar does.
    pub(super) fn hide(&self) {
        self.item.setVisible(false);
    }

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

#[cfg(feature = "tour")]
impl StatusItem {
    pub(super) fn facts(&self) -> String {
        let popover = self.panel.view.window().map(|w| (w.isVisible(), w.frame()));
        format!("{} | open {} {}", place(&self.item, self.mtm), self.popover.isShown(), popover.map(|(v, f)| format!("visible {v} {}", rect(f))).unwrap_or_default())
    }

    pub(super) fn exp_hide(&self, hidden: bool) {
        self.item.setVisible(!hidden);
    }

    pub(super) fn exp_open_at(&self, app: &App, view: &objc2_app_kit::NSView) {
        self.update_panel(app);
        self.popover.showRelativeToRect_ofView_preferredEdge(view.bounds(), view, NSRectEdge::MinY);
    }
}

#[cfg(feature = "tour")]
pub(super) fn rect(r: objc2_foundation::NSRect) -> String {
    format!("{:.0},{:.0} {:.0}x{:.0}", r.origin.x, r.origin.y, r.size.width, r.size.height)
}

#[cfg(feature = "tour")]
pub(super) fn place(item: &NSStatusItem, mtm: MainThreadMarker) -> String {
    let window = item.button(mtm).and_then(|button| button.window());
    let window = window.map(|w| {
        format!("window {} visible {} occlusion {:#x} screen {}", rect(w.frame()), w.isVisible(), w.occlusionState().0, w.screen().is_some())
    });
    format!("item {} {}", item.isVisible(), window.unwrap_or_else(|| "no window".into()))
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

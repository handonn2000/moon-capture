//! The window of the first start.

use mooncapture_core::ui::{App, Row};
use objc2::{MainThreadMarker, rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{
    NSApplication, NSButton, NSColor, NSLayoutAttribute, NSTextAlignment, NSTextField, NSView,
    NSWindow, NSWindowButton, NSWindowDelegate, NSWindowStyleMask, NSWindowTitleVisibility,
};
use objc2_foundation::{NSSize, NSString};

use super::{
    controls::{
        List, Style, column, hide_first_line, paragraph, picture, put_into, set_button, set_size,
        set_text,
    },
    draw::Plate,
    panel::main_button,
    rows,
    settings::window,
};

const WIDTH: f64 = 600.0;
const MARGIN: f64 = 40.0;
const INNER: f64 = WIDTH - 2.0 * MARGIN;

/// The window.
#[derive(Debug)]
pub(super) struct WelcomeWindow {
    pub(super) window: Retained<NSWindow>,
    title: Retained<NSTextField>,
    note: Retained<NSTextField>,
    rows: List<Row>,
    begin: Retained<NSButton>,
    consent: Retained<NSTextField>,
}

impl WelcomeWindow {
    pub(super) fn new(
        delegate: &ProtocolObject<dyn NSWindowDelegate>,
        mtm: MainThreadMarker,
    ) -> Self {
        let icon = picture(88.0, mtm);
        icon.setImage(NSApplication::sharedApplication(mtm).applicationIconImage().as_deref());
        let title = paragraph("", Style::Huge, INNER, mtm);
        let note = paragraph("", Style::Body, INNER, mtm);
        note.setTextColor(Some(&NSColor::secondaryLabelColor()));
        let rows = rows::rows(INNER, mtm);
        let area = Plate::new(&NSColor::quaternarySystemFillColor(), 14.0, mtm);
        put_into(&area, &rows.column, 0.0, 0.0);
        let begin = main_button(mtm);
        set_size(&begin, Some(220.0), None);
        let consent = paragraph("", Style::Note, INNER, mtm);
        for words in [&title, &note, &consent] {
            words.setAlignment(NSTextAlignment::Center);
        }
        let all = column(8.0, Some(INNER), &[&icon, &title, &note, &area, &begin, &consent], mtm);
        all.setAlignment(NSLayoutAttribute::CenterX);
        all.setCustomSpacing_afterView(14.0, &icon);
        all.setCustomSpacing_afterView(26.0, &note);
        all.setCustomSpacing_afterView(26.0, &area);
        all.setCustomSpacing_afterView(12.0, &begin);
        let content = NSView::new(mtm);
        put_into(&content, &all, MARGIN, MARGIN);

        let style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::FullSizeContentView;
        let window = window(NSSize::new(WIDTH, 600.0), style, mtm);
        window.setTitlebarAppearsTransparent(true);
        window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
        window.setMovableByWindowBackground(true);
        for button in [NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton] {
            if let Some(button) = window.standardWindowButton(button) {
                button.setHidden(true);
            }
        }
        window.setContentView(Some(&content));
        window.setDelegate(Some(delegate));
        Self { window, title, note, rows, begin, consent }
    }

    /// Shows what the core describes.
    pub(super) fn update(&self, app: &App) {
        let welcome = app.welcome();
        self.window.setTitle(&NSString::from_str(&welcome.title));
        set_text(&self.title, &welcome.title);
        set_text(&self.note, &welcome.note);
        self.rows.update(&welcome.rows);
        hide_first_line(&self.rows.column);
        set_button(&self.begin, &welcome.begin);
        set_text(&self.consent, &welcome.consent);
    }
}

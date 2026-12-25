//! Groups of rows with a name and a control, for the windows. They look like System Settings.

use std::cell::{Cell, RefCell};

use mooncapture_core::ui::{Action, Choice, Control, Event, Field, Group, Row, Sign};
use objc2::{
    MainThreadMarker, Message,
    rc::{Retained, Weak},
    runtime::AnyObject,
};
use objc2_app_kit::{
    NSAccessibility, NSButton, NSButtonType, NSColor, NSControlSize, NSLayoutAttribute,
    NSSegmentSwitchTracking, NSSegmentedControl, NSSwitch, NSTextField, NSTextFieldBezelStyle,
    NSView,
};
use objc2_foundation::{NSInteger, NSString};

use super::{
    controls::{
        Drawn, List, PopUp, Style, column, hide_first_line, icon_button, label, line, may_shrink,
        on_click, on_use, padded, paragraph, picture, progress_bar, put_into, separated,
        set_button, set_icon_button, set_size, set_switch, set_text, state, stays_small,
        stays_whole, takes_the_rest, text_button,
    },
    draw::{Bar, Plate, Weight, sign, symbol},
    program,
};

/// Room between the edge of a group and its rows.
const PADDING: f64 = 12.0;

/// Size of the picture in front of a row.
const SIGN: f64 = 30.0;

/// Room between the parts of a row.
const GAP: f64 = 12.0;

thread_local! {
    /// The bar that shows the microphone, if there is one.
    static LEVEL: RefCell<Weak<Bar>> = RefCell::default();
}

/// Shows how loud the microphone is.
pub(super) fn show_level(level: f32) {
    if let Some(bar) = LEVEL.with_borrow(Weak::load) {
        bar.set(level);
    }
}

/// Groups below each other.
pub(super) fn groups(width: f64, mtm: MainThreadMarker) -> List<Group> {
    let all = column(20.0, Some(width), &[], mtm);
    List::new(&all, move |_| group(width, mtm))
}

fn group(width: f64, mtm: MainThreadMarker) -> Drawn<Group> {
    let title = label("", Style::Title, mtm);
    let rows = rows(width, mtm);
    let note = paragraph("", Style::Note, width - 2.0 * PADDING, mtm);
    let area = Plate::new(&NSColor::quaternarySystemFillColor(), 12.0, mtm);
    put_into(&area, &rows.column, 0.0, 0.0);
    // The words stand above and below the names in the rows.
    let indent = |label: &NSTextField| padded(label, 0.0, PADDING, mtm);
    let (above, below) = (indent(&title), indent(&note));
    let view = column(8.0, Some(width), &[&above, &area, &below], mtm);
    Drawn::new(&view, move |group: &Group| {
        above.setHidden(group.title.is_none());
        set_text(&title, group.title.as_deref().unwrap_or_default());
        below.setHidden(group.note.is_none());
        set_text(&note, group.note.as_deref().unwrap_or_default());
        rows.update(&group.rows);
        hide_first_line(&rows.column);
        true
    })
}

/// Rows below each other, with thin lines between them.
pub(super) fn rows(width: f64, mtm: MainThreadMarker) -> List<Row> {
    let all = column(0.0, Some(width), &[], mtm);
    List::new(&all, move |row| draw(row, width, mtm))
}

fn draw(row: &Row, width: f64, mtm: MainThreadMarker) -> Drawn<Row> {
    match &row.control {
        Control::Model { .. } => model(width, mtm),
        Control::Word { .. } => word(width, mtm),
        _ if row.name.is_empty() => alone(row, width, mtm),
        _ => named(row, width, mtm),
    }
}

/// A row with a name at the left and a control at the right.
fn named(row: &Row, width: f64, mtm: MainThreadMarker) -> Drawn<Row> {
    let has_sign = row.sign.is_some();
    let image = picture(SIGN, mtm);
    image.setHidden(!has_sign);
    let shown = Cell::new(None);
    let (control, set_control) = control(&row.control, mtm);
    stays_small(&control);

    let name = paragraph("", Style::Body, width, mtm);
    let note = paragraph("", Style::Note, width, mtm);
    may_shrink(&name);
    may_shrink(&note);
    let texts = column(2.0, None, &[&name, &note], mtm);
    takes_the_rest(&texts);
    let content = line(GAP, &[&image, &texts, &control], mtm);
    let view = separated(&content, width, if has_sign { 12.0 } else { 9.0 }, PADDING, mtm);
    Drawn::new(&view, move |row: &Row| {
        if row.sign.is_some() != has_sign || row.name.is_empty() || !set_control(&row.control) {
            return false;
        }
        // The words get what the control leaves.
        let room = width - 2.0 * PADDING - control.fittingSize().width - GAP;
        let room = if has_sign { room - SIGN - GAP } else { room };
        for words in [&name, &note] {
            if (words.preferredMaxLayoutWidth() - room).abs() > 0.5 {
                words.setPreferredMaxLayoutWidth(room);
            }
        }
        if shown.replace(row.sign) != row.sign {
            image.setImage(row.sign.map(|s| sign(s, SIGN)).as_deref());
        }
        set_text(&name, &row.name);
        note.setHidden(row.note.is_none());
        set_text(&note, row.note.as_deref().unwrap_or_default());
        control.setAccessibilityLabel(Some(&NSString::from_str(&row.name)));
        true
    })
}

/// A row that has nothing but a control.
fn alone(row: &Row, width: f64, mtm: MainThreadMarker) -> Drawn<Row> {
    let (control, set_control) = control(&row.control, mtm);
    stays_small(&control);
    let gap = super::controls::spacer(mtm);
    let content = line(0.0, &[&control, &gap], mtm);
    let view = separated(&content, width, 9.0, PADDING, mtm);
    Drawn::new(&view, move |row: &Row| row.name.is_empty() && set_control(&row.control))
}

/// Shows the state of a control. False if it needs another view.
type SetControl = Box<dyn Fn(&Control) -> bool>;

fn control(control: &Control, mtm: MainThreadMarker) -> (Retained<NSView>, SetControl) {
    match control {
        Control::Switch(..) => {
            let switch = NSSwitch::new(mtm);
            switch.setControlSize(NSControlSize::Small);
            let view = view(&switch);
            let set = move |control: &Control| {
                let Control::Switch(on, action) = control else { return false };
                set_switch(&switch, *on, action);
                true
            };
            (view, Box::new(set))
        }
        Control::Segments(_) => segments(mtm),
        Control::Menu(_) => {
            let menu = PopUp::new(NSControlSize::Regular, mtm);
            let limit = menu.button.widthAnchor();
            limit.constraintLessThanOrEqualToConstant(270.0).setActive(true);
            let view = view(&menu.button);
            let set = move |control: &Control| {
                let Control::Menu(choices) = control else { return false };
                menu.set(choices);
                true
            };
            (view, Box::new(set))
        }
        Control::Button(_) => {
            let button = text_button(NSControlSize::Regular, mtm);
            let view = view(&button);
            let set = move |control: &Control| {
                let Control::Button(shown) = control else { return false };
                set_button(&button, shown);
                let action = shown.action.clone();
                on_use(&button, move |sender| {
                    end_editing(sender);
                    program::send(Event::Clicked(action.clone()));
                });
                true
            };
            (view, Box::new(set))
        }
        Control::Text(_) => {
            let words = label("", Style::Body, mtm);
            stays_whole(&words);
            words.setTextColor(Some(&NSColor::secondaryLabelColor()));
            let view = view(&words);
            let set = move |control: &Control| {
                let Control::Text(shown) = control else { return false };
                set_text(&words, shown);
                true
            };
            (view, Box::new(set))
        }
        Control::Good(_) => {
            let tick = picture(16.0, mtm);
            tick.setImage(Some(&sign(Sign::Done, 16.0)));
            let words = label("", Style::Body, mtm);
            stays_whole(&words);
            words.setTextColor(Some(&NSColor::secondaryLabelColor()));
            let both = line(5.0, &[&tick, &words], mtm);
            let set = move |control: &Control| {
                let Control::Good(shown) = control else { return false };
                set_text(&words, shown);
                true
            };
            (view(&both), Box::new(set))
        }
        Control::Progress(..) => {
            let bar = progress_bar(mtm);
            set_size(&bar, Some(130.0), None);
            let words = label("", Style::Note, mtm);
            let both = column(3.0, Some(130.0), &[&bar, &words], mtm);
            let cancel = text_button(NSControlSize::Small, mtm);
            let all = line(10.0, &[&both, &cancel], mtm);
            let set = move |control: &Control| {
                let Control::Progress(part, shown, button) = control else { return false };
                bar.setDoubleValue(f64::from(*part));
                set_text(&words, shown);
                set_button(&cancel, button);
                true
            };
            (view(&all), Box::new(set))
        }
        Control::Level => {
            let bar = Bar::new(NSColor::systemBlueColor(), mtm);
            set_size(&bar, Some(150.0), Some(6.0));
            LEVEL.set(Weak::from_retained(&bar));
            (view(&bar), Box::new(|control| matches!(control, Control::Level)))
        }
        // These two have rows of their own.
        Control::Model { .. } | Control::Word { .. } => (NSView::new(mtm), Box::new(|_| false)),
    }
}

fn view(control: &NSView) -> Retained<NSView> {
    control.retain()
}

fn segments(mtm: MainThreadMarker) -> (Retained<NSView>, SetControl) {
    let segments = NSSegmentedControl::new(mtm);
    segments.setTrackingMode(NSSegmentSwitchTracking::SelectOne);
    let shown = RefCell::new(Vec::<Choice>::new());
    let view = view(&segments);
    let set = move |control: &Control| {
        let Control::Segments(choices) = control else { return false };
        if *shown.borrow() != *choices {
            segments.setSegmentCount(number(choices.len()));
            for (i, choice) in choices.iter().enumerate() {
                segments.setLabel_forSegment(&NSString::from_str(&choice.title), number(i));
            }
            let actions: Vec<Action> = choices.iter().map(|c| c.action.clone()).collect();
            on_use(&segments, move |sender| {
                let control = sender.downcast_ref::<NSSegmentedControl>();
                let chosen = control.and_then(|c| usize::try_from(c.selectedSegment()).ok());
                if let Some(action) = chosen.and_then(|i| actions.get(i)) {
                    program::send(Event::Clicked(action.clone()));
                }
            });
            shown.replace(choices.clone());
        }
        let chosen = choices.iter().position(|choice| choice.chosen).map_or(-1, number);
        if segments.selectedSegment() != chosen {
            segments.setSelectedSegment(chosen);
        }
        true
    };
    (view, Box::new(set))
}

fn number(index: usize) -> NSInteger {
    NSInteger::try_from(index).unwrap_or(NSInteger::MAX)
}

/// A speech model: which one is used, and what is on the disk.
fn model(width: f64, mtm: MainThreadMarker) -> Drawn<Row> {
    // The note begins below the name, which stands to the right of the circle.
    const INDENT: f64 = 20.0;
    let radio = NSButton::new(mtm);
    radio.setButtonType(NSButtonType::Radio);
    let note = paragraph("", Style::Note, width - 2.0 * PADDING - 230.0, mtm);
    let gap = NSView::new(mtm);
    set_size(&gap, Some(INDENT), None);
    let below = line(0.0, &[&gap, &note], mtm);
    let texts = column(2.0, None, &[&radio, &below], mtm);
    takes_the_rest(&texts);
    let words = label("", Style::Note, mtm);
    stays_whole(&words);
    let bar = progress_bar(mtm);
    set_size(&bar, Some(120.0), None);
    let right = column(4.0, None, &[&words, &bar], mtm);
    right.setAlignment(NSLayoutAttribute::Trailing);
    let button = text_button(NSControlSize::Regular, mtm);
    stays_small(&button);
    stays_small(&right);
    let content = line(10.0, &[&texts, &right, &button], mtm);
    let view = separated(&content, width, 10.0, PADDING, mtm);
    Drawn::new(&view, move |row: &Row| {
        let Control::Model { choice, state: shown, button: next, progress } = &row.control else {
            return false;
        };
        if radio.title().to_string() != row.name {
            radio.setTitle(&NSString::from_str(&row.name));
        }
        radio.setState(state(choice.chosen));
        on_click(&radio, &choice.action);
        set_text(&note, row.note.as_deref().unwrap_or_default());
        set_text(&words, shown);
        bar.setHidden(progress.is_none());
        bar.setDoubleValue(f64::from(progress.unwrap_or(0.0)));
        button.setHidden(next.is_none());
        if let Some(next) = next {
            set_button(&button, next);
        }
        true
    })
}

/// Two fields for a word that is often heard wrong.
fn word(width: f64, mtm: MainThreadMarker) -> Drawn<Row> {
    let field = || {
        let field = NSTextField::textFieldWithString(&NSString::new(), mtm);
        field.setBezelStyle(NSTextFieldBezelStyle::RoundedBezel);
        takes_the_rest(&field);
        field
    };
    let (heard, written) = (field(), field());
    let arrow = picture(12.0, mtm);
    arrow.setImage(Some(&symbol("arrow.right", 11.0, Weight::Medium)));
    arrow.setContentTintColor(Some(&NSColor::tertiaryLabelColor()));
    let remove = icon_button(&symbol("minus.circle", 14.0, Weight::Medium), mtm);
    stays_small(&remove);
    let content = line(8.0, &[&heard, &arrow, &written, &remove], mtm);
    heard.widthAnchor().constraintEqualToAnchor(&written.widthAnchor()).setActive(true);
    let view = separated(&content, width, 7.0, PADDING, mtm);
    Drawn::new(&view, move |row: &Row| {
        let Control::Word { index, heard: a, written: b, remove: button } = &row.control else {
            return false;
        };
        set_field(&heard, a, *index, true);
        set_field(&written, b, *index, false);
        set_icon_button(&remove, button);
        let action = button.action.clone();
        on_use(&remove, move |sender| {
            end_editing(sender);
            program::send(Event::Clicked(action.clone()));
        });
        true
    })
}

/// Shows what is in a field, but leaves it alone while the user writes.
fn set_field(field: &NSTextField, shown: &Field, index: usize, heard: bool) {
    let name = NSString::from_str(&shown.name);
    field.setPlaceholderString(Some(&name));
    field.setAccessibilityLabel(Some(&name));
    if field.currentEditor().is_none() {
        set_text(field, &shown.text);
    }
    on_use(field, move |sender| {
        let Some(field) = sender.downcast_ref::<NSTextField>() else { return };
        let text = field.stringValue().to_string();
        program::send(Event::Clicked(Action::EditWord { index, heard, text }));
    });
}

/// Takes what the user has written so far before something else happens.
fn end_editing(sender: &AnyObject) {
    if let Some(window) = sender.downcast_ref::<NSView>().and_then(NSView::window) {
        window.makeFirstResponder(None);
    }
}

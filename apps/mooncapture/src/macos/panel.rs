//! The panel below the icon, drawn from the blocks that the core describes.

use std::cell::Cell;

use mooncapture_core::ui::{
    Action, Block, Button, Levels, Page, RecentItem, Remedy, Sign, SourceRow,
};
use objc2::{
    MainThreadMarker, MainThreadOnly, available, define_class, msg_send, rc::Retained,
    runtime::AnyObject,
};
use objc2_app_kit::{
    NSAccessibility, NSBezelStyle, NSButton, NSColor, NSControlSize, NSLayoutAttribute,
    NSStackViewDistribution, NSSwitch, NSView,
};
use objc2_foundation::{NSSize, NSString};

use super::{
    controls::{
        Drawn, List, PopUp, QuietChoice, Style, column, hide_first_line, icon_button, label, line,
        may_shrink, paragraph, picture, progress_bar, put_into, separated, set_button,
        set_icon_button, set_size, set_switch, set_text, stays_small, takes_the_rest, text_button,
    },
    draw::{Bar, Plate, Weight, moon, sign, symbol},
    program,
};

/// Width of the panel, and the room around its blocks.
const WIDTH: f64 = 320.0;
const MARGIN: f64 = 14.0;
const INNER: f64 = WIDTH - 2.0 * MARGIN;

/// Round corners and the room inside of an area.
const CORNER: f64 = 12.0;
const PADDING: f64 = 12.0;

define_class!(
    /// The view with everything in it. Closes the panel on Escape.
    // SAFETY: NSView can be subclassed, and this class does not implement `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[derive(Debug)]
    pub(super) struct Surface;

    impl Surface {
        #[unsafe(method(cancelOperation:))]
        fn cancel(&self, _sender: Option<&AnyObject>) {
            program::close_panel();
        }
    }
);

/// The content of the panel.
#[derive(Debug)]
pub(super) struct Panel {
    pub(super) view: Retained<Surface>,
    blocks: List<Block>,
}

impl Panel {
    pub(super) fn new(mtm: MainThreadMarker) -> Self {
        // SAFETY: `init` of NSView takes nothing and gives the view back.
        let view: Retained<Surface> = unsafe { msg_send![Surface::alloc(mtm), init] };
        let blocks = column(12.0, Some(INNER), &[], mtm);
        put_into(&view, &blocks, MARGIN, MARGIN);
        Self { view, blocks: List::new(&blocks, move |block| draw(block, mtm)) }
    }

    /// Shows these blocks and gives the size that they need.
    pub(super) fn update(&self, blocks: &[Block]) -> NSSize {
        self.blocks.update(blocks);
        self.view.fittingSize()
    }
}

/// A new view for a block. It is filled by its first update.
fn draw(block: &Block, mtm: MainThreadMarker) -> Drawn<Block> {
    match block {
        Block::Header { .. } => header(mtm),
        Block::Clock { .. } => clock(mtm),
        Block::Levels(_) => levels(mtm),
        Block::Card { .. } => card(mtm),
        Block::Warning { remedy, .. } => warning(remedy.as_ref(), mtm),
        Block::Line { .. } => quiet_line(mtm),
        Block::Start { .. } => start(mtm),
        Block::Pair(..) => pair(mtm),
        Block::Sources(_) => sources(mtm),
        Block::Recent { .. } => recent(mtm),
    }
}

fn header(mtm: MainThreadMarker) -> Drawn<Block> {
    let image = picture(18.0, mtm);
    let title = label("", Style::Title, mtm);
    takes_the_rest(&title);
    let settings = round_button("slider.horizontal.3", mtm);
    let view = line(8.0, &[&image, &title, &settings], mtm);
    set_size(&view, Some(INNER), None);
    let shown = Cell::new(None);
    Drawn::new(&view, move |block| {
        let Block::Header { sign, title: words, settings: name } = block else { return false };
        if shown.replace(Some(*sign)) != Some(*sign) {
            image.setImage(Some(&moon(*sign, 18.0)));
        }
        set_text(&title, words);
        set_icon_button(&settings, &Button { title: name.clone(), action: SETTINGS });
        true
    })
}

/// What the button in the first line does.
const SETTINGS: Action = Action::ShowSettings(Page::Video);

fn clock(mtm: MainThreadMarker) -> Drawn<Block> {
    let time = label("", Style::Clock, mtm);
    let note = label("", Style::Note, mtm);
    let view = column(0.0, Some(INNER), &[&time, &note], mtm);
    view.setAlignment(NSLayoutAttribute::CenterX);
    Drawn::new(&view, move |block| {
        let Block::Clock { time: words, note: more, running } = block else { return false };
        set_text(&time, words);
        set_text(&note, more);
        let color = if *running { NSColor::labelColor() } else { NSColor::secondaryLabelColor() };
        time.setTextColor(Some(&color));
        true
    })
}

fn levels(mtm: MainThreadMarker) -> Drawn<Block> {
    let source = |color| {
        let name = label("", Style::Note, mtm);
        set_size(&name, Some(74.0), None);
        let bar = Bar::new(color, mtm);
        set_size(&bar, None, Some(6.0));
        takes_the_rest(&bar);
        (line(8.0, &[&name, &bar], mtm), name, bar)
    };
    let (others, others_name, others_bar) = source(NSColor::systemTealColor());
    let (me, me_name, me_bar) = source(NSColor::systemBlueColor());
    let bars = column(10.0, None, &[&others, &me], mtm);
    takes_the_rest(&bars);
    let mute_others = Switch::new(["speaker.wave.2.fill", "speaker.slash.fill"], mtm);
    let mute_me = Switch::new(["mic.fill", "mic.slash.fill"], mtm);
    let content = line(8.0, &[&bars, &mute_others.button, &mute_me.button], mtm);
    content.setCustomSpacing_afterView(12.0, &bars);
    for row in [&others, &me] {
        row.widthAnchor().constraintEqualToAnchor(&bars.widthAnchor()).setActive(true);
    }
    let view = plate(&content, 10.0, mtm);
    Drawn::new(&view, move |block| {
        let Block::Levels(levels) = block else { return false };
        let Levels { others: they, others_level, mute_others: app, me: i, me_level, mute } = levels;
        for (row, name, bar, words, level) in [
            (&others, &others_name, &others_bar, they, others_level),
            (&me, &me_name, &me_bar, i, me_level),
        ] {
            row.setHidden(level.is_none());
            set_text(name, words);
            bar.set_name(words);
            bar.set(level.unwrap_or(0.0));
        }
        mute_others.set(app.as_ref());
        mute_me.set(mute.as_ref());
        true
    })
}

/// A round button for a sound that is on or off.
struct Switch {
    button: Retained<NSButton>,
    /// The symbols for on and off.
    symbols: [&'static str; 2],
    shown: Cell<Option<bool>>,
}

impl Switch {
    fn new(symbols: [&'static str; 2], mtm: MainThreadMarker) -> Self {
        Self { button: round_button(symbols[0], mtm), symbols, shown: Cell::new(None) }
    }

    /// Shows whether the sound is off. Without a button, there is nothing to switch.
    fn set(&self, button: Option<&(Button, bool)>) {
        self.button.setHidden(button.is_none());
        let Some((button, off)) = button else { return };
        set_icon_button(&self.button, button);
        if self.shown.replace(Some(*off)) != Some(*off) {
            let name = self.symbols[usize::from(*off)];
            self.button.setImage(Some(&symbol(name, 13.0, Weight::Medium)));
            let color = if *off { NSColor::systemRedColor() } else { NSColor::labelColor() };
            self.button.setContentTintColor(Some(&color));
        }
    }
}

fn card(mtm: MainThreadMarker) -> Drawn<Block> {
    const SIGN: f64 = 26.0;
    const TEXT: f64 = INNER - 2.0 * PADDING - SIGN - 10.0;
    let image = picture(SIGN, mtm);
    let title = paragraph("", Style::Title, TEXT - 22.0, mtm);
    takes_the_rest(&title);
    let close = icon_button(&symbol("xmark", 10.0, Weight::Semibold), mtm);
    set_size(&close, Some(16.0), Some(16.0));
    let top = line(6.0, &[&title, &close], mtm);
    top.setAlignment(NSLayoutAttribute::Top);
    set_size(&top, Some(TEXT), None);
    let note = paragraph("", Style::Note, TEXT, mtm);
    let bar = progress_bar(mtm);
    set_size(&bar, Some(TEXT), None);
    let row = line(6.0, &[], mtm);
    let texts = column(3.0, Some(TEXT), &[&top, &note, &bar, &row], mtm);
    texts.setCustomSpacing_afterView(8.0, &note);
    let content = line(10.0, &[&image, &texts], mtm);
    content.setAlignment(NSLayoutAttribute::Top);
    let view = plate(&content, PADDING, mtm);

    let buttons = List::new(&row, move |_: &Button| {
        let button = text_button(NSControlSize::Small, mtm);
        let view = button.clone();
        Drawn::new(&view, move |shown| {
            set_button(&button, shown);
            true
        })
    });
    let shown = Cell::new(None);
    Drawn::new(&view, move |block| {
        let Block::Card { sign: s, title: t, note: n, progress, buttons: b, close: c } = block
        else {
            return false;
        };
        if shown.replace(Some(*s)) != Some(*s) {
            image.setImage(Some(&sign(*s, SIGN)));
        }
        set_text(&title, t);
        set_text(&note, n);
        bar.setHidden(progress.is_none());
        bar.setDoubleValue(f64::from(progress.unwrap_or(0.0)));
        row.setHidden(b.is_empty());
        buttons.update(b);
        close.setHidden(c.is_none());
        if let Some(button) = c {
            set_icon_button(&close, button);
        }
        true
    })
}

fn warning(remedy: Option<&Remedy>, mtm: MainThreadMarker) -> Drawn<Block> {
    const SIGN: f64 = 18.0;
    const TEXT: f64 = INNER - 2.0 * PADDING - SIGN - 8.0;
    let image = picture(SIGN, mtm);
    image.setImage(Some(&sign(Sign::Attention, SIGN)));
    let text = paragraph("", Style::Note, TEXT, mtm);
    text.setTextColor(Some(&NSColor::labelColor()));
    let texts = column(7.0, Some(TEXT), &[&text], mtm);
    let content = line(8.0, &[&image, &texts], mtm);
    content.setAlignment(NSLayoutAttribute::Top);
    let view = plate(&content, 10.0, mtm);
    match remedy {
        None => Drawn::new(&view, move |block| {
            let Block::Warning { text: words, remedy: None } = block else { return false };
            set_text(&text, words);
            true
        }),
        Some(Remedy::Button(_)) => {
            let button = text_button(NSControlSize::Small, mtm);
            texts.addArrangedSubview(&button);
            Drawn::new(&view, move |block| {
                let Block::Warning { text: words, remedy: Some(Remedy::Button(shown)) } = block
                else {
                    return false;
                };
                set_text(&text, words);
                set_button(&button, shown);
                true
            })
        }
        Some(Remedy::Menu(..)) => {
            let menu = PopUp::pulling_down(NSControlSize::Small, mtm);
            texts.addArrangedSubview(&menu.button);
            Drawn::new(&view, move |block| {
                let Block::Warning { text: words, remedy: Some(Remedy::Menu(title, choices)) } =
                    block
                else {
                    return false;
                };
                set_text(&text, words);
                menu.set_titled(title, choices);
                true
            })
        }
    }
}

fn quiet_line(mtm: MainThreadMarker) -> Drawn<Block> {
    let image = picture(12.0, mtm);
    image.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
    let text = label("", Style::Note, mtm);
    let content = line(6.0, &[&image, &text], mtm);
    let view = column(0.0, Some(INNER), &[&content], mtm);
    view.setAlignment(NSLayoutAttribute::CenterX);
    let shown = Cell::new(None);
    Drawn::new(&view, move |block| {
        let Block::Line { sign, text: words } = block else { return false };
        if shown.replace(Some(*sign)) != Some(*sign) {
            image.setImage(Some(&moon(*sign, 12.0)));
        }
        set_text(&text, words);
        true
    })
}

/// A blue button that also answers to Return.
pub(super) fn main_button(mtm: MainThreadMarker) -> Retained<NSButton> {
    let size =
        if available!(macos = 26.0) { NSControlSize::ExtraLarge } else { NSControlSize::Large };
    let button = text_button(size, mtm);
    button.setKeyEquivalent(&NSString::from_str("\r"));
    // Blue also while another app is in front.
    button.setBezelColor(Some(&NSColor::controlAccentColor()));
    button
}

fn start(mtm: MainThreadMarker) -> Drawn<Block> {
    let main = main_button(mtm);
    let other = text_button(NSControlSize::Large, mtm);
    let view = column(8.0, Some(INNER), &[&main, &other], mtm);
    for button in [&main, &other] {
        set_size(button, Some(INNER), None);
    }
    Drawn::new(&view, move |block| {
        let Block::Start { main: first, other: second } = block else { return false };
        set_button(&main, first);
        set_button(&other, second);
        true
    })
}

fn pair(mtm: MainThreadMarker) -> Drawn<Block> {
    let first = text_button(main_button(mtm).controlSize(), mtm);
    let second = main_button(mtm);
    let view = line(8.0, &[&first, &second], mtm);
    view.setDistribution(NSStackViewDistribution::FillEqually);
    set_size(&view, Some(INNER), None);
    Drawn::new(&view, move |block| {
        let Block::Pair(a, b) = block else { return false };
        set_button(&first, a);
        set_button(&second, b);
        true
    })
}

fn sources(mtm: MainThreadMarker) -> Drawn<Block> {
    let rows = column(0.0, Some(INNER), &[], mtm);
    let view = plate(&rows, 0.0, mtm);
    let list = List::new(&rows, move |_| source(mtm));
    Drawn::new(&view, move |block| {
        let Block::Sources(sources) = block else { return false };
        list.update(sources);
        hide_first_line(&list.column);
        true
    })
}

fn source(mtm: MainThreadMarker) -> Drawn<SourceRow> {
    let name = label("", Style::Body, mtm);
    let choice = QuietChoice::new(mtm);
    let texts = column(1.0, None, &[&name, &choice.button], mtm);
    takes_the_rest(&texts);
    may_shrink(&texts);
    let switch = NSSwitch::new(mtm);
    switch.setControlSize(NSControlSize::Small);
    stays_small(&switch);
    let content = line(8.0, &[&texts, &switch], mtm);
    let view = separated(&content, INNER, 8.0, PADDING, mtm);
    Drawn::new(&view, move |row: &SourceRow| {
        set_text(&name, &row.name);
        choice.set(&row.name, &row.choices);
        choice.button.setEnabled(row.on);
        switch.setAccessibilityLabel(Some(&NSString::from_str(&row.name)));
        set_switch(&switch, row.on, &row.switch);
        true
    })
}

fn recent(mtm: MainThreadMarker) -> Drawn<Block> {
    let title = label("", Style::Small, mtm);
    let rows = column(2.0, Some(INNER), &[], mtm);
    let view = column(6.0, Some(INNER), &[&title, &rows], mtm);
    let list = List::new(&rows, move |_| recording(mtm));
    Drawn::new(&view, move |block| {
        let Block::Recent { title: words, items } = block else { return false };
        set_text(&title, words);
        list.update(items);
        true
    })
}

fn recording(mtm: MainThreadMarker) -> Drawn<RecentItem> {
    let play = picture(12.0, mtm);
    play.setImage(Some(&symbol("play.fill", 10.0, Weight::Medium)));
    play.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
    let thumbnail = Plate::new(&NSColor::quaternarySystemFillColor(), 6.0, mtm);
    set_size(&thumbnail, Some(38.0), Some(28.0));
    thumbnail.addSubview(&play);
    play.setTranslatesAutoresizingMaskIntoConstraints(false);
    play.centerXAnchor().constraintEqualToAnchor(&thumbnail.centerXAnchor()).setActive(true);
    play.centerYAnchor().constraintEqualToAnchor(&thumbnail.centerYAnchor()).setActive(true);
    let title = label("", Style::Body, mtm);
    let note = label("", Style::Note, mtm);
    let texts = column(0.0, None, &[&title, &note], mtm);
    takes_the_rest(&texts);
    let content = line(10.0, &[&thumbnail, &texts], mtm);
    // The whole line is a button that does not draw itself.
    let button = NSButton::new(mtm);
    button.setTransparent(true);
    let view = NSView::new(mtm);
    set_size(&view, Some(INNER), None);
    put_into(&view, &content, 3.0, 0.0);
    put_into(&view, &button, 0.0, 0.0);
    Drawn::new(&view, move |item: &RecentItem| {
        set_text(&title, &item.title);
        set_text(&note, &item.note);
        set_icon_button(&button, &item.button);
        let name = format!("{}, {}, {}", item.title, item.note, item.button.title);
        button.setAccessibilityLabel(Some(&NSString::from_str(&name)));
        true
    })
}

/// A small round button with a symbol.
fn round_button(name: &str, mtm: MainThreadMarker) -> Retained<NSButton> {
    let button = icon_button(&symbol(name, 13.0, Weight::Medium), mtm);
    button.setBordered(true);
    button.setBezelStyle(NSBezelStyle::Circular);
    button.setContentTintColor(Some(&NSColor::labelColor()));
    set_size(&button, Some(28.0), Some(28.0));
    button
}

/// A calm area behind a view, as wide as the panel.
fn plate(content: &NSView, vertical: f64, mtm: MainThreadMarker) -> Retained<Plate> {
    let plate = Plate::new(&NSColor::quaternarySystemFillColor(), CORNER, mtm);
    set_size(&plate, Some(INNER), None);
    put_into(&plate, content, vertical, if vertical > 0.0 { PADDING } else { 0.0 });
    plate
}

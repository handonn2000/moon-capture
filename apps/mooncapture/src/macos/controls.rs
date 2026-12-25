//! The controls of macOS, with Rust code behind them.
//!
//! A [`Drawn`] view follows a description from the core, and a [`List`] follows many of them. As
//! long as the structure stays the same, only what has changed is touched. So nothing flickers,
//! and a click is not lost because its button was replaced while the mouse was down.

use std::{
    cell::RefCell,
    ffi::c_void,
    fmt,
    ptr::{addr_of, from_ref},
    rc::Rc,
};

use mooncapture_core::ui::{Action, Button, Choice, Event};
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, ffi, msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObject},
    sel,
};
use objc2_app_kit::{
    NSAccessibility, NSAccessibilityPopUpButtonRole, NSBezelStyle, NSButton, NSCellImagePosition,
    NSColor, NSControl, NSControlSize, NSControlStateValueOff, NSControlStateValueOn, NSEventMask,
    NSFont, NSFontWeight, NSFontWeightLight, NSFontWeightMedium, NSFontWeightRegular,
    NSFontWeightSemibold, NSImage, NSImageView, NSLayoutAttribute, NSLayoutConstraintOrientation,
    NSLayoutPriority, NSLineBreakMode, NSMenu, NSMenuItem, NSPopUpButton, NSProgressIndicator,
    NSStackView, NSSwitch, NSTextAlignment, NSTextField, NSUserInterfaceLayoutOrientation, NSView,
};
use objc2_foundation::{NSArray, NSInteger, NSPoint, NSString};

use super::{
    draw::{Plate, Weight, symbol},
    program,
};

/// What a control calls.
type Handler = Rc<dyn Fn(&AnyObject)>;

define_class!(
    // SAFETY: NSObject can be subclassed freely, and this class does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = RefCell<Handler>]
    struct Target;

    impl Target {
        #[unsafe(method(fire:))]
        fn fire(&self, sender: &AnyObject) {
            // The handler may put another one in its place.
            let handler = self.ivars().borrow().clone();
            handler(sender);
        }
    }
);

impl Target {
    /// The target that belongs to a control or menu item, if it has one.
    fn of(object: &AnyObject) -> Option<Retained<Self>> {
        // SAFETY: only `Target::keep_with` uses this key, and only with a target.
        unsafe {
            let target = ffi::objc_getAssociatedObject(from_ref(object), key());
            Retained::retain(target.cast_mut().cast())
        }
    }

    /// A target that lives as long as `object`, because controls do not own their targets.
    fn keep_with(object: &AnyObject, handler: Handler, mtm: MainThreadMarker) -> Retained<Self> {
        let target = Self::alloc(mtm).set_ivars(RefCell::new(handler));
        // SAFETY: `init` of NSObject takes nothing and gives the object back.
        let target: Retained<Self> = unsafe { msg_send![super(target), init] };
        // SAFETY: both objects are alive, and the key is only used here.
        unsafe {
            ffi::objc_setAssociatedObject(
                from_ref(object).cast_mut(),
                key(),
                Retained::as_ptr(&target).cast_mut().cast(),
                ffi::OBJC_ASSOCIATION_RETAIN_NONATOMIC,
            );
        }
        target
    }
}

/// The address under which a control finds its target.
fn key() -> *const c_void {
    static KEY: u8 = 0;
    addr_of!(KEY).cast()
}

/// Calls `act` whenever the control is used, and nothing else any more.
pub(super) fn on_use(control: &NSControl, act: impl Fn(&AnyObject) + 'static) {
    let handler: Handler = Rc::new(act);
    if let Some(target) = Target::of(control) {
        target.ivars().replace(handler);
        return;
    }
    let target = Target::keep_with(control, handler, control.mtm());
    // SAFETY: the target has this method, and it lives as long as the control.
    unsafe {
        control.setTarget(Some(&target));
        control.setAction(Some(sel!(fire:)));
    }
}

/// Tells the app what was clicked.
pub(super) fn on_click(control: &NSControl, action: &Action) {
    let action = action.clone();
    on_use(control, move |_| program::send(Event::Clicked(action.clone())));
}

/// A line in a menu that tells the app what was clicked.
pub(super) fn menu_item(
    title: &str,
    action: &Action,
    mtm: MainThreadMarker,
) -> Retained<NSMenuItem> {
    let action = action.clone();
    let item = menu_title(title, mtm);
    let handler: Handler = Rc::new(move |_| program::send(Event::Clicked(action.clone())));
    let target = Target::keep_with(&item, handler, mtm);
    // SAFETY: the target has this method, and it lives as long as the item.
    unsafe {
        item.setTarget(Some(&target));
        item.setAction(Some(sel!(fire:)));
    }
    item.setEnabled(true);
    item
}

/// Words in a menu that cannot be clicked.
pub(super) fn menu_title(title: &str, mtm: MainThreadMarker) -> Retained<NSMenuItem> {
    let item = NSMenuItem::new(mtm);
    item.setTitle(&NSString::from_str(title));
    item.setEnabled(false);
    item
}

/// Fills a menu with choices, of which one has a tick. Gives back that one.
pub(super) fn add_choices(menu: &NSMenu, choices: &[Choice]) -> Option<Retained<NSMenuItem>> {
    menu.setAutoenablesItems(false);
    let mut chosen = None;
    for choice in choices {
        let item = menu_item(&choice.title, &choice.action, menu.mtm());
        item.setState(state(choice.chosen));
        menu.addItem(&item);
        if choice.chosen {
            chosen = Some(item);
        }
    }
    chosen
}

/// On or off, as AppKit writes it.
pub(super) fn state(on: bool) -> NSInteger {
    if on { NSControlStateValueOn } else { NSControlStateValueOff }
}

/// How words look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Style {
    /// The first words in a window.
    Huge,
    /// The time of a recording.
    Clock,
    /// The name of a part.
    Title,
    /// Usual words.
    Body,
    /// More about something.
    Note,
    /// The name of a small part.
    Small,
}

impl Style {
    fn font(self) -> Retained<NSFont> {
        // SAFETY: constants of AppKit.
        let (light, regular, medium, semibold): (_, _, _, NSFontWeight) = unsafe {
            (NSFontWeightLight, NSFontWeightRegular, NSFontWeightMedium, NSFontWeightSemibold)
        };
        match self {
            Self::Huge => NSFont::systemFontOfSize_weight(26.0, semibold),
            Self::Clock => NSFont::monospacedDigitSystemFontOfSize_weight(46.0, light),
            Self::Title => NSFont::systemFontOfSize_weight(13.0, semibold),
            Self::Body => NSFont::systemFontOfSize(13.0),
            // Digits that change should not move the words after them.
            Self::Note => NSFont::monospacedDigitSystemFontOfSize_weight(11.0, regular),
            Self::Small => NSFont::systemFontOfSize_weight(11.0, medium),
        }
    }

    fn color(self) -> Retained<NSColor> {
        match self {
            Self::Note | Self::Small => NSColor::secondaryLabelColor(),
            _ => NSColor::labelColor(),
        }
    }
}

/// A single line. If it is too long, it ends with dots.
pub(super) fn label(words: &str, style: Style, mtm: MainThreadMarker) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(&NSString::from_str(words), mtm);
    label.setFont(Some(&style.font()));
    label.setTextColor(Some(&style.color()));
    label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    // Anything else may be shown in full before a long line is.
    may_shrink(&label);
    label
}

/// As many lines as the words need at this width.
pub(super) fn paragraph(
    words: &str,
    style: Style,
    width: f64,
    mtm: MainThreadMarker,
) -> Retained<NSTextField> {
    let label = NSTextField::wrappingLabelWithString(&NSString::from_str(words), mtm);
    label.setFont(Some(&style.font()));
    label.setTextColor(Some(&style.color()));
    label.setSelectable(false);
    label.setPreferredMaxLayoutWidth(width);
    label
}

/// Changes words. Does nothing if they are the same, because the layout would be done again.
pub(super) fn set_text(field: &NSTextField, words: &str) {
    if field.stringValue().to_string() != words {
        field.setStringValue(&NSString::from_str(words));
    }
}

/// A button with words that sends an action.
pub(super) fn text_button(size: NSControlSize, mtm: MainThreadMarker) -> Retained<NSButton> {
    let button = NSButton::new(mtm);
    button.setBezelStyle(NSBezelStyle::Push);
    button.setControlSize(size);
    button.setFont(Some(&NSFont::systemFontOfSize(NSFont::systemFontSizeForControlSize(size))));
    button
}

/// A button without words. `name` is what VoiceOver says.
pub(super) fn icon_button(image: &NSImage, mtm: MainThreadMarker) -> Retained<NSButton> {
    let button = NSButton::new(mtm);
    button.setTitle(&NSString::new());
    button.setImage(Some(image));
    button.setImagePosition(NSCellImagePosition::ImageOnly);
    button.setBordered(false);
    button.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
    button
}

/// Shows other words on a button, and sends another action.
pub(super) fn set_button(button: &NSButton, shown: &Button) {
    if button.title().to_string() != shown.title {
        button.setTitle(&NSString::from_str(&shown.title));
    }
    on_click(button, &shown.action);
}

/// Sends another action from a button without words.
pub(super) fn set_icon_button(button: &NSButton, shown: &Button) {
    set_name(button, &shown.title);
    on_click(button, &shown.action);
}

/// What VoiceOver says for a control without words, and what appears under the mouse.
pub(super) fn set_name(control: &NSView, name: &str) {
    let name = NSString::from_str(name);
    control.setToolTip(Some(&name));
    control.setAccessibilityLabel(Some(&name));
}

/// Moves a switch.
pub(super) fn set_switch(switch: &NSSwitch, on: bool, action: &Action) {
    // The user may have moved it although nothing has changed.
    if switch.state() != state(on) {
        switch.setState(state(on));
    }
    on_click(switch, action);
}

/// A button that opens a menu with choices and shows the current one.
#[derive(Clone)]
pub(super) struct PopUp {
    pub(super) button: Retained<NSPopUpButton>,
    shown: Rc<RefCell<Vec<Choice>>>,
}

impl PopUp {
    pub(super) fn new(size: NSControlSize, mtm: MainThreadMarker) -> Self {
        let button = NSPopUpButton::new(mtm);
        button.setControlSize(size);
        button.setFont(Some(&NSFont::systemFontOfSize(NSFont::systemFontSizeForControlSize(size))));
        may_shrink(&button);
        Self { button, shown: Rc::default() }
    }

    /// One with a fixed title, for things to do.
    pub(super) fn pulling_down(size: NSControlSize, mtm: MainThreadMarker) -> Self {
        let this = Self::new(size, mtm);
        this.button.setPullsDown(true);
        this
    }

    pub(super) fn set(&self, choices: &[Choice]) {
        self.fill(None, choices);
        let chosen = choices.iter().position(|choice| choice.chosen);
        let chosen = chosen.and_then(|i| NSInteger::try_from(i).ok()).unwrap_or(-1);
        // The user may have chosen another one although nothing has changed.
        if self.button.indexOfSelectedItem() != chosen {
            self.button.selectItemAtIndex(chosen);
        }
    }

    pub(super) fn set_titled(&self, title: &str, choices: &[Choice]) {
        self.fill(Some(title), choices);
    }

    fn fill(&self, title: Option<&str>, choices: &[Choice]) {
        if *self.shown.borrow() == choices {
            return;
        }
        let mtm = self.button.mtm();
        let menu = NSMenu::new(mtm);
        if let Some(title) = title {
            // The first line of such a menu is the title of the button, and as grey as the button.
            let title = menu_title(title, mtm);
            title.setEnabled(true);
            menu.addItem(&title);
        }
        add_choices(&menu, choices);
        self.button.setMenu(Some(&menu));
        self.shown.replace(choices.to_vec());
    }
}

/// A choice that looks like a note below a name. A click opens a menu.
///
/// An [`NSPopUpButton`] without a border begins its words at another place when they are too long.
/// These always stand exactly below the name.
#[derive(Clone)]
pub(super) struct QuietChoice {
    pub(super) button: Retained<NSButton>,
    shown: Rc<RefCell<Vec<Choice>>>,
}

impl QuietChoice {
    pub(super) fn new(mtm: MainThreadMarker) -> Self {
        let button = icon_button(&symbol("chevron.up.chevron.down", 8.0, Weight::Semibold), mtm);
        button.setImagePosition(NSCellImagePosition::ImageTrailing);
        button.setImageHugsTitle(true);
        button.setFont(Some(&Style::Note.font()));
        button.setAlignment(NSTextAlignment::Left);
        button.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        // Like every menu of macOS, it opens when the mouse goes down.
        button.sendActionOn(NSEventMask::LeftMouseDown);
        // SAFETY: a constant of AppKit.
        button.setAccessibilityRole(Some(unsafe { NSAccessibilityPopUpButtonRole }));
        may_shrink(&button);
        Self { button, shown: Rc::default() }
    }

    pub(super) fn set(&self, name: &str, choices: &[Choice]) {
        self.button.setAccessibilityLabel(Some(&NSString::from_str(name)));
        if *self.shown.borrow() == choices {
            return;
        }
        let chosen = choices.iter().find(|choice| choice.chosen);
        self.button.setTitle(&NSString::from_str(chosen.map_or("", |choice| &choice.title)));
        let shown = self.shown.clone();
        shown.replace(choices.to_vec());
        on_use(&self.button, move |sender| {
            let Some(button) = sender.downcast_ref::<NSButton>() else { return };
            let menu = NSMenu::new(button.mtm());
            let chosen = add_choices(&menu, &shown.borrow());
            // The words in the menu stand to the right of the tick.
            let corner = NSPoint::new(-22.0, -4.0);
            menu.popUpMenuPositioningItem_atLocation_inView(
                chosen.as_deref(),
                corner,
                Some(button),
            );
        });
    }
}

/// A bar that shows how far something is.
pub(super) fn progress_bar(mtm: MainThreadMarker) -> Retained<NSProgressIndicator> {
    let bar = NSProgressIndicator::new(mtm);
    bar.setIndeterminate(false);
    bar.setMinValue(0.0);
    bar.setMaxValue(1.0);
    bar.setControlSize(NSControlSize::Small);
    bar
}

/// A picture of a fixed size.
pub(super) fn picture(size: f64, mtm: MainThreadMarker) -> Retained<NSImageView> {
    let view = NSImageView::new(mtm);
    set_size(&view, Some(size), Some(size));
    // The words next to it say the same.
    view.setAccessibilityElement(false);
    view
}

/// Views below each other, all as wide as `width`.
pub(super) fn column(
    spacing: f64,
    width: Option<f64>,
    views: &[&NSView],
    mtm: MainThreadMarker,
) -> Retained<NSStackView> {
    let stack = NSStackView::stackViewWithViews(&NSArray::from_slice(views), mtm);
    stack.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
    stack.setAlignment(NSLayoutAttribute::Leading);
    stack.setSpacing(spacing);
    // Nothing is higher than it has to be. Windows follow this.
    stack.setHuggingPriority_forOrientation(750.0, NSLayoutConstraintOrientation::Vertical);
    set_size(&stack, width, None);
    stack
}

/// Views next to each other. The first one that [`takes_the_rest`] fills what is left.
pub(super) fn line(
    spacing: f64,
    views: &[&NSView],
    mtm: MainThreadMarker,
) -> Retained<NSStackView> {
    let stack = NSStackView::stackViewWithViews(&NSArray::from_slice(views), mtm);
    stack.setOrientation(NSUserInterfaceLayoutOrientation::Horizontal);
    stack.setAlignment(NSLayoutAttribute::CenterY);
    stack.setSpacing(spacing);
    stack
}

/// A view with room around it. The insets of a stack do not work for a stack within it.
pub(super) fn padded(
    view: &NSView,
    vertical: f64,
    horizontal: f64,
    mtm: MainThreadMarker,
) -> Retained<NSView> {
    let outer = NSView::new(mtm);
    put_into(&outer, view, vertical, horizontal);
    outer
}

/// An invisible view that takes all room that is left in a line.
pub(super) fn spacer(mtm: MainThreadMarker) -> Retained<NSView> {
    let view = NSView::new(mtm);
    takes_the_rest(&view);
    view
}

/// The view becomes wider if there is room.
pub(super) fn takes_the_rest(view: &NSView) {
    hug(view, 1.0);
}

/// The view stays as wide as its content.
pub(super) fn stays_small(view: &NSView) {
    hug(view, 751.0);
}

fn hug(view: &NSView, priority: NSLayoutPriority) {
    let horizontal = NSLayoutConstraintOrientation::Horizontal;
    view.setContentHuggingPriority_forOrientation(priority, horizontal);
    if let Some(stack) = view.downcast_ref::<NSStackView>() {
        stack.setHuggingPriority_forOrientation(priority, horizontal);
    }
}

/// The view may be narrower than its content.
pub(super) fn may_shrink(view: &NSView) {
    resist(view, 240.0);
}

/// The view shows all of its content, even if other things have to be narrower for that.
pub(super) fn stays_whole(view: &NSView) {
    resist(view, 751.0);
}

fn resist(view: &NSView, priority: NSLayoutPriority) {
    let horizontal = NSLayoutConstraintOrientation::Horizontal;
    view.setContentCompressionResistancePriority_forOrientation(priority, horizontal);
}

/// Gives a view a fixed size.
pub(super) fn set_size(view: &NSView, width: Option<f64>, height: Option<f64>) {
    if let Some(width) = width {
        view.widthAnchor().constraintEqualToConstant(width).setActive(true);
    }
    if let Some(height) = height {
        view.heightAnchor().constraintEqualToConstant(height).setActive(true);
    }
}

/// Puts a view into another one and leaves some room around it.
pub(super) fn put_into(outer: &NSView, inner: &NSView, vertical: f64, horizontal: f64) {
    inner.setTranslatesAutoresizingMaskIntoConstraints(false);
    outer.addSubview(inner);
    for constraint in [
        inner.topAnchor().constraintEqualToAnchor_constant(&outer.topAnchor(), vertical),
        inner.bottomAnchor().constraintEqualToAnchor_constant(&outer.bottomAnchor(), -vertical),
        inner.leadingAnchor().constraintEqualToAnchor_constant(&outer.leadingAnchor(), horizontal),
        inner
            .trailingAnchor()
            .constraintEqualToAnchor_constant(&outer.trailingAnchor(), -horizontal),
    ] {
        constraint.setActive(true);
    }
}

/// A row of a group with room around it and a thin line above it.
pub(super) fn separated(
    row: &NSView,
    width: f64,
    vertical: f64,
    horizontal: f64,
    mtm: MainThreadMarker,
) -> Retained<NSStackView> {
    let hairline = Plate::new(&NSColor::separatorColor(), 0.0, mtm);
    set_size(&hairline, Some(width - 2.0 * horizontal), Some(1.0));
    let row = padded(row, vertical, horizontal, mtm);
    set_size(&row, Some(width), None);
    let view = column(0.0, Some(width), &[&hairline, &row], mtm);
    view.setAlignment(NSLayoutAttribute::CenterX);
    view
}

/// There is no line above the first of the rows.
pub(super) fn hide_first_line(rows: &NSStackView) {
    for (i, row) in rows.arrangedSubviews().iter().enumerate() {
        let line =
            row.downcast_ref::<NSStackView>().and_then(|r| r.arrangedSubviews().firstObject());
        if let Some(line) = line {
            line.setHidden(i == 0);
        }
    }
}

/// A view that can show other content of the same kind.
pub(super) struct Drawn<T> {
    view: Retained<NSView>,
    /// Shows this. False if it needs another view.
    update: Box<dyn Fn(&T) -> bool>,
}

impl<T> Drawn<T> {
    pub(super) fn new(view: &NSView, update: impl Fn(&T) -> bool + 'static) -> Self {
        Self { view: view.retain(), update: Box::new(update) }
    }
}

/// Views below each other that follow a list of descriptions.
pub(super) struct List<T> {
    pub(super) column: Retained<NSStackView>,
    drawn: RefCell<Vec<Drawn<T>>>,
    draw: Box<Draw<T>>,
}

/// Makes a new view for a description.
type Draw<T> = dyn Fn(&T) -> Drawn<T>;

impl<T> List<T> {
    pub(super) fn new(column: &NSStackView, draw: impl Fn(&T) -> Drawn<T> + 'static) -> Self {
        Self { column: column.retain(), drawn: RefCell::default(), draw: Box::new(draw) }
    }

    /// Shows these. Views at the beginning and at the end stay if they fit.
    pub(super) fn update(&self, items: &[T]) {
        let mut drawn = self.drawn.borrow_mut();
        let shorter = drawn.len().min(items.len());
        let fits = |(drawn, item): (&Drawn<T>, &T)| (drawn.update)(item);
        let front = drawn.iter().zip(items).map(fits).take_while(|fits| *fits).count();
        let both = drawn.iter().rev().zip(items.iter().rev()).take(shorter - front);
        let back = both.map(fits).take_while(|fits| *fits).count();
        let old = front..drawn.len() - back;
        for drawn in &drawn[old.clone()] {
            self.column.removeArrangedSubview(&drawn.view);
            drawn.view.removeFromSuperview();
        }
        let new: Vec<_> = items[front..items.len() - back].iter().map(&self.draw).collect();
        for ((at, new), item) in (front..).zip(&new).zip(&items[front..]) {
            (new.update)(item);
            let at = NSInteger::try_from(at).unwrap_or(0);
            self.column.insertArrangedSubview_atIndex(&new.view, at);
        }
        drawn.splice(old, new);
    }
}

impl<T> fmt::Debug for List<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("List").finish_non_exhaustive()
    }
}

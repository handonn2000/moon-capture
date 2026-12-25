//! The settings window: pages at the left, rows at the right.

use std::cell::{Cell, RefCell};

use mooncapture_core::{
    locale::Locale,
    ui::{App, Group, Page},
};
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{NSObject, NSObjectProtocol, ProtocolObject},
};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBackingStoreType, NSColor, NSControlTextEditingDelegate,
    NSScrollView, NSSplitViewController, NSSplitViewItem, NSTableColumn, NSTableView,
    NSTableViewDataSource, NSTableViewDelegate, NSTableViewStyle, NSToolbar, NSToolbarDelegate,
    NSToolbarDisplayMode, NSToolbarItemIdentifier, NSToolbarSidebarTrackingSeparatorItemIdentifier,
    NSView, NSViewController, NSWindow, NSWindowDelegate, NSWindowStyleMask, NSWindowToolbarStyle,
};
use objc2_foundation::{
    NSArray, NSIndexSet, NSInteger, NSNotification, NSPoint, NSRect, NSSize, NSString, ns_string,
};

use super::{
    controls::{List, Style, label, line, picture, put_into, set_insets},
    draw::badge,
    program, rows,
};

/// Sizes of the window and of its parts.
const SIDEBAR: f64 = 210.0;
const CONTENT: f64 = 620.0;
const MARGIN: f64 = 20.0;
const HEIGHT: f64 = 560.0;

/// The window.
#[derive(Debug)]
pub(super) struct SettingsWindow {
    pub(super) window: Retained<NSWindow>,
    sidebar: Retained<Sidebar>,
    table: Retained<NSTableView>,
    groups: List<Group>,
    document: Retained<Flipped>,
    page: Cell<Page>,
    /// The page and language that are shown now.
    shown: Cell<Option<(Page, Locale)>>,
}

impl SettingsWindow {
    pub(super) fn new(
        delegate: &ProtocolObject<dyn NSWindowDelegate>,
        mtm: MainThreadMarker,
    ) -> Self {
        let sidebar = Sidebar::new(mtm);
        let table = table(&sidebar, mtm);
        let left = NSScrollView::new(mtm);
        left.setDocumentView(Some(&table));
        left.setDrawsBackground(false);
        left.setHasVerticalScroller(false);

        let groups = rows::groups(CONTENT - 2.0 * MARGIN, mtm);
        // SAFETY: `init` of NSView takes nothing and gives the view back.
        let document: Retained<Flipped> = unsafe { msg_send![Flipped::alloc(mtm), init] };
        put_into(&document, &groups.column, 12.0, MARGIN);
        let right = NSScrollView::new(mtm);
        right.setDocumentView(Some(&document));
        right.setDrawsBackground(false);
        right.setHasVerticalScroller(true);
        right.setAutohidesScrollers(true);
        document.setTranslatesAutoresizingMaskIntoConstraints(false);
        let clip = right.contentView();
        document.topAnchor().constraintEqualToAnchor(&clip.topAnchor()).setActive(true);
        document.leadingAnchor().constraintEqualToAnchor(&clip.leadingAnchor()).setActive(true);
        document.widthAnchor().constraintEqualToConstant(CONTENT).setActive(true);

        let split = NSSplitViewController::new(mtm);
        let item = NSSplitViewItem::sidebarWithViewController(&controller(&left, mtm));
        item.setMinimumThickness(SIDEBAR);
        item.setMaximumThickness(SIDEBAR);
        item.setCanCollapse(false);
        split.addSplitViewItem(&item);
        let item = NSSplitViewItem::splitViewItemWithViewController(&controller(&right, mtm));
        item.setMinimumThickness(CONTENT);
        item.setMaximumThickness(CONTENT);
        split.addSplitViewItem(&item);

        let style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Miniaturizable
            | NSWindowStyleMask::Resizable
            | NSWindowStyleMask::FullSizeContentView;
        let size = NSSize::new(SIDEBAR + CONTENT, HEIGHT);
        let window = window(size, style, mtm);
        window.setContentViewController(Some(&split));
        window.setContentSize(size);
        window.setContentMinSize(NSSize::new(size.width, 360.0));
        window.setContentMaxSize(NSSize::new(size.width, 1200.0));
        let toolbar = NSToolbar::initWithIdentifier(NSToolbar::alloc(mtm), ns_string!("settings"));
        toolbar.setDelegate(Some(ProtocolObject::from_ref(&*sidebar)));
        toolbar.setDisplayMode(NSToolbarDisplayMode::IconOnly);
        window.setToolbar(Some(&toolbar));
        window.setToolbarStyle(NSWindowToolbarStyle::Unified);
        window.setDelegate(Some(delegate));
        window.center();
        window.setFrameAutosaveName(ns_string!("settings"));
        let (page, shown) = (Cell::default(), Cell::default());
        Self { window, sidebar, table, groups, document, page, shown }
    }

    /// The page that is open.
    pub(super) fn page(&self) -> Page {
        self.page.get()
    }

    pub(super) fn set_page(&self, page: Page) {
        self.page.set(page);
    }

    /// Shows what the core describes.
    pub(super) fn update(&self, app: &App) {
        let (page, locale) = (self.page.get(), app.locale());
        let before = self.shown.replace(Some((page, locale)));
        if before.map(|(_, locale)| locale) != Some(locale) {
            let titles = Page::ALL.map(|page| app.page_title(page)).to_vec();
            self.sidebar.ivars().titles.replace(titles);
            self.table.reloadData();
        }
        let row = Page::ALL.iter().position(|p| *p == page).unwrap_or(0);
        if usize::try_from(self.table.selectedRow()) != Ok(row) {
            let rows = NSIndexSet::indexSetWithIndex(row);
            self.table.selectRowIndexes_byExtendingSelection(&rows, false);
        }
        let turned = before.map(|(page, _)| page) != Some(page);
        if turned {
            // The new page gets new views, and is seen from its top.
            self.groups.update(&[]);
            self.window.setTitle(&NSString::from_str(app.page_title(page)));
        }
        self.groups.update(&app.page(page));
        if turned {
            self.document.scrollPoint(NSPoint::new(0.0, -200.0));
        }
    }
}

/// A window that stays when it is closed, so that it can be opened again.
pub(super) fn window(
    size: NSSize,
    style: NSWindowStyleMask,
    mtm: MainThreadMarker,
) -> Retained<NSWindow> {
    // SAFETY: the usual way to make a window. We own it, so it must not release itself.
    unsafe {
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            NSRect::new(NSPoint::ZERO, size),
            style,
            NSBackingStoreType::Buffered,
            false,
        );
        window.setReleasedWhenClosed(false);
        window
    }
}

/// A controller that does nothing but to own a view.
pub(super) fn controller(view: &NSView, mtm: MainThreadMarker) -> Retained<NSViewController> {
    let controller = NSViewController::new(mtm);
    controller.setView(view);
    controller
}

fn table(sidebar: &Retained<Sidebar>, mtm: MainThreadMarker) -> Retained<NSTableView> {
    let table = NSTableView::new(mtm);
    table.setStyle(NSTableViewStyle::SourceList);
    table.setHeaderView(None);
    table.setRowHeight(30.0);
    table.setAllowsEmptySelection(false);
    table.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    let column = NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), ns_string!("page"));
    table.addTableColumn(&column);
    // SAFETY: the window owns both, so the table does not outlive its delegate.
    unsafe {
        table.setDataSource(Some(ProtocolObject::from_ref(&**sidebar)));
        table.setDelegate(Some(ProtocolObject::from_ref(&**sidebar)));
    }
    table
}

define_class!(
    /// A view that begins at the top, so that short pages do not hang at the bottom.
    // SAFETY: NSView can be subclassed, and this class does not implement `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[derive(Debug)]
    struct Flipped;

    impl Flipped {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

/// What the sidebar shows.
#[derive(Debug, Default)]
struct SidebarState {
    titles: RefCell<Vec<&'static str>>,
}

define_class!(
    /// Fills the list of pages and tells which one was chosen.
    // SAFETY: NSObject can be subclassed freely, and this class does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = SidebarState]
    #[derive(Debug)]
    struct Sidebar;

    // SAFETY: there are no conditions.
    unsafe impl NSObjectProtocol for Sidebar {}

    // SAFETY: the method has the types that the protocol asks for.
    unsafe impl NSTableViewDataSource for Sidebar {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn number_of_rows(&self, _table: &NSTableView) -> NSInteger {
            NSInteger::try_from(self.ivars().titles.borrow().len()).unwrap_or(0)
        }
    }

    // SAFETY: all methods are optional.
    unsafe impl NSControlTextEditingDelegate for Sidebar {}

    // SAFETY: the methods have the types that the protocol asks for.
    unsafe impl NSTableViewDelegate for Sidebar {
        #[unsafe(method_id(tableView:viewForTableColumn:row:))]
        fn cell(
            &self,
            _table: &NSTableView,
            _column: Option<&NSTableColumn>,
            row: NSInteger,
        ) -> Option<Retained<NSView>> {
            usize::try_from(row).ok().and_then(|row| self.draw_row(row))
        }

        #[unsafe(method(tableViewSelectionDidChange:))]
        fn selected(&self, notification: &NSNotification) {
            let table = notification.object();
            let table = table.as_ref().and_then(|table| table.downcast_ref::<NSTableView>());
            let row = table.and_then(|table| usize::try_from(table.selectedRow()).ok());
            if let Some(page) = row.and_then(|row| Page::ALL.get(row)) {
                program::turn_to(*page);
            }
        }
    }

    // SAFETY: the methods have the types that the protocol asks for.
    unsafe impl NSToolbarDelegate for Sidebar {
        #[unsafe(method_id(toolbarDefaultItemIdentifiers:))]
        fn default_items(
            &self,
            _toolbar: &NSToolbar,
        ) -> Retained<NSArray<NSToolbarItemIdentifier>> {
            toolbar_items()
        }

        #[unsafe(method_id(toolbarAllowedItemIdentifiers:))]
        fn allowed_items(
            &self,
            _toolbar: &NSToolbar,
        ) -> Retained<NSArray<NSToolbarItemIdentifier>> {
            toolbar_items()
        }
    }
);

/// Nothing but the line that keeps the title above the content instead of the sidebar.
fn toolbar_items() -> Retained<NSArray<NSToolbarItemIdentifier>> {
    // SAFETY: a constant of AppKit.
    NSArray::from_slice(&[unsafe { NSToolbarSidebarTrackingSeparatorItemIdentifier }])
}

impl Sidebar {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(SidebarState::default());
        // SAFETY: `init` of NSObject takes nothing and gives the object back.
        unsafe { msg_send![super(this), init] }
    }

    fn draw_row(&self, row: usize) -> Option<Retained<NSView>> {
        let mtm = self.mtm();
        let title = *self.ivars().titles.borrow().get(row)?;
        let (name, color) = match Page::ALL.get(row)? {
            Page::Video => ("video.fill", NSColor::systemBlueColor()),
            Page::Sound => ("waveform", NSColor::systemPinkColor()),
            Page::Transcript => ("text.alignleft", NSColor::systemIndigoColor()),
            Page::Words => ("textformat", NSColor::systemGreenColor()),
            Page::General => ("gearshape.fill", NSColor::systemGrayColor()),
        };
        let image = picture(20.0, mtm);
        image.setImage(Some(&badge(name, color, 20.0)));
        let words = label(title, Style::Body, mtm);
        let content = line(7.0, &[&image, &words, &super::controls::spacer(mtm)], mtm);
        set_insets(&content, 0.0, 2.0);
        Some(Retained::into_super(content))
    }
}

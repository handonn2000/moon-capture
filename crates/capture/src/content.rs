//! What is recorded.

use std::{process, sync::mpsc, time::Duration};

use block2::RcBlock;
use mooncapture_core::{
    recording::CaptureError,
    settings::VideoSize,
    video::{PixelSize, picture_size},
};
use objc2::{AnyThread, rc::Retained};
use objc2_core_foundation::CGRect;
use objc2_core_graphics::{
    CGDirectDisplayID, CGDisplayCopyDisplayMode, CGDisplayMode, CGGetDisplaysWithRect,
    CGMainDisplayID,
};
use objc2_foundation::{NSArray, NSError};
use objc2_screen_capture_kit::{
    SCContentFilter, SCDisplay, SCShareableContent, SCShareableContentStyle, SCWindow,
};

use crate::error::failure;

/// How long macOS may take to list what is on the screen.
const PATIENCE: Duration = Duration::from_secs(10);

/// The kinds of content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A whole display.
    Display,
    /// All windows of an app.
    App,
    /// One window.
    Window,
}

/// Something that can be recorded.
#[derive(Clone, Debug)]
pub struct Content {
    filter: Retained<SCContentFilter>,
    kind: Kind,
    app: Option<String>,
    /// Number of its process.
    process: Option<i32>,
    /// Size in points, and pixels for each point.
    width: f64,
    height: f64,
    scale: f64,
}

// SAFETY: we never change a filter, and ScreenCaptureKit takes it on any thread.
unsafe impl Send for Content {}

impl Content {
    /// The display with the menu bar. Asks macOS and waits for the answer.
    ///
    /// # Errors
    ///
    /// Fails if the user has not allowed recording, or if there is no display.
    pub fn main_display() -> Result<Self, CaptureError> {
        Self::of_main_display(&Shareable::ask()?)
    }

    /// Like [`Self::main_display`], but without waiting. The answer comes on any thread, or never.
    pub(crate) fn find_main_display(answer: impl Fn(Result<Self, CaptureError>) + 'static) {
        Shareable::request(move |content| {
            answer(content.and_then(|content| Self::of_main_display(&content)));
        });
    }

    fn of_main_display(content: &Shareable) -> Result<Self, CaptureError> {
        let display = content.display(None)?;
        // SAFETY: the display comes from macOS.
        let filter = unsafe {
            SCContentFilter::initWithDisplay_excludingWindows(
                SCContentFilter::alloc(),
                &display,
                &NSArray::new(),
            )
        };
        Ok(Self::new(&filter))
    }

    /// A display with everything on it except for our own windows. Asks macOS and waits for the
    /// answer.
    ///
    /// This is the display with the menu bar if `id` is missing, or not connected any more.
    ///
    /// # Errors
    ///
    /// Fails if the user has not allowed recording, or if there is no display.
    pub fn display(id: Option<CGDirectDisplayID>) -> Result<Self, CaptureError> {
        let content = Shareable::ask()?;
        let display = content.display(id)?;
        let process = i32::try_from(process::id()).unwrap_or(-1);
        // SAFETY: only reads from the list, and makes a filter for a display that is in it.
        let filter = unsafe {
            let apps = content.0.applications();
            let ours: Vec<_> = apps.iter().filter(|app| app.processID() == process).collect();
            SCContentFilter::initWithDisplay_excludingApplications_exceptingWindows(
                SCContentFilter::alloc(),
                &display,
                &NSArray::from_retained_slice(&ours),
                &NSArray::new(),
            )
        };
        // The filter lists the apps that it leaves out as well.
        Ok(Self { kind: Kind::Display, app: None, process: None, ..Self::new(&filter) })
    }

    /// The windows that are on the screen, the one in front first.
    ///
    /// The picker of macOS is what users see. This is for tests.
    ///
    /// # Errors
    ///
    /// Fails if the user has not allowed recording.
    pub fn windows() -> Result<Vec<Self>, CaptureError> {
        let content = Shareable::ask()?;
        // SAFETY: only reads.
        let windows = unsafe { content.0.windows() };
        let normal = windows.iter().filter(|window| {
            // SAFETY: only reads.
            let (visible, layer, app) =
                unsafe { (window.isOnScreen(), window.windowLayer(), window.owningApplication()) };
            visible && layer == 0 && app.is_some()
        });
        Ok(normal.map(|window| Self::new(&window_filter(&window))).collect())
    }

    /// Reads what a filter contains.
    pub(crate) fn new(filter: &Retained<SCContentFilter>) -> Self {
        // SAFETY: only reads. The three lists exist since macOS 15.2, which we need.
        let (style, bounds, mut scale, apps, windows) = unsafe {
            (
                filter.style(),
                filter.contentRect(),
                f64::from(filter.pointPixelScale()),
                filter.includedApplications(),
                filter.includedWindows(),
            )
        };
        // The filter for an app says that it is a display, like the one for a display.
        let kind = if style == SCShareableContentStyle::Window {
            Kind::Window
        } else if apps.is_empty() {
            Kind::Display
        } else {
            Kind::App
        };
        let window = windows.firstObject();
        if let Some(window) = window.as_ref().filter(|_| kind == Kind::Window) {
            // For a window on a second display, macOS gives the scale of the first one.
            // SAFETY: only reads.
            scale = scale_at(unsafe { window.frame() }).unwrap_or(scale);
        }
        let app = match kind {
            Kind::Display => None,
            Kind::App => apps.firstObject(),
            // SAFETY: only reads.
            Kind::Window => window.and_then(|window| unsafe { window.owningApplication() }),
        };
        Self {
            filter: filter.clone(),
            kind,
            // SAFETY: only reads.
            process: app.as_ref().map(|app| unsafe { app.processID() }),
            // SAFETY: only reads.
            app: app.map(|app| unsafe { app.applicationName() }.to_string()),
            width: bounds.size.width,
            height: bounds.size.height,
            scale: scale.max(1.0),
        }
    }

    /// Whether this is a display, an app or a window.
    #[must_use]
    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// Name of the app, if this is not a display.
    #[must_use]
    pub fn app(&self) -> Option<&str> {
        self.app.as_deref()
    }

    /// Number of the process of the app.
    pub(crate) fn process(&self) -> Option<i32> {
        self.process
    }

    /// Size of the movie.
    #[must_use]
    pub fn picture_size(&self, limit: VideoSize) -> PixelSize {
        picture_size(self.width, self.height, self.scale, limit)
    }

    pub(crate) fn filter(&self) -> &SCContentFilter {
        &self.filter
    }
}

/// What is on the screen now.
struct Shareable(Retained<SCShareableContent>);

// SAFETY: a list that does not change after it was made.
unsafe impl Send for Shareable {}

impl Shareable {
    const DOING: &str = "listing what is on the screen";

    /// Asks macOS and waits for the answer.
    fn ask() -> Result<Self, CaptureError> {
        let (sender, receiver) = mpsc::sync_channel(1);
        Self::request(move |content| {
            let _ = sender.try_send(content);
        });
        receiver.recv_timeout(PATIENCE).unwrap_or(Err(CaptureError::NoAnswer(Self::DOING)))
    }

    /// Asks macOS. The answer comes on any thread, or never.
    fn request(answer: impl Fn(Result<Self, CaptureError>) + 'static) {
        let handler = RcBlock::new(move |content: *mut SCShareableContent, error: *mut NSError| {
            // SAFETY: we get living objects or null.
            answer(unsafe {
                match (Retained::retain(content), error.as_ref()) {
                    (Some(content), _) => Ok(Self(content)),
                    (None, Some(error)) => Err(failure(Self::DOING, error)),
                    (None, None) => Err(CaptureError::NoAnswer(Self::DOING)),
                }
            });
        });
        // SAFETY: the handler can be called on any thread.
        unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&handler) };
    }

    /// The display with this number, otherwise the one with the menu bar.
    fn display(&self, id: Option<CGDirectDisplayID>) -> Result<Retained<SCDisplay>, CaptureError> {
        // SAFETY: only reads.
        let displays = unsafe { self.0.displays() };
        let find = |id| {
            // SAFETY: only reads.
            displays.iter().find(|display| unsafe { display.displayID() } == id)
        };
        id.and_then(find)
            .or_else(|| find(CGMainDisplayID()))
            .or_else(|| displays.firstObject())
            .ok_or(CaptureError::NoDisplay)
    }
}

/// Pixels of the display with the menu bar.
#[must_use]
pub fn main_display_size() -> Option<PixelSize> {
    let mode = CGDisplayCopyDisplayMode(CGMainDisplayID())?;
    let (width, height) =
        (CGDisplayMode::pixel_width(Some(&mode)), CGDisplayMode::pixel_height(Some(&mode)));
    Some(PixelSize { width: u32::try_from(width).ok()?, height: u32::try_from(height).ok()? })
}

fn window_filter(window: &SCWindow) -> Retained<SCContentFilter> {
    // SAFETY: the window comes from macOS.
    unsafe { SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), window) }
}

/// Pixels for each point on the display that shows the middle of a window.
fn scale_at(window: CGRect) -> Option<f64> {
    let mut middle = window;
    middle.origin.x += window.size.width / 2.0;
    middle.origin.y += window.size.height / 2.0;
    middle.size.width = 1.0;
    middle.size.height = 1.0;
    let mut display: CGDirectDisplayID = 0;
    let mut count = 0;
    // SAFETY: there is room for the one display that we ask for.
    unsafe { CGGetDisplaysWithRect(middle, 1, &mut display, &mut count) };
    let mode = CGDisplayCopyDisplayMode(display).filter(|_| count > 0)?;
    let (pixels, points) =
        (CGDisplayMode::pixel_width(Some(&mode)), CGDisplayMode::width(Some(&mode)));
    #[allow(clippy::cast_precision_loss, reason = "displays are small")]
    let scale = pixels as f64 / points.max(1) as f64;
    Some(scale)
}

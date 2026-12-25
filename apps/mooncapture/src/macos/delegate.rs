//! Hears what macOS tells the app and its windows.

use std::cell::OnceCell;

use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send,
    rc::Retained,
    runtime::{NSObject, NSObjectProtocol},
};
use objc2_app_kit::{
    NSApplication, NSApplicationDelegate, NSApplicationTerminateReply, NSPopoverDelegate, NSWindow,
    NSWindowDelegate,
};
use objc2_foundation::NSNotification;

use super::program::{self, Folders, Program};

define_class!(
    // SAFETY: NSObject can be subclassed freely, and this class does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = OnceCell<Folders>]
    #[derive(Debug)]
    pub(super) struct Delegate;

    // SAFETY: there are no conditions.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: the methods have the types that the protocol asks for.
    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn launched(&self, _notification: &NSNotification) {
            if let Some(folders) = self.ivars().get() {
                Program::start(folders.clone(), self.retain(), self.mtm());
            }
        }

        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, _app: &NSApplication) -> NSApplicationTerminateReply {
            program::may_quit()
        }

        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn reopened(&self, _app: &NSApplication, _has_windows: bool) -> bool {
            program::reopened();
            false
        }

        #[unsafe(method(applicationDidBecomeActive:))]
        fn became_active(&self, _notification: &NSNotification) {
            program::became_active();
        }

        #[unsafe(method(applicationSupportsSecureRestorableState:))]
        fn restores_securely(&self, _app: &NSApplication) -> bool {
            true
        }
    }

    // SAFETY: the methods have the types that the protocol asks for.
    unsafe impl NSPopoverDelegate for Delegate {
        #[unsafe(method(popoverWillShow:))]
        fn panel_opening(&self, _notification: &NSNotification) {
            program::panel_opening();
        }

        #[unsafe(method(popoverWillClose:))]
        fn panel_closing(&self, _notification: &NSNotification) {
            program::panel_closing();
        }

        #[unsafe(method(popoverDidClose:))]
        fn panel_closed(&self, _notification: &NSNotification) {
            program::panel_closed();
        }
    }

    // SAFETY: the method has the types that the protocol asks for.
    unsafe impl NSWindowDelegate for Delegate {
        #[unsafe(method(windowWillClose:))]
        fn window_closing(&self, notification: &NSNotification) {
            let window = notification.object();
            if let Some(window) = window.as_ref().and_then(|w| w.downcast_ref::<NSWindow>()) {
                program::window_closing(window);
            }
        }
    }
);

impl Delegate {
    /// `folders` is missing in a tour, which does not start the program.
    pub(super) fn new(folders: Option<Folders>, mtm: MainThreadMarker) -> Retained<Self> {
        let cell = OnceCell::new();
        if let Some(folders) = folders {
            let _ = cell.set(folders);
        }
        let this = Self::alloc(mtm).set_ivars(cell);
        // SAFETY: `init` of NSObject takes nothing and gives the object back.
        unsafe { msg_send![super(this), init] }
    }
}

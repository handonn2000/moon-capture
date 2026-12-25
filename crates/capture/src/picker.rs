//! The window of macOS in which the user chooses what to record.

use std::{fmt, sync::Arc, thread};

use mooncapture_core::recording::CaptureError;
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, Message, define_class, msg_send,
    rc::Retained,
    runtime::{NSObject, NSObjectProtocol, ProtocolObject},
};
use objc2_foundation::{NSArray, NSBundle, NSError};
use objc2_screen_capture_kit::{
    SCContentFilter, SCContentSharingPicker, SCContentSharingPickerConfiguration,
    SCContentSharingPickerMode, SCContentSharingPickerObserver, SCStream,
};

use crate::{content::Content, error::failure};

/// What the user did in the picker.
#[derive(Clone, Debug)]
pub enum Choice {
    /// The user chose something.
    Content(Content),
    /// The user closed the picker.
    Nothing,
    /// The picker did not open.
    Failed(CaptureError),
}

type Handler = Arc<dyn Fn(Choice) + Send + Sync>;

/// What the user has chosen, on its way to another thread.
struct Chosen(Retained<SCContentFilter>);

// SAFETY: it only becomes a `Content`, which is `Send` for the same reason.
unsafe impl Send for Chosen {}

impl Chosen {
    fn content(self) -> Content {
        Content::new(&self.0)
    }
}

define_class!(
    // SAFETY: NSObject can be subclassed freely, and this class does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[ivars = Handler]
    struct Observer;

    // SAFETY: there are no conditions.
    unsafe impl NSObjectProtocol for Observer {}

    // SAFETY: the methods have the types that the protocol asks for.
    unsafe impl SCContentSharingPickerObserver for Observer {
        #[unsafe(method(contentSharingPicker:didUpdateWithFilter:forStream:))]
        fn chosen(
            &self,
            _picker: &SCContentSharingPicker,
            filter: &SCContentFilter,
            _stream: Option<&SCStream>,
        ) {
            tracing::info!("something was chosen in the picker");
            let (chosen, handler) = (Chosen(filter.retain()), self.ivars().clone());
            // A filter asks macOS for its windows and apps. The answer does not come as long as
            // macOS waits for the end of this method.
            thread::spawn(move || handler(Choice::Content(chosen.content())));
        }

        #[unsafe(method(contentSharingPicker:didCancelForStream:))]
        fn cancelled(&self, _picker: &SCContentSharingPicker, _stream: Option<&SCStream>) {
            tracing::info!("the picker was closed");
            self.ivars()(Choice::Nothing);
        }

        #[unsafe(method(contentSharingPickerStartDidFailWithError:))]
        fn failed(&self, error: &NSError) {
            self.ivars()(Choice::Failed(failure("opening the picker", error)));
        }
    }
);

/// Access to the picker. There is only one in the system, so make only one of these.
pub struct Picker {
    picker: Retained<SCContentSharingPicker>,
    observer: Retained<Observer>,
    _main_thread: MainThreadMarker,
}

impl Picker {
    /// Prepares the picker. `handler` is called on any thread.
    pub fn new(
        main_thread: MainThreadMarker,
        handler: impl Fn(Choice) + Send + Sync + 'static,
    ) -> Self {
        let observer = Observer::alloc().set_ivars(Arc::new(handler) as Handler);
        // SAFETY: `init` of NSObject takes nothing and gives the object back.
        let observer: Retained<Observer> = unsafe { msg_send![super(observer), init] };
        // SAFETY: we are on the main thread, and the observer is removed before it goes away.
        let picker = unsafe {
            let picker = SCContentSharingPicker::sharedPicker();
            picker.addObserver(ProtocolObject::from_ref(&*observer));
            let configuration: Retained<SCContentSharingPickerConfiguration> =
                SCContentSharingPickerConfiguration::new();
            configuration.setAllowedPickerModes(
                SCContentSharingPickerMode::SingleDisplay
                    | SCContentSharingPickerMode::SingleWindow
                    | SCContentSharingPickerMode::SingleApplication,
            );
            if let Some(id) = NSBundle::mainBundle().bundleIdentifier() {
                configuration.setExcludedBundleIDs(&NSArray::from_retained_slice(&[id]));
            }
            picker.setDefaultConfiguration(&configuration);
            picker
        };
        Self { picker, observer, _main_thread: main_thread }
    }

    /// Opens the picker.
    pub fn open(&self) {
        tracing::info!("opening the picker");
        // SAFETY: we are on the main thread.
        unsafe {
            self.picker.setActive(true);
            self.picker.present();
        }
    }

    /// Call this after every [`Choice`]. macOS shows a sign in the menu bar until then.
    pub fn close(&self) {
        // SAFETY: we are on the main thread.
        unsafe { self.picker.setActive(false) };
    }
}

impl Drop for Picker {
    fn drop(&mut self) {
        self.close();
        // SAFETY: we are on the main thread, and this observer was added once.
        unsafe { self.picker.removeObserver(ProtocolObject::from_ref(&*self.observer)) };
    }
}

impl fmt::Debug for Picker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Picker").finish_non_exhaustive()
    }
}

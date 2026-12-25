//! Messages in the notification centre.
//!
//! What a click does is written into the message itself, because the message can outlive the app.

use std::{cell::RefCell, collections::BTreeMap};

use block2::{DynBlock, RcBlock};
use mooncapture_core::ui::{Action, Event, Notice};
use objc2::{
    AnyThread, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject},
};
use objc2_foundation::{NSArray, NSBundle, NSDictionary, NSError, NSSet, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotification, UNNotificationAction,
    UNNotificationActionOptions, UNNotificationCategory, UNNotificationCategoryOptions,
    UNNotificationDefaultActionIdentifier, UNNotificationPresentationOptions,
    UNNotificationRequest, UNNotificationResponse, UNNotificationSound, UNUserNotificationCenter,
    UNUserNotificationCenterDelegate,
};

use super::program;

/// Key for what a click on the message itself does. The buttons use their numbers.
const CLICK: &str = "click";

define_class!(
    /// Hears about clicks.
    // SAFETY: NSObject can be subclassed freely, and this class does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[derive(Debug)]
    struct Answers;

    // SAFETY: there are no conditions.
    unsafe impl NSObjectProtocol for Answers {}

    // SAFETY: the methods have the types that the protocol asks for.
    unsafe impl UNUserNotificationCenterDelegate for Answers {
        /// Shows messages also while a window of ours is in front.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn present(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            done: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            done.call((UNNotificationPresentationOptions::Banner
                | UNNotificationPresentationOptions::List
                | UNNotificationPresentationOptions::Sound,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn clicked(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            done: &DynBlock<dyn Fn()>,
        ) {
            let button = response.actionIdentifier();
            // SAFETY: a constant of the framework.
            let itself = *button == *unsafe { UNNotificationDefaultActionIdentifier };
            let key = if itself { NSString::from_str(CLICK) } else { button };
            let actions = response.notification().request().content().userInfo();
            let action = actions.objectForKey(&key);
            let action = action.as_deref().and_then(AnyObject::downcast_ref::<NSString>);
            if let Some(action) = action.and_then(|text| Action::from_text(&text.to_string())) {
                program::post(move |program| program.send(Event::Clicked(action)));
            }
            done.call(());
        }
    }
);

/// Access to the notification centre.
#[derive(Debug)]
pub(super) struct Notices {
    /// Only an app in a bundle has one. macOS ends any other program that asks for it.
    center: Option<Retained<UNUserNotificationCenter>>,
    /// Which buttons a message has is registered once for each combination.
    categories: RefCell<BTreeMap<String, Retained<UNNotificationCategory>>>,
    _answers: Retained<Answers>,
}

impl Notices {
    pub(super) fn new() -> Self {
        // SAFETY: `init` of NSObject takes nothing and gives the object back.
        let answers: Retained<Answers> = unsafe { msg_send![Answers::alloc(), init] };
        let has_bundle = NSBundle::mainBundle().bundleIdentifier().is_some();
        let center = has_bundle.then(UNUserNotificationCenter::currentNotificationCenter);
        if let Some(center) = &center {
            center.setDelegate(Some(ProtocolObject::from_ref(&*answers)));
        }
        Self { center, categories: RefCell::default(), _answers: answers }
    }

    /// Lets macOS ask the user, if they have not answered yet.
    pub(super) fn ask(&self) {
        self.when_allowed(|_| {});
    }

    /// Does something after the user has answered. macOS remembers the answer.
    fn when_allowed(&self, then: impl Fn(&UNUserNotificationCenter) + 'static) {
        let Some(center) = self.center.clone() else { return };
        let options = UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound;
        let handler = RcBlock::new(move |granted: Bool, error: *mut NSError| {
            // SAFETY: we get a living object or null.
            if let Some(error) = unsafe { error.as_ref() } {
                tracing::warn!(error = %error.localizedDescription(), "no notices");
            }
            if granted.as_bool() {
                then(&UNUserNotificationCenter::currentNotificationCenter());
            }
        });
        center.requestAuthorizationWithOptions_completionHandler(options, &handler);
    }

    /// Shows a message. Replaces the last one of the same kind.
    pub(super) fn show(&self, notice: &Notice) {
        let Some(center) = &self.center else { return };
        let category = self.category(center, notice);
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(&notice.title));
        content.setBody(&NSString::from_str(&notice.text));
        content.setSound(Some(&UNNotificationSound::defaultSound()));
        content.setCategoryIdentifier(&NSString::from_str(&category));

        let numbers = (0..).map(|number: usize| number.to_string());
        let buttons = numbers.zip(notice.buttons.iter().map(|button| &button.action));
        let actions = buttons.chain([(CLICK.to_owned(), &notice.click)]);
        let (keys, texts): (Vec<_>, Vec<_>) = actions
            .map(|(key, action)| (NSString::from_str(&key), NSString::from_str(&action.to_text())))
            .unzip();
        let keys: Vec<&NSString> = keys.iter().map(|key| &**key).collect();
        let info = NSDictionary::from_retained_objects(&keys, &texts);
        // SAFETY: the dictionary holds nothing but strings.
        unsafe { content.setUserInfo(info.cast_unchecked()) };

        let name = NSString::from_str(notice.kind);
        let request =
            UNNotificationRequest::requestWithIdentifier_content_trigger(&name, &content, None);
        self.when_allowed(move |center| {
            let request = request.clone();
            // The categories arrive a moment later, and a message without its category has no
            // buttons. Asking for them waits until they are there.
            let add = RcBlock::new(move |_| {
                UNUserNotificationCenter::currentNotificationCenter()
                    .addNotificationRequest_withCompletionHandler(&request, None);
            });
            center.getNotificationCategoriesWithCompletionHandler(&add);
        });
    }

    /// Registers the buttons of a message and gives their name.
    fn category(&self, center: &UNUserNotificationCenter, notice: &Notice) -> String {
        let titles: Vec<&str> = notice.buttons.iter().map(|button| &*button.title).collect();
        let name = titles.join("|");
        let mut categories = self.categories.borrow_mut();
        if !categories.contains_key(&name) {
            let action = |(number, title): (usize, &&str)| {
                UNNotificationAction::actionWithIdentifier_title_options(
                    &NSString::from_str(&number.to_string()),
                    &NSString::from_str(title),
                    UNNotificationActionOptions::empty(),
                )
            };
            let actions: Vec<_> = titles.iter().enumerate().map(action).collect();
            let category =
                UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
                    &NSString::from_str(&name),
                    &NSArray::from_retained_slice(&actions),
                    &NSArray::new(),
                    UNNotificationCategoryOptions::empty(),
                );
            categories.insert(name.clone(), category);
            let all: Vec<_> = categories.values().cloned().collect();
            center.setNotificationCategories(&NSSet::from_retained_slice(&all));
        }
        name
    }

    /// Takes messages back that are not true any more.
    pub(super) fn forget(&self, kinds: &[&str]) {
        if let Some(center) = &self.center {
            let kinds: Vec<_> = kinds.iter().map(|kind| NSString::from_str(kind)).collect();
            let kinds = NSArray::from_retained_slice(&kinds);
            center.removeDeliveredNotificationsWithIdentifiers(&kinds);
        }
    }
}

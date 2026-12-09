//! The system's notification centre on macOS (NTF-1): `UNUserNotificationCenter` behind
//! the [`Platform`] and [`Centre`] seam.
//!
//! [`System::install`] runs the eligibility guard before anything else: outside a `.app`
//! the centre's first touch raises inside `dispatch_once`, and the process aborts with
//! nothing able to catch it. Only a process whose main bundle has a non-empty identifier
//! and a path ending in `.app` ([`eligible`]) ever names the centre's class. The guard
//! reads the process layout, which no bundle can change.
//!
//! Every system callback does one thing and returns: a completion settles its call's
//! `done`, which either completes the reply or posts a second step on ntf-2a's bounded
//! queue, and the delegate's click offers the click to [`Responses`], a bounded channel
//! (X5). A click's id and data are bounded by their UTF-16 length before they are
//! converted ([`bounded`]). The centre receives only bounded, non-empty strings and a nil
//! trigger: a method that raised on its input would abort the process the same way.
//!
//! The plain rules ([`eligible`], [`plan`], [`user_info`] and [`posted_data`],
//! [`bounded`], [`clicked`], [`os_error`], [`new_id`], [`Once`]) are tested without the centre; prompting, posting and clicks need a real
//! bundle and a person, so they are checked on screen.

#![expect(
    unsafe_code,
    reason = "a notification centre delegate is a defined class; completion arguments, two framework constants and the user info setter are raw"
)]

use super::{Centre, ErrorDomain, OsError, Platform, Responses};
use block2::RcBlock;
use dekto_core::{NotificationField, NotificationPermission, NotificationRequest};
use objc2::{
    AllocAnyThread, DefinedClass, Message, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject},
};
use objc2_foundation::{NSBundle, NSDictionary, NSError, NSString, NSUUID, ns_string};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNErrorDomain, UNMutableNotificationContent, UNNotification,
    UNNotificationDefaultActionIdentifier, UNNotificationPresentationOptions,
    UNNotificationRequest, UNNotificationResponse, UNNotificationSettings, UNNotificationSound,
    UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};
use std::{
    path::Path,
    ptr::NonNull,
    rc::Rc,
    sync::{Mutex, PoisonError},
};

/// The user info key a notification's data is posted under and read back from.
fn data_key() -> &'static NSString {
    ns_string!("dekto.data")
}

/// The macOS platform: installs `UNUserNotificationCenter` only inside a `.app`.
pub(crate) struct System;

impl Platform for System {
    fn install(&self, responses: Responses) -> Option<Rc<dyn Centre>> {
        // First, before the centre's class is named: outside a `.app` its first touch
        // aborts the process (NTF-1).
        if !process_eligible() {
            return None;
        }
        let center = UNUserNotificationCenter::currentNotificationCenter();
        let delegate = Delegate::new(responses);
        center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        Some(Rc::new(SystemCentre {
            center,
            _delegate: delegate,
        }))
    }
}

/// Whether notifications can work in this process: its main bundle has a non-empty
/// identifier and a path ending in `.app`. Reads `NSBundle` only.
pub(crate) fn process_eligible() -> bool {
    let bundle = NSBundle::mainBundle();
    let identifier = bundle
        .bundleIdentifier()
        .map(|identifier| identifier.to_string());
    eligible(identifier.as_deref(), &bundle.bundlePath().to_string())
}

/// The guard's rule (NTF-1): a non-empty bundle identifier and a bundle path whose
/// extension is `app`, ASCII case-insensitively. Every probe run that passed had both;
/// a bare executable, with or without an embedded Info.plist, aborted.
pub(crate) fn eligible(identifier: Option<&str>, bundle_path: &str) -> bool {
    identifier.is_some_and(|identifier| !identifier.is_empty())
        && Path::new(bundle_path)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("app"))
}

/// The installed centre. The delegate property is weak, so this keeps the delegate alive
/// for as long as the process's slot holds the centre, which is the process's life.
struct SystemCentre {
    center: Retained<UNUserNotificationCenter>,
    _delegate: Retained<Delegate>,
}

impl Centre for SystemCentre {
    fn permission(&self, done: Done<NotificationPermission>) {
        let done = Once::new(done, || NotificationPermission::Denied);
        let block = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
            // SAFETY: the completion's argument is a non-null `UNNotificationSettings *`
            // (`UNUserNotificationCenter.h`, inside `NS_ASSUME_NONNULL`) that the centre
            // keeps alive for the call.
            let settings = unsafe { settings.as_ref() };
            done.call(NotificationPermission::from_authorization_status(
                settings.authorizationStatus().0,
            ));
        });
        self.center
            .getNotificationSettingsWithCompletionHandler(&block);
    }

    fn request_permission(&self, done: Done<Result<(), OsError>>) {
        let done = Once::new(done, unanswered);
        let block = RcBlock::new(move |_granted: Bool, error: *mut NSError| {
            // SAFETY: the completion's error is `NSError *__nullable`: null, or an error
            // the centre keeps alive for the call. A refusal without an error is not an
            // error: the permission read that follows says `denied`.
            let error = unsafe { error.as_ref() };
            done.call(error.map_or(Ok(()), |error| Err(os_error(&error.domain(), error.code()))));
        });
        self.center
            .requestAuthorizationWithOptions_completionHandler(
                UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
                &block,
            );
    }

    fn add(&self, request: &NotificationRequest, id: &str, done: Done<Result<(), OsError>>) {
        let content = content(request);
        // A nil trigger delivers at once; the same id replaces a delivered notification.
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            &NSString::from_str(id),
            &content,
            None,
        );
        let done = Once::new(done, unanswered);
        let block = RcBlock::new(move |error: *mut NSError| {
            // SAFETY: as for the permission request: null, or an error the centre keeps
            // alive for the call.
            let error = unsafe { error.as_ref() };
            done.call(error.map_or(Ok(()), |error| Err(os_error(&error.domain(), error.code()))));
        });
        self.center
            .addNotificationRequest_withCompletionHandler(&request, Some(&block));
    }

    fn new_id(&self) -> String {
        new_id()
    }

    fn remove_all_delivered(&self) {
        self.center.removeAllDeliveredNotifications();
    }
}

/// A fresh `NSUUID` in its 36-character string form: unique across launches, and within
/// the id rule.
pub(crate) fn new_id() -> String {
    NSUUID::UUID().UUIDString().to_string()
}

/// The error a call settles with when the system released its completion without calling
/// it, which it is not documented to do.
fn unanswered() -> Result<(), OsError> {
    Err(OsError {
        domain: ErrorDomain::Other,
        code: 0,
    })
}

/// The [`OsError`] for an `NSError`'s domain and code: `UNErrorDomain` is the
/// notification framework's own, any other domain is [`ErrorDomain::Other`].
pub(crate) fn os_error(domain: &NSString, code: isize) -> OsError {
    // SAFETY: `UNErrorDomain` is an immutable framework constant, read once; the
    // binding types it optional, as a weakly linked symbol.
    let notifications = unsafe { UNErrorDomain };
    OsError {
        domain: if notifications.is_some_and(|notifications| notifications == domain) {
            ErrorDomain::UserNotifications
        } else {
            ErrorDomain::Other
        },
        code,
    }
}

/// One piece of a notification's content, in the order it is set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Content {
    /// `title`, never empty (the request's own rule).
    Title(String),
    /// `subtitle`, set only when non-empty.
    Subtitle(String),
    /// `body`, set only when non-empty.
    Body(String),
    /// The user info's data entry, set whenever the app gave data, empty or not: it is a
    /// dictionary value, not a text field of the centre's.
    Data(String),
    /// The default sound.
    Sound,
}

/// What a post sets on its content. The centre's text setters are non-null
/// (`UNNotificationContent.h`), and an empty subtitle or body is what an unset one
/// already is, so only non-empty text is passed.
pub(crate) fn plan(request: &NotificationRequest) -> Vec<Content> {
    let mut plan = vec![Content::Title(request.title.clone())];
    let text = |text: &Option<String>| text.clone().filter(|text| !text.is_empty());
    plan.extend(text(&request.subtitle).map(Content::Subtitle));
    plan.extend(text(&request.body).map(Content::Body));
    plan.extend(request.data.clone().map(Content::Data));
    if request.sound {
        plan.push(Content::Sound);
    }
    plan
}

fn content(request: &NotificationRequest) -> Retained<UNMutableNotificationContent> {
    let content = UNMutableNotificationContent::new();
    for piece in plan(request) {
        match piece {
            Content::Title(title) => content.setTitle(&NSString::from_str(&title)),
            Content::Subtitle(subtitle) => content.setSubtitle(&NSString::from_str(&subtitle)),
            Content::Body(body) => content.setBody(&NSString::from_str(&body)),
            Content::Data(data) => {
                let user_info = user_info(&data);
                // SAFETY: `userInfo` takes an `NSDictionary` of property list values;
                // this one maps an `NSString` key to an `NSString`.
                unsafe { content.setUserInfo(&user_info) };
            }
            Content::Sound => content.setSound(Some(&UNNotificationSound::defaultSound())),
        }
    }
    content
}

/// The user info a post with `data` carries: one `NSString` under [`data_key`].
pub(crate) fn user_info(data: &str) -> Retained<NSDictionary> {
    let typed = NSDictionary::from_slices(&[data_key()], &[&*NSString::from_str(data)]);
    // SAFETY: the generics of `NSDictionary` only type its keys and values;
    // `NSString` keys and values are valid as the `AnyObject` ones `setUserInfo` takes.
    unsafe { Retained::cast_unchecked::<NSDictionary>(typed) }
}

/// The data a notification was posted with, from its user info: `None` without an entry
/// or when the entry is not a string ([`text`]).
pub(crate) fn posted_data(user_info: &NSDictionary) -> Option<Retained<NSString>> {
    text(&*user_info.objectForKey(data_key())?).map(NSString::retain)
}

/// `object` as a string, or `None` when it is any other kind of object, which only
/// another version of this app could have posted.
pub(crate) fn text(object: &AnyObject) -> Option<&NSString> {
    object.downcast_ref::<NSString>()
}

/// `text` converted only when its UTF-16 length is within `field`'s cap: every code unit
/// is at least one UTF-8 byte, so a longer text is over the cap and never copied.
/// [`dekto_core::NotificationResponse::from_os`] then checks the converted text exactly.
pub(crate) fn bounded(
    field: NotificationField,
    utf16_units: usize,
    convert: impl FnOnce() -> String,
) -> Option<String> {
    field
        .check_utf16_units(utf16_units)
        .ok()
        .map(|()| convert())
}

/// The click a response is, as owned text: only the default action (a click on the
/// notification) counts, an id over its cap drops the click, and data over its cap, or
/// not a string, becomes `None`.
pub(crate) fn clicked(
    default_action: bool,
    id: &NSString,
    data: Option<&NSString>,
) -> Option<(String, Option<String>)> {
    if !default_action {
        return None;
    }
    let id = bounded(NotificationField::Id, id.length(), || id.to_string())?;
    let data =
        data.and_then(|data| bounded(NotificationField::Data, data.length(), || data.to_string()));
    Some((id, data))
}

/// What a [`Centre`] call settles: called exactly once, on any thread.
pub(crate) type Done<A> = Box<dyn FnOnce(A) + Send>;

/// A completion's `done`, called at most once from a block the system may call on any
/// thread. A block released without being called settles it with `fallback`, so every
/// call's reply settles exactly once, as [`Centre`] promises.
pub(crate) struct Once<A> {
    done: Mutex<Option<Done<A>>>,
    fallback: fn() -> A,
}

impl<A> Once<A> {
    pub(crate) fn new(done: Done<A>, fallback: fn() -> A) -> Self {
        Self {
            done: Mutex::new(Some(done)),
            fallback,
        }
    }

    /// Settles with `value` unless already settled.
    pub(crate) fn call(&self, value: A) {
        let done = self
            .done
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(done) = done {
            done(value);
        }
    }
}

impl<A> Drop for Once<A> {
    fn drop(&mut self) {
        let done = self
            .done
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(done) = done {
            done((self.fallback)());
        }
    }
}

define_class!(
    // SAFETY: `NSObject` has no subclassing requirements, and this class does not
    // implement `Drop`; objc2 drops its ivars when the object is deallocated. The class
    // may be used from any thread (the centre calls its delegate on a thread of its
    // own): its only ivar, a `Responses` around an `async_channel::Sender`, is
    // `Send + Sync`.
    #[unsafe(super(NSObject))]
    #[name = "DektoNotificationDelegate"]
    #[ivars = Responses]
    struct Delegate;

    // SAFETY: `NSObjectProtocol` has no requirements beyond `NSObject`'s.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: each method has the selector and signature
    // `UNUserNotificationCenterDelegate` declares (`UNUserNotificationCenter.h`),
    // as objc2-user-notifications 0.3.2 binds them.
    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        // A click: offered to the process's queue, then the system is told it was
        // handled, on every path.
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            completion_handler: &block2::DynBlock<dyn Fn()>,
        ) {
            // SAFETY: an immutable framework constant.
            let default_action =
                &*response.actionIdentifier() == unsafe { UNNotificationDefaultActionIdentifier };
            let request = response.notification().request();
            let data = posted_data(&request.content().userInfo());
            if let Some((id, data)) =
                clicked(default_action, &request.identifier(), data.as_deref())
            {
                self.ivars().offer(id, data);
            }
            completion_handler.call(());
        }

        // A notification arriving while the app is frontmost shows as it would in the
        // background: posting is the app's decision.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            completion_handler: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            completion_handler.call((UNNotificationPresentationOptions::Banner
                | UNNotificationPresentationOptions::List
                | UNNotificationPresentationOptions::Sound,));
        }
    }
);

impl Delegate {
    fn new(responses: Responses) -> Retained<Self> {
        let this = Self::alloc().set_ivars(responses);
        // SAFETY: `init` is `NSObject`'s designated initializer and returns the object
        // it was sent to, fully initialized; the ivars are already set.
        unsafe { msg_send![super(this), init] }
    }
}

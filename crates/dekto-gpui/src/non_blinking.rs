//! Accessibility's "Prefer non-blinking text insertion indicator" (CARET-1b): the one
//! read of it and the one observer of its change notification.
//!
//! The setting is public only as a C function and a notification name in
//! `Accessibility.framework` (`AXSettings.h`): `AXPrefersNonBlinkingTextInsertionIndicator`
//! and `AXPrefersNonBlinkingTextInsertionIndicatorDidChangeNotification`, macOS 15 and
//! later. No safe route reaches them: the macOS 26 SDK declares them nowhere else (no
//! `AppKit`, `NSWorkspace` or Objective-C accessor), and no crate in `Cargo.lock` binds
//! `Accessibility.framework`. Calling a C function, or reading a data symbol, is unsafe
//! however it is bound. A static link would also stop the app launching on macOS 11–14,
//! where the symbols do not exist, and stable Rust has no weak import. So this module
//! loads the framework with `dlopen` and looks both symbols up with `dlsym` at run time:
//! a missing framework or symbol reads as "blinking allowed" and observes nothing.
//!
//! The observer does one thing, as `quit_event`'s handler does: it posts on a channel. A
//! foreground task on the surface re-reads the setting outside the callback. The class
//! knows nothing of the setting, so [`crate::main_window::follow_unhide`] observes with it
//! too ([`observe_name`]) instead of with a second class of its own.

#![expect(
    unsafe_code,
    reason = "a C function looked up at run time, a data symbol and a notification observer class"
)]

use objc2::{
    AllocAnyThread, DefinedClass, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool, NSObject},
    sel,
};
use objc2_foundation::{NSNotificationCenter, NSString};
use std::ffi::{CStr, c_char, c_int, c_void};

/// The framework binary. On macOS 11 and later it lives in the shared cache, which
/// `dlopen` resolves by this path.
const FRAMEWORK: &CStr = c"/System/Library/Frameworks/Accessibility.framework/Accessibility";

/// `BOOL AXPrefersNonBlinkingTextInsertionIndicator(void)` (`AXSettings.h:33`).
const PREFERS: &CStr = c"AXPrefersNonBlinkingTextInsertionIndicator";

/// `NSNotificationName const AXPrefersNonBlinkingTextInsertionIndicatorDidChangeNotification`
/// (`AXSettings.h:34`).
const CHANGED: &CStr = c"AXPrefersNonBlinkingTextInsertionIndicatorDidChangeNotification";

/// `RTLD_LAZY` (`<dlfcn.h>`).
const RTLD_LAZY: c_int = 0x1;

/// `RTLD_LOCAL` (`<dlfcn.h>`): the framework's symbols do not join the global namespace.
const RTLD_LOCAL: c_int = 0x4;

// libSystem, which every macOS binary links. Declared here because the workspace locks
// no `libc` binding for `dekto-gpui`.
unsafe extern "C" {
    fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

/// The function's type. `Bool` is `BOOL`'s ABI on every Apple target (a C `bool` on
/// arm64, a signed char on `x86_64`).
type Prefers = unsafe extern "C" fn() -> Bool;

/// What the lookup found on this system.
struct Symbols {
    prefers: Option<Prefers>,
    changed: Option<&'static NSString>,
}

thread_local! {
    // Resolved once per thread that asks (in the app, the main thread). `NSString` is not
    // `Sync`, so the cache is per thread rather than process-wide; `dlopen` of an image
    // already loaded only bumps its reference count.
    static SYMBOLS: Symbols = resolve();
}

fn resolve() -> Symbols {
    // SAFETY: `FRAMEWORK` is NUL-terminated. Loading a system framework runs its
    // initializers, exactly as linking it would. The handle is never closed, so the
    // image, and every address taken from it below, stays mapped for the process.
    let handle = unsafe { dlopen(FRAMEWORK.as_ptr(), RTLD_LAZY | RTLD_LOCAL) };
    if handle.is_null() {
        return Symbols {
            prefers: None,
            changed: None,
        };
    }
    // SAFETY: `handle` came from `dlopen` and was not closed; the names are NUL-terminated.
    let (prefers, changed) = unsafe {
        (
            dlsym(handle, PREFERS.as_ptr()),
            dlsym(handle, CHANGED.as_ptr()),
        )
    };
    let prefers = (!prefers.is_null()).then(|| {
        // SAFETY: a non-null result for this name is the address of the function the
        // header declares as `BOOL (void)`, which `Prefers` matches.
        unsafe { std::mem::transmute::<*mut c_void, Prefers>(prefers) }
    });
    // SAFETY: a non-null result for this name is the address of an `NSString * const`
    // variable in the loaded image. The framework initialises it to a constant string
    // object (a non-null name is checked, not assumed) that lives as long as the image,
    // which is never unloaded, so the reference is valid for `'static`.
    let changed = unsafe {
        changed
            .cast::<*const NSString>()
            .as_ref()
            .and_then(|name| name.as_ref())
    };
    Symbols { prefers, changed }
}

/// Whether the user turned on "Prefer non-blinking text insertion indicator". False
/// before macOS 15, where the setting does not exist. Read only at the palette refresh
/// points and on the change notification, never per frame.
#[cfg_attr(
    test,
    expect(dead_code, reason = "tests never read the user's real setting")
)]
pub(crate) fn prefers_non_blinking() -> bool {
    SYMBOLS.with(|symbols| {
        symbols.prefers.is_some_and(|prefers| {
            // SAFETY: `prefers` is the function the header declares, with this exact
            // signature; it takes no arguments and has no documented precondition.
            unsafe { prefers() }.as_bool()
        })
    })
}

/// The observer's state: where it posts.
struct Ivars {
    posts: async_channel::Sender<()>,
}

define_class!(
    // SAFETY: `NSObject` has no subclassing requirements, and this class does not
    // implement `Drop`; objc2 drops its ivars when the object is deallocated. The class
    // may be used from any thread (a notification is delivered on the thread that posts
    // it): its only ivar, an `async_channel::Sender`, is `Send + Sync`, and its method
    // touches nothing else.
    #[unsafe(super(NSObject))]
    #[name = "DektoNotificationObserver"]
    #[ivars = Ivars]
    struct Handler;

    impl Handler {
        // SAFETY: `NSNotificationCenter` calls an observer's selector as
        // `-(void)name:(NSNotification *)notification` (`NSNotification.h`): one object
        // argument, no result. It is taken as optional, so even nil is sound.
        #[unsafe(method(dektoPosted:))]
        fn posted(&self, _notification: Option<&AnyObject>) {
            // A full channel already holds a pending message; a closed one has nobody left
            // to tell, such as a surface whose window closed.
            let _ = self.ivars().posts.try_send(());
        }
    }
);

impl Handler {
    fn new(posts: async_channel::Sender<()>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(Ivars { posts });
        // SAFETY: `init` is `NSObject`'s designated initializer and returns the object
        // it was sent to, fully initialized; the ivars are already set.
        unsafe { msg_send![super(this), init] }
    }
}

/// A registration for one notification. While it lives, every such notification posted to
/// its center posts one message on its channel, and a message already pending in a full
/// channel absorbs the next. Dropping it removes the registration and only then releases
/// the observer.
pub(crate) struct Observer {
    center: Retained<NSNotificationCenter>,
    handler: Retained<Handler>,
}

/// Observes the setting's change notification on `center` (the default center in the
/// app). `None` when the system has no such notification (before macOS 15).
pub(crate) fn observe(
    center: Retained<NSNotificationCenter>,
    changes: async_channel::Sender<()>,
) -> Option<Observer> {
    let name = SYMBOLS.with(|symbols| symbols.changed)?;
    Some(observe_name(center, name, changes))
}

/// Observes the notification `name` on `center`, whoever posts it.
pub(crate) fn observe_name(
    center: Retained<NSNotificationCenter>,
    name: &NSString,
    posts: async_channel::Sender<()>,
) -> Observer {
    let handler = Handler::new(posts);
    // SAFETY: `handler` implements the selector with the signature the center calls
    // (see the method above), and the name is an `NSString`. The center does not keep
    // its observers alive, so the observer keeps `handler` and removes the registration
    // before releasing it (`Drop` below): the center never calls a released object.
    unsafe {
        center.addObserver_selector_name_object(&handler, sel!(dektoPosted:), Some(name), None);
    }
    Observer { center, handler }
}

impl Drop for Observer {
    fn drop(&mut self) {
        // SAFETY: `handler` is the object registered above, still alive: its `Retained`
        // field is released only after this body returns.
        unsafe { self.center.removeObserver(&self.handler) };
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{SYMBOLS, observe};
    use objc2_foundation::{NSNotificationCenter, NSString};

    /// Posts `name` on `center`, as the system does.
    pub(crate) fn post(center: &NSNotificationCenter, name: &NSString) {
        // SAFETY: the name is an `NSString` and no object is sent.
        unsafe { center.postNotificationName_object(name, None) };
    }

    /// Every macOS this suite runs on has the symbols (macOS 15 and later); an older one
    /// has neither, and nothing is observed.
    #[test]
    fn the_lookup_finds_both_symbols_or_neither() {
        let (prefers, changed) = SYMBOLS.with(|symbols| {
            (
                symbols.prefers.is_some(),
                symbols.changed.map(ToString::to_string),
            )
        });
        if objc2::available!(macos = 15.0) {
            assert!(prefers);
            // The value is not the symbol's name: macOS 26 reads
            // "com.apple.accessibility.non.blinking.cursor.status".
            assert!(changed.is_some_and(|name| !name.is_empty()));
        } else {
            assert!(!prefers);
            assert_eq!(changed, None);
        }
    }

    /// Posts on a private center, so no other observer in the process sees it, and never
    /// reads the user's setting.
    #[test]
    fn a_posted_change_reaches_the_channel_until_the_observer_drops() {
        let center = NSNotificationCenter::new();
        let (changes, received) = async_channel::bounded(1);
        let (Some(observer), Some(name)) = (
            observe(center.clone(), changes),
            SYMBOLS.with(|symbols| symbols.changed),
        ) else {
            assert!(
                !objc2::available!(macos = 15.0),
                "macOS 15 has the notification"
            );
            return;
        };
        let post = |name: &NSString| self::post(&center, name);
        post(name);
        post(name);
        assert_eq!(received.try_recv(), Ok(()));
        assert_eq!(
            received.try_recv(),
            Err(async_channel::TryRecvError::Empty),
            "a pending change absorbs the next"
        );
        // An unrelated name posts nothing.
        post(&NSString::from_str("Unrelated"));
        assert_eq!(received.try_recv(), Err(async_channel::TryRecvError::Empty));
        drop(observer);
        // Removing the registration released the observer and with it the sender.
        assert!(received.is_closed());
        post(name);
        assert_eq!(
            received.try_recv(),
            Err(async_channel::TryRecvError::Closed)
        );
    }
}

//! The only code in `dekto-gpui` that sends unchecked Objective-C messages: the
//! handler for the quit Apple Event (`kCoreEventClass`, `kAEQuitApplication`).
//!
//! Quits `AppKit` starts on its own arrive as that event: a scripted quit (`osascript
//! -e 'tell application … to quit'`), and logout, restart and shutdown, which add a
//! `kAEQuitReason` parameter (`AE.framework` `AERegistry.h`, `kAEQuitReason`). Dock
//! Quit and Activity Monitor's Quit are expected to send it too. Only the event itself
//! was measured, sent by process ID from another process. `AppKit`'s own handler meets
//! an attached alert sheet before it reaches `terminate:` or
//! `applicationShouldTerminate:`. Measured on macOS 26 with a plain `NSAlert` sheet:
//! with two or more buttons it answers the event `userCanceledErr` (-128) and the app
//! keeps running (to loginwindow that refusal is expected to cancel a logout; not
//! measured); with one button it presses that button and then quits. So a delegate
//! `applicationShouldTerminate:` cannot help, and this module replaces the event's
//! handler instead.
//!
//! The handler does one thing: it posts a request on a channel. A foreground task
//! (`quit_routes::receive_system_quit`) takes it and puts it to the quit driver, as menu
//! Quit does, outside the `AppKit` callback and with no app borrow held. A quit that goes
//! on runs the runner's `quit_routes::Exit`, which ends with `App::quit`, which sends `terminate:`
//! directly (`gpui_macos/src/platform.rs:578-595`) and never posts a quit event, so the
//! exit cannot re-enter this handler.
//!
//! objc2-foundation 0.3.2 gates the typed `setEventHandler:…` and
//! `removeEventHandlerForEventClass:…` bindings behind `objc2-core-services`, which this
//! workspace does not lock, so they are sent with `msg_send!`. objc2 checks each
//! message's argument encodings against the runtime in debug builds.

#![expect(
    unsafe_code,
    reason = "registering an Apple Event handler needs a defined class and two raw messages"
)]

use objc2::{
    AllocAnyThread, DefinedClass, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObject},
    sel,
};
use objc2_foundation::NSAppleEventManager;

/// `kCoreEventClass` (`AE.framework` `AppleEvents.h`): a `FourCharCode`, a `UInt32`.
const CORE_EVENT_CLASS: u32 = u32::from_be_bytes(*b"aevt");

/// `kAEQuitApplication` (`AE.framework` `AppleEvents.h`).
const QUIT_APPLICATION: u32 = u32::from_be_bytes(*b"quit");

/// The handler's state: where it posts quit requests.
struct Ivars {
    requests: async_channel::Sender<()>,
}

define_class!(
    // SAFETY: `NSObject` has no subclassing requirements, and this class does not
    // implement `Drop`; objc2 drops its ivars when the object is deallocated. The class
    // may be used from any thread (the manager calls it on the thread that dispatches
    // the event, the main thread in the app): its only ivar, an
    // `async_channel::Sender`, is `Send + Sync`, and its method touches nothing else.
    #[unsafe(super(NSObject))]
    #[name = "DektoQuitEventHandler"]
    #[ivars = Ivars]
    struct Handler;

    impl Handler {
        // SAFETY: `NSAppleEventManager` calls a handler selector as
        // `-handleEvent:(NSAppleEventDescriptor *)event withReplyEvent:(NSAppleEventDescriptor *)reply`
        // (`NSAppleEventManager.h`): two object arguments, no result. Both are taken as
        // optional, so even a nil argument is sound.
        #[unsafe(method(handleQuitEvent:withReplyEvent:))]
        fn handle_quit_event(&self, _event: Option<&AnyObject>, _reply: Option<&AnyObject>) {
            // A full or closed channel means a quit is already on its way. The event
            // gets an empty reply, which the sender reads as success, so a logout
            // proceeds and waits for this process to exit.
            let _ = self.ivars().requests.try_send(());
        }
    }
);

impl Handler {
    fn new(requests: async_channel::Sender<()>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(Ivars { requests });
        // SAFETY: `init` is `NSObject`'s designated initializer and returns the object
        // it was sent to, fully initialized; the ivars are already set.
        unsafe { msg_send![super(this), init] }
    }
}

/// The installed quit event handler. While it lives, every quit Apple Event posts one
/// request on its channel, and a request already pending absorbs the next. Dropping
/// it removes the registration and only then releases the handler.
pub(crate) struct Hook {
    /// Owned only to keep the registered handler alive; nothing reads it.
    _handler: Retained<Handler>,
}

/// Makes `requests` the destination of every quit Apple Event, replacing whatever
/// handler was registered for it, `AppKit`'s included. Keep the returned hook alive for
/// as long as the app runs.
pub(crate) fn install(requests: async_channel::Sender<()>) -> Hook {
    let handler = Handler::new(requests);
    let manager = NSAppleEventManager::sharedAppleEventManager();
    // SAFETY: `handler` implements the selector with the signature the manager calls
    // (see the method above). The class and ID are `UInt32` four-character codes, as
    // the method declares (`AEEventClass`, `AEEventID`). The manager is not documented
    // to retain its handler, so the hook keeps `handler` alive and removes the
    // registration before releasing it (`Drop` below): the manager never calls a
    // released object.
    unsafe {
        let () = msg_send![
            &manager,
            setEventHandler: &*handler,
            andSelector: sel!(handleQuitEvent:withReplyEvent:),
            forEventClass: CORE_EVENT_CLASS,
            andEventID: QUIT_APPLICATION
        ];
    }
    Hook { _handler: handler }
}

impl Drop for Hook {
    fn drop(&mut self) {
        let manager = NSAppleEventManager::sharedAppleEventManager();
        // SAFETY: the method takes two `UInt32` four-character codes and returns
        // nothing. It runs before the handler is released, so the registration never
        // outlives its object.
        unsafe {
            let () = msg_send![
                &manager,
                removeEventHandlerForEventClass: CORE_EVENT_CLASS,
                andEventID: QUIT_APPLICATION
            ];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2::ClassType;
    use objc2_foundation::{NSAppleEventDescriptor, NSAppleEventSendOptions};

    /// `kAutoGenerateReturnID` (`AppleEvents.h`): an `AEReturnID`, an `SInt16`.
    const AUTO_GENERATE_RETURN_ID: i16 = -1;

    /// `kAnyTransactionID` (`AppleEvents.h`): an `AETransactionID`, an `SInt32`.
    const ANY_TRANSACTION_ID: i32 = 0;

    /// Sends a quit Apple Event to this process and waits for its reply. The Apple
    /// Event Manager dispatches an event addressed to the current process directly to
    /// the registered handler, on the calling thread, before `sendEvent` returns.
    fn quit_this_process() -> Result<(), String> {
        let target = NSAppleEventDescriptor::currentProcessDescriptor();
        // SAFETY: the factory takes two `UInt32` codes, a descriptor, an `SInt16` and
        // an `SInt32`, and returns a new autoreleased descriptor.
        let event: Retained<NSAppleEventDescriptor> = unsafe {
            msg_send![
                NSAppleEventDescriptor::class(),
                appleEventWithEventClass: CORE_EVENT_CLASS,
                eventID: QUIT_APPLICATION,
                targetDescriptor: &*target,
                returnID: AUTO_GENERATE_RETURN_ID,
                transactionID: ANY_TRANSACTION_ID
            ]
        };
        event
            .sendEventWithOptions_timeout_error(NSAppleEventSendOptions::WaitForReply, 2.0)
            .map(drop)
            .map_err(|error| error.to_string())
    }

    /// The only test that registers a quit handler: registrations are process-wide.
    #[test]
    fn a_quit_event_posts_one_request_and_a_pending_request_absorbs_the_next() {
        let (requests, received) = async_channel::bounded(1);
        let hook = install(requests);
        assert_eq!(quit_this_process(), Ok(()));
        assert_eq!(quit_this_process(), Ok(()));
        assert_eq!(received.try_recv(), Ok(()));
        assert_eq!(received.try_recv(), Err(async_channel::TryRecvError::Empty));
        // With the request taken, the next event posts again.
        assert_eq!(quit_this_process(), Ok(()));
        assert_eq!(received.try_recv(), Ok(()));
        drop(hook);
        // Removing the registration released the handler and with it the sender.
        assert!(received.is_closed());
    }
}

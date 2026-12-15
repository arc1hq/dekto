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
//! The handler does two things, and waits for nothing. It posts a request on a channel: a
//! foreground task (`quit_routes::receive_system_quit`) takes it and puts it to the quit
//! driver, as menu Quit does, outside the `AppKit` callback and with no app borrow held. A
//! quit that goes on runs the runner's `quit_routes::Exit`, which ends with `App::quit`,
//! which sends `terminate:` directly (`gpui_macos/src/platform.rs:578-595`) and never posts
//! a quit event, so the exit cannot re-enter this handler. And when the app may be asked
//! first, it suspends the event, so that its sender waits for the decision (QUIT-2): success
//! if the app quits, `userCanceledErr` if it stays open. Otherwise the event gets its empty
//! reply, success, as the handler returns.
//!
//! Measured on macOS 27 with a second process as the sender (`tests/platform_quit_event.rs`):
//! the reply leaves inside `resumeWithSuspensionID:`, also when the process exits right
//! after it, events may resume in any order, and resuming one whose sender gave up is
//! harmless. An event a process sends to itself is dispatched directly: suspending it ends
//! the send at once with `errAETimeout` (-1712), and its reply goes nowhere.
//!
//! objc2-foundation 0.3.2 gates the typed `setEventHandler:…`,
//! `removeEventHandlerForEventClass:…`, `descriptorType` and `setParamDescriptor:…` bindings
//! behind `objc2-core-services`, which this workspace does not lock, so they are sent with
//! `msg_send!`. objc2 checks each message's argument encodings against the runtime in debug
//! builds.

#![expect(
    unsafe_code,
    reason = "registering an Apple Event handler needs a defined class, and answering a suspended event raw messages"
)]

use crate::application::SystemQuits;
use crate::quit_replies::{Reply, Waiting};
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObject},
    sel,
};
use objc2_foundation::{
    NSAppleEventDescriptor, NSAppleEventManager, NSAppleEventManagerSuspensionID,
};

/// `kCoreEventClass` (`AE.framework` `AppleEvents.h`): a `FourCharCode`, a `UInt32`.
const CORE_EVENT_CLASS: u32 = u32::from_be_bytes(*b"aevt");

/// `kAEQuitApplication` (`AE.framework` `AppleEvents.h`).
const QUIT_APPLICATION: u32 = u32::from_be_bytes(*b"quit");

/// `keyErrorNumber` (`AE.framework` `AppleEvents.h`): the reply parameter that holds the
/// handler's error, an `SInt32`.
const ERROR_NUMBER: u32 = u32::from_be_bytes(*b"errn");

/// `typeNull` (`AE.framework` `AEDataModel.h`): the type of the reply of an event whose
/// sender wants none.
const TYPE_NULL: u32 = u32::from_be_bytes(*b"null");

/// `userCanceledErr` (`CarbonCore.framework` `MacErrors.h`): what `AppKit`'s own handler
/// answers when the app does not quit.
const USER_CANCELED: i32 = -128;

/// One quit event whose handling is suspended. Dropping it resumes the event, and nothing
/// else does, so every event is resumed exactly once and never used after that. It belongs
/// to the main thread: the raw ID makes it neither `Send` nor `Sync`.
struct Suspended {
    /// Not null, and valid until `drop` resumes the event.
    event: NSAppleEventManagerSuspensionID,
    /// What the sender hears.
    reply: Reply,
}

impl Suspended {
    /// Suspends the event whose handler is running on this thread; `None` when none is.
    fn current() -> Option<Self> {
        let event = NSAppleEventManager::sharedAppleEventManager().suspendCurrentAppleEvent();
        (!event.is_null()).then_some(Self {
            event,
            reply: Reply::StaysOpen,
        })
    }

    /// Resumes the event with `reply`.
    fn answer(mut self, reply: Reply) {
        self.reply = reply;
    }
}

impl Drop for Suspended {
    fn drop(&mut self) {
        let manager = NSAppleEventManager::sharedAppleEventManager();
        // The reply starts out empty, which means success.
        if self.reply == Reply::StaysOpen {
            // SAFETY: `event` came from `suspendCurrentAppleEvent` and has not been resumed,
            // which only the end of this function does. The message returns the reply's
            // descriptor, an object the header declares non-null; it is taken unretained, as
            // the header asks, and not used once the event is resumed.
            let reply: Option<&NSAppleEventDescriptor> =
                unsafe { msg_send![&manager, replyAppleEventForSuspensionID: self.event] };
            if let Some(reply) = reply {
                refuse(reply);
            }
        }
        // SAFETY: as above, `event` is a suspended event's ID. This is its last use: `self`
        // is gone when this returns, and nothing else holds the ID.
        unsafe { manager.resumeWithSuspensionID(self.event) };
    }
}

/// Puts `userCanceledErr` into a suspended event's `reply`, unless its sender wants none.
fn refuse(reply: &NSAppleEventDescriptor) {
    // SAFETY: `descriptorType` takes no arguments and returns a `DescType`, a `UInt32`.
    let kind: u32 = unsafe { msg_send![reply, descriptorType] };
    if kind == TYPE_NULL {
        // `NSAppleEventManager.h`: such a reply "should not be touched".
        return;
    }
    let canceled = NSAppleEventDescriptor::descriptorWithInt32(USER_CANCELED);
    // SAFETY: the method takes a descriptor, which it keeps on its own, and an `AEKeyword`,
    // a `UInt32`, and returns nothing. `reply` is an Apple Event record, which has
    // parameters.
    unsafe {
        let () = msg_send![reply, setParamDescriptor: &*canceled, forKeyword: ERROR_NUMBER];
    }
}

/// The handler's state: where it puts each event.
struct Ivars {
    quits: SystemQuits,
}

define_class!(
    // SAFETY: `NSObject` has no subclassing requirements, and this class does not
    // implement `Drop`; objc2 drops its ivars when the object is deallocated. The class
    // is main-thread-only, as its ivars are: it is made and released there, with a
    // `MainThreadMarker`. The manager calls it on the thread that dispatches the event. For
    // an event of another process that is the main thread, where `AppKit` receives them; one
    // this process sends to itself is dispatched on the sending thread, so the method looks
    // where it runs before it touches anything that belongs to the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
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
            let quits = &self.ivars().quits;
            if MainThreadMarker::new().is_none() {
                // Posting is all any thread may do, so this sender does not wait.
                quits.post();
                return;
            }
            quits.request(|| {
                let suspended = Suspended::current()?;
                let waiting: Waiting = Box::new(move |reply| suspended.answer(reply));
                Some(waiting)
            });
        }
    }
);

impl Handler {
    fn new(quits: SystemQuits, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars { quits });
        // SAFETY: `init` is `NSObject`'s designated initializer and returns the object
        // it was sent to, fully initialized; the ivars are already set.
        unsafe { msg_send![super(this), init] }
    }
}

/// The installed quit event handler. While it lives, every quit Apple Event makes one
/// request of its [`SystemQuits`]. Dropping it removes the registration and only then
/// releases the handler.
pub(crate) struct Hook {
    /// Owned only to keep the registered handler alive; nothing reads it.
    _handler: Retained<Handler>,
}

/// Makes `quits` the destination of every quit Apple Event, replacing whatever handler was
/// registered for it, `AppKit`'s included. Keep the returned hook alive for as long as the
/// app runs.
pub(crate) fn install(quits: SystemQuits, mtm: MainThreadMarker) -> Hook {
    let handler = Handler::new(quits, mtm);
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

/// Sends real quit events, for `quit_event_probe` (no libtest test runs on the main
/// thread, where the handler lives).
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod sending {
    use super::{CORE_EVENT_CLASS, ERROR_NUMBER, QUIT_APPLICATION, TYPE_NULL};
    use objc2::{ClassType, msg_send, rc::Retained};
    use objc2_foundation::{NSAppleEventDescriptor, NSAppleEventSendOptions};

    /// `kAutoGenerateReturnID` (`AppleEvents.h`): an `AEReturnID`, an `SInt16`.
    const AUTO_GENERATE_RETURN_ID: i16 = -1;

    /// `kAnyTransactionID` (`AppleEvents.h`): an `AETransactionID`, an `SInt32`.
    const ANY_TRANSACTION_ID: i32 = 0;

    /// `kAEDoNotPromptForUserConsent` (`AppleEvents.h`): a send that would ask the person
    /// for consent fails instead.
    const DO_NOT_PROMPT: usize = 0x0002_0000;

    /// How long a sender waits for its reply, in seconds. Only a broken handler takes it up.
    const TIMEOUT: f64 = 60.0;

    /// What a sender got back.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Heard {
        /// A reply without an error: the app quits.
        Success,
        /// A reply with this error number.
        Refused(i32),
        /// No reply event at all: the sender wanted none, or its event was still suspended
        /// when the app ended, which macOS reports as a success too.
        Nothing,
        /// The send failed with this code.
        Failed(isize),
    }

    /// Sends a quit Apple Event to the process `target`, or to this one, and waits for the
    /// reply if it `wants_reply`; otherwise it hears [`Heard::Nothing`] at once. An event to
    /// this process is dispatched directly to the registered handler, on the calling thread,
    /// before the send returns.
    pub(crate) fn quit(target: Option<i32>, wants_reply: bool) -> Heard {
        let target = match target {
            None => NSAppleEventDescriptor::currentProcessDescriptor(),
            // SAFETY: the factory takes a `pid_t`, an `SInt32`, and returns a new
            // autoreleased descriptor.
            Some(process) => unsafe {
                msg_send![
                    NSAppleEventDescriptor::class(),
                    descriptorWithProcessIdentifier: process
                ]
            },
        };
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
        let reply = if wants_reply {
            NSAppleEventSendOptions::WaitForReply
        } else {
            NSAppleEventSendOptions::NoReply
        };
        let options = reply | NSAppleEventSendOptions::from_bits_retain(DO_NOT_PROMPT);
        let reply = match event.sendEventWithOptions_timeout_error(options, TIMEOUT) {
            Ok(reply) => reply,
            Err(error) => return Heard::Failed(error.code()),
        };
        // SAFETY: `descriptorType` takes no arguments and returns a `DescType`, a `UInt32`.
        let kind: u32 = unsafe { msg_send![&reply, descriptorType] };
        if kind == TYPE_NULL {
            return Heard::Nothing;
        }
        // SAFETY: the method takes an `AEKeyword`, a `UInt32`, and returns an autoreleased
        // descriptor, or nil when the reply has no such parameter.
        let error: Option<Retained<NSAppleEventDescriptor>> =
            unsafe { msg_send![&reply, paramDescriptorForKeyword: ERROR_NUMBER] };
        error.map_or(Heard::Success, |error| Heard::Refused(error.int32Value()))
    }
}

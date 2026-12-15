//! Dekto's own alert as an `NSAlert` of Dekto's (QUIT-2), shown in place of
//! `Window::prompt` for one reason: where the keyboard focus starts.
//!
//! The alert can come up seconds after a Quit, while the person is typing. GPUI's prompt
//! puts the focus on the last button that is neither first nor cancel-style
//! (`gpui_macos/src/window.rs:1744`), which is Quit Anyway, and Space presses the focused
//! button. Here the focus starts on the cancel-style button, set before the sheet begins
//! so that no moment is left in which Space quits, and no key is bound to another button.
//!
//! [`present`] runs inside the window's update and only finds its `NSWindow`. The alert is
//! built and begun when its answer is first polled, which the controller does in a
//! main-thread task of its own, outside every GPUI update, because `AppKit` may call GPUI's
//! window callbacks back from inside `beginSheetModalForWindow:completionHandler:`. That
//! task is dropped when the window closes or anything else ends the alert first, so a
//! sheet never begins on a closed window. The completion handler only posts the response
//! code on a bounded channel.

use crate::appkit::native_window;
use crate::prompt::{Presented, Spec, end_sheet};
use block2::RcBlock;
use gpui::{PromptLevel, Window};
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSAlertStyle, NSModalResponse, NSWindow};
use objc2_foundation::NSString;

/// The key equivalent of the cancel-style button.
const ESCAPE: &str = "\u{1b}";

/// Shows `spec` as a sheet on `window` once its answer is polled, with the keyboard focus
/// on the cancel-style button. `None` for a window without an `AppKit` view, such as
/// GPUI's test window.
pub(in crate::prompt) fn present(spec: &Spec, window: &Window) -> Option<Presented> {
    let native = native_window(window)?.window;
    let spec = spec.clone();
    Some(Presented {
        answer: Box::pin(async move {
            let responses = begin(&spec, &native)?;
            // The handler holds the only sender, so this also ends, unanswered, when
            // `AppKit` releases the handler without running it.
            responses.recv().await.ok().map(answered)
        }),
        end_sheet: end_sheet(window),
    })
}

/// Begins the alert as a sheet on `window` and returns where its response code arrives.
/// `AppKit` keeps the alert and its handler for as long as the sheet is up. Runs on the
/// main thread outside every GPUI update.
fn begin(spec: &Spec, window: &NSWindow) -> Option<async_channel::Receiver<NSModalResponse>> {
    let alert = alert(spec, MainThreadMarker::new()?);
    let (sender, responses) = async_channel::bounded(1);
    // A closed channel means nobody waits any more: the controller ends this sheet itself.
    let handler = RcBlock::new(move |response: NSModalResponse| {
        let _ = sender.try_send(response);
    });
    alert.beginSheetModalForWindow_completionHandler(window, Some(&handler));
    Some(responses)
}

/// The alert `spec` describes, not yet shown. Escape is the cancel-style button's key and
/// the keyboard focus starts on that button; no other button has a key, so nothing but a
/// click, or Space after the person moved the focus, answers one.
pub(crate) fn alert(spec: &Spec, main_thread: MainThreadMarker) -> Retained<NSAlert> {
    let alert = NSAlert::new(main_thread);
    alert.setAlertStyle(match spec.level {
        PromptLevel::Info => NSAlertStyle::Informational,
        PromptLevel::Warning => NSAlertStyle::Warning,
        PromptLevel::Critical => NSAlertStyle::Critical,
    });
    alert.setMessageText(&NSString::from_str(&spec.title));
    if let Some(detail) = &spec.detail {
        alert.setInformativeText(&NSString::from_str(detail));
    }
    for answer in &spec.buttons {
        let button = alert.addButtonWithTitle(&NSString::from_str(answer.label()));
        // Set for every button: `AppKit` gives the first one Return by itself.
        let key = if answer.is_cancel() { ESCAPE } else { "" };
        button.setKeyEquivalent(&NSString::from_str(key));
        if answer.is_cancel() {
            alert.window().setInitialFirstResponder(Some(&button));
        }
    }
    alert
}

/// The index of the button a response code names. `AppKit` numbers them up from
/// `NSAlertFirstButtonReturn`; a code below that names none and becomes `usize::MAX`, past
/// every button, as a code above the last one is.
pub(crate) fn answered(response: NSModalResponse) -> usize {
    response
        .checked_sub(NSAlertFirstButtonReturn)
        .and_then(|index| usize::try_from(index).ok())
        .unwrap_or(usize::MAX)
}

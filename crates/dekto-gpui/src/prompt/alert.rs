//! An alert of Dekto's own, an `NSAlert`, for what GPUI's prompt cannot show (HUE-1): a
//! destructive button, a preferred one, and the keyboard focus on Cancel that Dekto's
//! "Quit Anyway" question needs (QUIT-2).
//!
//! This file decides which alerts those are, which button answers Return and Escape, and
//! where the keyboard focus starts. The keyboard can answer an alert by accident, since
//! Space presses the focused button, so these rules are kept apart from `AppKit`, where a
//! test can read them. [`macos`] builds and shows the alert.

pub(crate) mod macos;

use super::{Focus, PromptButton, Spec};

/// Whether `spec` asks for something GPUI's prompt cannot show.
pub(crate) fn is_needed(spec: &Spec) -> bool {
    let kind = |button: &PromptButton| {
        matches!(
            button,
            PromptButton::Preferred(_) | PromptButton::Destructive(_)
        )
    };
    spec.focus == Focus::Cancel || spec.buttons.iter().any(kind)
}

/// Which key answers a button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    Return,
    Escape,
    /// The key `AppKit` gives the button for its title, such as Command-D for "Don't
    /// Save", and never Return. Most titles have none.
    OfTitle,
}

/// The key of each button, in order. Escape is the cancel-style button's. Return is the
/// preferred one's; without one it is the first button's, as `AppKit` has it, unless that
/// button is cancel-style, whose one key is Escape, or destructive.
pub(crate) fn keys(buttons: &[PromptButton]) -> impl Iterator<Item = Key> {
    let answers_return = buttons
        .iter()
        .position(|button| matches!(button, PromptButton::Preferred(_)))
        .or_else(|| matches!(buttons.first(), Some(PromptButton::Other(_))).then_some(0));
    buttons.iter().enumerate().map(move |(index, button)| {
        if button.is_cancel() {
            Key::Escape
        } else if answers_return == Some(index) {
            Key::Return
        } else {
            Key::OfTitle
        }
    })
}

/// The button the keyboard focus starts on, or `None` to leave it to `AppKit`, which takes
/// Cancel when it is beside one other button.
///
/// It is where GPUI's prompt puts it, so an app that marks a button as preferred does not
/// move the focus. Only when that is a destructive button does it start on Cancel, or else
/// on the first button that is not destructive.
pub(crate) fn first_focus(spec: &Spec) -> Option<usize> {
    let cancel = || spec.buttons.iter().position(PromptButton::is_cancel);
    if spec.focus == Focus::Cancel {
        return cancel();
    }
    let is_destructive = |button: &PromptButton| matches!(button, PromptButton::Destructive(_));
    // GPUI's rule (`gpui_macos/src/window.rs:1744`), which leaves a first button to `AppKit`.
    let (usual, button) = spec
        .buttons
        .iter()
        .enumerate()
        .rev()
        .find(|(_, button)| !button.is_cancel())?;
    if is_destructive(button) {
        cancel().or_else(|| {
            spec.buttons
                .iter()
                .position(|button| !is_destructive(button))
        })
    } else {
        (usual > 0).then_some(usual)
    }
}

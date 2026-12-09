//! Assistive-technology requests from GPUI's action listeners.
//!
//! `SurfaceElement::paint` registers one listener per advertised action of every
//! published node, and each one runs [`accessibility_request`] with the platform's
//! data, decoded per request.
use super::Surface;
use crate::retained::a11y::{AccessibilityAction, ActionTarget};
use dekto_core::{
    NodeId,
    editing::{ByteOffset, EditCommand, EditEffect, Utf16Offset, utf8_to_utf16},
};
use gpui::{
    App, WeakEntity, Window,
    accesskit::{Action, ActionData},
};

/// Runs the platform request `action` with `data` on `node`, as a GPUI action
/// listener receives it. A `SetValue` that carries a string is a text set (see
/// [`set_text`]); any other combination Dekto does not handle is a no-op, as a stale
/// target is.
pub(crate) fn accessibility_request(
    surface: &WeakEntity<Surface>,
    node: ActionTarget,
    action: Action,
    data: Option<&ActionData>,
    window: &mut Window,
    cx: &mut App,
) {
    if let (Action::SetValue, Some(ActionData::Value(text)), ActionTarget::Node(id)) =
        (action, data, node)
    {
        set_text(surface, id, text, window, cx);
    } else if let Some(request) = AccessibilityAction::request(action, data) {
        accessibility_action(surface, node, request, window, cx);
    }
}

/// Replaces the whole text of `TextInput` `id` with `text`, as `NSTextField` applies a set
/// `AXValue`: one native edit, exactly a paste over a full selection. It is normalized
/// and bounded as a paste is (line breaks, `max_length_utf16`, `MAX_TEXT_BYTES` and the
/// tree's text budget refuse it whole), leaves the caret at the end, is its own undo
/// unit, and posts one `change_text` when it changes anything. The ranged replacement
/// also replaces a marked range, so the input's composition ends in the same edit and
/// the platform session is then discarded. A target `Renderer::text_settable` refuses
/// (not a live, shown, editable and enabled `TextInput`) is a no-op. The text comes from
/// the platform, never from JS, and is untrusted like a paste.
fn set_text(
    surface: &WeakEntity<Surface>,
    id: NodeId,
    text: &str,
    window: &mut Window,
    cx: &mut App,
) {
    let delivery = surface.update(cx, |surface, cx| {
        let tree = surface.tree(cx);
        let settable = surface.renderer.text_settable(tree, id).then(|| {
            let Some(edit) = tree.edit_state(id) else {
                unreachable!("a settable target is a live TextInput, which owns edit state");
            };
            utf8_to_utf16(edit.text(), ByteOffset(edit.text().len()))
        });
        if let Some(end) = settable {
            let composing = surface.session.owner() == Some(id);
            let command = EditCommand::Replace {
                range: Some(Utf16Offset(0)..end),
                text,
            };
            if let EditEffect::Changed { .. } = surface.edit_input(id, command, window, cx) {
                surface.renderer.a11y_text_set();
                window.notify_text_input_changed(&surface.focus_handle);
                // The edit cleared the mark; the platform must forget its session too.
                if composing {
                    surface.discard_composition(cx);
                }
            }
        }
        (
            surface.renderer.focus_events(),
            surface.core.read(cx).event.clone(),
        )
    });
    if let Ok((events, callback)) = delivery {
        for event in events {
            callback(event);
        }
    }
}

/// Runs an assistive-technology request for `node` from a GPUI action listener: the
/// renderer re-validates the target inside the surface lease, and the events it queued
/// are delivered after the lease ends, so a callback may re-enter the surface. Never
/// calls into JS synchronously; the event callback only posts to the JS queue.
pub(crate) fn accessibility_action(
    surface: &WeakEntity<Surface>,
    node: impl Into<ActionTarget>,
    action: AccessibilityAction,
    window: &mut Window,
    cx: &mut App,
) {
    let node = node.into();
    let delivery = surface.update(cx, |surface, cx| {
        let acted = surface.lease(cx, |renderer, core, _| {
            renderer.accessibility_action(&mut core.tree, node, action)
        });
        if acted {
            // Dekto focus reaches keys only while the surface holds GPUI focus. Blur
            // never touches GPUI focus, so keys keep reaching the surface.
            if action == AccessibilityAction::Focus && !surface.focus_handle.is_focused(window) {
                window.focus(&surface.focus_handle, cx);
            }
            // Moving focus can end a composition, as Tab does.
            surface.settle_composition(cx);
            cx.notify();
        }
        // A refused Stepper step (revision exhaustion) queues a diagnostic but draws no
        // frame, so deliver it now rather than at the next unrelated frame.
        surface.deliver_diagnostics(cx);
        (
            surface.renderer.focus_events(),
            surface.core.read(cx).event.clone(),
        )
    });
    if let Ok((events, callback)) = delivery {
        for event in events {
            callback(event);
        }
    }
}

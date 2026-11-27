//! The single GPUI element that draws a surface. It requests one window-filling layout
//! node from GPUI and lays out, paints and hit-tests the tree itself.
//!
//! Pointer input reaches JS only as a completed press, a `context_menu` request and
//! the events its native state changes post (`change_text`, `value_change`,
//! `slide_start`, `slide_end`):
//! moves, exits, wheel deltas and press-down change native hover, press, scroll,
//! input selection and slider value state and at most request a repaint. The cursor goes through GPUI's own per-hitbox cursor requests,
//! as `div` sets `mouse_cursor`: one hitbox covers the surface and each frame requests
//! the cursor the renderer resolved for the pointer. A divider band shows a resize
//! cursor; while a divider drag is held its cursor is requested window-wide instead,
//! so it stays over other content.
use super::paint::replay::Still;
use crate::application::Surface;
use gpui::{
    App, Bounds, Context, CursorStyle, DispatchPhase, Element, ElementId, ElementInputHandler,
    Entity, FileDropEvent, GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId,
    IntoElement, LayoutId, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, Render, ScrollEvent, Style, Styled, Window, canvas, relative,
    size,
};
use tansy_core::Cursor;

pub(crate) struct SurfaceElement {
    surface: Entity<Surface>,
    snapshot: Option<super::a11y::SharedSnapshot>,
}

impl SurfaceElement {
    pub(crate) fn new(
        surface: Entity<Surface>,
        snapshot: Option<super::a11y::SharedSnapshot>,
    ) -> Self {
        Self { surface, snapshot }
    }
}

/// GPUI's cursor for a protocol cursor.
fn cursor_style(cursor: Cursor) -> CursorStyle {
    match cursor {
        Cursor::Default => CursorStyle::Arrow,
        Cursor::Pointer => CursorStyle::PointingHand,
        Cursor::Text => CursorStyle::IBeam,
    }
}

impl Element for SurfaceElement {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let style = Style {
            size: size(relative(1.0).into(), relative(1.0).into()),
            ..Style::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.surface.update(cx, |surface, cx| {
            surface.arm_modal_timer(cx);
            let Surface { tree, renderer, .. } = surface;
            renderer.animation.begin_frame(cx);
            // Offsets move before layout, so this frame draws them, the owner's paint
            // moves the head to the content now under the still pointer and a reorder
            // drag finds its gap there.
            renderer.autoscroll_text(tree, cx);
            renderer.autoscroll_reorder(tree, cx);
            renderer.layout(tree, bounds, window);
            if window.is_a11y_active()
                && let Some(snapshot) = &self.snapshot
            {
                snapshot.build(tree, renderer, bounds, window.scale_factor());
            }
        });
        // GPUI resolves cursor requests against hitboxes, and only prepaint inserts them.
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one registration per input kind keeps every handler next to the state it changes"
    )]
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        // Listeners are cleared only when an active frame starts, so registering while
        // inactive would accumulate them; the published set was fixed in prepaint.
        let targets = self
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.take_targets(window.is_a11y_active()))
            .unwrap_or_default();
        let (cursor, divider, input) = self.surface.update(cx, |surface, cx| {
            let fill = surface.renderer.window_fill(surface.background);
            let Surface { tree, renderer, .. } = surface;
            renderer.paint(tree, fill, bounds, window, cx);
            if renderer.text_autoscrolling() || renderer.reorder_autoscrolling() {
                window.request_animation_frame();
            }
            renderer.layers.painted_blocking = renderer.layers.topmost_blocking;
            renderer.count_a11y_listeners(&targets);
            // The platform text handler exists only while a TextInput is focused. Its
            // element bounds are the field's content box; a field culled this frame
            // keeps its last box, or the surface's before it was ever recorded.
            let input = renderer.focused_input(tree).map(|id| {
                (
                    surface.focus_handle.clone(),
                    renderer.input_content_bounds(id).unwrap_or(bounds),
                )
            });
            let cursor = renderer.cursor();
            let divider = renderer.divider_cursor(tree);
            // Paint ends the frame and its rehover pass can lay out again, so this one
            // drain sees everything prepaint and paint measured.
            surface.deliver_frame_output(cx);
            surface.arm_tooltip_timer(cx);
            surface.arm_indicator_timer(cx);
            surface.arm_caret_timer(cx);
            // Modal show is produced by the first recorded frame. Deliver after the
            // frame and entity lease end, like range requests and apply-time events.
            let events = surface.renderer.focus_events();
            if !events.is_empty() {
                let callback = surface.event.clone();
                cx.defer(move |_| {
                    for event in events {
                        callback(event);
                    }
                });
            }
            (cursor, divider, input)
        });
        match divider {
            // A held drag keeps its cursor over other content and outside the window.
            Some(divider) if divider.held => window.set_window_cursor_style(divider.style),
            Some(divider) => window.set_cursor_style(divider.style, hitbox),
            None => window.set_cursor_style(cursor_style(cursor), hitbox),
        }
        if let Some((focus_handle, content)) = input {
            window.handle_input(
                &focus_handle,
                ElementInputHandler::new(content, self.surface.clone()),
                cx,
            );
        }
        let surface = self.surface.downgrade();
        for (platform, action, node) in targets.into_iter().flat_map(super::a11y::Target::listeners)
        {
            let surface = surface.clone();
            window.on_a11y_action(platform, action, move |data, window, cx| {
                // The data is the platform's, decoded per request: a SetValue that
                // carries no number is a no-op, as a stale target is.
                if let Some(request) = super::a11y::AccessibilityAction::request(action, data) {
                    crate::application::accessibility_action(&surface, node, request, window, cx);
                }
            });
        }
        // GPUI's scrollable `div` converts line deltas with the painting element's
        // `Window::line_height()`; this element pushes no text style, so it is GPUI's
        // default text line height, exactly what a `div` here would use.
        let line_height = window.line_height();
        window.on_mouse_event({
            let surface = surface.clone();
            move |event: &ScrollEvent, phase, _, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let delta = event.delta.pixel_delta(line_height);
                let _ = surface.update(cx, |surface, cx| {
                    // Wheel input never reaches JS; a moved offset only needs a repaint,
                    // whose frame also re-resolves hover under the pointer.
                    let hidden = surface.renderer.hide_tooltip(false);
                    surface.arm_stepper_timer(cx);
                    surface.arm_tooltip_timer(cx);
                    if hidden {
                        cx.notify();
                    }
                    if surface.renderer.scroll(event.position, delta) {
                        cx.notify();
                    }
                });
            }
        });
        window.on_mouse_event({
            let surface = surface.clone();
            move |event: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let mut effect = None;
                let delivery = surface.update(cx, |surface, cx| {
                    effect = surface.renderer.window_drag_moved(
                        event.position,
                        event.pressed_button == Some(MouseButton::Left),
                    );
                    // Tansy never starts a GPUI drag, so an active one is a file drag
                    // from another app. It owns the move: no hover, input, slider or
                    // selection drag sees it.
                    let external = cx.has_active_drag();
                    if external || surface.renderer.file_dragging() {
                        let Surface {
                            tree,
                            renderer,
                            clipboard,
                            ..
                        } = surface;
                        let repaint = if external {
                            // A file drag over the window ends any reorder gesture.
                            renderer.cancel_reorder();
                            renderer.cancel_selection_press();
                            // The packager's policy lives with the other host grants.
                            renderer.file_drag_moved(
                                tree,
                                event.position,
                                clipboard.policy.file_drops,
                            )
                        } else {
                            // GPUI dropped its drag without a drop or exit reaching us.
                            renderer.end_file_drag(tree)
                        };
                        if repaint {
                            cx.notify();
                        }
                        if external {
                            return (surface.renderer.focus_events(), surface.event.clone());
                        }
                    }
                    let Surface { tree, renderer, .. } = surface;
                    let hidden = renderer.tooltip_button_held(event.pressed_button.is_some());
                    let selection_changed = renderer.combobox_pointer_moved(tree, event.position);
                    let mut repaint =
                        renderer.pointer_moved(tree, event.position) || hidden || selection_changed;
                    repaint |= renderer.drag_split(
                        tree,
                        event.position,
                        event.pressed_button == Some(MouseButton::Left),
                    );
                    if renderer.reordering() {
                        // A reorder press claimed the gesture, so no input, slider or
                        // text drag is running.
                        repaint |= renderer.reorder_moved(
                            tree,
                            event.position,
                            event.pressed_button == Some(MouseButton::Left),
                        );
                        if matches!(
                            renderer.reorder.as_deref(),
                            Some(super::drag::ReorderSession::Dragging { .. })
                        ) {
                            renderer.cancel_selection_press();
                        }
                    } else if event.pressed_button == Some(MouseButton::Left) {
                        if renderer.drag_input(tree, event.position, window.text_system()) {
                            repaint = true;
                            window.invalidate_character_coordinates();
                        }
                        // A moved thumb needs a frame and no layout.
                        repaint |= renderer.drag_slider(tree, event.position);
                    }
                    repaint |= renderer.drag_text(
                        tree,
                        event.position,
                        event.pressed_button == Some(MouseButton::Left),
                    );
                    surface.arm_stepper_timer(cx);
                    surface.arm_tooltip_timer(cx);
                    if repaint {
                        cx.notify();
                    }
                    (surface.renderer.focus_events(), surface.event.clone())
                });
                if let Ok((events, callback)) = delivery {
                    for event in events {
                        callback(event);
                    }
                }
                // Outside the lease, while this drag event is the current one: AppKit's
                // move loop runs inside the call.
                if let Some(effect) = effect {
                    effect.perform(window, cx);
                }
            }
        });
        window.on_mouse_event({
            let surface = surface.clone();
            move |event: &FileDropEvent, phase, _, cx| {
                // Entering, moving and the drop arrive as mouse events; leaving the window
                // and the end of the platform session end the drag with nothing posted.
                if phase != DispatchPhase::Bubble
                    || !matches!(event, FileDropEvent::Exited | FileDropEvent::Ended)
                {
                    return;
                }
                let _ = surface.update(cx, |surface, cx| {
                    let Surface { tree, renderer, .. } = surface;
                    let mut repaint = renderer.end_file_drag(tree);
                    if matches!(event, FileDropEvent::Exited) {
                        repaint |= renderer.pointer_left(tree);
                    }
                    if repaint {
                        cx.notify();
                    }
                    surface.arm_stepper_timer(cx);
                    surface.arm_tooltip_timer(cx);
                });
            }
        });
        window.on_mouse_event({
            let surface = surface.clone();
            move |_: &MouseExitEvent, phase, _, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let _ = surface.update(cx, |surface, cx| {
                    let Surface { tree, renderer, .. } = surface;
                    if renderer.pointer_left(tree) {
                        cx.notify();
                    }
                    surface.arm_stepper_timer(cx);
                    surface.arm_tooltip_timer(cx);
                });
            }
        });
        window.on_mouse_event({
            let surface = surface.clone();
            move |event: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble {
                    let delivery = surface.update(cx, |surface, cx| {
                        // A real press means no file drag is over the window any more,
                        // even if its end never reached this surface.
                        let Surface { tree, renderer, .. } = surface;
                        renderer.end_file_drag(tree);
                        // Any press ends a reorder gesture: a secondary press cancels a
                        // drag, and a primary one means its release never arrived.
                        renderer.cancel_reorder();
                        surface.renderer.tooltip_press();
                        surface.arm_stepper_timer(cx);
                        surface.arm_tooltip_timer(cx);
                        cx.notify();
                        if matches!(event.button, MouseButton::Left | MouseButton::Right) {
                            surface.renderer.focus.last_input = super::focus::LastInput::Pointer;
                        }
                        surface.renderer.disarm_window_drag();
                        let primary = event.button == MouseButton::Left && !event.modifiers.control;
                        if let Some(consumed) = surface.renderer.consume_layer_press(event.position)
                        {
                            surface.renderer.cancel_selection_press();
                            if primary {
                                surface.renderer.clear_text_selection();
                            }
                            // As with a transient NSPopover, the press that closes it
                            // can go on to move the window (TL-0).
                            if primary && consumed == super::LayerPress::Dismissed {
                                let press = super::window_drag::Press::new(
                                    surface,
                                    window,
                                    event.click_count,
                                    true,
                                );
                                let Surface { tree, renderer, .. } = surface;
                                renderer.claim_window_drag(tree, event.position, press);
                            }
                            return (surface.renderer.focus_events(), surface.event.clone());
                        }
                        // A context-menu press (secondary, or Control + primary as
                        // macOS treats it) never presses, focuses or moves a caret.
                        if event.button == MouseButton::Right
                            || (event.button == MouseButton::Left && event.modifiers.control)
                        {
                            let Surface { tree, renderer, .. } = surface;
                            renderer.cancel_selection_press();
                            renderer.context_press(tree, event.position);
                            return (surface.renderer.focus_events(), surface.event.clone());
                        }
                        if event.button != MouseButton::Left {
                            surface.renderer.cancel_selection_press();
                            return (Vec::new(), surface.event.clone());
                        }
                        // Before every press step: a claim takes no press, focus,
                        // caret, selection or drag, and leaves a composition alone,
                        // as a click on AppKit's titlebar does.
                        let press = super::window_drag::Press::new(
                            surface,
                            window,
                            event.click_count,
                            false,
                        );
                        let Surface { tree, renderer, .. } = surface;
                        if renderer.claim_window_drag(tree, event.position, press) {
                            renderer.cancel_selection_press();
                            return (renderer.focus_events(), surface.event.clone());
                        }
                        // A press anywhere ends a composition before it moves focus or
                        // the caret. AppKit offers the click to the input context
                        // first, so the input method may already have committed it.
                        surface.commit_composition(cx);
                        let Surface { tree, renderer, .. } = surface;
                        // So does a date field's pending digit buffer; the early returns
                        // below still repaint the committed segment.
                        if renderer.press_date(tree) {
                            cx.notify();
                        }
                        // A divider drag focuses, presses, selects and arms nothing; a
                        // disclosure slot press only focuses its list and posts intent.
                        if renderer.press_divider(tree, event.position)
                            || renderer.press_disclosure(tree, event.position, event.modifiers.alt)
                        {
                            renderer.cancel_selection_press();
                            return (renderer.focus_events(), surface.event.clone());
                        }
                        let stepper = renderer.press_stepper(
                            tree,
                            event.position,
                            cx.background_executor().now(),
                        );
                        if stepper != super::stepper::StepperPress::None {
                            renderer.cancel_selection_press();
                            // A date field's text press focused the field and selected
                            // a segment; it still presses its pressable ancestors, so
                            // a `calendarOverlay` anchor opens on release. It starts no
                            // input caret, text selection, slider, list or reorder
                            // gesture: the field owns the pointer as a control does.
                            if stepper == super::stepper::StepperPress::DateText {
                                renderer.press(tree, event.position);
                            }
                            surface.arm_stepper_timer(cx);
                            surface.deliver_frame_output(cx);
                            cx.notify();
                            return (surface.renderer.focus_events(), surface.event.clone());
                        }
                        renderer.press(tree, event.position);
                        // Focus moved first, so a press focuses an input and places
                        // its caret in one gesture.
                        if renderer.press_input(
                            tree,
                            event.position,
                            event.modifiers.shift,
                            window.text_system(),
                        ) {
                            window.invalidate_character_coordinates();
                        }
                        renderer.press_text(
                            tree,
                            event.position,
                            event.click_count,
                            event.modifiers.shift,
                            window.text_system(),
                        );
                        // After focus moved, so `slide_start` follows the focus events.
                        renderer.press_slider(tree, event.position);
                        renderer.press_list_selection(
                            tree,
                            event.position,
                            event.modifiers,
                            event.click_count,
                        );
                        // Last, so an input, slider or text selection keeps its drag.
                        renderer.arm_reorder(tree, event.position);
                        // The press committed any pending date digits: disarm their wake.
                        surface.arm_date_timer(cx);
                        cx.notify();
                        (surface.renderer.focus_events(), surface.event.clone())
                    });
                    if let Ok((events, callback)) = delivery {
                        for event in events {
                            callback(event);
                        }
                    }
                }
            }
        });
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            let primary = event.button == MouseButton::Left;
            // A claimed press marked nothing, so the release below completes nothing.
            if let Ok(Some(effect)) = surface.update(cx, |surface, _| {
                surface.renderer.window_drag_released(primary)
            }) {
                effect.perform(window, cx);
            }
            // Only a file drop releases while GPUI holds a drag. The host div's
            // `ExternalPaths` listener owns it, whichever listener GPUI runs first, and
            // it completes no press.
            if cx.has_active_drag() {
                return;
            }
            // Resolve inside the lease, deliver after it ends: the callback may re-enter.
            let Ok((press, ended, callback)) = surface.update(cx, |surface, cx| {
                // A drag cancelled its press at its start, so this release completes
                // none; an armed press completes as usual.
                let dropped =
                    surface
                        .renderer
                        .reorder_released(&surface.tree, event.position, primary);
                surface.renderer.release_list_selection(
                    &mut surface.tree,
                    event.position,
                    primary && !dropped,
                );
                let (press, repaint) = surface.release(event.position, primary);
                surface.arm_stepper_timer(cx);
                if repaint || dropped {
                    cx.notify();
                }
                (
                    press,
                    surface.renderer.focus_events(),
                    surface.event.clone(),
                )
            }) else {
                return;
            };
            // A drag's `slide_end` precedes the press the same release completes, as a
            // pointer-up precedes its click.
            for event in ended {
                callback(event);
            }
            if let Some((event, callback)) = press {
                cx.stop_propagation();
                callback(event);
            }
        });
    }
}

impl super::Renderer {
    /// The palette this renderer paints with, for what the surface draws beside it.
    pub(crate) fn selection_colors(&self) -> &crate::selection_colors::SelectionColors {
        &self.selection_look.colors
    }
}

/// The frame a surface whose session stopped drew last, as the window's root view.
/// Drawing it again, whatever asked for it (a resize, the pointer entering the window, the
/// window becoming key), emits the same recording: it registers no listener, hitbox,
/// cursor, focus handle, input handler or accessibility node.
pub(crate) struct LastFrame {
    surface: Entity<Surface>,
    still: Still,
}

impl LastFrame {
    /// The frame `surface` has just drawn into `window`.
    pub(crate) fn of(surface: Entity<Surface>, window: &Window, cx: &mut App) -> Self {
        let bounds = Bounds::new(Point::default(), window.viewport_size());
        let still = surface.update(cx, |surface, _| {
            surface.renderer.still(&surface.tree, bounds)
        });
        Self { surface, still }
    }

    /// The surface that drew it.
    pub(crate) fn surface(&self) -> &Entity<Surface> {
        &self.surface
    }
}

impl Render for LastFrame {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame = cx.entity();
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                frame.update(cx, |Self { surface, still }, cx| {
                    surface.update(cx, |Surface { tree, renderer, .. }, cx| {
                        renderer.replay(still, tree, bounds, window, cx);
                    });
                });
            },
        )
        .size_full()
    }
}

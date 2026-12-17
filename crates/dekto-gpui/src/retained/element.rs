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
use super::text_handler::TextHandler;
use crate::application::Surface;
use dekto_core::Cursor;
use gpui::{
    App, Bounds, Context, CursorStyle, DispatchPhase, Element, ElementId, Entity, FileDropEvent,
    GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, IntoElement, LayoutId,
    MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    Render, ScrollEvent, Style, Styled, Window, canvas, relative, size,
};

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
            surface.lease(cx, |renderer, core, cx| {
                // Before anything this frame shapes text, so no line shapes with fonts the
                // session has replaced.
                renderer.use_fonts(&core.tree, &core.fonts);
                let tree = &mut core.tree;
                renderer.animation.begin_frame(cx);
                // Offsets move before layout, so this frame draws them, the owner's paint
                // moves the head to the content now under the still pointer and a
                // reorder drag finds its gap there.
                renderer.autoscroll_text(tree, cx);
                renderer.autoscroll_reorder(tree, cx);
                renderer.layout(tree, bounds, window);
                if window.is_a11y_active()
                    && let Some(snapshot) = &self.snapshot
                {
                    snapshot.build(tree, renderer, bounds, window.scale_factor());
                }
            });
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
            let Surface {
                core,
                renderer,
                focus_handle,
                ..
            } = surface;
            let (cursor, divider, input) = core.update(cx, |core, cx| {
                let tree = &mut core.tree;
                renderer.paint(tree, fill, bounds, window, cx);
                renderer.post_at_end_changes(tree, &mut core.told_ends);
                if renderer.post_layout_changes(tree, &mut core.told_frames) {
                    window.request_animation_frame();
                }
                if renderer.text_autoscrolling() || renderer.reorder_autoscrolling() {
                    window.request_animation_frame();
                }
                renderer.layers.painted_blocking = renderer.layers.topmost_blocking;
                renderer.count_a11y_listeners(&targets);
                // The platform text handler exists only while a TextInput is focused.
                let input = renderer
                    .platform_text(tree, bounds)
                    .map(|text| (focus_handle.clone(), text));
                (renderer.cursor(), renderer.divider_cursor(tree), input)
            });
            let wash = surface.page_wash(cx);
            surface
                .titlebar_wash
                .follow(wash, cx.weak_entity(), window, cx);
            if surface.renderer.sheet_fades(cx) {
                surface
                    .titlebar_wash
                    .next_frame(cx.weak_entity(), window, cx);
            } else {
                surface.titlebar_wash.rest();
            }
            // Paint ends the frame and its rehover pass can lay out again, so this one
            // drain sees everything prepaint and paint measured.
            surface.deliver_frame_output(cx);
            surface.arm_tooltip_timer(cx);
            surface.arm_indicator_timer(cx);
            surface.arm_caret_timer(cx);
            // Modal show is produced by the first recorded frame. Deliver after the
            // frame and entity lease end, like range requests and apply-time events.
            surface.deliver_deferred(cx);
            (cursor, divider, input)
        });
        match divider {
            // A held drag keeps its cursor over other content and outside the window.
            Some(divider) if divider.held => window.set_window_cursor_style(divider.style),
            Some(divider) => window.set_cursor_style(divider.style, hitbox),
            None => window.set_cursor_style(cursor_style(cursor), hitbox),
        }
        if let Some((focus_handle, text)) = input {
            window.handle_input(
                &focus_handle,
                TextHandler::of_surface(text, self.surface.clone()),
                cx,
            );
        }
        let surface = self.surface.downgrade();
        for (platform, action, node) in targets.into_iter().flat_map(super::a11y::Target::listeners)
        {
            let surface = surface.clone();
            window.on_a11y_action(platform, action, move |data, window, cx| {
                crate::application::accessibility_request(&surface, node, action, data, window, cx);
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
                    surface.arm_pointer_timers(cx);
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
                    // Dekto never starts a GPUI drag, so an active one is a file drag
                    // from another app. It owns the move: no hover, input, slider or
                    // selection drag sees it.
                    let external = cx.has_active_drag();
                    if external || surface.renderer.file_dragging() {
                        let core = surface.core.read(cx);
                        let renderer = &mut surface.renderer;
                        let repaint = if external {
                            // A file drag over the window ends any reorder gesture; its
                            // first move ends the other claims and a list-selection press.
                            renderer.cancel_reorder();
                            // The packager's policy lives with the other host grants.
                            renderer.file_drag_moved(
                                &core.tree,
                                event.position,
                                core.clipboard.policy.file_drops,
                            )
                        } else {
                            // GPUI dropped its drag without a drop or exit reaching us.
                            renderer.end_file_drag(&core.tree)
                        };
                        let callback = core.event.clone();
                        if repaint {
                            cx.notify();
                        }
                        if external {
                            return (surface.renderer.focus_events(), callback);
                        }
                    }
                    let pressed = event.pressed_button;
                    let (repaint, moved) = surface.lease(cx, |renderer, core, _| {
                        let tree = &mut core.tree;
                        let hidden = renderer.tooltip_button_held(pressed.is_some());
                        let selection_changed =
                            renderer.combobox_pointer_moved(tree, event.position);
                        let repaint = renderer.pointer_moved(tree, event.position)
                            || hidden
                            || selection_changed;
                        let moved = renderer.move_claim(
                            tree,
                            event.position,
                            pressed == Some(MouseButton::Left),
                            window.text_system(),
                        );
                        (repaint, moved)
                    });
                    let mut repaint = repaint;
                    if moved.caret_moved {
                        window.invalidate_character_coordinates();
                    }
                    repaint |= moved.repaint;
                    surface.arm_pointer_timers(cx);
                    if repaint {
                        cx.notify();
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
                    let tree = surface.tree(cx);
                    let renderer = &mut surface.renderer;
                    let mut repaint = renderer.end_file_drag(tree);
                    if matches!(event, FileDropEvent::Exited) {
                        repaint |= renderer.pointer_left(tree);
                    }
                    if repaint {
                        cx.notify();
                    }
                    surface.arm_pointer_timers(cx);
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
                    if surface.renderer.pointer_left(surface.tree(cx)) {
                        cx.notify();
                    }
                    surface.arm_pointer_timers(cx);
                });
            }
        });
        window.on_mouse_event({
            let surface = surface.clone();
            move |event: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let delivery = surface.update(cx, |surface, cx| {
                    let events = surface.press_down(event, window, cx);
                    (events, surface.core.read(cx).event.clone())
                });
                if let Ok((events, callback)) = delivery {
                    for event in events {
                        callback(event);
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
                let dropped = surface.lease(cx, |renderer, core, _| {
                    let dropped = renderer.reorder_released(&core.tree, event.position, primary);
                    renderer.release_list_selection(
                        &mut core.tree,
                        event.position,
                        primary && !dropped,
                    );
                    dropped
                });
                let (press, repaint) = surface.release(event.position, primary, cx);
                surface.arm_stepper_timer(cx);
                if repaint || dropped {
                    cx.notify();
                }
                (
                    press,
                    surface.renderer.focus_events(),
                    surface.core.read(cx).event.clone(),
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

    /// The system colours this renderer resolves by, for what the surface draws beside it.
    pub(crate) fn system_colors(&self) -> &crate::system_colors::SystemColors {
        &self.system_colors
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
        let still = surface.update(cx, |surface, cx| {
            surface.renderer.still(surface.tree(cx), bounds)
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
                    surface.update(cx, |surface, cx| {
                        surface.lease(cx, |renderer, core, cx| {
                            renderer.replay(still, &core.tree, bounds, window, cx);
                        });
                    });
                });
            },
        )
        .size_full()
    }
}

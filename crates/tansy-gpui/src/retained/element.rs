//! The single GPUI element that draws a surface. It requests one window-filling layout
//! node from GPUI and lays out, paints and hit-tests the tree itself.
//!
//! Pointer input never reaches JS except as a completed press: moves, exits, wheel
//! deltas and press-down change native hover, press and scroll state and at most
//! request a repaint. The cursor goes through GPUI's own per-hitbox cursor requests,
//! as `div` sets `mouse_cursor`: one hitbox covers the surface and each frame requests
//! the cursor the renderer resolved for the pointer.
use crate::application::Surface;
use gpui::{
    App, Bounds, CursorStyle, DispatchPhase, Element, ElementId, Entity, GlobalElementId, Hitbox,
    HitboxBehavior, InspectorElementId, LayoutId, MouseButton, MouseDownEvent, MouseExitEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, ScrollEvent, Style, Window, relative, size,
};
use tansy_core::Cursor;

pub(crate) struct SurfaceElement {
    surface: Entity<Surface>,
}

impl SurfaceElement {
    pub(crate) fn new(surface: Entity<Surface>) -> Self {
        Self { surface }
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
            window.set_focus_handle(&surface.focus_handle, cx);
            let Surface { tree, renderer, .. } = surface;
            renderer.layout(tree, bounds, window);
        });
        // GPUI resolves cursor requests against hitboxes, and only prepaint inserts them.
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    // One registration per input kind keeps every handler next to the state it changes.
    #[allow(clippy::too_many_lines)]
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
        let cursor = self.surface.update(cx, |surface, cx| {
            let fill = crate::style::color(surface.background);
            let Surface { tree, renderer, .. } = surface;
            renderer.paint(tree, fill, bounds, window, cx);
            renderer.cursor()
        });
        window.set_cursor_style(cursor_style(cursor), hitbox);
        let surface = self.surface.downgrade();
        // GPUI's scrollable `div` converts line deltas with the painting element's
        // `Window::line_height()`; this element pushes no text style, so it is GPUI's
        // default text line height, exactly what a `div` here would use.
        let line_height = window.line_height();
        for down in [true, false] {
            let surface = self.surface.downgrade();
            let listener = move |keystroke: &gpui::Keystroke, repeat: bool, cx: &mut App| {
                let delivery = surface.update(cx, |surface, cx| {
                    let modifiers = keystroke.modifiers;
                    surface.renderer.key(
                        &surface.tree,
                        &keystroke.key,
                        tansy_core::Modifiers {
                            control: modifiers.control,
                            alt: modifiers.alt,
                            shift: modifiers.shift,
                            platform: modifiers.platform,
                            function: modifiers.function,
                        },
                        down,
                        repeat,
                    );
                    cx.notify();
                    (surface.renderer.focus_events(), surface.event.clone())
                });
                if let Ok((events, callback)) = delivery {
                    for event in events {
                        callback(event);
                    }
                }
            };
            if down {
                window.on_key_event(move |event: &gpui::KeyDownEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble {
                        listener(&event.keystroke, event.is_held, cx);
                    }
                });
            } else {
                window.on_key_event(move |event: &gpui::KeyUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble {
                        listener(&event.keystroke, false, cx);
                    }
                });
            }
        }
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
                    if surface.renderer.scroll(event.position, delta) {
                        cx.notify();
                    }
                });
            }
        });
        window.on_mouse_event({
            let surface = surface.clone();
            move |event: &MouseMoveEvent, phase, _, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let _ = surface.update(cx, |surface, cx| {
                    let Surface { tree, renderer, .. } = surface;
                    if renderer.pointer_moved(tree, event.position) {
                        cx.notify();
                    }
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
                });
            }
        });
        window.on_mouse_event({
            let surface = surface.clone();
            move |event: &MouseDownEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                    let delivery = surface.update(cx, |surface, cx| {
                        surface.renderer.press(&surface.tree, event.position);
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
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            let primary = event.button == MouseButton::Left;
            // Resolve inside the lease, deliver after it ends: the callback may re-enter.
            let press = surface
                .update(cx, |surface, cx| {
                    let (press, repaint) = surface.release(event.position, primary);
                    if repaint {
                        cx.notify();
                    }
                    press
                })
                .ok()
                .flatten();
            if let Some((event, callback)) = press {
                cx.stop_propagation();
                callback(event);
            }
        });
    }
}

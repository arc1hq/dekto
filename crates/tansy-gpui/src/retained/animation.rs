//! Surface-local native loops. No clock, allocation or frame demand while idle.
use gpui::{App, Bounds, Hsla, Path, PathBuilder, Pixels, Window, point, px};
use std::{collections::HashMap, time::Instant};
use tansy_core::{Color, Kind, NodeId, NodeKind, NodeRef};

enum Running {
    Loop { color: Hsla },
}

#[derive(Default)]
pub(super) struct Animations {
    running: HashMap<NodeId, Running>,
    epoch: Option<Instant>,
    frame_time: Option<Instant>,
    painted: bool,
    reduce_motion: bool,
}

impl Animations {
    pub(super) fn has_frame(&self) -> bool {
        self.frame_time.is_some()
    }

    pub(super) fn refresh(&mut self, node: NodeRef<'_>) {
        if let NodeKind::Element(Kind::ActivityIndicator(indicator)) = node.kind() {
            if indicator.animating {
                self.running
                    .entry(node.id())
                    .or_insert_with(|| Running::Loop {
                        color: crate::style::color(indicator.color()),
                    });
            } else {
                self.remove(node.id());
            }
        }
    }

    pub(super) fn remove(&mut self, id: NodeId) {
        self.running.remove(&id);
    }

    pub(super) fn set_color(&mut self, id: NodeId, color: Color) {
        // Restyles of every node pass through here; skip hashing while nothing runs.
        if self.running.is_empty() {
            return;
        }
        if let Some(Running::Loop { color: current }) = self.running.get_mut(&id) {
            *current = crate::style::color(color);
        }
    }

    /// Called immediately before layout, once even if rehover lays out a second time.
    pub(super) fn begin_frame(&mut self, cx: &App) {
        if self.running.is_empty() {
            self.frame_time = None;
            return;
        }
        let now = cx.background_executor().now();
        self.epoch.get_or_insert(now);
        self.frame_time = Some(now);
        self.reduce_motion = cx.reduce_motion();
    }

    pub(super) fn clear_painted(&mut self) {
        self.painted = false;
    }

    pub(super) fn request_frame(&self, window: &Window, cx: &App) {
        if self.painted && !cx.reduce_motion() {
            window.request_animation_frame();
        }
    }

    pub(super) fn path(
        &mut self,
        id: NodeId,
        content: Bounds<Pixels>,
        opacity: f32,
    ) -> Option<(Path<Pixels>, Hsla)> {
        let Running::Loop { color } = self.running.get(&id)?;
        let diameter = f32::from(content.size.width.min(content.size.height));
        let stroke = (diameter / 10.0).max(2.0);
        let radius = (diameter - stroke) / 2.0;
        if radius <= 0.0 || opacity <= 0.0 || color.is_transparent() {
            return None;
        }
        let angle = if self.reduce_motion {
            0.0
        } else {
            let (Some(now), Some(epoch)) = (self.frame_time, self.epoch) else {
                unreachable!("prepaint initializes the clock before recording active loops");
            };
            let phase = crate::style::number(now.duration_since(epoch).as_secs_f64().fract());
            phase * std::f32::consts::TAU
        };
        let center = content.center();
        let at = |angle: f32| center + point(px(radius * angle.cos()), px(radius * angle.sin()));
        let mut builder = PathBuilder::stroke(px(stroke));
        builder.move_to(at(angle));
        builder.arc_to(
            point(px(radius), px(radius)),
            px(0.0),
            true,
            true,
            at(angle + 1.5 * std::f32::consts::PI),
        );
        // All geometry is finite and bounded by the validated layout. A tessellation
        // failure draws nothing and must not keep a window spinning without a path.
        let path = match builder.build() {
            Ok(path) => path,
            Err(error) => {
                eprintln!("ActivityIndicator path tessellation failed: {error}");
                return None;
            }
        };
        self.painted = true;
        Some((path, color.opacity(opacity)))
    }
}

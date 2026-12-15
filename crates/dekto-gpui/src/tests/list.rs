//! Native list realization and geometry, independently of React mounting.
use super::{fixtures::*, support::TestWindow, *};
use dekto_core::{Color, ItemExtent, ListAxis, ListConfig, Overscan, Patch, PropsPatch};

pub(super) const LIST: u64 = 65_536;

pub(super) const FIRST: u64 = 65_537;

pub(super) fn config(
    axis: ListAxis,
    extent: f64,
    overscan: Option<f64>,
) -> Result<Box<ListConfig>, Box<dyn Error>> {
    Ok(Box::new(ListConfig {
        outline: false,
        row_metadata: dekto_core::ListMetadata::default(),
        reorder: false,
        selection: None,
        windowed: false,
        axis,
        extent: dekto_core::ListExtent::Fixed(ItemExtent::new(extent)?),
        overscan: overscan.map(Overscan::new).transpose()?,
        stick_to_end: false,
    }))
}

fn rows(count: u64, axis: ListAxis, overscan: Option<f64>) -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = vec![
        view(
            LIST,
            Props {
                list: Some(config(axis, 20.0, overscan)?),
                style: Style {
                    width: Some(points(200.0)),
                    height: Some(points(100.0)),
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            },
        ),
        append(0, LIST),
    ];
    for index in 0..count {
        ops.extend([
            view(
                FIRST + index,
                Props {
                    press: true,
                    focusable: true.into(),
                    ..Props::default()
                },
            ),
            append(LIST, FIRST + index),
        ]);
    }
    Ok(ops)
}

pub(super) fn wheel(cx: &mut gpui::VisualTestContext, distance: f32, horizontal: bool) {
    let delta = if horizontal {
        point(px(-distance), px(0.0))
    } else {
        point(px(0.0), px(-distance))
    };
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(50.0), px(50.0)),
        delta: gpui::ScrollDelta::Pixels(delta),
        ..Default::default()
    });
}

/// Applies one native Tab and draws its frame; returns the nodes that gained focus.
fn tab(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>) -> Vec<NodeId> {
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.lease(cx, |renderer, core, _| {
                renderer.key(
                    &mut core.tree,
                    "tab",
                    dekto_core::Modifiers::default(),
                    true,
                    false,
                )
            });
            cx.notify();
            surface
                .renderer
                .focus_events()
                .into_iter()
                .filter(|event| event.kind == EventKind::Focus)
                .map(|event| event.node)
                .collect()
        })
    })
}

fn list_offset(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
) -> gpui::Point<gpui::Pixels> {
    cx.update(|_, cx| entity.read(cx).renderer.scroll_offset(id(LIST)))
        .expect("test list scrolls")
}

fn anchored_offset(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>) -> f64 {
    cx.update(|_, cx| entity.read(cx).renderer.logical_scroll_offset(id(LIST)))
        .map_or(f64::NAN, |offset| offset.y)
}

/// Offsets in these tests are exact binary fractions, so equality is bitwise.
fn assert_offset(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>, expected: f64) {
    assert_eq!(
        anchored_offset(cx, entity).to_bits(),
        expected.to_bits(),
        "offset {} != {expected}",
        anchored_offset(cx, entity)
    );
}

fn top(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>, node: u64) -> Option<f32> {
    painted(cx, entity, id(node)).map(|bounds| f32::from(bounds.top()))
}

fn list_style() -> Style {
    sized(200.0, 100.0)
}

/// Creates `count` rows from node `first` and inserts them before `before`.
fn insert_rows(first: u64, count: u64, before: u64) -> Vec<Op> {
    (first..first + count)
        .flat_map(|node| {
            [
                view(node, Props::default()),
                Op::Insert {
                    parent: id(LIST),
                    child: id(node),
                    before: id(before),
                },
            ]
        })
        .collect()
}

fn remove(node: u64) -> Op {
    Op::Remove {
        parent: id(LIST),
        child: id(node),
    }
}

pub(super) fn estimated_commit(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    ops: Vec<Op>,
    estimate: f64,
) -> TestResult {
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| -> TestResult {
            let mut remaining = ops;
            while !remaining.is_empty() {
                let tail = remaining.split_off(remaining.len().min(90_000));
                surface.apply(batch(remaining), cx)?;
                remaining = tail;
            }
            surface.renderer.estimate_list(id(LIST), estimate);
            cx.notify();
            Ok(())
        })
    })?;
    cx.run_until_parked();
    Ok(())
}

pub(super) fn measured_text_rows() -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = rows(100, ListAxis::Vertical, Some(0.0))?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node != id(LIST)
        {
            props.style.min_height = Some(points(40.0));
        }
    }
    ops.extend([
        text(90_000, Props::default()),
        raw(90_001, "short"),
        append(90_000, 90_001),
        append(FIRST, 90_000),
    ]);
    Ok(ops)
}

fn tiny_measured_rows(count: u64, extent: f64) -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = rows(count, ListAxis::Vertical, Some(0.0))?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node != id(LIST)
        {
            props.style.height = Some(points(extent));
        }
    }
    Ok(ops)
}

fn settle(cx: &mut gpui::VisualTestContext) {
    for _ in 0..16 {
        if cx.update(gpui::Window::simulate_next_frame) == 0 {
            return;
        }
        cx.run_until_parked();
    }
}

fn measured_config(
    axis: ListAxis,
    extent: f64,
    overscan: f64,
) -> Result<Box<ListConfig>, Box<dyn Error>> {
    Ok(Box::new(ListConfig {
        outline: false,
        row_metadata: dekto_core::ListMetadata::default(),
        reorder: false,
        selection: None,
        windowed: false,
        axis,
        extent: dekto_core::ListExtent::Estimated(dekto_core::EstimatedItemExtent::new(extent)?),
        overscan: Some(Overscan::new(overscan)?),
        stick_to_end: false,
    }))
}

// Wire semantics are unchanged; only the cold native patch representation is boxed.
fn boxed_list_patch(
    update: Patch<Box<dekto_core::ListConfig>>,
) -> Option<Box<Patch<dekto_core::ListConfig>>> {
    match update {
        Patch::Keep => None,
        Patch::Reset => Some(Box::new(Patch::Reset)),
        Patch::Set(config) => Some(Box::new(Patch::Set(*config))),
    }
}

/// 100 rows of 50 by 35 points in a wire-declared estimated list (estimate 20, no
/// overscan), measured at the start and then wheeled 1000 points down in one event,
/// so the rows the wheel skipped over still hold the estimate.
fn wheeled_wire_estimated_list(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
) -> TestResult {
    let mut ops = rows(100, ListAxis::Vertical, Some(0.0))?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
        {
            if *node == id(LIST) {
                props.list = Some(measured_config(ListAxis::Vertical, 20.0, 0.0)?);
            } else {
                props.style.height = Some(points(35.0));
                props.style.width = Some(points(50.0));
            }
        }
    }
    commit(cx, entity, ops)?;
    settle(cx);
    wheel(cx, 1000.0, false);
    settle(cx);
    Ok(())
}

/// Every drawn row of the 100-row fixture with its top edge.
fn drawn_rows(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>) -> Vec<(u64, f32)> {
    (FIRST..FIRST + 100)
        .filter_map(|row| top(cx, entity, row).map(|top| (row, top)))
        .collect()
}

mod realisation;

mod precision;

mod anchoring;

mod measured;

mod reveal;

mod images;

mod modes;

mod links;

mod windowed;

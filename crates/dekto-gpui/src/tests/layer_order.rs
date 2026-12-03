//! Root layer paint and hit order (LAYER-ORDER): a root's ordinary children paint in
//! child order, then its layers in child order, wherever they sit among the root's
//! children, and a frame derives none of that from the root's children.
use super::{fixtures::*, *};
use crate::headless::Headless;
use dekto_core::{
    Color, Finite, Layer, ModalLayer, PopoverAlign, PopoverAnchor, PopoverInitialFocus,
    PopoverLayer, PopoverNavigation, PopoverSide, PropsPatch, SheetLayer,
};

const ROOT: u64 = 0;

// Core requires each created ID above every earlier one, so these follow creation order.
const OTHER: u64 = 65_536;

const OTHER_BUTTON: u64 = 65_537;

const LAYER: u64 = 65_538;

const LAYER_BUTTON: u64 = 65_539;

const PAGE: u64 = 65_540;

const LATE_PAGE: u64 = 65_541;

const EXTRA: u64 = 65_542;

const EXTRA_TEXT: u64 = 65_543;

const RED: [u8; 4] = [255, 0, 0, 255];

const BLUE: [u8; 4] = [0, 0, 255, 255];

const GREEN: [u8; 4] = [0, 255, 0, 255];

const YELLOW: [u8; 4] = [255, 255, 0, 255];

#[derive(Clone, Copy, Debug)]
enum Kind {
    Modal,
    Popover,
    Sheet,
}

impl Kind {
    const ALL: [Self; 3] = [Self::Modal, Self::Popover, Self::Sheet];

    fn layer(self) -> Result<Layer, Box<dyn Error>> {
        Ok(match self {
            Self::Modal => Layer::Modal(ModalLayer::default()),
            Self::Popover => Layer::Popover(PopoverLayer {
                anchor: PopoverAnchor::Point([Finite::new(0.0)?; 2]),
                side: PopoverSide::Bottom,
                align: PopoverAlign::Start,
                offset: NonNegative::ZERO,
                match_width: false,
                navigation: PopoverNavigation::Tab,
                initial_focus: PopoverInitialFocus::First,
            }),
            Self::Sheet => Layer::Sheet(SheetLayer { open: true }),
        })
    }

    /// A point inside the layer's 200 by 100 box: a modal fills the window, a popover
    /// hangs from its point anchor at the origin, and a sheet is centred.
    fn inside(self) -> (f32, f32) {
        match self {
            Self::Modal | Self::Popover => (50.0, 50.0),
            Self::Sheet => (320.0, 240.0),
        }
    }
}

fn layer_props(kind: Kind, color: [u8; 4]) -> Result<Props, Box<dyn Error>> {
    Ok(Props {
        view: kind.layer()?.into(),
        style: Style {
            background: Some(Color::from(color)),
            ..sized(200.0, 100.0)
        }
        .into(),
        ..Props::default()
    })
}

/// A full-window pressable page filled `color`.
fn page(node: u64, color: [u8; 4]) -> Op {
    view(
        node,
        pressable(Style {
            background: Some(Color::from(color)),
            ..sized(640.0, 480.0)
        }),
    )
}

/// Layer `node` of `kind` filled `color`, holding a 200 by 100 pressable button.
fn layer_ops(
    node: u64,
    button: u64,
    kind: Kind,
    color: [u8; 4],
) -> Result<Vec<Op>, Box<dyn Error>> {
    Ok(vec![
        view(node, layer_props(kind, color)?),
        view(button, pressable(sized(200.0, 100.0))),
        append(node, button),
    ])
}

fn insert(parent: u64, child: u64, before: u64) -> Op {
    Op::Insert {
        parent: id(parent),
        child: id(child),
        before: id(before),
    }
}

fn remove(parent: u64, child: u64) -> Op {
    Op::Remove {
        parent: id(parent),
        child: id(child),
    }
}

fn patch(node: u64, props: PropsPatch) -> Op {
    Op::Patch {
        id: id(node),
        props,
    }
}

/// Applies `ops`, lets any layer entry they start finish and draws a frame.
fn apply(native: &mut Headless, ops: Vec<Op>) -> TestResult {
    native.handle().submit(batch(ops))?;
    native.apply_next()?;
    native.advance_clock(400);
    native.render_pass();
    Ok(())
}

/// Insertion indices, in the latest scene, of the first solid fill of each colour;
/// `None` for a colour that was not drawn.
fn fill_order(native: &mut Headless, colors: &[[u8; 4]]) -> Vec<Option<usize>> {
    let quads = native.read_window(gpui::Window::painted_quads);
    colors
        .iter()
        .map(|&color| {
            let expected = crate::style::color(Color::from(color));
            quads
                .iter()
                .position(|quad| quad.background.as_solid() == Some(expected))
        })
        .collect()
}

/// Asserts the fills of `colors` were drawn, each above the one before it.
fn assert_paints_in_order(native: &mut Headless, colors: &[[u8; 4]]) -> TestResult {
    let order = fill_order(native, colors);
    let drawn: Vec<usize> = order
        .iter()
        .map(|index| index.ok_or("a fill was not drawn"))
        .collect::<Result<_, _>>()?;
    assert!(
        drawn.windows(2).all(|pair| pair.first() < pair.get(1)),
        "fills {colors:?} drew at {drawn:?}"
    );
    Ok(())
}

fn presses(native: &mut Headless, position: (f32, f32)) -> Vec<NodeId> {
    native.take_events();
    native.press_down(position);
    native.release(position);
    native
        .take_events()
        .into_iter()
        .filter(|event| event.kind == EventKind::Press)
        .map(|event| event.node)
        .collect()
}

#[test]
fn a_layer_declared_before_an_ordinary_child_paints_and_hits_above_it() -> TestResult {
    for kind in Kind::ALL {
        for with_other_popover in [false, true] {
            let mut native = Headless::new()?;
            let mut ops = Vec::new();
            if with_other_popover {
                // An earlier layer elsewhere: below the layer under test, which stays
                // the topmost blocking one.
                ops.extend(layer_ops(OTHER, OTHER_BUTTON, Kind::Popover, GREEN)?);
                ops.push(append(ROOT, OTHER));
            }
            ops.extend(layer_ops(LAYER, LAYER_BUTTON, kind, BLUE)?);
            ops.extend([append(ROOT, LAYER), page(PAGE, RED), append(ROOT, PAGE)]);
            apply(&mut native, ops)?;
            if with_other_popover {
                assert_paints_in_order(&mut native, &[RED, GREEN, BLUE])?;
            } else {
                assert_paints_in_order(&mut native, &[RED, BLUE])?;
            }
            assert_eq!(
                presses(&mut native, kind.inside()),
                vec![id(LAYER_BUTTON)],
                "{kind:?}, other popover {with_other_popover}"
            );
        }
    }
    Ok(())
}

#[test]
fn later_layers_paint_and_hit_above_earlier_ones_of_any_kind() -> TestResult {
    for lower in Kind::ALL {
        for upper in Kind::ALL {
            let mut native = Headless::new()?;
            let mut ops = layer_ops(OTHER, OTHER_BUTTON, lower, GREEN)?;
            ops.extend(layer_ops(LAYER, LAYER_BUTTON, upper, BLUE)?);
            ops.extend([page(PAGE, RED), page(LATE_PAGE, YELLOW)]);
            ops.extend([OTHER, PAGE, LAYER, LATE_PAGE].map(|child| append(ROOT, child)));
            apply(&mut native, ops)?;
            assert_paints_in_order(&mut native, &[RED, YELLOW, GREEN, BLUE])?;
            assert_eq!(
                presses(&mut native, upper.inside()),
                vec![id(LAYER_BUTTON)],
                "{lower:?} below {upper:?}"
            );
        }
    }
    Ok(())
}

/// A page whose layer is the first root child, before two ordinary pages.
fn layered_page(kind: Kind) -> Result<Headless, Box<dyn Error>> {
    let mut native = Headless::new()?;
    let mut ops = layer_ops(LAYER, LAYER_BUTTON, kind, BLUE)?;
    ops.extend([append(ROOT, LAYER), page(PAGE, RED), append(ROOT, PAGE)]);
    apply(&mut native, ops)?;
    Ok(native)
}

#[test]
fn root_child_insert_remove_and_reorder_rederive_the_layer_order() -> TestResult {
    for kind in Kind::ALL {
        let mut native = layered_page(kind)?;
        // Insert an ordinary child before the layer and append another after it.
        apply(
            &mut native,
            vec![
                page(LATE_PAGE, YELLOW),
                insert(ROOT, LATE_PAGE, LAYER),
                view(EXTRA, styled(sized(10.0, 10.0))),
                append(ROOT, EXTRA),
            ],
        )?;
        assert_paints_in_order(&mut native, &[YELLOW, RED, BLUE])?;
        assert_eq!(presses(&mut native, kind.inside()), vec![id(LAYER_BUTTON)]);
        // Move the layer to the end, then back to the front.
        apply(&mut native, vec![remove(ROOT, LAYER), append(ROOT, LAYER)])?;
        assert_paints_in_order(&mut native, &[YELLOW, RED, BLUE])?;
        apply(
            &mut native,
            vec![remove(ROOT, LAYER), insert(ROOT, LAYER, LATE_PAGE)],
        )?;
        assert_paints_in_order(&mut native, &[YELLOW, RED, BLUE])?;
        assert_eq!(presses(&mut native, kind.inside()), vec![id(LAYER_BUTTON)]);
        // Reorder the ordinary children around the layer: their own order changes.
        apply(
            &mut native,
            vec![remove(ROOT, PAGE), insert(ROOT, PAGE, LATE_PAGE)],
        )?;
        assert_paints_in_order(&mut native, &[RED, YELLOW, BLUE])?;
        // Remove ordinary children, then the layer itself.
        apply(&mut native, vec![remove(ROOT, EXTRA), remove(ROOT, PAGE)])?;
        assert_paints_in_order(&mut native, &[YELLOW, BLUE])?;
        apply(&mut native, vec![remove(ROOT, LAYER)])?;
        assert_eq!(fill_order(&mut native, &[BLUE]), vec![None]);
        assert_eq!(presses(&mut native, (50.0, 50.0)), vec![id(LATE_PAGE)]);
    }
    Ok(())
}

#[test]
fn layer_open_close_hide_and_declaration_changes_rederive_the_layer_order() -> TestResult {
    let hidden = |value: bool| PropsPatch {
        hidden: dekto_core::Patch::Set(value),
        ..PropsPatch::default()
    };
    let declare = |layer: Option<Layer>| PropsPatch {
        view: layer
            .map_or(dekto_core::Patch::Reset, dekto_core::Patch::Set)
            .into(),
        ..PropsPatch::default()
    };
    for kind in Kind::ALL {
        let mut native = layered_page(kind)?;
        // Hidden, it paints nothing; shown again it is back above the later page.
        apply(&mut native, vec![patch(LAYER, hidden(true))])?;
        assert_eq!(fill_order(&mut native, &[BLUE]), vec![None]);
        assert_eq!(presses(&mut native, kind.inside()), vec![id(PAGE)]);
        apply(&mut native, vec![patch(LAYER, hidden(false))])?;
        assert_paints_in_order(&mut native, &[RED, BLUE])?;
        assert_eq!(presses(&mut native, kind.inside()), vec![id(LAYER_BUTTON)]);
        // Without its declaration it is an ordinary child, painted in child order.
        apply(&mut native, vec![patch(LAYER, declare(None))])?;
        assert_paints_in_order(&mut native, &[BLUE, RED])?;
        // Declared again, of another kind, it paints on top again.
        let other = match kind {
            Kind::Modal => Kind::Sheet,
            Kind::Popover => Kind::Modal,
            Kind::Sheet => Kind::Popover,
        };
        apply(
            &mut native,
            vec![patch(LAYER, declare(Some(other.layer()?)))],
        )?;
        assert_paints_in_order(&mut native, &[RED, BLUE])?;
        assert_eq!(presses(&mut native, other.inside()), vec![id(LAYER_BUTTON)]);
        apply(
            &mut native,
            vec![patch(LAYER, declare(Some(kind.layer()?)))],
        )?;
        assert_paints_in_order(&mut native, &[RED, BLUE])?;
    }
    // Closed, after its exit, it paints and takes nothing; reopened it is back on top.
    for (kind, closed) in [
        (
            Kind::Modal,
            Layer::Modal(ModalLayer {
                open: false,
                ..ModalLayer::default()
            }),
        ),
        (Kind::Sheet, Layer::Sheet(SheetLayer { open: false })),
    ] {
        let mut native = layered_page(kind)?;
        apply(&mut native, vec![patch(LAYER, declare(Some(closed)))])?;
        assert_eq!(fill_order(&mut native, &[BLUE]), vec![None]);
        assert_eq!(presses(&mut native, kind.inside()), vec![id(PAGE)]);
        apply(
            &mut native,
            vec![patch(LAYER, declare(Some(kind.layer()?)))],
        )?;
        assert_paints_in_order(&mut native, &[RED, BLUE])?;
        assert_eq!(presses(&mut native, kind.inside()), vec![id(LAYER_BUTTON)]);
    }
    Ok(())
}

#[test]
fn a_quiet_frame_with_one_layer_reads_no_root_child_to_order_it() -> TestResult {
    const SIBLINGS: u64 = 20_000;
    for kind in Kind::ALL {
        let mut app = TestAppContext::single();
        let (view_entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        let mut ops = layer_ops(LAYER, LAYER_BUTTON, kind, BLUE)?;
        ops.push(append(ROOT, LAYER));
        for sibling in 0..SIBLINGS {
            let node = 70_000 + sibling;
            ops.extend([view(node, styled(sized(1.0, 1.0))), append(ROOT, node)]);
        }
        let before_commit = cx.update(|_, cx| view_entity.read(cx).renderer.counters());
        commit(cx, &view_entity, ops)?;
        let before = cx.update(|_, cx| view_entity.read(cx).renderer.counters());
        cx.update(|window, _| window.refresh());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let frame = cx.update(|_, cx| view_entity.read(cx).renderer.counters()) - before;
        // The frame walked every root child but read none to order the layer.
        assert!(frame.painted > SIBLINGS, "{kind:?}: {frame:?}");
        assert_eq!(frame.layer_order_reads, 0, "{kind:?}");
        assert_eq!(frame.child_reads, 0, "{kind:?}");
        // The commit, which also drew a frame, derived the order once: one read per
        // root child.
        assert_eq!(
            (before - before_commit).layer_order_reads,
            SIBLINGS + 1,
            "{kind:?}"
        );
    }
    Ok(())
}

/// `x,y wxh` of device-pixel bounds.
fn device(bounds: gpui::Bounds<gpui::ScaledPixels>) -> String {
    format!(
        "{},{} {}x{}",
        bounds.origin.x.0, bounds.origin.y.0, bounds.size.width.0, bounds.size.height.0
    )
}

/// The scene of a small page with no layers, in insertion order: each fill's colour,
/// bounds and draw order, then each text run's underline bounds and draw order.
fn plain_scene(native: &mut Headless) -> Vec<String> {
    native.read_window(|window| {
        let quads = window.painted_quads().into_iter().map(|quad| {
            let fill = quad.background.as_solid().map(gpui::Rgba::from);
            let fill = fill.map_or_else(
                || "none".to_owned(),
                |rgba| format!("{:.2},{:.2},{:.2},{:.2}", rgba.r, rgba.g, rgba.b, rgba.a),
            );
            format!("quad {fill} {} {}", device(quad.bounds), quad.order)
        });
        let underlines = window
            .painted_underlines()
            .into_iter()
            .map(|underline| format!("underline {} {}", device(underline.bounds), underline.order));
        quads.chain(underlines).collect()
    })
}

#[test]
fn a_frame_with_no_layers_records_the_same_scene_as_before() -> TestResult {
    let _probe = probe::enable();
    let mut native = Headless::new()?;
    apply(
        &mut native,
        vec![
            view(
                PAGE,
                styled(Style {
                    background: Some(Color::from(RED)),
                    ..sized(300.0, 200.0)
                }),
            ),
            append(ROOT, PAGE),
            view(
                LATE_PAGE,
                styled(Style {
                    background: Some(Color::from(BLUE)),
                    ..sized(100.0, 50.0)
                }),
            ),
            append(PAGE, LATE_PAGE),
            text(EXTRA, Props::default()),
            raw(EXTRA_TEXT, "Plain"),
            append(EXTRA, EXTRA_TEXT),
            append(ROOT, EXTRA),
        ],
    )?;
    let scene = plain_scene(&mut native);
    // Recorded at 51447c7, before root layers had a commit-time order; this layer-free
    // page must still record exactly this.
    let expected = [
        "quad 1.00,1.00,1.00,1.00 0,0 1280x960 1",
        "quad 1.00,0.00,0.00,1.00 0,0 600x400 1",
        "quad 0.00,0.00,1.00,1.00 0,0 200x100 1",
        "underline 0,430 84x2 2",
    ];
    assert_eq!(scene, expected);
    Ok(())
}

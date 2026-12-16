//! Protocol v53: `inactive_style` applies natively while the window is not key, with no
//! commit and no JS; an activation change restyles only the nodes that declare it.
//! Order: `style`, then `inactive_style`, then the focus, hover and pressed overlays.
use super::animation::{self, advance, assert_rgba, fading};
use super::support::hsla;
use super::{fixtures::*, *};
use dekto_core::{Color, Overlay, Patch, PropsPatch, TransitionEasing};
use gpui::{Hsla, Pixels, Point, VisualTestContext};

type View = gpui::Entity<Surface>;

const BOX: u64 = 65536;
const LABEL: u64 = 65537;
const LABEL_TEXT: u64 = 65538;
const PLAIN: u64 = 65539;

const BASE: Color = Color {
    r: 240,
    g: 240,
    b: 240,
    a: 255,
};
const DIMMED: Color = Color {
    r: 120,
    g: 120,
    b: 120,
    a: 255,
};
const HOVER: Color = Color {
    r: 200,
    g: 220,
    b: 255,
    a: 255,
};
const INK: Color = Color {
    r: 29,
    g: 29,
    b: 31,
    a: 255,
};
const GREY: Color = Color {
    r: 178,
    g: 178,
    b: 178,
    a: 255,
};

fn window() -> (VisualTestContext, View) {
    let mut app = TestAppContext::single();
    let window = app.open_active_window(size(px(640.0), px(480.0)), |window, cx| {
        surface(Rc::new(|_| {}), window, cx)
    });
    let view = window.root(&mut app).expect("new test window has a root");
    let cx = VisualTestContext::from_window(window.into(), &app);
    (cx, view)
}

/// Solid fill of `node`'s background quad in the latest frame.
fn fill(cx: &mut VisualTestContext, view: &View, node: u64) -> Option<Hsla> {
    let bounds = painted(cx, view, id(node))?;
    cx.update(|window, _| {
        let scaled = bounds.scale(window.scale_factor());
        window
            .painted_quads()
            .into_iter()
            .find(|quad| quad.bounds == scaled && quad.border_widths == gpui::Edges::default())
            .and_then(|quad| quad.background.as_solid())
    })
}

/// The underline colours the probe draws under each run of `node`'s paragraph.
fn inks(cx: &mut VisualTestContext, view: &View, node: u64) -> Vec<Hsla> {
    let Some(bounds) = painted(cx, view, id(node)) else {
        return Vec::new();
    };
    cx.update(|window, _| {
        let bounds = bounds.scale(window.scale_factor());
        window
            .painted_underlines()
            .iter()
            .filter(|underline| bounds.contains(&underline.bounds.origin))
            .map(|underline| underline.color)
            .collect()
    })
}

fn declared(cx: &mut VisualTestContext, view: &View) -> usize {
    cx.update(|_, cx| view.read(cx).renderer.inactive_styled())
}

fn deactivate(cx: &mut VisualTestContext) {
    cx.deactivate_window();
    cx.run_until_parked();
}

fn activate(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
}

fn move_to(cx: &mut VisualTestContext, position: Point<Pixels>) {
    cx.simulate_mouse_move(position, None, Modifiers::default());
}

/// A 100×40 box whose inactive overlay swaps its background, holding a Text whose
/// inactive overlay greys its ink, and a plain 100×40 box that declares nothing.
fn mounted(cx: &mut VisualTestContext, view: &View) -> TestResult {
    let mut boxed = styled(Style {
        background: Some(BASE.into()),
        ..sized(100.0, 40.0)
    });
    boxed.inactive_style = Overlay::new(background(DIMMED));
    let mut label = styled(Style {
        color: Some(INK.into()),
        ..Style::default()
    });
    label.inactive_style = Overlay::new(Style {
        color: Some(GREY.into()),
        ..Style::default()
    });
    commit(
        cx,
        view,
        vec![
            view_op(BOX, boxed),
            text(LABEL, label),
            raw(LABEL_TEXT, "Count"),
            append(LABEL, LABEL_TEXT),
            append(BOX, LABEL),
            append(0, BOX),
            view_op(PLAIN, styled(sized(100.0, 40.0))),
            append(0, PLAIN),
        ],
    )?;
    Ok(())
}

fn view_op(node: u64, props: Props) -> Op {
    view(node, props)
}

#[::core::prelude::v1::test]
fn an_activation_change_restyles_declared_nodes_without_a_commit() -> TestResult {
    let _probe = probe::enable();
    let (mut cx, view) = window();
    mounted(&mut cx, &view)?;
    assert_eq!(declared(&mut cx, &view), 2);
    assert_eq!(fill(&mut cx, &view, BOX), Some(hsla(BASE)));
    assert_eq!(inks(&mut cx, &view, LABEL), [hsla(INK)]);
    // Resigning key restyles both declared nodes in the next frame; nothing is
    // committed, so this holds while JS is blocked.
    let before = frames(&mut cx, &view);
    deactivate(&mut cx);
    assert!(frames(&mut cx, &view) > before);
    assert_eq!(fill(&mut cx, &view, BOX), Some(hsla(DIMMED)));
    assert_eq!(inks(&mut cx, &view, LABEL), [hsla(GREY)]);
    // The box that declares nothing draws as before.
    assert_eq!(fill(&mut cx, &view, PLAIN), None);
    activate(&mut cx);
    assert_eq!(fill(&mut cx, &view, BOX), Some(hsla(BASE)));
    assert_eq!(inks(&mut cx, &view, LABEL), [hsla(INK)]);
    Ok(())
}

/// A Switch's track fades to its inactive face, as it does to its other state.
#[::core::prelude::v1::test]
fn a_declared_transition_fades_to_the_inactive_overlay_and_back() -> TestResult {
    let (mut cx, view) = window();
    let mut track = styled(fading([0, 0, 255, 255], 150.0, TransitionEasing::Linear));
    track.inactive_style = Overlay::new(background(Color::from([255, 0, 0, 255])));
    commit(&mut cx, &view, vec![view_op(BOX, track), append(0, BOX)])?;
    let halfway = [0.5, 0.0, 0.5, 1.0];
    deactivate(&mut cx);
    for step in [halfway, [1.0, 0.0, 0.0, 1.0]] {
        advance(&mut cx, 75);
        next(&mut cx);
        assert_rgba(animation::background(&mut cx, &view, BOX), step);
    }
    activate(&mut cx);
    for step in [halfway, [0.0, 0.0, 1.0, 1.0]] {
        advance(&mut cx, 75);
        next(&mut cx);
        assert_rgba(animation::background(&mut cx, &view, BOX), step);
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn patches_and_resets_apply_at_once_in_an_inactive_window_and_keep_the_index() -> TestResult {
    let (mut cx, view) = window();
    mounted(&mut cx, &view)?;
    deactivate(&mut cx);
    assert_eq!(fill(&mut cx, &view, BOX), Some(hsla(DIMMED)));
    // A new overlay on a node that had none joins the index and draws at once.
    commit(
        &mut cx,
        &view,
        one_patch(
            PLAIN,
            PropsPatch {
                view: dekto_core::ViewPatch {
                    inactive_style: Patch::Set(Overlay::new(background(HOVER))),
                    ..dekto_core::ViewPatch::default()
                }
                .into(),
                ..PropsPatch::default()
            },
        ),
    )?;
    assert_eq!(declared(&mut cx, &view), 3);
    assert_eq!(fill(&mut cx, &view, PLAIN), Some(hsla(HOVER)));
    // A reset leaves the index and restores the base style while still inactive.
    commit(
        &mut cx,
        &view,
        one_patch(
            BOX,
            PropsPatch {
                view: dekto_core::ViewPatch {
                    inactive_style: Patch::Reset,
                    ..dekto_core::ViewPatch::default()
                }
                .into(),
                ..PropsPatch::default()
            },
        ),
    )?;
    assert_eq!(declared(&mut cx, &view), 2);
    assert_eq!(fill(&mut cx, &view, BOX), Some(hsla(BASE)));
    // Destroying a declaring subtree leaves the index too.
    commit(
        &mut cx,
        &view,
        vec![
            Op::Remove {
                parent: id(BOX),
                child: id(LABEL),
            },
            Op::Destroy { id: id(LABEL) },
        ],
    )?;
    assert_eq!(declared(&mut cx, &view), 1);
    activate(&mut cx);
    assert_eq!(fill(&mut cx, &view, PLAIN), None);
    Ok(())
}

#[::core::prelude::v1::test]
fn a_rejected_batch_leaves_the_drawn_overlay_and_the_index_alone() -> TestResult {
    let (mut cx, view) = window();
    mounted(&mut cx, &view)?;
    deactivate(&mut cx);
    let rejected = commit(
        &mut cx,
        &view,
        vec![
            Op::Patch {
                id: id(BOX),
                props: PropsPatch {
                    view: dekto_core::ViewPatch {
                        inactive_style: Patch::Reset,
                        ..dekto_core::ViewPatch::default()
                    }
                    .into(),
                    ..PropsPatch::default()
                },
            },
            Op::Destroy { id: id(999_999) },
        ],
    );
    assert!(rejected.is_err());
    assert_eq!(declared(&mut cx, &view), 2);
    assert_eq!(fill(&mut cx, &view, BOX), Some(hsla(DIMMED)));
    Ok(())
}

// Headless counts restyles only under test-support.
#[cfg(feature = "test-support")]
#[::core::prelude::v1::test]
fn a_window_that_declares_nothing_restyles_nothing_on_activation() -> TestResult {
    let mut native = crate::headless::Headless::new()?;
    let plain = crate::shapes::node(0)?;
    native.handle().submit(batch(vec![
        Op::Create {
            id: plain,
            kind: Kind::View(styled(Style {
                background: Some(BASE.into()),
                ..sized(50.0, 50.0)
            })),
        },
        Op::Append {
            parent: native.root(),
            child: plain,
        },
    ]))?;
    native.apply_next()?;
    let _ = native.take_restyles();
    native.deactivate();
    native.activate();
    assert_eq!(native.take_restyles(), 0);
    // One declaring node costs exactly one restyle per activation change.
    native.handle().submit(batch(vec![Op::Patch {
        id: plain,
        props: PropsPatch {
            view: dekto_core::ViewPatch {
                inactive_style: Patch::Set(Overlay::new(background(DIMMED))),
                ..dekto_core::ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    }]))?;
    native.apply_next()?;
    let _ = native.take_restyles();
    native.deactivate();
    assert_eq!(native.take_restyles(), 1);
    native.next_frame();
    assert_eq!(native.painted_background(plain), Some(DIMMED));
    native.activate();
    assert_eq!(native.take_restyles(), 1);
    assert_eq!(native.painted_background(plain), Some(BASE));
    Ok(())
}

#[::core::prelude::v1::test]
fn hover_draws_over_the_inactive_overlay_and_a_layout_overlay_relays_out() -> TestResult {
    let (mut cx, view) = window();
    let mut boxed = styled(Style {
        background: Some(BASE.into()),
        ..sized(100.0, 40.0)
    });
    boxed.hover_style = Overlay::new(background(HOVER));
    boxed.inactive_style = Overlay::new(Style {
        background: Some(DIMMED.into()),
        width: Some(points(60.0)),
        ..Style::default()
    });
    commit(&mut cx, &view, vec![view_op(BOX, boxed), append(0, BOX)])?;
    deactivate(&mut cx);
    assert_eq!(fill(&mut cx, &view, BOX), Some(hsla(DIMMED)));
    let bounds = painted(&mut cx, &view, id(BOX)).ok_or("box not painted")?;
    assert_eq!(bounds.size.width, px(60.0));
    // Hover overrides the inactive overlay's background; its width still applies.
    move_to(&mut cx, point(px(10.0), px(10.0)));
    assert_eq!(fill(&mut cx, &view, BOX), Some(hsla(HOVER)));
    let bounds = painted(&mut cx, &view, id(BOX)).ok_or("box not painted")?;
    assert_eq!(bounds.size.width, px(60.0));
    activate(&mut cx);
    assert_eq!(fill(&mut cx, &view, BOX), Some(hsla(HOVER)));
    let bounds = painted(&mut cx, &view, id(BOX)).ok_or("box not painted")?;
    assert_eq!(bounds.size.width, px(100.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn focus_style_never_coexists_with_the_inactive_overlay_and_returns_on_activation() -> TestResult {
    let (mut cx, view) = window();
    let mut boxed = styled(Style {
        background: Some(BASE.into()),
        ..sized(100.0, 40.0)
    });
    boxed.focusable = true.into();
    boxed.focus_style = Overlay::new(background(HOVER));
    boxed.inactive_style = Overlay::new(background(DIMMED));
    commit(&mut cx, &view, vec![view_op(BOX, boxed), append(0, BOX)])?;
    cx.simulate_keystrokes("tab");
    assert_eq!(fill(&mut cx, &view, BOX), Some(hsla(HOVER)));
    // An inactive window shows no focus ring, so only the inactive overlay applies.
    deactivate(&mut cx);
    assert_eq!(fill(&mut cx, &view, BOX), Some(hsla(DIMMED)));
    activate(&mut cx);
    assert_eq!(fill(&mut cx, &view, BOX), Some(hsla(HOVER)));
    Ok(())
}

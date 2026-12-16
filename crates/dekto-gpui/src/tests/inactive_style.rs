//! Protocol v53: `inactive_style` applies natively while the window is not key, with no
//! commit and no JS; an activation change restyles only the nodes that declare it.
//! Order: `style`, then the focus, hover and pressed overlays, then `inactive_style`.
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

/// A Switch's track fades to its other state, but to its inactive face and back it changes in
/// one frame, as `AppKit`'s does (desk-22).
#[::core::prelude::v1::test]
fn a_declared_transition_does_not_fade_a_change_of_the_key_window() -> TestResult {
    let (mut cx, view) = window();
    let mut track = styled(fading([0, 0, 255, 255], 150.0, TransitionEasing::Linear));
    track.inactive_style = Overlay::new(Style {
        opacity: Some(dekto_core::Opacity::new(0.5)?),
        ..background(Color::from([255, 0, 0, 255]))
    });
    commit(&mut cx, &view, vec![view_op(BOX, track), append(0, BOX)])?;
    let shown = |cx: &mut VisualTestContext| {
        let shown = animation::background(cx, &view, BOX);
        let mut frames = vec![shown];
        for _ in 0..2 {
            advance(cx, 50);
            next(cx);
            frames.push(animation::background(cx, &view, BOX));
        }
        frames
    };
    deactivate(&mut cx);
    for frame in shown(&mut cx) {
        assert_rgba(frame, [1.0, 0.0, 0.0, 0.5]);
    }
    activate(&mut cx);
    for frame in shown(&mut cx) {
        assert_rgba(frame, [0.0, 0.0, 1.0, 1.0]);
    }
    Ok(())
}

/// The focus look leaves with the key window in the same frame, also where one node
/// declares both.
#[::core::prelude::v1::test]
fn a_focused_node_changes_to_its_inactive_look_and_back_without_a_fade() -> TestResult {
    let (mut cx, view) = window();
    let mut node = styled(fading([0, 0, 255, 255], 150.0, TransitionEasing::Linear));
    node.focusable = true.into();
    node.focus_style = Overlay::new(background(Color::from([0, 255, 0, 255])));
    node.inactive_style = Overlay::new(background(Color::from([255, 0, 0, 255])));
    commit(&mut cx, &view, vec![view_op(BOX, node), append(0, BOX)])?;
    cx.simulate_keystrokes("tab");
    advance(&mut cx, 200);
    next(&mut cx);
    let green = [0.0, 1.0, 0.0, 1.0];
    assert_rgba(animation::background(&mut cx, &view, BOX), green);
    deactivate(&mut cx);
    let red = [1.0, 0.0, 0.0, 1.0];
    assert_rgba(animation::background(&mut cx, &view, BOX), red);
    activate(&mut cx);
    assert_rgba(animation::background(&mut cx, &view, BOX), green);
    Ok(())
}

/// What is already in motion goes on when the key window changes, unless the change moved
/// its target. An opacity and a margin the change did move are there in the same frame.
#[::core::prelude::v1::test]
fn a_change_of_the_key_window_stops_only_the_motion_whose_target_it_moves() -> TestResult {
    let (mut cx, view) = window();
    // `moving` takes the left edge last and runs for 150 ms.
    let opacity = |value: f64| dekto_core::Opacity::new(value).ok();
    let moved = |left: f64, colour: [u8; 4], shown: f64| Style {
        background: Some(Color::from(colour).into()),
        opacity: opacity(shown),
        ..animation::moving([0.0, 0.0, 0.0, left])
    };
    let mut node = styled(moved(0.0, [0, 0, 255, 255], 1.0));
    node.inactive_style = Overlay::new(Style {
        margin: moved(80.0, [0; 4], 1.0).margin,
        opacity: opacity(0.4),
        ..Style::default()
    });
    commit(&mut cx, &view, vec![view_op(BOX, node), append(0, BOX)])?;
    commit(
        &mut cx,
        &view,
        vec![animation::restyle(BOX, moved(40.0, [255, 0, 0, 255], 0.6))],
    )?;
    let assert_shown = |cx: &mut VisualTestContext, colour: [f32; 4], left: f32| {
        assert_rgba(animation::background(cx, &view, BOX), colour);
        assert_eq!(animation::origin(cx, &view, BOX), (left, 0.0));
    };
    advance(&mut cx, 75);
    next(&mut cx);
    assert_shown(&mut cx, [0.5, 0.0, 0.5, 0.8], 20.0);
    deactivate(&mut cx);
    assert_shown(&mut cx, [0.5, 0.0, 0.5, 0.4], 80.0);
    advance(&mut cx, 75);
    next(&mut cx);
    assert_shown(&mut cx, [1.0, 0.0, 0.0, 0.4], 80.0);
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
fn the_inactive_overlay_covers_the_hover_one_and_a_layout_overlay_relays_out() -> TestResult {
    let (mut cx, view) = window();
    let mut boxed = styled(Style {
        background: Some(BASE.into()),
        ..sized(100.0, 40.0)
    });
    boxed.hover_style = Overlay::new(Style {
        height: Some(points(50.0)),
        ..background(HOVER)
    });
    boxed.inactive_style = Overlay::new(Style {
        background: Some(DIMMED.into()),
        width: Some(points(60.0)),
        ..Style::default()
    });
    commit(&mut cx, &view, vec![view_op(BOX, boxed), append(0, BOX)])?;
    let shown = |cx: &mut VisualTestContext| -> Result<_, Box<dyn Error>> {
        let bounds = painted(cx, &view, id(BOX)).ok_or("box not painted")?;
        Ok((fill(cx, &view, BOX), bounds.size))
    };
    deactivate(&mut cx);
    assert_eq!(
        shown(&mut cx)?,
        (Some(hsla(DIMMED)), size(px(60.0), px(40.0)))
    );
    // Hover changes only what the inactive overlay leaves alone: the height.
    move_to(&mut cx, point(px(10.0), px(10.0)));
    assert_eq!(
        shown(&mut cx)?,
        (Some(hsla(DIMMED)), size(px(60.0), px(50.0)))
    );
    activate(&mut cx);
    assert_eq!(
        shown(&mut cx)?,
        (Some(hsla(HOVER)), size(px(100.0), px(50.0)))
    );
    Ok(())
}

/// What a filled Button declares: an accent face with a darker held one, and a grey face
/// with a dark title while the window is not key.
fn filled_button(cx: &mut VisualTestContext, view: &View) -> TestResult {
    let mut face = styled(Style {
        background: Some(BASE.into()),
        ..sized(100.0, 40.0)
    });
    face.press = true;
    face.pressed_style = Overlay::new(background(HOVER));
    face.inactive_style = Overlay::new(background(DIMMED));
    let mut title = styled(Style {
        color: Some(INK.into()),
        ..Style::default()
    });
    title.inactive_style = Overlay::new(Style {
        color: Some(GREY.into()),
        ..Style::default()
    });
    commit(
        cx,
        view,
        vec![
            view_op(BOX, face),
            text(LABEL, title),
            raw(LABEL_TEXT, "Save"),
            append(LABEL, LABEL_TEXT),
            append(BOX, LABEL),
            append(0, BOX),
        ],
    )?;
    Ok(())
}

/// A Command-click holds a button in a window that stays behind. Its face and title must
/// come from one look: the held face here would put the dark title on the accent colour.
#[::core::prelude::v1::test]
fn a_button_held_in_a_window_that_stays_inactive_keeps_its_whole_inactive_look() -> TestResult {
    let _probe = probe::enable();
    let (mut cx, view) = window();
    filled_button(&mut cx, &view)?;
    deactivate(&mut cx);
    let position = point(px(50.0), px(20.0));
    let command = Modifiers::command();
    cx.simulate_mouse_down(position, MouseButton::Left, command);
    assert_eq!(fill(&mut cx, &view, BOX), Some(hsla(DIMMED)));
    assert_eq!(inks(&mut cx, &view, LABEL), [hsla(GREY)]);
    cx.simulate_mouse_up(position, MouseButton::Left, command);
    assert_eq!(fill(&mut cx, &view, BOX), Some(hsla(DIMMED)));
    Ok(())
}

/// A plain first click makes the window key while the button is held. GPUI may hear of the
/// press before it hears that the window is key, so the two looks must not mix on the way.
#[::core::prelude::v1::test]
fn a_first_click_shows_the_held_look_from_the_frame_the_window_is_key_in() -> TestResult {
    let _probe = probe::enable();
    let (mut cx, view) = window();
    filled_button(&mut cx, &view)?;
    deactivate(&mut cx);
    let position = point(px(50.0), px(20.0));
    cx.simulate_mouse_down(position, MouseButton::Left, Modifiers::default());
    assert_eq!(fill(&mut cx, &view, BOX), Some(hsla(DIMMED)));
    assert_eq!(inks(&mut cx, &view, LABEL), [hsla(GREY)]);
    let before = frames(&mut cx, &view);
    activate(&mut cx);
    // One frame: there is none in which only the face or only the title has changed.
    assert_eq!(frames(&mut cx, &view), before + 1);
    assert_eq!(fill(&mut cx, &view, BOX), Some(hsla(HOVER)));
    assert_eq!(inks(&mut cx, &view, LABEL), [hsla(INK)]);
    // The window that is left behind while the button is still held goes grey at once.
    deactivate(&mut cx);
    assert_eq!(fill(&mut cx, &view, BOX), Some(hsla(DIMMED)));
    assert_eq!(inks(&mut cx, &view, LABEL), [hsla(GREY)]);
    Ok(())
}

/// A pointer over a node and its cursor read the style field by field, other painters read
/// it whole; both must put the inactive overlay over the interaction ones and under the
/// selected and drop ones.
#[::core::prelude::v1::test]
fn both_effective_read_paths_put_the_inactive_overlay_over_the_held_one() {
    let mut props = styled(background(BASE));
    props.hover_style = Overlay::new(background(BASE));
    props.pressed_style = Overlay::new(background(HOVER));
    props.inactive_style = Overlay::new(background(DIMMED));
    props.drop_style = Overlay::new(background(INK));
    props.view.selected_style = Overlay::new(background(GREY));
    let held = crate::overlay::Activity {
        inactive: true,
        hovered: true,
        pressed: true,
        ..crate::overlay::Activity::IDLE
    };
    let selected = crate::overlay::Activity {
        selected: true,
        ..held
    };
    let dropping = crate::overlay::Activity {
        drop_target: true,
        ..selected
    };
    for (activity, expected) in [(held, DIMMED), (selected, GREY), (dropping, INK)] {
        assert_eq!(
            crate::overlay::effective(&props, activity).background,
            Some(expected.into())
        );
        assert_eq!(
            crate::overlay::field(&props, activity, |style| style.background),
            Some(expected.into())
        );
    }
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

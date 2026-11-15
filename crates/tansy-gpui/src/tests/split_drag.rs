//! Split divider paint, pointer bands, cursors and drags through the production
//! element in GPUI's scale-2 test window, with real pinned Taffy laying the panes out,
//! and the `split_change` snapshots they, resizes, requests and visibility post (SV-5).
use super::{fixtures::*, *};
use gpui::{CursorStyle, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, VisualTestContext};
use tansy_core::{
    Color, Direction, Layer, Patch, PopoverAlign, PopoverAnchor, PopoverInitialFocus, PopoverLayer,
    PopoverNavigation, PopoverSide, Position, PropsPatch, Split, SplitPane, SplitPaneRequest,
    SplitThickness, ViewDeclarations,
};

const SPLIT: u64 = 65_536;

const FIRST: u64 = 65_537;

const SECOND: u64 = 65_538;

const THIRD: u64 = 65_539;

const DIVIDER: Color = Color {
    r: 10,
    g: 20,
    b: 30,
    a: 255,
};

const OPEN: f64 = f64::INFINITY;

fn number(value: f64) -> NonNegative {
    NonNegative::new(value).unwrap_or_else(|error| unreachable!("fixture size: {error}"))
}

/// A split `width` × `height` with a one-point divider in `DIVIDER`.
fn split(direction: Direction, width: f64, height: f64) -> Props {
    Props {
        view: ViewDeclarations {
            split: Some(Split {
                direction,
                thickness: SplitThickness::new(1.0)
                    .unwrap_or_else(|error| unreachable!("fixture thickness: {error}")),
                divider_color: DIVIDER,
                split_change: true,
            }),
            ..ViewDeclarations::default()
        }
        .into(),
        style: sized(width, height).into(),
        ..Props::default()
    }
}

/// A pressable, focusable pane of `size` points within `min..=max`.
fn pane(size: f64, min: f64, max: f64, collapsible: bool, collapsed: bool) -> Props {
    Props {
        view: ViewDeclarations {
            split_pane: Some(SplitPane {
                min: number(min),
                max: (max.is_finite()).then(|| number(max)),
                collapsible,
                default_size: Some(number(size)),
                default_collapsed: collapsed,
                ..SplitPane::default()
            }),
            ..ViewDeclarations::default()
        }
        .into(),
        press: true,
        focusable: true,
        ..Props::default()
    }
}

fn plain(size: f64) -> Props {
    pane(size, 0.0, OPEN, false, false)
}

/// The split at the window origin with `panes` in order, `FIRST` onwards.
fn mount(props: Props, panes: Vec<Props>) -> Vec<Op> {
    let mut ops = vec![view(SPLIT, props), append(0, SPLIT)];
    for (offset, pane) in (0_u64..).zip(panes) {
        ops.push(view(FIRST + offset, pane));
        ops.push(append(SPLIT, FIRST + offset));
    }
    ops
}

fn hide(node: u64, hidden: bool) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            hidden: Patch::Set(hidden),
            ..PropsPatch::default()
        },
    }
}

fn detach_and_destroy(parent: u64, child: u64) -> Vec<Op> {
    vec![
        Op::Remove {
            parent: id(parent),
            child: id(child),
        },
        Op::Destroy { id: id(child) },
    ]
}

fn redeclare(node: u64, min: f64, max: f64) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            view: tansy_core::ViewPatch {
                split_pane: Patch::Set(SplitPane {
                    min: number(min),
                    max: (max.is_finite()).then(|| number(max)),
                    ..SplitPane::default()
                }),
                ..tansy_core::ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    }
}

struct Window {
    entity: gpui::Entity<Surface>,
    cx: VisualTestContext,
    events: Rc<RefCell<Vec<Event>>>,
}

impl Window {
    fn new(app: &mut TestAppContext, ops: Vec<Op>) -> Result<Self, Box<dyn Error>> {
        let events: Rc<RefCell<Vec<Event>>> = Rc::default();
        let emitted = events.clone();
        let (entity, cx) = app.add_window_view(move |window, cx| {
            surface(
                Rc::new(move |event| emitted.borrow_mut().push(event)),
                window,
                cx,
            )
        });
        let mut cx = cx.clone();
        commit(&mut cx, &entity, ops)?;
        cx.run_until_parked();
        Ok(Self { entity, cx, events })
    }

    fn commit(&mut self, ops: Vec<Op>) -> Result<(), tansy_core::ApplyError> {
        commit(&mut self.cx, &self.entity, ops)?;
        self.cx.run_until_parked();
        Ok(())
    }

    fn hover(&mut self, x: f32, y: f32) {
        self.cx
            .simulate_mouse_move(point(px(x), px(y)), None, Modifiers::default());
    }

    fn press(&mut self, x: f32, y: f32) {
        self.cx
            .simulate_mouse_down(point(px(x), px(y)), MouseButton::Left, Modifiers::default());
    }

    fn drag(&mut self, x: f32, y: f32) {
        self.cx
            .simulate_mouse_move(point(px(x), px(y)), MouseButton::Left, Modifiers::default());
    }

    fn release(&mut self, x: f32, y: f32) {
        self.cx
            .simulate_mouse_up(point(px(x), px(y)), MouseButton::Left, Modifiers::default());
    }

    /// Every focus, blur and press event delivered since the last call.
    fn posted(&mut self) -> Vec<String> {
        self.events
            .take()
            .iter()
            .filter_map(|event| match &event.kind {
                EventKind::Focus => Some(format!("focus:{}", event.node.get())),
                EventKind::Blur => Some(format!("blur:{}", event.node.get())),
                EventKind::Press => Some(format!("press:{}", event.node.get())),
                _ => None,
            })
            .collect()
    }

    /// Pane `node`'s native size and collapse.
    fn pane(&mut self, node: u64) -> Option<(f64, bool)> {
        self.cx.update(|_, cx| {
            let state = self.entity.read(cx).tree.pane_state(id(node))?;
            Some((state.size?.get(), state.collapsed))
        })
    }

    fn painted(&mut self, node: u64) -> Option<Bounds<Pixels>> {
        painted(&mut self.cx, &self.entity, id(node))
    }

    /// The scene quads of the latest frame drawn in `color`, in logical points.
    fn quads(&mut self, color: Color) -> Vec<Bounds<Pixels>> {
        self.cx.update(|window, _| {
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| {
                    quad.background
                        .as_solid()
                        .is_some_and(|solid| rgba8(solid) == color)
                })
                .map(|quad| {
                    Bounds::new(
                        point(
                            px(quad.bounds.origin.x.0 / scale),
                            px(quad.bounds.origin.y.0 / scale),
                        ),
                        size(
                            px(quad.bounds.size.width.0 / scale),
                            px(quad.bounds.size.height.0 / scale),
                        ),
                    )
                })
                .collect()
        })
    }

    fn band(&mut self, x: f32, y: f32) -> Option<NodeId> {
        self.cx.update(|_, cx| {
            self.entity.update(cx, |surface, _| {
                surface.renderer.divider_split_at(point(px(x), px(y)))
            })
        })
    }

    /// The divider cursor the element applies this frame, as it asks for it.
    fn cursor(&mut self) -> Option<(CursorStyle, bool)> {
        self.cx.update(|_, cx| {
            self.entity.update(cx, |surface, _| {
                let Surface { tree, renderer, .. } = surface;
                renderer
                    .divider_cursor(tree)
                    .map(|cursor| (cursor.style, cursor.held))
            })
        })
    }

    fn dragged(&mut self) -> Option<(NodeId, NodeId)> {
        self.cx
            .update(|_, cx| self.entity.read(cx).renderer.dragged_panes())
    }

    fn phase(&mut self) -> Option<&'static str> {
        self.cx
            .update(|_, cx| self.entity.read(cx).renderer.split_phase(id(SPLIT)))
    }

    fn focused(&mut self) -> Option<NodeId> {
        self.cx
            .update(|_, cx| self.entity.read(cx).renderer.blocking_test_focus_target())
    }

    /// Every `split_change` delivered since the last call; other events are dropped.
    fn snapshots(&mut self) -> Vec<Snapshot> {
        self.events
            .take()
            .into_iter()
            .filter_map(|event| match event.kind {
                EventKind::SplitChange(change) => Some(Snapshot {
                    split: event.node.get(),
                    panes: change
                        .panes()
                        .iter()
                        .map(|pane| (pane.node.get(), pane.size.get(), pane.collapsed))
                        .collect(),
                    active: change.active(),
                }),
                _ => None,
            })
            .collect()
    }

    /// Dispatches `inputs`, then applies `ops` unless empty, inside one update, so
    /// one frame at most follows them all.
    fn turn(&mut self, inputs: Vec<PlatformInput>, ops: Vec<Op>) -> TestResult {
        let entity = self.entity.clone();
        self.cx
            .update(|window, cx| -> Result<(), tansy_core::ApplyError> {
                for input in inputs {
                    window.dispatch_event(input, cx);
                }
                if ops.is_empty() {
                    return Ok(());
                }
                entity.update(cx, |surface, cx| surface.apply(batch(ops), cx))
            })?;
        self.cx.run_until_parked();
        Ok(())
    }
}

/// One delivered `split_change`: panes as (node, size, collapsed).
#[derive(Debug, PartialEq)]
struct Snapshot {
    split: u64,
    panes: Vec<(u64, f64, bool)>,
    active: bool,
}

/// The snapshot of `SPLIT` with `panes` as (node, size) and none collapsed.
fn shown(panes: &[(u64, f64)], active: bool) -> Snapshot {
    Snapshot {
        split: SPLIT,
        panes: panes
            .iter()
            .map(|&(node, size)| (node, size, false))
            .collect(),
        active,
    }
}

fn moved(x: f32, y: f32) -> PlatformInput {
    PlatformInput::MouseMove(MouseMoveEvent {
        position: point(px(x), px(y)),
        pressed_button: Some(MouseButton::Left),
        modifiers: Modifiers::default(),
    })
}

fn released(x: f32, y: f32) -> PlatformInput {
    PlatformInput::MouseUp(MouseUpEvent {
        button: MouseButton::Left,
        position: point(px(x), px(y)),
        modifiers: Modifiers::default(),
        click_count: 1,
    })
}

fn request(node: u64, size: Option<f64>, collapsed: Option<bool>) -> Result<Op, Box<dyn Error>> {
    Ok(Op::SetSplitPane(SplitPaneRequest::new(
        id(node),
        size.map(number),
        collapsed,
    )?))
}

fn resize(width: f64, height: f64) -> Op {
    Op::Patch {
        id: id(SPLIT),
        props: PropsPatch {
            style: Patch::Set(sized(width, height).into()),
            ..PropsPatch::default()
        },
    }
}

fn rgba8(color: gpui::Hsla) -> Color {
    let rgba = gpui::Rgba::from(color);
    // Channels are in 0..=1, so the rounded products fit in u8.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let channel = |value: f32| (value * 255.0).round() as u8;
    Color::from([
        channel(rgba.r),
        channel(rgba.g),
        channel(rgba.b),
        channel(rgba.a),
    ])
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

/// 200 + 1 + 150 + 1 + 249 across 601 points.
fn three() -> Vec<Op> {
    mount(
        split(Direction::Row, 601.0, 100.0),
        vec![plain(200.0), plain(150.0), plain(249.0)],
    )
}

#[test]
fn dividers_paint_only_between_shown_panes() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, three())?;
    assert_eq!(
        window.quads(DIVIDER),
        [rect(200.0, 0.0, 1.0, 100.0), rect(351.0, 0.0, 1.0, 100.0)]
    );
    // A hidden middle pane leaves one divider between the panes that remain.
    window.commit(vec![hide(SECOND, true)])?;
    assert_eq!(window.quads(DIVIDER).len(), 1);
    // A collapsed edge pane leaves no divider at the edge, and its grip is unpainted.
    // The revealed middle pane is pinned, so the first absorbs the collapsed space.
    window.commit(vec![
        hide(SECOND, false),
        Op::SetSplitPane(tansy_core::SplitPaneRequest::new(
            id(THIRD),
            None,
            Some(true),
        )?),
    ])?;
    assert_eq!(window.painted(FIRST), Some(rect(0.0, 0.0, 450.0, 100.0)));
    assert_eq!(window.quads(DIVIDER), [rect(450.0, 0.0, 1.0, 100.0)]);
    Ok(())
}

#[test]
fn bands_are_seven_points_above_panes_and_below_later_layers() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        mount(
            split(Direction::Row, 401.0, 100.0),
            vec![plain(200.0), plain(200.0)],
        ),
    )?;
    // The 1-point divider at x 200 takes the pointer from 197 to 204, over the
    // pressable panes either side.
    assert_eq!(window.band(197.0, 50.0), Some(id(SPLIT)));
    assert_eq!(window.band(203.9, 50.0), Some(id(SPLIT)));
    assert_eq!(window.band(196.9, 50.0), None);
    assert_eq!(window.band(204.1, 50.0), None);
    // An anchored popover painted over the divider takes the pointer instead.
    let anchor = Props {
        style: sized(10.0, 10.0).into(),
        ..Props::default()
    };
    let popover = Props {
        view: Layer::Popover(PopoverLayer {
            anchor: PopoverAnchor::Node(id(THIRD)),
            side: PopoverSide::Bottom,
            align: PopoverAlign::Start,
            offset: NonNegative::ZERO,
            match_width: false,
            navigation: PopoverNavigation::Tab,
            initial_focus: PopoverInitialFocus::First,
        })
        .into(),
        style: sized(400.0, 60.0).into(),
        ..Props::default()
    };
    window.commit(vec![
        view(THIRD, anchor),
        append(FIRST, THIRD),
        view(65_540, popover),
        append(0, 65_540),
    ])?;
    assert_eq!(window.painted(65_540), Some(rect(0.0, 10.0, 400.0, 60.0)));
    assert_eq!(window.band(200.0, 40.0), None);
    window.commit(detach_and_destroy(0, 65_540))?;
    assert_eq!(window.band(200.0, 40.0), Some(id(SPLIT)));
    Ok(())
}

#[test]
fn a_divider_press_focuses_presses_and_resizes_nothing() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        mount(
            split(Direction::Row, 401.0, 100.0),
            vec![plain(200.0), plain(200.0)],
        ),
    )?;
    // Focus the trailing pane with an ordinary click first.
    window.press(300.0, 50.0);
    window.release(300.0, 50.0);
    assert_eq!(window.posted(), ["focus:65538", "press:65538"]);
    window.press(200.0, 50.0);
    assert_eq!(window.dragged(), Some((id(FIRST), id(SECOND))));
    window.release(200.0, 50.0);
    assert_eq!(window.posted(), Vec::<String>::new());
    assert_eq!(window.focused(), Some(id(SECOND)));
    assert_eq!(window.pane(FIRST), Some((200.0, false)));
    assert_eq!(window.dragged(), None);
    Ok(())
}

#[test]
fn moves_clamp_to_both_panes_minimums_and_maximums() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        mount(
            split(Direction::Row, 601.0, 100.0),
            vec![
                pane(200.0, 150.0, 300.0, false, false),
                pane(400.0, 100.0, OPEN, false, false),
            ],
        ),
    )?;
    window.press(200.0, 50.0);
    window.drag(120.0, 50.0);
    assert_eq!(window.pane(FIRST), Some((150.0, false)));
    assert_eq!(window.pane(SECOND), Some((450.0, false)));
    window.drag(500.0, 50.0);
    assert_eq!(window.pane(FIRST), Some((300.0, false)));
    assert_eq!(window.pane(SECOND), Some((300.0, false)));
    window.drag(260.0, 50.0);
    window.release(260.0, 50.0);
    // Laid out where the drag left the panes.
    assert_eq!(window.painted(SECOND), Some(rect(261.0, 0.0, 340.0, 100.0)));
    // The trailing pane's limits bind the other way round.
    window.commit(vec![
        redeclare(FIRST, 0.0, OPEN),
        redeclare(SECOND, 250.0, 420.0),
    ])?;
    window.press(260.0, 50.0);
    window.drag(0.0, 50.0);
    assert_eq!(window.pane(FIRST), Some((180.0, false)));
    window.drag(600.0, 50.0);
    assert_eq!(window.pane(FIRST), Some((350.0, false)));
    window.release(600.0, 50.0);
    assert_eq!(window.painted(FIRST), Some(rect(0.0, 0.0, 350.0, 100.0)));
    Ok(())
}

#[test]
fn collapsible_panes_collapse_at_half_their_minimum_and_return_in_the_same_drag() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        mount(
            split(Direction::Row, 601.0, 100.0),
            vec![
                pane(200.0, 100.0, OPEN, true, false),
                pane(400.0, 100.0, OPEN, true, false),
            ],
        ),
    )?;
    window.press(200.0, 50.0);
    window.drag(51.0, 50.0);
    assert_eq!(window.pane(FIRST), Some((100.0, false)));
    window.drag(49.0, 50.0);
    // Collapsed at its stored size; the other pane takes the divider's space too.
    assert_eq!(window.pane(FIRST), Some((100.0, true)));
    assert_eq!(window.pane(SECOND), Some((601.0, false)));
    assert_eq!(window.painted(SECOND), Some(rect(0.0, 0.0, 601.0, 100.0)));
    assert!(window.quads(DIVIDER).is_empty());
    window.drag(70.0, 50.0);
    assert_eq!(window.pane(FIRST), Some((100.0, false)));
    assert_eq!(window.painted(SECOND), Some(rect(101.0, 0.0, 500.0, 100.0)));
    // The trailing pane collapses the same way.
    window.drag(560.0, 50.0);
    assert_eq!(
        window.pane(SECOND).map(|(_, collapsed)| collapsed),
        Some(true)
    );
    assert_eq!(window.pane(FIRST), Some((601.0, false)));
    window.drag(450.0, 50.0);
    assert_eq!(window.pane(SECOND), Some((150.0, false)));
    window.release(450.0, 50.0);
    Ok(())
}

#[test]
fn edge_grips_restore_collapsed_first_and_last_panes() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        mount(
            split(Direction::Row, 602.0, 100.0),
            vec![
                pane(150.0, 100.0, OPEN, true, true),
                plain(300.0),
                pane(120.0, 100.0, OPEN, true, true),
            ],
        ),
    )?;
    assert_eq!(window.painted(SECOND), Some(rect(0.0, 0.0, 602.0, 100.0)));
    assert!(window.quads(DIVIDER).is_empty());
    // The leading grip spans the first 7 points; a short move keeps it collapsed.
    assert_eq!(window.band(6.9, 50.0), Some(id(SPLIT)));
    window.press(3.0, 50.0);
    assert_eq!(window.dragged(), Some((id(FIRST), id(SECOND))));
    window.drag(30.0, 50.0);
    assert_eq!(window.pane(FIRST), Some((150.0, true)));
    window.drag(160.0, 50.0);
    window.release(160.0, 50.0);
    assert_eq!(window.pane(FIRST), Some((160.0, false)));
    assert_eq!(window.painted(SECOND), Some(rect(161.0, 0.0, 441.0, 100.0)));
    // The trailing grip ends at the content end. The divider's leading edge follows
    // the pointer, as it does from the leading grip.
    assert_eq!(window.band(595.1, 50.0), Some(id(SPLIT)));
    window.press(599.0, 50.0);
    assert_eq!(window.dragged(), Some((id(SECOND), id(THIRD))));
    window.drag(480.0, 50.0);
    window.release(480.0, 50.0);
    assert_eq!(window.pane(THIRD), Some((122.0, false)));
    assert_eq!(window.painted(SECOND), Some(rect(161.0, 0.0, 318.0, 100.0)));
    assert_eq!(window.painted(THIRD), Some(rect(480.0, 0.0, 122.0, 100.0)));
    Ok(())
}

#[test]
fn a_release_posts_the_final_inactive_snapshot_even_without_a_move() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, three())?;
    let resting = shown(&[(FIRST, 200.0), (SECOND, 150.0), (THIRD, 249.0)], false);
    assert_eq!(window.phase(), Some("idle"));
    window.press(200.0, 50.0);
    assert_eq!(window.phase(), Some("active"));
    window.release(200.0, 50.0);
    // The release's frame posts the snapshot it owed, once, and owes nothing more.
    assert_eq!(window.phase(), Some("idle"));
    assert_eq!(window.snapshots(), [resting]);
    window.hover(100.0, 50.0);
    assert!(window.snapshots().is_empty());
    // A move without the button is a release that went elsewhere.
    window.press(351.0, 50.0);
    window.hover(300.0, 50.0);
    assert_eq!(window.dragged(), None);
    assert_eq!(window.phase(), Some("idle"));
    assert_eq!(
        window.snapshots(),
        [shown(
            &[(FIRST, 200.0), (SECOND, 150.0), (THIRD, 249.0)],
            false
        )]
    );
    Ok(())
}

#[test]
fn destroy_hide_or_detach_ends_a_drag_silently() -> TestResult {
    let teardowns: [Vec<Op>; 4] = [
        vec![hide(SECOND, true)],
        vec![Op::Remove {
            parent: id(SPLIT),
            child: id(FIRST),
        }],
        detach_and_destroy(SPLIT, SECOND),
        vec![hide(SPLIT, true)],
    ];
    for teardown in teardowns {
        let mut app = TestAppContext::single();
        let mut window = Window::new(&mut app, three())?;
        window.press(200.0, 50.0);
        window.drag(190.0, 50.0);
        assert_eq!(window.pane(FIRST), Some((190.0, false)));
        window.commit(teardown)?;
        assert_eq!(window.dragged(), None);
        assert_eq!(window.phase(), Some("idle"));
        window.drag(100.0, 50.0);
        window.release(100.0, 50.0);
        assert_eq!(window.phase(), Some("idle"));
    }
    // Destroying the split itself drops its state with the drag.
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, three())?;
    window.press(200.0, 50.0);
    window.commit(detach_and_destroy(0, SPLIT))?;
    assert_eq!(window.dragged(), None);
    window.release(200.0, 50.0);
    Ok(())
}

#[test]
fn cursors_show_the_axis_and_one_way_arrows_at_limits() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        mount(
            split(Direction::Row, 601.0, 100.0),
            vec![
                pane(200.0, 200.0, OPEN, false, false),
                pane(400.0, 100.0, OPEN, false, false),
            ],
        ),
    )?;
    window.hover(100.0, 50.0);
    assert_eq!(window.cursor(), None);
    // The leading pane is at its minimum: the divider can only move right.
    window.hover(200.0, 50.0);
    assert_eq!(window.cursor(), Some((CursorStyle::ResizeRight, false)));
    window.press(200.0, 50.0);
    window.drag(300.0, 50.0);
    assert_eq!(window.cursor(), Some((CursorStyle::ResizeLeftRight, true)));
    window.drag(700.0, 50.0);
    assert_eq!(window.cursor(), Some((CursorStyle::ResizeLeft, true)));
    window.release(700.0, 50.0);
    assert_eq!(window.cursor(), None);
    // A column split resizes up and down.
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        mount(
            split(Direction::Column, 100.0, 401.0),
            vec![plain(200.0), plain(200.0)],
        ),
    )?;
    window.hover(50.0, 200.0);
    assert_eq!(window.cursor(), Some((CursorStyle::ResizeUpDown, false)));
    window.hover(50.0, 210.0);
    assert_eq!(window.cursor(), None);
    Ok(())
}

#[test]
fn the_drag_cursor_stays_off_the_band_and_outside_the_split() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, three())?;
    window.press(200.0, 50.0);
    window.drag(220.0, 400.0);
    assert_eq!(window.band(220.0, 400.0), None);
    assert_eq!(window.cursor(), Some((CursorStyle::ResizeLeftRight, true)));
    assert_eq!(window.pane(FIRST), Some((220.0, false)));
    window.release(220.0, 400.0);
    assert_eq!(window.cursor(), None);
    Ok(())
}

#[test]
fn a_held_drag_keeps_its_panes_rigid_while_the_split_resizes() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, three())?;
    window.press(200.0, 50.0);
    window.drag(180.0, 50.0);
    window.commit(vec![Op::Patch {
        id: id(SPLIT),
        props: PropsPatch {
            style: Patch::Set(sized(701.0, 100.0).into()),
            ..PropsPatch::default()
        },
    }])?;
    // The untouched third pane absorbs all 100 points.
    assert_eq!(window.painted(FIRST), Some(rect(0.0, 0.0, 180.0, 100.0)));
    assert_eq!(window.painted(SECOND), Some(rect(181.0, 0.0, 170.0, 100.0)));
    assert_eq!(window.painted(THIRD), Some(rect(352.0, 0.0, 349.0, 100.0)));
    window.release(180.0, 50.0);
    Ok(())
}

#[test]
fn drag_moves_post_one_active_snapshot_per_frame_then_one_inactive_on_release() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, three())?;
    assert!(
        window.snapshots().is_empty(),
        "the first resolution posts nothing"
    );
    window.press(200.0, 50.0);
    assert!(window.snapshots().is_empty(), "a press changes no size");
    // Three moves before one frame: one snapshot, with the last move's sizes.
    window.turn(
        vec![moved(190.0, 50.0), moved(180.0, 50.0), moved(170.0, 50.0)],
        Vec::new(),
    )?;
    assert_eq!(
        window.snapshots(),
        [shown(
            &[(FIRST, 170.0), (SECOND, 180.0), (THIRD, 249.0)],
            true
        )]
    );
    // A move that changes nothing posts nothing.
    window.drag(170.0, 50.0);
    assert!(window.snapshots().is_empty());
    window.drag(160.0, 50.0);
    assert_eq!(
        window.snapshots(),
        [shown(
            &[(FIRST, 160.0), (SECOND, 190.0), (THIRD, 249.0)],
            true
        )]
    );
    // A last move and the release before one frame post the final snapshot only.
    window.turn(vec![moved(150.0, 50.0), released(150.0, 50.0)], Vec::new())?;
    assert_eq!(
        window.snapshots(),
        [shown(
            &[(FIRST, 150.0), (SECOND, 200.0), (THIRD, 249.0)],
            false
        )]
    );
    // A drag that collapses a pane reports it with the size it returns to.
    window.commit(vec![Op::Patch {
        id: id(FIRST),
        props: PropsPatch {
            view: tansy_core::ViewPatch {
                split_pane: Patch::Set(SplitPane {
                    min: number(100.0),
                    collapsible: true,
                    ..SplitPane::default()
                }),
                ..tansy_core::ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    }])?;
    assert!(
        window.snapshots().is_empty(),
        "a declaration alone moves nothing"
    );
    window.press(150.0, 50.0);
    window.drag(20.0, 50.0);
    window.release(20.0, 50.0);
    assert_eq!(
        window.snapshots(),
        [
            Snapshot {
                split: SPLIT,
                panes: vec![
                    (FIRST, 150.0, true),
                    (SECOND, 351.0, false),
                    (THIRD, 249.0, false)
                ],
                active: true,
            },
            Snapshot {
                split: SPLIT,
                panes: vec![
                    (FIRST, 150.0, true),
                    (SECOND, 351.0, false),
                    (THIRD, 249.0, false)
                ],
                active: false,
            },
        ]
    );
    Ok(())
}

#[test]
fn an_unsubscribed_split_posts_nothing_until_it_subscribes() -> TestResult {
    let mut props = split(Direction::Row, 601.0, 100.0);
    let mut quiet = Split {
        split_change: false,
        ..Split::default()
    };
    props.view = ViewDeclarations {
        split: Some(quiet),
        ..ViewDeclarations::default()
    }
    .into();
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        mount(props, vec![plain(200.0), plain(150.0), plain(249.0)]),
    )?;
    window.press(200.0, 50.0);
    window.drag(180.0, 50.0);
    window.release(180.0, 50.0);
    window.commit(vec![resize(701.0, 100.0)])?;
    window.commit(vec![request(SECOND, Some(100.0), None)?])?;
    window.commit(vec![hide(THIRD, true)])?;
    // Every change above moved the panes, and none posted.
    assert_ne!(window.pane(FIRST).map(|(size, _)| size), Some(200.0));
    assert!(window.snapshots().is_empty());
    // Subscribing posts nothing by itself: the split kept observing its panes.
    quiet.split_change = true;
    window.commit(vec![Op::Patch {
        id: id(SPLIT),
        props: PropsPatch {
            view: tansy_core::ViewPatch {
                split: Patch::Set(quiet),
                ..tansy_core::ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    }])?;
    assert!(window.snapshots().is_empty());
    window.commit(vec![hide(THIRD, false)])?;
    assert_eq!(window.snapshots().len(), 1);
    Ok(())
}

#[test]
fn resizes_requests_and_pane_list_changes_post_snapshots() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        mount(
            split(Direction::Row, 601.0, 100.0),
            vec![plain(200.0), plain(400.0)],
        ),
    )?;
    // A container resize: the equal-priority panes absorb 300 points in proportion.
    window.commit(vec![resize(901.0, 100.0)])?;
    assert_eq!(
        window.snapshots(),
        [shown(&[(FIRST, 300.0), (SECOND, 600.0)], false)]
    );
    // A request: the pane keeps its size and its sibling absorbs.
    window.commit(vec![request(FIRST, Some(100.0), None)?])?;
    assert_eq!(
        window.snapshots(),
        [shown(&[(FIRST, 100.0), (SECOND, 800.0)], false)]
    );
    // A request that changes nothing posts nothing.
    window.commit(vec![request(FIRST, Some(100.0), None)?])?;
    assert!(window.snapshots().is_empty());
    // A collapse request: the collapsed pane is listed with its return size.
    window.commit(vec![request(FIRST, None, Some(true))?])?;
    assert_eq!(
        window.snapshots(),
        [Snapshot {
            split: SPLIT,
            panes: vec![(FIRST, 100.0, true), (SECOND, 901.0, false)],
            active: false,
        }]
    );
    window.commit(vec![request(FIRST, None, Some(false))?])?;
    assert_eq!(
        window.snapshots(),
        [shown(&[(FIRST, 100.0), (SECOND, 800.0)], false)]
    );
    // Hiding and unhiding a pane change the pane list.
    window.commit(vec![hide(SECOND, true)])?;
    assert_eq!(window.snapshots(), [shown(&[(FIRST, 901.0)], false)]);
    window.commit(vec![hide(SECOND, false)])?;
    assert_eq!(
        window.snapshots(),
        [shown(&[(FIRST, 100.0), (SECOND, 800.0)], false)]
    );
    // An absolute overlay is not a pane; a new child is.
    let overlay = Props {
        style: Style {
            position: Some(Position::Absolute),
            ..sized(10.0, 10.0)
        }
        .into(),
        ..Props::default()
    };
    window.commit(vec![view(THIRD, overlay), append(SPLIT, THIRD)])?;
    assert!(window.snapshots().is_empty());
    window.commit(vec![view(THIRD + 1, plain(1.0)), append(SPLIT, THIRD + 1)])?;
    let snapshots = window.snapshots();
    assert_eq!(snapshots.len(), 1);
    assert_eq!(
        snapshots.first().map(|snapshot| snapshot
            .panes
            .iter()
            .map(|pane| pane.0)
            .collect::<Vec<_>>()),
        Some(vec![FIRST, SECOND, THIRD + 1])
    );
    Ok(())
}

#[test]
fn a_window_resize_posts_the_stretched_split_sizes() -> TestResult {
    let mut props = split(Direction::Row, 0.0, 100.0);
    // No width: the root stretches the split across the window.
    props.style = Style {
        height: sized(0.0, 100.0).height,
        ..Style::default()
    }
    .into();
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, mount(props, vec![plain(200.0), plain(400.0)]))?;
    let width = |window: &mut Window| {
        window
            .painted(SPLIT)
            .map(|bounds| f32::from(bounds.size.width))
    };
    assert!(window.snapshots().is_empty());
    window.cx.simulate_resize(size(px(1001.0), px(600.0)));
    window.cx.run_until_parked();
    assert_eq!(width(&mut window), Some(1001.0));
    let snapshots = window.snapshots();
    assert_eq!(snapshots.len(), 1);
    let total: f64 = snapshots
        .iter()
        .flat_map(|snapshot| snapshot.panes.iter().map(|pane| pane.1))
        .sum();
    assert!(
        (total - 1000.0).abs() < 0.02,
        "panes share 1000 points: {total}"
    );
    Ok(())
}

#[test]
fn hiding_detaching_or_destroying_a_split_drops_what_it_owed() -> TestResult {
    let restore: [(Vec<Op>, Vec<Op>); 2] = [
        (vec![hide(SPLIT, true)], vec![hide(SPLIT, false)]),
        (
            vec![Op::Remove {
                parent: id(0),
                child: id(SPLIT),
            }],
            vec![append(0, SPLIT)],
        ),
    ];
    for (retire, revive) in restore {
        let mut app = TestAppContext::single();
        let mut window = Window::new(&mut app, three())?;
        window.press(200.0, 50.0);
        // The release and the retiring commit land before one frame.
        window.turn(vec![released(200.0, 50.0)], retire)?;
        assert_eq!(window.phase(), Some("idle"));
        assert!(window.snapshots().is_empty());
        // Back on screen with nothing changed, it owes nothing.
        window.commit(revive)?;
        assert!(window.snapshots().is_empty());
        window.commit(vec![resize(701.0, 100.0)])?;
        assert_eq!(
            window.snapshots().len(),
            1,
            "it posts again once sizes change"
        );
    }
    // A destroyed split posts nothing for the move its last frame never resolved,
    // and its channel is retired with it.
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, three())?;
    window.press(200.0, 50.0);
    window.turn(vec![moved(150.0, 50.0)], detach_and_destroy(0, SPLIT))?;
    assert!(window.snapshots().is_empty());
    Ok(())
}

#[test]
fn redraw_divider_release_draws_without_another_input() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, three())?;
    window.press(200.0, 50.0);
    window.drag(170.0, 50.0);
    window.snapshots();
    let before = window
        .cx
        .update(|_, cx| window.entity.read(cx).renderer.frames());
    window.release(170.0, 50.0);
    let after = window
        .cx
        .update(|_, cx| window.entity.read(cx).renderer.frames());
    assert_eq!(after, before + 1);
    assert_eq!(window.dragged(), None);
    assert_eq!(
        window.snapshots(),
        [shown(
            &[(FIRST, 170.0), (SECOND, 180.0), (THIRD, 249.0)],
            false
        )]
    );
    Ok(())
}

#[test]
fn closing_sheet_cancels_a_split_drag_in_its_subtree() -> TestResult {
    let mut ops = three();
    ops.push(Op::Patch {
        id: id(SPLIT),
        props: PropsPatch {
            view: Patch::Set(Layer::Sheet(tansy_core::SheetLayer::default())).into(),
            ..PropsPatch::default()
        },
    });
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, ops)?;
    // Native centres the sheet, so the divider is found from where the split painted.
    let origin = window
        .painted(SPLIT)
        .ok_or("sheet split not painted")?
        .origin;
    let (x, y) = (f32::from(origin.x), f32::from(origin.y));
    window.press(x + 200.0, y + 50.0);
    window.drag(x + 190.0, y + 50.0);
    assert!(window.dragged().is_some());
    window.commit(vec![Op::Patch {
        id: id(SPLIT),
        props: PropsPatch {
            view: Patch::Set(Layer::Sheet(tansy_core::SheetLayer { open: false })).into(),
            ..PropsPatch::default()
        },
    }])?;
    assert_eq!(window.dragged(), None);
    Ok(())
}

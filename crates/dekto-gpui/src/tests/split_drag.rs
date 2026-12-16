//! Split divider paint, pointer bands, cursors and drags through the production
//! element in GPUI's scale-2 test window, with real pinned Taffy laying the panes out,
//! and the `split_change` snapshots they, resizes, requests and visibility post (SV-5).
use super::color_pairs::{flip, notice};
use super::support::{TestWindow, logical, rgba8, test_window_harness};
use super::system_colors::{ACCENT, PURPLE, open_with_accent};
use super::{fixtures::*, *};
use dekto_core::{
    Color, ColorScheme, ColorValue, Direction, DividerDrag, Layer, Patch, PopoverAlign,
    PopoverAnchor, PopoverInitialFocus, PopoverLayer, PopoverNavigation, PopoverSide, Position,
    PropsPatch, Split, SplitPane, SplitPaneRequest, SplitThickness, ViewDeclarations,
};
use gpui::{CursorStyle, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput};

mod own_sizes;
mod random;
mod rows;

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

/// A split `width` × `height` with a one-point divider in `DIVIDER`.
pub(super) fn split(direction: Direction, width: f64, height: f64) -> Props {
    ruled(direction, width, height, DividerDrag::Adjacent, 0.0)
}

/// `split` with an explicit drag rule and divider inset.
fn ruled(direction: Direction, width: f64, height: f64, drag: DividerDrag, inset: f64) -> Props {
    Props {
        view: ViewDeclarations {
            split: Some(Split {
                direction,
                thickness: SplitThickness::new(1.0).expect("fixture thickness"),
                divider_color: DIVIDER.into(),
                split_change: true,
                drag,
                divider_inset: number(inset),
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
        focusable: true.into(),
        ..Props::default()
    }
}

pub(super) fn plain(size: f64) -> Props {
    pane(size, 0.0, OPEN, false, false)
}

/// The split at the window origin with `panes` in order, `FIRST` onwards.
pub(super) fn mount(props: Props, panes: Vec<Props>) -> Vec<Op> {
    let mut ops = vec![view(SPLIT, props), append(0, SPLIT)];
    for (offset, pane) in (0_u64..).zip(panes) {
        ops.push(view(FIRST + offset, pane));
        ops.push(append(SPLIT, FIRST + offset));
    }
    ops
}

/// `ops` with every create first, in the order of their IDs that a batch must have.
fn creates_first(mut ops: Vec<Op>) -> Vec<Op> {
    ops.sort_by_key(|op| match op {
        Op::Create { id, .. } => id.get(),
        _ => u64::MAX,
    });
    ops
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
            view: dekto_core::ViewPatch {
                split_pane: Patch::Set(SplitPane {
                    min: number(min),
                    max: (max.is_finite()).then(|| number(max)),
                    ..SplitPane::default()
                }),
                ..dekto_core::ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    }
}

struct Window {
    base: TestWindow,
}

test_window_harness!(Window);

impl Window {
    fn new(app: &mut TestAppContext, ops: Vec<Op>) -> Result<Self, Box<dyn Error>> {
        let mut base = TestWindow::open(app).parking();
        base.commit(ops)?;
        Ok(Self { base })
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

    /// The size pane `node` was laid out at, and its collapse.
    fn pane(&mut self, node: u64) -> Option<(f64, bool)> {
        self.read_with(|surface, cx| {
            let state = surface.tree(cx).pane_state(id(node))?;
            Some((state.size?.get(), state.collapsed))
        })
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
                .map(|quad| logical(quad.bounds, scale))
                .collect()
        })
    }

    fn band(&mut self, x: f32, y: f32) -> Option<NodeId> {
        let entity = self.entity.clone();
        self.cx.update(|_, cx| {
            entity.update(cx, |surface, _| {
                surface.renderer.divider_split_at(point(px(x), px(y)))
            })
        })
    }

    /// The divider cursor the element applies this frame, as it asks for it.
    fn cursor(&mut self) -> Option<(CursorStyle, bool)> {
        let entity = self.entity.clone();
        self.cx.update(|_, cx| {
            entity.update(cx, |surface, cx| {
                surface.lease(cx, |renderer, core, _| {
                    let tree = &mut core.tree;
                    renderer
                        .divider_cursor(tree)
                        .map(|cursor| (cursor.style, cursor.held))
                })
            })
        })
    }

    fn dragged(&mut self) -> Option<DraggedPanes> {
        self.read(|surface| surface.renderer.dragged_panes())
    }

    fn phase(&mut self) -> Option<&'static str> {
        self.phase_of(SPLIT)
    }

    fn phase_of(&mut self, split: u64) -> Option<&'static str> {
        self.read(|surface| surface.renderer.split_phase(id(split)))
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
            .update(|window, cx| -> Result<(), dekto_core::ApplyError> {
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
    // The middle pane is pinned to a size, so the first absorbs the collapsed space.
    window.commit(vec![
        hide(SECOND, false),
        request(SECOND, Some(150.0), None)?,
        Op::SetSplitPane(dekto_core::SplitPaneRequest::new(
            id(THIRD),
            None,
            Some(true),
        )?),
    ])?;
    assert_eq!(window.painted(FIRST), Some(rect(0.0, 0.0, 450.0, 100.0)));
    assert_eq!(window.quads(DIVIDER), [rect(450.0, 0.0, 1.0, 100.0)]);
    Ok(())
}

/// The default divider is black on a light window and white on a dark one, as macOS draws it.
#[test]
fn a_flip_and_a_new_accent_redraw_the_dividers_with_no_batch_no_event_and_no_layout() -> TestResult
{
    let drawn = [rect(200.0, 0.0, 1.0, 100.0)];
    let (black, white) = (Color::from([0, 0, 0, 38]), Color::from([255, 255, 255, 38]));
    let colored = |color: Option<ColorValue>| {
        let mut split = Split {
            thickness: SplitThickness::new(1.0).expect("fixture thickness"),
            ..Split::default()
        };
        if let Some(color) = color {
            split.divider_color = color;
        }
        split
    };
    let mut app = TestAppContext::single();
    let (base, accent) = open_with_accent(&mut app);
    let mut window = Window { base };
    let props = Props {
        view: ViewDeclarations {
            split: Some(colored(None)),
            ..ViewDeclarations::default()
        }
        .into(),
        style: sized(401.0, 100.0).into(),
        ..Props::default()
    };
    window.commit(mount(props, vec![plain(200.0), plain(200.0)]))?;
    window.take_events();
    assert_eq!(window.quads(black), drawn);

    let before = window.counters();
    flip(&mut window, ColorScheme::Dark);
    assert_eq!(window.quads(white), drawn);
    assert_eq!(window.quads(black), []);
    let work = window.counters() - before;
    assert_eq!(work.styled, 0);
    assert_eq!(work.layout_writes, 0);
    assert_eq!(work.measures, 0);

    window.commit(vec![Op::Patch {
        id: id(SPLIT),
        props: PropsPatch {
            view: dekto_core::ViewPatch {
                split: Patch::Set(colored(Some(ACCENT))),
                ..dekto_core::ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    }])?;
    let before = window.counters();
    accent.set(Some(PURPLE));
    notice(&mut window);
    assert_eq!(window.quads(PURPLE), drawn);
    let work = window.counters() - before;
    assert_eq!(work.layout_writes, 0);
    assert_eq!(work.measures, 0);
    assert!(window.take_events().is_empty(), "JS is told nothing");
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
    window.press((300.0, 50.0));
    window.release((300.0, 50.0));
    assert_eq!(window.posted(), ["focus:65538", "press:65538"]);
    window.press((200.0, 50.0));
    assert_eq!(
        window.dragged(),
        Some(DraggedPanes {
            leading: id(FIRST),
            trailing: id(SECOND)
        })
    );
    window.release((200.0, 50.0));
    assert_eq!(window.posted(), Vec::<String>::new());
    assert_eq!(window.blocking_focus_target(), Some(id(SECOND)));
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
    window.press((200.0, 50.0));
    window.drag((120.0, 50.0));
    assert_eq!(window.pane(FIRST), Some((150.0, false)));
    assert_eq!(window.pane(SECOND), Some((450.0, false)));
    window.drag((500.0, 50.0));
    assert_eq!(window.pane(FIRST), Some((300.0, false)));
    assert_eq!(window.pane(SECOND), Some((300.0, false)));
    window.drag((260.0, 50.0));
    window.release((260.0, 50.0));
    // Laid out where the drag left the panes.
    assert_eq!(window.painted(SECOND), Some(rect(261.0, 0.0, 340.0, 100.0)));
    // The trailing pane's limits bind the other way round.
    window.commit(vec![
        redeclare(FIRST, 0.0, OPEN),
        redeclare(SECOND, 250.0, 420.0),
    ])?;
    window.press((260.0, 50.0));
    window.drag((0.0, 50.0));
    assert_eq!(window.pane(FIRST), Some((180.0, false)));
    window.drag((600.0, 50.0));
    assert_eq!(window.pane(FIRST), Some((350.0, false)));
    window.release((600.0, 50.0));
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
    window.press((200.0, 50.0));
    window.drag((51.0, 50.0));
    assert_eq!(window.pane(FIRST), Some((100.0, false)));
    window.drag((49.0, 50.0));
    // Collapsed at its stored size; the other pane takes the divider's space too.
    assert_eq!(window.pane(FIRST), Some((100.0, true)));
    assert_eq!(window.pane(SECOND), Some((601.0, false)));
    assert_eq!(window.painted(SECOND), Some(rect(0.0, 0.0, 601.0, 100.0)));
    assert!(window.quads(DIVIDER).is_empty());
    window.drag((70.0, 50.0));
    assert_eq!(window.pane(FIRST), Some((100.0, false)));
    assert_eq!(window.painted(SECOND), Some(rect(101.0, 0.0, 500.0, 100.0)));
    // The trailing pane collapses the same way.
    window.drag((560.0, 50.0));
    assert_eq!(
        window.pane(SECOND).map(|(_, collapsed)| collapsed),
        Some(true)
    );
    assert_eq!(window.pane(FIRST), Some((601.0, false)));
    window.drag((450.0, 50.0));
    assert_eq!(window.pane(SECOND), Some((150.0, false)));
    window.release((450.0, 50.0));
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
    window.press((3.0, 50.0));
    assert_eq!(
        window.dragged(),
        Some(DraggedPanes {
            leading: id(FIRST),
            trailing: id(SECOND)
        })
    );
    window.drag((30.0, 50.0));
    assert_eq!(window.pane(FIRST), Some((150.0, true)));
    window.drag((160.0, 50.0));
    window.release((160.0, 50.0));
    assert_eq!(window.pane(FIRST), Some((160.0, false)));
    assert_eq!(window.painted(SECOND), Some(rect(161.0, 0.0, 441.0, 100.0)));
    // The trailing grip ends at the content end. The divider's leading edge follows
    // the pointer, as it does from the leading grip.
    assert_eq!(window.band(595.1, 50.0), Some(id(SPLIT)));
    window.press((599.0, 50.0));
    assert_eq!(
        window.dragged(),
        Some(DraggedPanes {
            leading: id(SECOND),
            trailing: id(THIRD)
        })
    );
    window.drag((480.0, 50.0));
    window.release((480.0, 50.0));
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
    window.press((200.0, 50.0));
    assert_eq!(window.phase(), Some("active"));
    window.release((200.0, 50.0));
    // The release's frame posts the snapshot it owed, once, and owes nothing more.
    assert_eq!(window.phase(), Some("idle"));
    assert_eq!(window.snapshots(), [resting]);
    window.hover((100.0, 50.0));
    assert!(window.snapshots().is_empty());
    // A move without the button is a release that went elsewhere.
    window.press((351.0, 50.0));
    window.hover((300.0, 50.0));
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
        window.press((200.0, 50.0));
        window.drag((190.0, 50.0));
        assert_eq!(window.pane(FIRST), Some((190.0, false)));
        window.commit(teardown)?;
        assert_eq!(window.dragged(), None);
        assert_eq!(window.phase(), Some("idle"));
        window.drag((100.0, 50.0));
        window.release((100.0, 50.0));
        assert_eq!(window.phase(), Some("idle"));
    }
    // Destroying the split itself drops its state with the drag.
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, three())?;
    window.press((200.0, 50.0));
    window.commit(detach_and_destroy(0, SPLIT))?;
    assert_eq!(window.dragged(), None);
    window.release((200.0, 50.0));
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
    window.hover((100.0, 50.0));
    assert_eq!(window.cursor(), None);
    // The leading pane is at its minimum: the divider can only move right.
    window.hover((200.0, 50.0));
    assert_eq!(window.cursor(), Some((CursorStyle::ResizeRight, false)));
    window.press((200.0, 50.0));
    window.drag((300.0, 50.0));
    assert_eq!(window.cursor(), Some((CursorStyle::ResizeLeftRight, true)));
    window.drag((700.0, 50.0));
    assert_eq!(window.cursor(), Some((CursorStyle::ResizeLeft, true)));
    window.release((700.0, 50.0));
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
    window.hover((50.0, 200.0));
    assert_eq!(window.cursor(), Some((CursorStyle::ResizeUpDown, false)));
    window.hover((50.0, 210.0));
    assert_eq!(window.cursor(), None);
    Ok(())
}

#[test]
fn the_drag_cursor_stays_off_the_band_and_outside_the_split() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, three())?;
    window.press((200.0, 50.0));
    window.drag((220.0, 400.0));
    assert_eq!(window.band(220.0, 400.0), None);
    assert_eq!(window.cursor(), Some((CursorStyle::ResizeLeftRight, true)));
    assert_eq!(window.pane(FIRST), Some((220.0, false)));
    window.release((220.0, 400.0));
    assert_eq!(window.cursor(), None);
    Ok(())
}

#[test]
fn a_held_drag_keeps_its_panes_rigid_while_the_split_resizes() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, three())?;
    window.press((200.0, 50.0));
    window.drag((180.0, 50.0));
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
    window.release((180.0, 50.0));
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
    window.press((200.0, 50.0));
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
    window.drag((170.0, 50.0));
    assert!(window.snapshots().is_empty());
    window.drag((160.0, 50.0));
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
            view: dekto_core::ViewPatch {
                split_pane: Patch::Set(SplitPane {
                    min: number(100.0),
                    collapsible: true,
                    ..SplitPane::default()
                }),
                ..dekto_core::ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    }])?;
    assert!(
        window.snapshots().is_empty(),
        "a declaration alone moves nothing"
    );
    window.press((150.0, 50.0));
    window.drag((20.0, 50.0));
    window.release((20.0, 50.0));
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
    window.press((200.0, 50.0));
    window.drag((180.0, 50.0));
    window.release((180.0, 50.0));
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
            view: dekto_core::ViewPatch {
                split: Patch::Set(quiet),
                ..dekto_core::ViewPatch::default()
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
fn requests_and_pane_list_changes_post_snapshots_and_resizes_none() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        mount(
            split(Direction::Row, 601.0, 100.0),
            vec![plain(200.0), plain(400.0)],
        ),
    )?;
    // A container resize: the equal-priority panes absorb 300 points in proportion, and
    // their own sizes stay 200 and 400.
    window.commit(vec![resize(901.0, 100.0)])?;
    assert_eq!(window.pane(FIRST), Some((300.0, false)));
    assert_eq!(window.pane(SECOND), Some((600.0, false)));
    assert!(window.snapshots().is_empty());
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
            panes: vec![(FIRST, 100.0, true), (SECOND, 800.0, false)],
            active: false,
        }]
    );
    assert_eq!(window.pane(SECOND), Some((901.0, false)));
    window.commit(vec![request(FIRST, None, Some(false))?])?;
    assert_eq!(
        window.snapshots(),
        [shown(&[(FIRST, 100.0), (SECOND, 800.0)], false)]
    );
    // Hiding and unhiding a pane change the pane list.
    window.commit(vec![hide(SECOND, true)])?;
    assert_eq!(window.snapshots(), [shown(&[(FIRST, 100.0)], false)]);
    assert_eq!(window.pane(FIRST), Some((901.0, false)));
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
fn a_window_resize_stretches_a_split_and_posts_nothing() -> TestResult {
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
    let panes = [FIRST, SECOND].map(|node| window.pane(node).expect("a pane").0);
    let total: f64 = panes.iter().sum();
    assert!(
        (total - 1000.0).abs() < 0.02,
        "panes share 1000 points: {total}"
    );
    assert!(window.snapshots().is_empty());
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
        window.press((200.0, 50.0));
        // The release and the retiring commit land before one frame.
        window.turn(vec![released(200.0, 50.0)], retire)?;
        assert_eq!(window.phase(), Some("idle"));
        assert!(window.snapshots().is_empty());
        // Back on screen with nothing changed, it owes nothing.
        window.commit(revive)?;
        assert!(window.snapshots().is_empty());
        window.commit(vec![request(FIRST, Some(150.0), None)?])?;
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
    window.press((200.0, 50.0));
    window.turn(vec![moved(150.0, 50.0)], detach_and_destroy(0, SPLIT))?;
    assert!(window.snapshots().is_empty());
    Ok(())
}

#[test]
fn redraw_divider_release_draws_without_another_input() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, three())?;
    window.press((200.0, 50.0));
    window.drag((170.0, 50.0));
    window.snapshots();
    let before = window
        .base
        .cx
        .update(|_, cx| window.base.entity.read(cx).renderer.frames());
    window.release((170.0, 50.0));
    let after = window
        .base
        .cx
        .update(|_, cx| window.base.entity.read(cx).renderer.frames());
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
            view: Patch::Set(Layer::Sheet(dekto_core::SheetLayer::default())).into(),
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
    window.press((x + 200.0, y + 50.0));
    window.drag((x + 190.0, y + 50.0));
    assert!(window.dragged().is_some());
    window.commit(vec![Op::Patch {
        id: id(SPLIT),
        props: PropsPatch {
            view: Patch::Set(Layer::Sheet(dekto_core::SheetLayer { open: false })).into(),
            ..PropsPatch::default()
        },
    }])?;
    assert_eq!(window.dragged(), None);
    Ok(())
}

const FOURTH: u64 = 65_540;

/// 150 + 1 + 150 + 1 + 150 + 1 + 151 across 604 points under `drag`: dividers at
/// 150, 301 and 452.
fn four(drag: DividerDrag, panes: [Props; 4]) -> Vec<Op> {
    mount(ruled(Direction::Row, 604.0, 100.0, drag, 0.0), panes.into())
}

fn four_plain() -> [Props; 4] {
    [plain(150.0), plain(150.0), plain(150.0), plain(151.0)]
}

/// Every pane's native size, `FIRST` to `FOURTH`.
fn sizes(window: &mut Window) -> Vec<Option<(f64, bool)>> {
    (FIRST..=FOURTH).map(|node| window.pane(node)).collect()
}

fn open(sizes: [f64; 4]) -> Vec<Option<(f64, bool)>> {
    sizes.into_iter().map(|size| Some((size, false))).collect()
}

#[test]
fn last_drag_trades_with_the_last_pane_only() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, four(DividerDrag::Last, four_plain()))?;
    assert_eq!(sizes(&mut window), open([150.0, 150.0, 150.0, 151.0]));
    window.press((150.0, 50.0));
    assert_eq!(
        window.dragged(),
        Some(DraggedPanes {
            leading: id(FIRST),
            trailing: id(FOURTH)
        })
    );
    window.drag((250.0, 50.0));
    assert_eq!(sizes(&mut window), open([250.0, 150.0, 150.0, 51.0]));
    // Laid out in the next frame: the middle panes move along, at their sizes.
    assert_eq!(window.painted(SECOND), Some(rect(251.0, 0.0, 150.0, 100.0)));
    assert_eq!(window.painted(FOURTH), Some(rect(553.0, 0.0, 51.0, 100.0)));
    // Dragging left grows the last pane.
    window.drag((50.0, 50.0));
    assert_eq!(sizes(&mut window), open([50.0, 150.0, 150.0, 251.0]));
    window.release((50.0, 50.0));
    assert_eq!(sizes(&mut window), open([50.0, 150.0, 150.0, 251.0]));
    assert_eq!(window.painted(FOURTH), Some(rect(353.0, 0.0, 251.0, 100.0)));
    assert_eq!(
        window.snapshots().last(),
        Some(&shown(
            &[
                (FIRST, 50.0),
                (SECOND, 150.0),
                (THIRD, 150.0),
                (FOURTH, 251.0)
            ],
            false
        ))
    );
    Ok(())
}

#[test]
fn adjacent_drags_keep_their_v35_results() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, four(DividerDrag::Adjacent, four_plain()))?;
    window.press((150.0, 50.0));
    assert_eq!(
        window.dragged(),
        Some(DraggedPanes {
            leading: id(FIRST),
            trailing: id(SECOND)
        })
    );
    window.drag((250.0, 50.0));
    assert_eq!(sizes(&mut window), open([250.0, 50.0, 150.0, 151.0]));
    window.drag((50.0, 50.0));
    assert_eq!(sizes(&mut window), open([50.0, 250.0, 150.0, 151.0]));
    window.drag((-500.0, 50.0));
    assert_eq!(sizes(&mut window), open([0.0, 300.0, 150.0, 151.0]));
    window.release((-500.0, 50.0));
    assert_eq!(window.painted(SECOND), Some(rect(1.0, 0.0, 300.0, 100.0)));
    Ok(())
}

#[test]
fn the_divider_before_the_last_pane_drags_as_adjacent() -> TestResult {
    let script = [480.0, 360.0, 700.0, -100.0, 455.0];
    let mut results = Vec::new();
    for drag in [DividerDrag::Adjacent, DividerDrag::Last] {
        let mut app = TestAppContext::single();
        let panes = [
            plain(150.0),
            plain(150.0),
            pane(150.0, 40.0, 200.0, false, false),
            pane(151.0, 30.0, 220.0, false, false),
        ];
        let mut window = Window::new(&mut app, four(drag, panes))?;
        window.press((452.0, 50.0));
        assert_eq!(
            window.dragged(),
            Some(DraggedPanes {
                leading: id(THIRD),
                trailing: id(FOURTH)
            })
        );
        let mut steps = Vec::new();
        for x in script {
            window.drag((x, 50.0));
            steps.push((sizes(&mut window), window.cursor()));
        }
        window.release((455.0, 50.0));
        steps.push((sizes(&mut window), window.cursor()));
        results.push(steps);
    }
    assert_eq!(results.first(), results.last());
    Ok(())
}

#[test]
fn last_drag_stops_at_either_panes_limit_and_others_keep_their_sizes() -> TestResult {
    let mut app = TestAppContext::single();
    let panes = [
        pane(150.0, 100.0, OPEN, false, false),
        plain(150.0),
        plain(150.0),
        pane(151.0, 60.0, 180.0, false, false),
    ];
    let mut window = Window::new(&mut app, four(DividerDrag::Last, panes))?;
    window.press((150.0, 50.0));
    // Left: the last pane reaches its 180-point maximum before the first its minimum.
    window.drag((-1000.0, 50.0));
    assert_eq!(sizes(&mut window), open([121.0, 150.0, 150.0, 180.0]));
    assert_eq!(window.cursor(), Some((CursorStyle::ResizeRight, true)));
    // Right: the last pane stops at its 60-point minimum; nothing cascades.
    window.drag((1000.0, 50.0));
    assert_eq!(sizes(&mut window), open([241.0, 150.0, 150.0, 60.0]));
    assert_eq!(window.cursor(), Some((CursorStyle::ResizeLeft, true)));
    window.release((1000.0, 50.0));
    // The leading pane's own minimum binds once the last pane may grow further.
    window.commit(vec![redeclare(FOURTH, 60.0, OPEN)])?;
    window.press((241.0, 50.0));
    window.drag((-1000.0, 50.0));
    assert_eq!(sizes(&mut window), open([100.0, 150.0, 150.0, 201.0]));
    window.release((-1000.0, 50.0));
    // A hovered divider shows the pair's limit: the first pane is at its minimum.
    window.hover((100.0, 50.0));
    assert_eq!(window.cursor(), Some((CursorStyle::ResizeRight, false)));
    // The middle divider pairs the second pane with the last; neither is at a limit.
    window.hover((251.0, 50.0));
    assert_eq!(window.cursor(), Some((CursorStyle::ResizeLeftRight, false)));
    Ok(())
}

#[test]
fn last_drag_never_collapses_a_pane() -> TestResult {
    let mut app = TestAppContext::single();
    let panes = [
        pane(150.0, 100.0, OPEN, true, false),
        plain(150.0),
        plain(150.0),
        pane(151.0, 100.0, OPEN, true, false),
    ];
    let mut window = Window::new(&mut app, four(DividerDrag::Last, panes))?;
    window.press((150.0, 50.0));
    window.drag((-1000.0, 50.0));
    assert_eq!(sizes(&mut window), open([100.0, 150.0, 150.0, 201.0]));
    window.drag((1000.0, 50.0));
    assert_eq!(sizes(&mut window), open([201.0, 150.0, 150.0, 100.0]));
    window.release((1000.0, 50.0));
    // The divider before the last pane does not collapse it either.
    let divider = f32::from(window.painted(FOURTH).ok_or("last pane painted")?.origin.x) - 1.0;
    window.press((divider, 50.0));
    window.drag((1000.0, 50.0));
    assert_eq!(window.pane(FOURTH), Some((100.0, false)));
    window.release((1000.0, 50.0));
    Ok(())
}

#[test]
fn a_hidden_or_collapsed_last_pane_hands_the_trade_to_the_previous_one() -> TestResult {
    // The second pane holds least, so it alone absorbs the freed space.
    let held = |size: f64, priority: u16| -> Result<Props, Box<dyn Error>> {
        Ok(Props {
            view: ViewDeclarations {
                split_pane: Some(SplitPane {
                    default_size: Some(number(size)),
                    priority: dekto_core::SplitPriority::new(priority)?,
                    ..SplitPane::default()
                }),
                ..ViewDeclarations::default()
            }
            .into(),
            ..Props::default()
        })
    };
    for (ops, last) in [
        (vec![hide(FOURTH, true)], (151.0, false)),
        (vec![request(FOURTH, None, Some(true))?], (151.0, true)),
    ] {
        let mut app = TestAppContext::single();
        let panes = [
            held(150.0, 300)?,
            held(150.0, 250)?,
            held(150.0, 300)?,
            held(151.0, 300)?,
        ];
        let mut window = Window::new(&mut app, four(DividerDrag::Last, panes))?;
        window.commit(ops)?;
        let before = sizes(&mut window);
        assert_eq!(
            before,
            [
                Some((150.0, false)),
                Some((302.0, false)),
                Some((150.0, false)),
                Some(last)
            ]
        );
        window.press((150.0, 50.0));
        assert_eq!(
            window.dragged(),
            Some(DraggedPanes {
                leading: id(FIRST),
                trailing: id(THIRD)
            })
        );
        window.drag((190.0, 50.0));
        assert_eq!(
            sizes(&mut window),
            [
                Some((190.0, false)),
                Some((302.0, false)),
                Some((110.0, false)),
                Some(last)
            ]
        );
        window.release((190.0, 50.0));
        assert_eq!(window.painted(THIRD), Some(rect(494.0, 0.0, 110.0, 100.0)));
    }
    Ok(())
}

#[test]
fn divider_inset_shortens_the_fill_but_not_the_band() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        mount(
            ruled(Direction::Row, 401.0, 28.0, DividerDrag::Last, 6.0),
            vec![plain(200.0), plain(200.0)],
        ),
    )?;
    // 28 points less 6 at each end: 16 tall, centred.
    assert_eq!(window.quads(DIVIDER), [rect(200.0, 6.0, 1.0, 16.0)]);
    // The band still spans the whole cross extent.
    assert_eq!(window.band(200.0, 0.25), Some(id(SPLIT)));
    assert_eq!(window.band(200.0, 27.75), Some(id(SPLIT)));
    window.press((200.0, 0.25));
    window.drag((220.0, 0.25));
    window.release((220.0, 0.25));
    assert_eq!(window.pane(FIRST), Some((220.0, false)));
    // An inset of half the extent or more paints nothing; the band remains.
    for inset in [14.0, 20.0] {
        window.commit(vec![Op::Patch {
            id: id(SPLIT),
            props: PropsPatch {
                view: dekto_core::ViewPatch {
                    split: Patch::Set(Split {
                        divider_color: DIVIDER.into(),
                        divider_inset: number(inset),
                        ..Split::default()
                    }),
                    ..dekto_core::ViewPatch::default()
                }
                .into(),
                ..PropsPatch::default()
            },
        }])?;
        assert!(window.quads(DIVIDER).is_empty(), "inset {inset}");
        assert_eq!(window.band(220.0, 14.0), Some(id(SPLIT)));
    }
    // A column split insets its horizontal divider from the left and right.
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        mount(
            ruled(Direction::Column, 40.0, 401.0, DividerDrag::Adjacent, 6.0),
            vec![plain(200.0), plain(200.0)],
        ),
    )?;
    assert_eq!(window.quads(DIVIDER), [rect(6.0, 200.0, 28.0, 1.0)]);
    Ok(())
}

#[test]
fn under_last_a_grip_restores_its_collapsed_pane_and_never_collapses_it_again() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        mount(
            ruled(Direction::Row, 602.0, 100.0, DividerDrag::Last, 0.0),
            vec![
                pane(150.0, 100.0, OPEN, true, true),
                plain(300.0),
                plain(150.0),
            ],
        ),
    )?;
    assert_eq!(window.pane(FIRST), Some((150.0, true)));
    let third = window.pane(THIRD);
    window.press((3.0, 50.0));
    // A grip keeps its own pair: the collapsed pane and its in-flow neighbour.
    assert_eq!(
        window.dragged(),
        Some(DraggedPanes {
            leading: id(FIRST),
            trailing: id(SECOND)
        })
    );
    // The first move restores the pane at least at its minimum, and moving back
    // towards the edge does not collapse it again.
    window.drag((30.0, 50.0));
    assert_eq!(window.pane(FIRST), Some((100.0, false)));
    window.drag((0.0, 50.0));
    assert_eq!(window.pane(FIRST), Some((100.0, false)));
    window.release((0.0, 50.0));
    assert_eq!(
        window.pane(THIRD),
        third,
        "the grip's pair does not include it"
    );
    Ok(())
}

/// A 50 × 20 popover below `anchor`, at the root, passive unless `navigation` says
/// otherwise.
fn anchored(popover: u64, anchor: u64, navigation: PopoverNavigation) -> Vec<Op> {
    let layer = Props {
        view: Layer::Popover(PopoverLayer {
            anchor: PopoverAnchor::Node(id(anchor)),
            side: PopoverSide::Bottom,
            align: PopoverAlign::Start,
            offset: NonNegative::ZERO,
            match_width: false,
            navigation,
            initial_focus: if navigation == PopoverNavigation::None {
                PopoverInitialFocus::Checked
            } else {
                PopoverInitialFocus::First
            },
        })
        .into(),
        style: sized(50.0, 20.0).into(),
        ..Props::default()
    };
    vec![view(popover, layer), append(0, popover)]
}

/// The popovers that requested close since the last take, in posting order.
fn closes(window: &mut Window) -> Vec<u64> {
    window
        .take_events()
        .into_iter()
        .filter(|event| event.kind == EventKind::RequestClose)
        .map(|event| event.node.get())
        .collect()
}

const INNER: u64 = 65_540;

const OUTER: u64 = 65_541;

/// FIRST and SECOND, both collapsible at half their 100-point minimum, across 601
/// points, each holding a 10-point box: INNER in FIRST, OUTER in SECOND.
fn collapsible_with_boxes() -> Vec<Op> {
    let mut ops = mount(
        split(Direction::Row, 601.0, 100.0),
        vec![
            pane(200.0, 100.0, OPEN, true, false),
            pane(400.0, 100.0, OPEN, true, false),
        ],
    );
    for (node, parent) in [(INNER, FIRST), (OUTER, SECOND)] {
        ops.extend([view(node, styled(sized(10.0, 10.0))), append(parent, node)]);
    }
    ops
}

#[test]
fn a_drag_that_collapses_a_pane_closes_the_popovers_anchored_in_it_once_per_collapse() -> TestResult
{
    let mut app = TestAppContext::single();
    let mut ops = collapsible_with_boxes();
    // Anchored to the pane itself: a press on the band inside the pane's box is an
    // anchor press, which does not light-dismiss it.
    ops.extend(anchored(70_000, FIRST, PopoverNavigation::None));
    let mut window = Window::new(&mut app, ops)?;
    assert_eq!(window.painted(70_000), Some(rect(0.0, 100.0, 50.0, 20.0)));
    // The band's leading edge follows the pointer 2 points right of where it pressed.
    window.press((198.0, 50.0));
    assert_eq!(window.phase(), Some("active"));
    // Opened while the drag is held: no press ever reached them.
    let mut opened = anchored(70_001, INNER, PopoverNavigation::None);
    opened.extend(anchored(70_002, OUTER, PopoverNavigation::None));
    window.commit(opened)?;
    assert_eq!(window.painted(70_001), Some(rect(0.0, 10.0, 50.0, 20.0)));
    assert_eq!(window.painted(70_002), Some(rect(201.0, 10.0, 50.0, 20.0)));
    window.take_events();
    window.drag((40.0, 50.0));
    assert_eq!(window.pane(FIRST), Some((200.0, true)));
    assert_eq!(closes(&mut window), [70_000, 70_001]);
    assert_eq!(window.painted(70_000), None);
    assert_eq!(window.painted(70_001), None);
    assert_eq!(window.painted(70_002), Some(rect(0.0, 10.0, 50.0, 20.0)));
    // Still collapsed: nothing more to post.
    window.drag((30.0, 50.0));
    assert_eq!(closes(&mut window), [0_u64; 0]);
    // The restore shows the anchors again before JS closed the popovers, which
    // re-arms them: they paint at their anchors and post nothing.
    window.drag((70.0, 50.0));
    assert_eq!(window.pane(FIRST), Some((100.0, false)));
    assert_eq!(closes(&mut window), [0_u64; 0]);
    assert_eq!(window.painted(70_000), Some(rect(0.0, 100.0, 50.0, 20.0)));
    assert_eq!(window.painted(70_001), Some(rect(0.0, 10.0, 50.0, 20.0)));
    // A second collapse is a second transition.
    window.drag((40.0, 50.0));
    assert_eq!(window.pane(FIRST), Some((100.0, true)));
    assert_eq!(closes(&mut window), [70_000, 70_001]);
    window.release((40.0, 50.0));
    assert_eq!(closes(&mut window), [0_u64; 0]);
    Ok(())
}

#[test]
fn a_drag_that_collapses_the_anchor_of_a_dialog_popover_returns_focus_from_it() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, collapsible_with_boxes())?;
    window.click((400.0, 50.0));
    assert_eq!(window.focus_and_closes(), ["focus:65538"]);
    window.press((198.0, 50.0));
    // A dialog popover anchored in the leading pane opens while the drag is held and
    // takes focus to its first Tab stop.
    let mut opened = anchored(70_000, INNER, PopoverNavigation::Tab);
    opened.extend([view(70_001, stop()), append(70_000, 70_001)]);
    window.commit(opened)?;
    assert_eq!(window.focus_and_closes(), ["blur:65538", "focus:70001"]);
    window.drag((40.0, 50.0));
    assert_eq!(window.pane(FIRST), Some((200.0, true)));
    // Closing is JS's, but focus leaves the layer that stopped drawing at once, for
    // the node it returns to.
    assert_eq!(
        window.focus_and_closes(),
        ["close:70000", "blur:70001", "focus:65538"]
    );
    assert_eq!(window.painted(70_000), None);
    // The restore shows the anchor again before JS closed the popover: it draws and
    // is the blocking layer again, as when a commit shows its anchor.
    window.drag((70.0, 50.0));
    assert_eq!(window.focus_and_closes(), ["blur:65538", "focus:70001"]);
    assert!(window.painted(70_000).is_some());
    // A collapse and the release in one frame: the move changes the blocking layer
    // with no paint between, and the release still ends the drag.
    window.turn(vec![moved(40.0, 50.0), released(40.0, 50.0)], vec![])?;
    assert_eq!(
        window.focus_and_closes(),
        ["close:70000", "blur:70001", "focus:65538"]
    );
    assert_eq!(window.dragged(), None);
    assert_eq!(window.pane(FIRST), Some((100.0, true)));
    Ok(())
}

#[test]
fn a_drag_that_collapses_the_focused_pane_clears_focus() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, collapsible_with_boxes())?;
    window.click((100.0, 50.0));
    assert_eq!(window.focus_and_closes(), ["focus:65537"]);
    window.press((198.0, 50.0));
    window.drag((40.0, 50.0));
    assert_eq!(window.pane(FIRST), Some((200.0, true)));
    assert_eq!(window.focus_and_closes(), ["blur:65537"]);
    window.release((40.0, 50.0));
    Ok(())
}

/// A focusable 20-point box.
fn stop() -> Props {
    Props {
        focusable: true.into(),
        ..styled(sized(20.0, 20.0))
    }
}

#[test]
fn a_collapse_command_closes_the_popovers_anchored_in_its_pane() -> TestResult {
    let mut app = TestAppContext::single();
    let mut ops = collapsible_with_boxes();
    ops.extend(anchored(70_000, INNER, PopoverNavigation::None));
    ops.extend(anchored(70_001, OUTER, PopoverNavigation::None));
    let mut window = Window::new(&mut app, ops)?;
    window.take_events();
    window.commit(vec![request(FIRST, None, Some(true))?])?;
    assert_eq!(window.pane(FIRST), Some((200.0, true)));
    assert_eq!(closes(&mut window), [70_000]);
    assert_eq!(window.painted(70_000), None);
    assert_eq!(window.painted(70_001), Some(rect(0.0, 10.0, 50.0, 20.0)));
    window.commit(vec![request(FIRST, None, Some(false))?])?;
    assert_eq!(closes(&mut window), [0_u64; 0]);
    assert_eq!(window.painted(70_000), Some(rect(0.0, 10.0, 50.0, 20.0)));
    window.commit(vec![request(FIRST, None, Some(true))?])?;
    assert_eq!(closes(&mut window), [70_000]);
    // Dropping the split declaration reveals the collapsed pane, which re-arms it.
    window.commit(vec![Op::Patch {
        id: id(SPLIT),
        props: PropsPatch {
            view: dekto_core::ViewPatch {
                split: Patch::Reset,
                ..dekto_core::ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    }])?;
    assert_eq!(closes(&mut window), [0_u64; 0]);
    assert!(window.painted(70_000).is_some());
    Ok(())
}

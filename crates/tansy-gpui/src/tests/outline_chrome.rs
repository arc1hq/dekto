//! Native outline chrome (O-N2): the leading gutter, disclosure triangles and their
//! pointer slot, through the production element in GPUI's test window, with real
//! pinned Taffy laying rows out.
use super::super::Renderer;
use crate::application::Surface;
use crate::tests::OpenActive;
use gpui::{
    Bounds, Hsla, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, TestAppContext,
    VisualTestContext, point, px,
};
use std::{cell::RefCell, error::Error, rc::Rc};
use tansy_core::{
    Batch, Cursor, Disclosure, DisclosureAction, DisclosureInput, Edges, Event, EventKind,
    ItemExtent, Kind, Layer, Length, ListAxis, ListConfig, ListExtent, ListMetadata,
    ListRowsRequest, ListRun, ListSplice, ModalLayer, NodeId, NonNegative, Op, OutlineRow, Patch,
    Props, PropsPatch, SelectionConfig, SelectionHighlight, SelectionMode, SelectionRange, Style,
    Tree, ViewDeclarations, ViewPatch,
};

type TestResult = Result<(), Box<dyn Error>>;

const LIST: u64 = 65_536;

/// Mounted row `index` is `ROW + 2 × index`; its content View is the next id, so
/// creation order keeps ids rising as core requires.
const ROW: u64 = 65_537;

const CONTENT: u64 = 65_538;

const MODAL: u64 = 80_000;

/// Declared leading padding of every row, inside the native gutter.
const PADDING: f32 = 4.0;

/// Row height of the fixed-extent fixture lists.
const EXTENT: f32 = 20.0;

fn id(value: u64) -> NodeId {
    NodeId::new(value).unwrap_or_else(|error| unreachable!("test ID: {error}"))
}

fn points(value: f64) -> Result<Length, Box<dyn Error>> {
    Ok(Length::Points(NonNegative::new(value)?))
}

fn outline(level: u32, expandable: bool, expanded: bool) -> Result<OutlineRow, Box<dyn Error>> {
    Ok(OutlineRow::new(level, expandable, expanded)?)
}

/// What every fixture row declares beyond its padding and outline declaration.
#[derive(Clone, Copy, Default)]
struct Extra {
    cursor: Option<Cursor>,
    context_menu: bool,
}

/// A row wrapper with the fixture padding, an optional outline declaration and
/// `extra`, holding one 10-point content View.
fn row_ops(
    index: u64,
    declaration: Option<OutlineRow>,
    extra: Extra,
) -> Result<Vec<Op>, Box<dyn Error>> {
    let row = ROW + 2 * index;
    let content = CONTENT + 2 * index;
    Ok(vec![
        Op::Create {
            id: id(row),
            kind: Kind::View(Props {
                view: ViewDeclarations {
                    outline_row: declaration,
                    ..ViewDeclarations::default()
                }
                .into(),
                style: Style {
                    padding: Some(Edges {
                        top: NonNegative::new(0.0)?,
                        right: NonNegative::new(0.0)?,
                        bottom: NonNegative::new(0.0)?,
                        left: NonNegative::new(f64::from(PADDING))?,
                    }),
                    cursor: extra.cursor,
                    ..Style::default()
                }
                .into(),
                context_menu: extra.context_menu,
                ..Props::default()
            }),
        },
        Op::Append {
            parent: id(LIST),
            child: id(row),
        },
        Op::Create {
            id: id(content),
            kind: Kind::View(Props {
                style: Style {
                    width: Some(points(10.0)?),
                    height: Some(points(10.0)?),
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            }),
        },
        Op::Append {
            parent: id(row),
            child: id(content),
        },
    ])
}

fn config(outline: bool) -> Result<ListConfig, Box<dyn Error>> {
    Ok(ListConfig {
        outline,
        axis: ListAxis::Vertical,
        extent: ListExtent::Fixed(ItemExtent::new(f64::from(EXTENT))?),
        windowed: true,
        reorder: false,
        overscan: None,
        row_metadata: ListMetadata::default(),
        selection: Some(SelectionConfig {
            mode: SelectionMode::Multiple,
            allow_empty: true,
            highlight: SelectionHighlight::Native,
        }),
    })
}

struct Window {
    entity: gpui::Entity<Surface>,
    cx: VisualTestContext,
    events: Rc<RefCell<Vec<Event>>>,
}

impl Window {
    /// A 200 by 200 point windowed outline list at the window origin with `count`
    /// logical rows, the first `rows.len()` mounted with these declarations (`None`
    /// mounts an undeclared wrapper) and `extra` props, at device `scale`.
    fn new(
        scale: f32,
        list_outline: bool,
        rows: &[Option<OutlineRow>],
        count: u32,
        extra: Extra,
    ) -> Result<Self, Box<dyn Error>> {
        let mut app = TestAppContext::single();
        let events: Rc<RefCell<Vec<Event>>> = Rc::default();
        let emitted = events.clone();
        let (entity, cx) = app.add_active_window_view(move |window, cx| {
            window.set_scale_factor(scale);
            let mut tree = Tree::default();
            tree.add_root(id(0))
                .unwrap_or_else(|error| unreachable!("test root: {error}"));
            Surface::new(
                tree,
                id(0),
                crate::Options::default().background,
                Rc::new(move |event| emitted.borrow_mut().push(event)),
                window,
                cx,
            )
        });
        let mut window = Self {
            entity,
            cx: cx.clone(),
            events,
        };
        let mut ops = vec![
            Op::Create {
                id: id(LIST),
                kind: Kind::View(Props {
                    focusable: true,
                    list: Some(Box::new(config(list_outline)?)),
                    style: Style {
                        width: Some(points(200.0)?),
                        height: Some(points(200.0)?),
                        ..Style::default()
                    }
                    .into(),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: id(0),
                child: id(LIST),
            },
        ];
        for (index, declaration) in (0_u64..).zip(rows) {
            ops.extend(row_ops(index, *declaration, extra)?);
        }
        let mounted = u32::try_from(rows.len())?;
        ops.push(Op::ListRows(Box::new(ListRowsRequest::new(
            id(LIST),
            1,
            count,
            if mounted == 0 {
                Box::default()
            } else {
                vec![ListRun {
                    start: 0,
                    count: mounted,
                }]
                .into()
            },
            vec![ListSplice {
                at: 0,
                remove: 0,
                insert: count,
            }]
            .into(),
        )?)));
        window.commit(ops)?;
        window.update(|renderer, tree| {
            renderer.window_active(tree, true);
            renderer.set_surface_focused(true);
        });
        window.events.take();
        Ok(window)
    }

    fn commit(&mut self, ops: Vec<Op>) -> TestResult {
        let entity = self.entity.clone();
        self.cx.update(|_, cx| {
            entity.update(cx, |surface, cx| {
                surface.apply(
                    Batch {
                        version: tansy_core::PROTOCOL_VERSION,
                        ops,
                    },
                    cx,
                )
            })
        })?;
        self.cx.run_until_parked();
        Ok(())
    }

    /// Applies `ops` and then dispatches a primary press at `(x, y)` in one update,
    /// so the press resolves against the frame painted before the commit.
    fn commit_then_press(&mut self, ops: Vec<Op>, (x, y): (f32, f32)) -> TestResult {
        let entity = self.entity.clone();
        self.cx
            .update(|window, cx| -> Result<(), tansy_core::ApplyError> {
                entity.update(cx, |surface, cx| {
                    surface.apply(
                        Batch {
                            version: tansy_core::PROTOCOL_VERSION,
                            ops,
                        },
                        cx,
                    )
                })?;
                window.dispatch_event(
                    gpui::PlatformInput::MouseDown(down(
                        (x, y),
                        1,
                        Modifiers::default(),
                        MouseButton::Left,
                    )),
                    cx,
                );
                Ok(())
            })?;
        self.cx.run_until_parked();
        Ok(())
    }

    fn update(&mut self, update: impl FnOnce(&mut Renderer, &mut Tree)) {
        let entity = self.entity.clone();
        self.cx.update(|_, cx| {
            entity.update(cx, |surface, cx| {
                update(&mut surface.renderer, &mut surface.tree);
                cx.notify();
            });
        });
        self.cx.run_until_parked();
    }

    fn read<T>(&mut self, read: impl FnOnce(&Surface) -> T) -> T {
        let entity = self.entity.clone();
        self.cx.update(|_, cx| read(entity.read(cx)))
    }

    fn press_with(
        &mut self,
        at: (f32, f32),
        clicks: usize,
        modifiers: Modifiers,
        button: MouseButton,
    ) {
        self.cx.simulate_event(down(at, clicks, modifiers, button));
    }

    fn press(&mut self, at: (f32, f32)) {
        self.press_with(at, 1, Modifiers::default(), MouseButton::Left);
    }

    fn release(&mut self, (x, y): (f32, f32)) {
        self.cx.simulate_event(MouseUpEvent {
            position: point(px(x), px(y)),
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count: 1,
        });
    }

    fn click(&mut self, at: (f32, f32)) {
        self.press(at);
        self.release(at);
    }

    fn hover(&mut self, (x, y): (f32, f32)) {
        self.cx
            .simulate_mouse_move(point(px(x), px(y)), None, Modifiers::default());
    }

    fn painted(&mut self, node: u64) -> Result<Bounds<Pixels>, Box<dyn Error>> {
        Ok(self
            .read(|surface| surface.renderer.painted_bounds(id(node)))
            .ok_or("node was not painted")?)
    }

    /// The chevrons the latest frame recorded: bounds, clip and colour.
    fn paths(&mut self) -> Vec<(Bounds<Pixels>, Bounds<Pixels>, Hsla)> {
        self.read(|surface| surface.renderer.paint.recorded_paths())
    }

    fn slots(&mut self) -> Vec<(NodeId, Bounds<Pixels>)> {
        self.read(|surface| surface.renderer.hits.painted_disclosures())
    }

    fn events(&mut self) -> Vec<Event> {
        self.events.take()
    }

    fn selection(&mut self) -> (Vec<SelectionRange>, Option<u32>, Option<u32>) {
        self.read(|surface| {
            surface.tree.list_selection(id(LIST)).map_or_else(
                || (Vec::new(), None, None),
                |selection| {
                    (
                        selection.ranges().to_vec(),
                        selection.anchor(),
                        selection.cursor(),
                    )
                },
            )
        })
    }

    fn select(&mut self, index: u32) {
        self.update(|renderer, tree| {
            renderer.replace_selection(
                tree,
                id(LIST),
                vec![SelectionRange {
                    start: index,
                    count: 1,
                }],
                Some(index),
                Some(index),
            );
        });
    }

    fn revision(&mut self) -> Result<u64, Box<dyn Error>> {
        Ok(self
            .read(|surface| {
                surface
                    .tree
                    .list_rows(id(LIST))
                    .map(tansy_core::ListRowsState::revision)
            })
            .ok_or("outline list has a row space")?)
    }
}

fn down(
    (x, y): (f32, f32),
    clicks: usize,
    modifiers: Modifiers,
    button: MouseButton,
) -> MouseDownEvent {
    MouseDownEvent {
        position: point(px(x), px(y)),
        button,
        modifiers,
        click_count: clicks,
        first_mouse: false,
    }
}

fn intents(events: &[Event]) -> Vec<Disclosure> {
    events
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::Disclosure(intent) => {
                assert_eq!(event.node, id(LIST), "disclosure targets the list");
                Some(intent)
            }
            _ => None,
        })
        .collect()
}

fn patch_outline(index: u64, value: Patch<OutlineRow>) -> Op {
    Op::Patch {
        id: id(ROW + 2 * index),
        props: PropsPatch {
            view: ViewPatch {
                outline_row: value,
                ..ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    }
}

/// The disclosure slot centre of mounted row `index` at `level`.
fn slot_centre(index: u32, level: u32) -> (f32, f32) {
    // Small fixture levels and indices, exact in f32.
    #[allow(clippy::cast_precision_loss)]
    let (level, index) = (level as f32, index as f32);
    (
        (level - 1.0) * super::INDENT + super::MARKER / 2.0,
        index * EXTENT + EXTENT / 2.0,
    )
}

/// A three-level fixture: a collapsed root branch, an expanded level-2 branch, a
/// level-2 leaf, a level-4 leaf and a level-1 leaf, then 95 unmounted rows.
fn mixed() -> Result<Vec<Option<OutlineRow>>, Box<dyn Error>> {
    Ok(vec![
        Some(outline(1, true, false)?),
        Some(outline(2, true, true)?),
        Some(outline(2, false, false)?),
        Some(outline(4, false, false)?),
        Some(outline(1, false, false)?),
    ])
}

#[test]
fn gutter_follows_the_level_and_leaves_reserve_the_marker_column() -> TestResult {
    let mut window = Window::new(2.0, true, &mixed()?, 100, Extra::default())?;
    for (index, level) in [(0_u64, 1.0_f32), (1, 2.0), (2, 2.0), (3, 4.0), (4, 1.0)] {
        let content = window.painted(CONTENT + 2 * index)?;
        let row = window.painted(ROW + 2 * index)?;
        assert_eq!(row.origin.x, px(0.0), "row {index} keeps its full width");
        assert_eq!(row.size.width, px(200.0));
        assert_eq!(
            content.origin.x,
            px((level - 1.0) * 16.0 + 20.0 + PADDING),
            "row {index}"
        );
    }
    // A level change moves only that row's content, with no other row restyled.
    let styled = window.read(|surface| surface.renderer.counters.styled);
    window.commit(vec![patch_outline(
        2,
        Patch::Set(outline(3, false, false)?),
    )])?;
    assert_eq!(
        window.painted(CONTENT + 4)?.origin.x,
        px(32.0 + 20.0 + PADDING)
    );
    assert_eq!(
        window.painted(CONTENT + 2)?.origin.x,
        px(16.0 + 20.0 + PADDING)
    );
    assert_eq!(
        window.read(|surface| surface.renderer.counters.styled) - styled,
        1
    );
    Ok(())
}

#[test]
fn chevrons_follow_the_committed_declaration_at_one_and_two_device_pixels() -> TestResult {
    for scale in [1.0_f32, 2.0] {
        let mut window = Window::new(scale, true, &mixed()?, 100, Extra::default())?;
        let paths = window.paths();
        // Only the two branches paint a triangle; leaves and placeholders do not.
        assert_eq!(paths.len(), 2, "scale {scale}");
        let slots = window.slots();
        assert_eq!(
            slots.iter().map(|(row, _)| *row).collect::<Vec<_>>(),
            vec![id(ROW), id(ROW + 2)]
        );
        for ((bounds, _, color), ((_, slot), (index, level))) in
            paths.iter().zip(slots.iter().zip([(0_u32, 1_u32), (1, 2)]))
        {
            assert_eq!(
                *color,
                crate::selection_colors::SelectionColors::FALLBACK.secondary_label
            );
            let (x, y) = slot_centre(index, level);
            assert_eq!(slot.size.width, px(20.0));
            assert_eq!(slot.size.height, px(EXTENT));
            assert_eq!(slot.center(), point(px(x), px(y)));
            // Centred on a device pixel and inside the slot.
            let centre = bounds.center();
            assert!((f32::from(centre.x) - x).abs() < 1e-3);
            assert!((f32::from(centre.y) - y).abs() < 1e-3);
            assert!(slot.contains(&bounds.origin) && slot.contains(&bounds.bottom_right()));
            assert!((x * scale).fract().abs() < 1e-6);
        }
        // Collapsed points right (taller than wide); expanded points down.
        let tall = |bounds: &Bounds<Pixels>| bounds.size.height > bounds.size.width;
        assert!(paths.first().is_some_and(|(bounds, ..)| tall(bounds)));
        assert!(paths.get(1).is_some_and(|(bounds, ..)| !tall(bounds)));
        assert!(paths.iter().all(|(bounds, ..)| {
            f32::from(bounds.size.height.max(bounds.size.width)) <= 8.0 + 1e-3
        }));
        window.commit(vec![
            patch_outline(0, Patch::Set(outline(1, true, true)?)),
            patch_outline(1, Patch::Set(outline(2, true, false)?)),
        ])?;
        let paths = window.paths();
        assert!(paths.first().is_some_and(|(bounds, ..)| !tall(bounds)));
        assert!(paths.get(1).is_some_and(|(bounds, ..)| tall(bounds)));
    }
    Ok(())
}

#[test]
fn chevrons_and_slots_are_clipped_by_the_list() -> TestResult {
    let rows: Vec<_> = (0..16)
        .map(|_| outline(1, true, false).map(Some))
        .collect::<Result<_, _>>()?;
    let mut window = Window::new(2.0, true, &rows, 16, Extra::default())?;
    window.update(|renderer, _| {
        renderer.scroll(point(px(50.0), px(50.0)), point(px(0.0), px(-10.0)));
    });
    let list = window.painted(LIST)?;
    let paths = window.paths();
    assert!(!paths.is_empty());
    for (bounds, clip, _) in &paths {
        assert_eq!(*clip, list, "drawn under the list's clip");
        assert!(bounds.intersects(&list));
    }
    // Row 0 starts 10 points above the list: its slot is cut at the list's top edge.
    let slots = window.slots();
    let first = slots
        .iter()
        .find(|(row, _)| *row == id(ROW))
        .ok_or("row 0 is still partly visible")?;
    assert_eq!(first.1.origin.y, px(0.0));
    assert_eq!(first.1.size.height, px(10.0));
    assert!(slots.iter().all(|(_, slot)| list.contains(&slot.origin)));
    Ok(())
}

#[test]
fn a_slot_press_posts_one_pointer_intent_and_keeps_selection() -> TestResult {
    let mut window = Window::new(2.0, true, &mixed()?, 100, Extra::default())?;
    window.select(3);
    let selection = window.selection();
    let revision = window.revision()?;
    window.press(slot_centre(0, 1));
    let pressed = window.events();
    assert!(
        pressed
            .iter()
            .any(|event| event.node == id(LIST) && event.kind == EventKind::Focus),
        "the press focuses the list"
    );
    assert_eq!(
        intents(&pressed),
        vec![Disclosure::new(
            revision,
            0,
            DisclosureAction::Expand,
            false,
            DisclosureInput::Pointer
        )?]
    );
    assert!(window.read(|surface| surface.renderer.pressed().is_empty()));
    assert!(window.read(|surface| surface.renderer.reorder.is_none()));
    window.release(slot_centre(0, 1));
    assert!(window.events().is_empty(), "the release posts nothing");
    assert_eq!(window.selection(), selection);
    // Option requests the subtree; an expanded row requests collapse.
    window.press_with(
        slot_centre(1, 2),
        1,
        Modifiers {
            alt: true,
            ..Modifiers::default()
        },
        MouseButton::Left,
    );
    window.release(slot_centre(1, 2));
    assert_eq!(
        intents(&window.events()),
        vec![Disclosure::new(
            revision,
            1,
            DisclosureAction::Collapse,
            true,
            DisclosureInput::Pointer
        )?]
    );
    assert_eq!(window.selection(), selection);
    Ok(())
}

#[test]
fn a_double_click_on_the_slot_posts_no_row_action_and_one_intent_per_press() -> TestResult {
    let mut window = Window::new(2.0, true, &mixed()?, 100, Extra::default())?;
    let at = slot_centre(0, 1);
    window.click(at);
    window.press_with(at, 2, Modifiers::default(), MouseButton::Left);
    window.release(at);
    let events = window.events();
    assert_eq!(intents(&events).len(), 2);
    assert!(
        !events
            .iter()
            .any(|event| matches!(event.kind, EventKind::RowAction(_) | EventKind::Press)),
        "{events:?}"
    );
    // The same double-click on row content still activates the row.
    let content = (100.0, EXTENT / 2.0);
    window.click(content);
    window.press_with(content, 2, Modifiers::default(), MouseButton::Left);
    window.release(content);
    let events = window.events();
    assert!(intents(&events).is_empty());
    assert!(
        events
            .iter()
            .any(|event| matches!(event.kind, EventKind::RowAction(_)))
    );
    Ok(())
}

#[test]
fn a_secondary_or_control_press_on_the_slot_routes_to_the_context_menu() -> TestResult {
    let menu = Extra {
        context_menu: true,
        ..Extra::default()
    };
    let mut window = Window::new(2.0, true, &mixed()?, 100, menu)?;
    let at = slot_centre(0, 1);
    window.press_with(at, 1, Modifiers::default(), MouseButton::Right);
    window.press_with(
        at,
        1,
        Modifiers {
            control: true,
            ..Modifiers::default()
        },
        MouseButton::Left,
    );
    let events = window.events();
    assert!(intents(&events).is_empty());
    let menus: Vec<_> = events
        .iter()
        .filter(|event| matches!(event.kind, EventKind::ContextMenu(_)))
        .map(|event| event.node)
        .collect();
    assert_eq!(menus, vec![id(ROW), id(ROW)]);
    Ok(())
}

#[test]
fn a_press_on_a_stale_slot_posts_nothing() -> TestResult {
    let at = slot_centre(0, 1);
    let cases: Vec<(&str, Vec<Op>)> = vec![
        (
            "expansion committed since paint",
            vec![patch_outline(0, Patch::Set(outline(1, true, true)?))],
        ),
        (
            "now a leaf",
            vec![patch_outline(0, Patch::Set(outline(1, false, false)?))],
        ),
        (
            "row destroyed",
            vec![
                Op::Remove {
                    parent: id(LIST),
                    child: id(ROW),
                },
                Op::Remove {
                    parent: id(ROW),
                    child: id(CONTENT),
                },
                Op::Destroy { id: id(CONTENT) },
                Op::Destroy { id: id(ROW) },
                Op::ListRows(Box::new(ListRowsRequest::new(
                    id(LIST),
                    2,
                    99,
                    vec![ListRun { start: 0, count: 4 }].into(),
                    vec![ListSplice {
                        at: 0,
                        remove: 1,
                        insert: 0,
                    }]
                    .into(),
                )?)),
            ],
        ),
        (
            "row space revised",
            vec![Op::ListRows(Box::new(ListRowsRequest::new(
                id(LIST),
                2,
                101,
                vec![ListRun { start: 0, count: 5 }].into(),
                vec![ListSplice {
                    at: 100,
                    remove: 0,
                    insert: 1,
                }]
                .into(),
            )?))],
        ),
    ];
    for (case, ops) in cases {
        let mut window = Window::new(2.0, true, &mixed()?, 100, Extra::default())?;
        let selection = window.selection();
        window.commit_then_press(ops, at)?;
        let events = window.events();
        assert!(intents(&events).is_empty(), "{case}: {events:?}");
        assert_eq!(window.selection(), selection, "{case}");
        assert!(
            !events.iter().any(|event| event.kind == EventKind::Focus),
            "{case}: a stale slot takes the press and moves no focus"
        );
    }
    Ok(())
}

#[test]
fn placeholders_get_no_slot_and_row_content_still_selects() -> TestResult {
    let mut window = Window::new(2.0, true, &mixed()?, 100, Extra::default())?;
    // Row 6 is an unmounted placeholder: where its slot would be, a press does what it
    // does anywhere else on the placeholder.
    window.select(2);
    window.click((100.0, 6.0 * EXTENT + EXTENT / 2.0));
    let elsewhere = window.selection();
    window.select(2);
    window.events();
    window.click(slot_centre(6, 1));
    assert!(intents(&window.events()).is_empty());
    assert_eq!(window.selection(), elsewhere);
    assert!(
        window
            .slots()
            .iter()
            .all(|(row, _)| *row == id(ROW) || *row == id(ROW + 2))
    );
    // A press on mounted branch content past the slot selects it as before.
    window.click((100.0, EXTENT / 2.0));
    assert!(intents(&window.events()).is_empty());
    assert_eq!(
        window.selection(),
        (
            vec![SelectionRange { start: 0, count: 1 }],
            Some(0),
            Some(0)
        )
    );
    // The gutter beside the slot of a deeper branch is row background, not the slot.
    window.click((4.0, EXTENT * 1.5));
    assert!(intents(&window.events()).is_empty());
    assert_eq!(window.selection().2, Some(1));
    Ok(())
}

#[test]
fn a_modal_above_the_list_blocks_the_slot() -> TestResult {
    let mut window = Window::new(2.0, true, &mixed()?, 100, Extra::default())?;
    window.commit(vec![
        Op::Create {
            id: id(MODAL),
            kind: Kind::View(Props {
                view: Layer::Modal(ModalLayer::default()).into(),
                ..Props::default()
            }),
        },
        Op::Append {
            parent: id(0),
            child: id(MODAL),
        },
    ])?;
    window.events();
    window.click(slot_centre(0, 1));
    window.hover(slot_centre(1, 2));
    assert!(intents(&window.events()).is_empty());
    assert!(!window.read(|surface| surface.renderer.interaction.over_disclosure));
    Ok(())
}

#[test]
fn the_slot_shows_the_arrow_over_a_declared_row_cursor() -> TestResult {
    let pointer = Extra {
        cursor: Some(Cursor::Pointer),
        ..Extra::default()
    };
    let mut window = Window::new(2.0, true, &mixed()?, 100, pointer)?;
    window.hover((100.0, EXTENT / 2.0));
    assert_eq!(
        window.read(|surface| surface.renderer.cursor()),
        Cursor::Pointer
    );
    window.hover(slot_centre(0, 1));
    assert_eq!(
        window.read(|surface| surface.renderer.cursor()),
        Cursor::Default
    );
    // A leaf has no slot: its marker column keeps the row's cursor.
    window.hover(slot_centre(2, 2));
    assert_eq!(
        window.read(|surface| surface.renderer.cursor()),
        Cursor::Pointer
    );
    Ok(())
}

#[test]
fn a_frame_without_outline_declarations_records_no_chrome() -> TestResult {
    // The same rows in a plain selectable list: no gutter, triangle or slot, and the
    // per-row region and paint op counts of a list that never had outline support.
    let mut window = Window::new(
        2.0,
        false,
        &[None, None, None, None, None],
        100,
        Extra::default(),
    )?;
    assert!(window.paths().is_empty());
    assert!(window.slots().is_empty());
    for index in 0..5 {
        assert_eq!(window.painted(CONTENT + 2 * index)?.origin.x, px(PADDING));
    }
    let (regions, ops) = window.read(|surface| {
        (
            surface.renderer.hits.region_count(),
            surface.renderer.paint_op_count(),
        )
    });
    // A regression pin: the focusable list's hover region only, and one quad run of
    // two quads, recorded with no outline code reached.
    assert_eq!(regions, 1);
    assert_eq!(ops, (1, 2));
    assert!(window.read(|surface| surface.renderer.outline_rows.is_none()));
    assert!(!window.read(|surface| surface.renderer.interaction.over_disclosure));
    window.click(slot_centre(0, 1));
    assert!(intents(&window.events()).is_empty());
    assert_eq!(window.selection().2, Some(0));
    Ok(())
}

#[test]
fn chevron_palette_tracks_selected_emphasis_and_preserves_ordinary_rows() -> TestResult {
    use crate::selection_colors::SelectionColors;
    let mut window = Window::new(1.0, true, &mixed()?, 100, Extra::default())?;
    let palette = SelectionColors {
        secondary_label: gpui::hsla(0.2, 0.3, 0.4, 0.7),
        alternate_selected_text: gpui::hsla(0.6, 0.7, 0.8, 0.9),
        ..SelectionColors::FALLBACK
    };
    window.select(0);
    window.update(|renderer, tree| {
        renderer.window_active(tree, true);
        renderer.set_surface_focused(true);
        renderer.change_focus(tree, Some(id(LIST)), false);
        renderer.set_selection_colors(tree, &palette);
    });
    let colors = |window: &mut Window| {
        window
            .paths()
            .into_iter()
            .map(|(_, _, color)| color)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        colors(&mut window),
        [palette.alternate_selected_text, palette.secondary_label]
    );
    // Focus inside a row still emphasizes its list.
    window.update(|renderer, tree| renderer.change_focus(tree, Some(id(CONTENT)), false));
    assert_eq!(
        colors(&mut window),
        [palette.alternate_selected_text, palette.secondary_label]
    );
    window.update(|renderer, tree| {
        renderer.set_surface_focused(true);
        renderer.window_active(tree, false);
    });
    assert_eq!(colors(&mut window), [palette.secondary_label; 2]);
    window.update(|renderer, tree| renderer.window_active(tree, true));
    window.select(1);
    assert_eq!(
        colors(&mut window),
        [palette.secondary_label, palette.alternate_selected_text]
    );
    window.cx.update(gpui::Window::blur);
    window.cx.update(|window, _| window.refresh());
    window.cx.run_until_parked();
    assert_eq!(colors(&mut window), [palette.secondary_label; 2]);
    Ok(())
}

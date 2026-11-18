use super::Cursor;
use crate::tests::OpenActive;
use tansy_core::SelectionRange;

#[test]
fn cursor_seeks_then_advances_across_sparse_ranges_without_expanding_them() {
    let ranges = [
        SelectionRange { start: 1, count: 3 },
        SelectionRange {
            start: 10,
            count: 90_000,
        },
    ];
    assert_eq!(Cursor::new(&ranges, 11).next, 1);
    assert_eq!(Cursor::new(&ranges, 100_000).next, 2);
    let mut cursor = Cursor::new(&ranges, 3);
    assert_eq!(cursor.next, 0);
    assert!(cursor.contains(3));
    assert!(!cursor.contains(4));
    assert!(cursor.contains(10));
    assert!(cursor.contains(99));
    assert!(!cursor.contains(90_010));
    assert_eq!(cursor.next, 2);
}

use crate::{
    application::Surface,
    retained::Renderer,
    selection_colors::{SelectionColors, TestReader},
};
use gpui::{Entity, Hsla, TestAppContext, VisualTestContext, px};
use std::{cell::Cell, error::Error, rc::Rc};
use tansy_core::{
    Batch, Color, ItemExtent, Kind, Length, ListAxis, ListConfig, ListExtent, ListMetadata,
    ListRowKind, ListRowMetadata, ListRowsRequest, ListRun, ListSplice, NodeId, NonNegative, Op,
    Props, SelectionConfig, SelectionHighlight, SelectionMode, Style, Tree,
};

type TestResult = Result<(), Box<dyn Error>>;
const LIST: u64 = 65_536;
const OTHER: u64 = 65_537;
const ROW: u64 = 70_000;
const ACTIVE: Hsla = Hsla {
    h: 0.1,
    s: 0.7,
    l: 0.4,
    a: 0.8,
};
const INACTIVE: Hsla = Hsla {
    h: 0.4,
    s: 0.1,
    l: 0.6,
    a: 0.6,
};
const PALETTE: SelectionColors = SelectionColors {
    sheet_backdrop: SelectionColors::FALLBACK.sheet_backdrop,
    active: gpui::hsla(0.9, 0.8, 0.7, 0.6),
    inactive: gpui::hsla(0.8, 0.7, 0.6, 0.5),
    content_active: ACTIVE,
    content_inactive: INACTIVE,
    secondary_label: gpui::hsla(0.7, 0.6, 0.5, 0.4),
    alternate_selected_text: gpui::hsla(0.6, 0.5, 0.4, 0.3),
    stepper: SelectionColors::FALLBACK.stepper,
    stripes: SelectionColors::FALLBACK.stripes,
    ink: SelectionColors::FALLBACK.ink,
    insertion_point: SelectionColors::FALLBACK.insertion_point,
    window_background: SelectionColors::FALLBACK.window_background,
};

const RED: Color = Color {
    r: 255,
    g: 0,
    b: 0,
    a: 255,
};

fn id(value: u64) -> NodeId {
    NodeId::new(value).unwrap_or_else(|error| unreachable!("test identity: {error}"))
}
fn points(value: f64) -> Length {
    Length::Points(
        NonNegative::new(value).unwrap_or_else(|error| unreachable!("test dimension: {error}")),
    )
}
fn config(windowed: bool, native: bool) -> ListConfig {
    ListConfig {
        outline: false,
        axis: ListAxis::Vertical,
        windowed,
        reorder: false,
        selection: Some(SelectionConfig {
            mode: SelectionMode::Multiple,
            allow_empty: true,
            highlight: if native {
                SelectionHighlight::Native
            } else {
                SelectionHighlight::None
            },
        }),
        extent: ListExtent::Fixed(
            ItemExtent::new(20.0).unwrap_or_else(|error| unreachable!("test extent: {error}")),
        ),
        overscan: None,
        row_metadata: ListMetadata::default(),
    }
}

fn test_app(palette: Rc<Cell<SelectionColors>>, reads: Rc<Cell<usize>>) -> TestAppContext {
    let app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(TestReader(Rc::new(move |_| {
            reads.set(reads.get() + 1);
            palette.get()
        })));
    });
    app
}

fn test_surface(window: &mut gpui::Window, cx: &mut gpui::Context<Surface>) -> Surface {
    window.set_scale_factor(1.0);
    let mut tree = Tree::default();
    tree.add_root(id(0))
        .unwrap_or_else(|error| unreachable!("test root: {error}"));
    Surface::new(
        tree,
        id(0),
        crate::Options::default().background,
        Rc::new(|_| {}),
        window,
        cx,
    )
}

struct Harness {
    cx: VisualTestContext,
    view: Entity<Surface>,
    palette: Rc<Cell<SelectionColors>>,
    reads: Rc<Cell<usize>>,
}
impl Harness {
    fn new(
        config: ListConfig,
        count: u32,
        mounted: u32,
        overlay: Style,
    ) -> Result<Self, Box<dyn Error>> {
        let overlay: tansy_core::Overlay = overlay.into();
        let palette = Rc::new(Cell::new(PALETTE));
        let reads = Rc::new(Cell::new(0));
        let mut app = test_app(palette.clone(), reads.clone());
        let (view, cx) = app.add_active_window_view(test_surface);
        let mut harness = Self {
            cx: cx.clone(),
            view,
            palette,
            reads,
        };
        let mut ops = vec![
            Op::Create {
                id: id(LIST),
                kind: Kind::View(Props {
                    list: Some(Box::new(config)),
                    focusable: true,
                    style: Style {
                        width: Some(points(100.0)),
                        height: Some(points(100.0)),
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
            Op::Create {
                id: id(OTHER),
                kind: Kind::View(Props {
                    focusable: true,
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: id(0),
                child: id(OTHER),
            },
        ];
        for row in 0..mounted {
            ops.extend([
                Op::Create {
                    id: id(ROW + u64::from(row)),
                    kind: Kind::View(Props {
                        view: tansy_core::ViewDeclarations {
                            selected_style: overlay.clone(),
                            ..tansy_core::ViewDeclarations::default()
                        }
                        .into(),
                        ..Props::default()
                    }),
                },
                Op::Append {
                    parent: id(LIST),
                    child: id(ROW + u64::from(row)),
                },
            ]);
        }
        ops.push(Op::ListRows(Box::new(ListRowsRequest::new(
            id(LIST),
            1,
            count,
            if mounted == 0 {
                vec![]
            } else {
                vec![ListRun {
                    start: 0,
                    count: mounted,
                }]
            }
            .into(),
            vec![ListSplice {
                at: 0,
                remove: 0,
                insert: count,
            }]
            .into(),
        )?)));
        harness.commit(ops)?;
        harness.update(|renderer, tree| {
            renderer.window_active(tree, true);
            renderer.set_surface_focused(true);
            renderer.change_focus(tree, Some(id(LIST)), false);
        });
        Ok(harness)
    }
    fn commit(&mut self, ops: Vec<Op>) -> TestResult {
        self.cx.update(|_, cx| {
            self.view.update(cx, |surface, cx| {
                surface.apply(
                    Batch {
                        version: tansy_core::PROTOCOL_VERSION,
                        ops,
                    },
                    cx,
                )
            })
        })?;
        Ok(())
    }
    fn update(&mut self, update: impl FnOnce(&mut Renderer, &mut Tree)) {
        self.cx.update(|_, cx| {
            self.view.update(cx, |surface, cx| {
                update(&mut surface.renderer, &mut surface.tree);
                cx.notify();
            });
        });
    }
    fn read<T>(&mut self, read: impl FnOnce(&Surface) -> T) -> T {
        self.cx.update(|_, cx| read(self.view.read(cx)))
    }
    fn select(&mut self, ranges: Vec<SelectionRange>) {
        self.update(|renderer, tree| {
            renderer.replace_selection(tree, id(LIST), ranges, None, None);
        });
    }
    fn quads(&mut self, color: Hsla) -> Vec<gpui::Quad> {
        self.cx.update(|window, _| {
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.background.as_solid() == Some(color))
                .collect()
        })
    }
    fn active(&mut self, row: u64) -> bool {
        self.read(|surface| {
            surface
                .renderer
                .interaction
                .selection_styles
                .active
                .contains(&id(row))
        })
    }
}

#[test]
fn native_selection_covers_unmounted_rows_and_uses_the_system_palette() -> TestResult {
    let mut harness = Harness::new(config(true, true), 100_000, 0, Style::default())?;
    harness.update(|renderer, tree| {
        renderer.key(
            tree,
            "a",
            tansy_core::Modifiers {
                platform: true,
                ..tansy_core::Modifiers::default()
            },
            true,
            false,
        );
    });
    let quads = harness.quads(ACTIVE);
    assert!(
        quads.len() >= 5,
        "visible placeholders highlighted before JS mounts: {}",
        quads.len()
    );
    for quad in quads {
        assert_eq!(quad.bounds.size.width, gpui::ScaledPixels(100.0));
        assert_eq!(quad.bounds.size.height, gpui::ScaledPixels(20.0));
        assert_eq!(quad.corner_radii.top_left, gpui::ScaledPixels(6.0));
    }
    harness.update(|renderer, tree| renderer.change_focus(tree, Some(id(OTHER)), false));
    assert!(harness.quads(ACTIVE).is_empty());
    assert!(harness.quads(INACTIVE).len() >= 5);
    harness.update(|renderer, tree| renderer.change_focus(tree, Some(id(LIST)), false));
    assert!(harness.quads(ACTIVE).len() >= 5);
    harness.update(|renderer, tree| renderer.window_active(tree, false));
    assert!(harness.quads(ACTIVE).is_empty());
    assert!(harness.quads(INACTIVE).len() >= 5);
    Ok(())
}

#[test]
fn none_suppresses_native_highlight_without_suppressing_selected_style() -> TestResult {
    let mut harness = Harness::new(
        config(false, false),
        3,
        3,
        Style {
            background: Some(RED),
            ..Style::default()
        },
    )?;
    harness.select(vec![SelectionRange { start: 1, count: 1 }]);
    assert!(harness.quads(ACTIVE).is_empty());
    assert!(harness.quads(INACTIVE).is_empty());
    assert!(harness.active(ROW + 1));
    assert!(!harness.active(ROW));
    assert!(!harness.quads(crate::style::color(RED)).is_empty());
    Ok(())
}

#[test]
fn color_only_selection_repaints_without_layout_and_emphasis_removes_the_overlay() -> TestResult {
    let mut harness = Harness::new(
        config(false, true),
        3,
        3,
        Style {
            background: Some(RED),
            ..Style::default()
        },
    )?;
    let before = harness.read(|surface| surface.renderer.counters());
    harness.select(vec![SelectionRange { start: 1, count: 1 }]);
    let after = harness.read(|surface| surface.renderer.counters());
    assert_eq!(before.layout_writes, after.layout_writes);
    assert_eq!(before.styled, after.styled);
    assert!(harness.active(ROW + 1));
    let fills = harness.cx.update(|window, _| {
        window
            .painted_quads()
            .iter()
            .map(|quad| quad.background.as_solid())
            .collect::<Vec<_>>()
    });
    let highlight = fills
        .iter()
        .position(|fill| *fill == Some(ACTIVE))
        .ok_or("native highlight")?;
    let subtree = fills
        .iter()
        .position(|fill| *fill == Some(crate::style::color(RED)))
        .ok_or("row subtree")?;
    assert!(
        highlight < subtree,
        "native fill is beneath the row subtree"
    );
    harness.update(|renderer, tree| renderer.change_focus(tree, Some(id(ROW + 1)), false));
    // Descendant focus still emphasizes the list.
    assert!(harness.active(ROW + 1));
    harness.update(|renderer, tree| renderer.window_active(tree, false));
    assert!(!harness.active(ROW + 1));
    assert!(harness.quads(crate::style::color(RED)).is_empty());
    Ok(())
}

#[test]
fn layout_overlay_restyles_only_the_row_and_changes_its_cross_extent() -> TestResult {
    let mut harness = Harness::new(
        config(false, true),
        3,
        3,
        Style {
            margin: Some(tansy_core::Edges {
                left: tansy_core::Finite::new(10.0)?,
                right: tansy_core::Finite::new(10.0)?,
                top: tansy_core::Finite::new(0.0)?,
                bottom: tansy_core::Finite::new(0.0)?,
            }),
            ..Style::default()
        },
    )?;
    let before = harness.read(|surface| surface.renderer.counters());
    harness.select(vec![SelectionRange { start: 1, count: 1 }]);
    let after = harness.read(|surface| surface.renderer.counters());
    assert!(after.layout_writes > before.layout_writes);
    let bounds = harness
        .read(|surface| surface.renderer.painted_bounds(id(ROW + 1)))
        .ok_or("selected row not painted")?;
    assert_eq!(bounds.size.width, px(80.0));
    let other = harness
        .read(|surface| surface.renderer.painted_bounds(id(ROW)))
        .ok_or("other row not painted")?;
    assert_eq!(other.size.width, px(100.0));
    Ok(())
}

#[test]
fn headers_and_hidden_rows_never_highlight() -> TestResult {
    let mut list = config(false, true);
    list.row_metadata = ListMetadata::new(&[ListRowMetadata::new(1, ListRowKind::Header, false)?])?;
    let mut harness = Harness::new(list, 4, 4, Style::default())?;
    harness.commit(vec![Op::Patch {
        id: id(ROW + 2),
        props: tansy_core::PropsPatch {
            hidden: tansy_core::Patch::Set(true),
            ..tansy_core::PropsPatch::default()
        },
    }])?;
    harness.select(vec![SelectionRange { start: 0, count: 4 }]);
    assert_eq!(harness.quads(ACTIVE).len(), 2);
    Ok(())
}

fn selected_patch(node: u64, overlay: tansy_core::Patch<tansy_core::Overlay>) -> Op {
    Op::Patch {
        id: id(node),
        props: tansy_core::PropsPatch {
            view: tansy_core::ViewPatch {
                selected_style: overlay,
                ..tansy_core::ViewPatch::default()
            }
            .into(),
            ..tansy_core::PropsPatch::default()
        },
    }
}

#[test]
fn changing_and_removing_an_active_overlay_updates_only_its_row() -> TestResult {
    let mut harness = Harness::new(
        config(false, true),
        3,
        3,
        Style {
            background: Some(RED),
            ..Style::default()
        },
    )?;
    harness.select(vec![SelectionRange { start: 1, count: 1 }]);
    let original = harness.read(|surface| {
        surface
            .renderer
            .interaction
            .selection_styles
            .rows
            .get(&id(ROW))
            .map(|row| row.nodes.as_ptr())
    });
    harness.commit(vec![selected_patch(
        ROW + 1,
        tansy_core::Patch::Set(
            Style {
                margin: Some([tansy_core::Finite::new(10.0)?; 4].into()),
                ..Style::default()
            }
            .into(),
        ),
    )])?;
    assert_eq!(
        harness.read(|surface| surface
            .renderer
            .interaction
            .selection_styles
            .rows
            .get(&id(ROW))
            .map(|row| row.nodes.as_ptr())),
        original,
        "an untouched row keeps its ownership table allocation"
    );
    assert_eq!(
        harness
            .read(|surface| surface.renderer.painted_bounds(id(ROW + 1)))
            .ok_or("row")?
            .size
            .width,
        px(80.0)
    );
    harness.commit(vec![selected_patch(ROW + 1, tansy_core::Patch::Reset)])?;
    assert!(!harness.active(ROW + 1));
    assert_eq!(
        harness
            .read(|surface| surface.renderer.painted_bounds(id(ROW + 1)))
            .ok_or("row")?
            .size
            .width,
        px(100.0)
    );
    assert!(harness.quads(crate::style::color(RED)).is_empty());
    Ok(())
}

#[test]
fn text_and_inline_spans_receive_selected_activity_without_remeasuring_colors() -> TestResult {
    let mut harness = Harness::new(config(false, true), 3, 3, Style::default())?;
    let selected = || {
        tansy_core::ViewDeclarations {
            selected_style: Style {
                color: Some(RED),
                ..Style::default()
            }
            .into(),
            ..tansy_core::ViewDeclarations::default()
        }
        .into()
    };
    harness.commit(vec![
        Op::Create {
            id: id(80_000),
            kind: Kind::Text(Props {
                view: selected(),
                ..Props::default()
            }),
        },
        Op::Append {
            parent: id(ROW + 1),
            child: id(80_000),
        },
        Op::Create {
            id: id(80_001),
            kind: Kind::Text(Props {
                view: selected(),
                ..Props::default()
            }),
        },
        Op::Append {
            parent: id(80_000),
            child: id(80_001),
        },
        Op::Create {
            id: id(80_002),
            kind: Kind::Raw("label".into()),
        },
        Op::Append {
            parent: id(80_001),
            child: id(80_002),
        },
    ])?;
    let before = harness.read(|surface| surface.renderer.counters());
    harness.select(vec![SelectionRange { start: 1, count: 1 }]);
    assert!(harness.active(80_000));
    assert!(harness.active(80_001));
    let after = harness.read(|surface| surface.renderer.counters());
    assert!(after.paragraphs > before.paragraphs);
    assert_eq!(after.layout_writes, before.layout_writes);
    assert_eq!(after.measures, before.measures);
    harness.read(|surface| {
        let paragraph = crate::paragraph::styled(
            surface
                .tree
                .get(id(80_000))
                .unwrap_or_else(|| unreachable!("test paragraph")),
            crate::selection_colors::TextInks::LIGHT.label,
            |node| surface.renderer.interaction.activity(node),
        );
        assert_eq!(
            paragraph.runs.first().map(|run| run.color),
            Some(crate::style::color(RED))
        );
    });
    harness.select(vec![SelectionRange { start: 2, count: 1 }]);
    assert!(!harness.active(80_000));
    assert!(!harness.active(80_001));
    Ok(())
}

#[test]
fn selected_overlay_precedes_drop_and_both_effective_read_paths_agree() {
    let blue = Color {
        r: 0,
        g: 0,
        b: 255,
        a: 255,
    };
    let mut props = Props::default();
    props.view.selected_style = Style {
        color: Some(RED),
        ..Style::default()
    }
    .into();
    props.view.drop_style = Style {
        color: Some(blue),
        ..Style::default()
    }
    .into();
    let activity = crate::overlay::Activity {
        selected: true,
        drop_target: true,
        ..crate::overlay::Activity::IDLE
    };
    assert_eq!(
        crate::overlay::effective(&props, activity).color,
        Some(blue)
    );
    assert_eq!(
        crate::overlay::field(&props, activity, |style| style.color),
        Some(blue)
    );
}

#[test]
fn selected_cursor_appears_on_selection_and_disappears_with_its_overlay() -> TestResult {
    let mut harness = Harness::new(
        config(false, true),
        3,
        3,
        Style {
            cursor: Some(tansy_core::Cursor::Pointer),
            ..Style::default()
        },
    )?;
    let bounds = harness
        .read(|surface| surface.renderer.painted_bounds(id(ROW + 1)))
        .ok_or("row")?;
    let position = bounds.center();
    harness.update(|renderer, tree| {
        renderer.pointer_moved(tree, position);
    });
    assert_eq!(
        harness.read(|surface| surface.renderer.cursor()),
        tansy_core::Cursor::Default
    );
    harness.select(vec![SelectionRange { start: 1, count: 1 }]);
    assert_eq!(
        harness.read(|surface| surface.renderer.cursor()),
        tansy_core::Cursor::Pointer
    );
    harness.commit(vec![selected_patch(ROW + 1, tansy_core::Patch::Reset)])?;
    assert_eq!(
        harness.read(|surface| surface.renderer.cursor()),
        tansy_core::Cursor::Default
    );
    Ok(())
}

#[test]
fn nearest_list_row_owns_overlays_and_nodes_outside_rows_remain_idle() -> TestResult {
    let mut harness = Harness::new(config(false, true), 3, 3, Style::default())?;
    let declaration = || {
        tansy_core::ViewDeclarations {
            selected_style: Style {
                background: Some(RED),
                ..Style::default()
            }
            .into(),
            ..tansy_core::ViewDeclarations::default()
        }
        .into()
    };
    harness.commit(vec![
        selected_patch(
            OTHER,
            tansy_core::Patch::Set(
                Style {
                    background: Some(RED),
                    ..Style::default()
                }
                .into(),
            ),
        ),
        Op::Create {
            id: id(80_000),
            kind: Kind::View(Props {
                list: Some(Box::new(config(false, false))),
                view: declaration(),
                focusable: true,
                style: Style {
                    width: Some(points(40.0)),
                    height: Some(points(40.0)),
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            }),
        },
        Op::Append {
            parent: id(ROW + 1),
            child: id(80_000),
        },
        Op::Create {
            id: id(80_001),
            kind: Kind::View(Props {
                view: declaration(),
                ..Props::default()
            }),
        },
        Op::Append {
            parent: id(80_000),
            child: id(80_001),
        },
        Op::Create {
            id: id(80_002),
            kind: Kind::View(Props {
                view: declaration(),
                ..Props::default()
            }),
        },
        Op::Append {
            parent: id(80_000),
            child: id(80_002),
        },
        Op::ListRows(Box::new(ListRowsRequest::new(
            id(80_000),
            1,
            2,
            vec![ListRun { start: 0, count: 2 }].into(),
            vec![ListSplice {
                at: 0,
                remove: 0,
                insert: 2,
            }]
            .into(),
        )?)),
    ])?;
    harness.select(vec![SelectionRange { start: 1, count: 1 }]);
    assert!(!harness.active(OTHER));
    assert!(harness.active(80_000));
    assert!(!harness.active(80_001));
    assert!(!harness.active(80_002));
    harness.update(|renderer, tree| {
        renderer.change_focus(tree, Some(id(80_000)), false);
        renderer.replace_selection(
            tree,
            id(80_000),
            vec![SelectionRange { start: 1, count: 1 }],
            None,
            None,
        );
    });
    assert!(harness.active(80_000));
    assert!(!harness.active(80_001));
    assert!(harness.active(80_002));
    Ok(())
}

#[test]
fn selected_recordings_reuse_viewport_rank_and_highlight_buffers() -> TestResult {
    for windowed in [false, true] {
        let mounted = if windowed { 10 } else { 100 };
        let mut harness = Harness::new(config(windowed, true), 100, mounted, Style::default())?;
        harness.select(vec![SelectionRange {
            start: 0,
            count: 100,
        }]);
        harness.update(|renderer, tree| {
            renderer.prepare_selection_highlights(tree);
            let buffers = renderer
                .pointer_selection
                .as_deref()
                .and_then(|state| state.paint.as_deref())
                .unwrap_or_else(|| unreachable!("visible selection buffers"));
            let capacity = buffers.capacity();
            let growths = renderer.paint.selection_growths;
            assert!(capacity > 0);
            assert!(growths > 0);
            for _ in 0..8 {
                // Force geometry recording too: caching must not hide a dropped buffer.
                let buffers = renderer
                    .pointer_selection
                    .as_deref_mut()
                    .and_then(|state| state.paint.as_deref_mut())
                    .unwrap_or_else(|| unreachable!("retained buffers"));
                for entry in buffers.highlights.values_mut() {
                    entry.stamp = None;
                }
                renderer.prepare_selection_highlights(tree);
                let buffers = renderer
                    .pointer_selection
                    .as_deref()
                    .and_then(|state| state.paint.as_deref())
                    .unwrap_or_else(|| unreachable!("retained buffers"));
                assert_eq!(buffers.capacity(), capacity);
                assert_eq!(
                    renderer.paint.selection_growths, growths,
                    "steady recording must not grow storage"
                );
            }
            renderer.replace_selection(tree, id(LIST), vec![], None, None);
            renderer.prepare_selection_highlights(tree);
            renderer.replace_selection(
                tree,
                id(LIST),
                vec![SelectionRange {
                    start: 0,
                    count: 100,
                }],
                None,
                None,
            );
            renderer.prepare_selection_highlights(tree);
            let buffers = renderer
                .pointer_selection
                .as_deref()
                .and_then(|state| state.paint.as_deref())
                .unwrap_or_else(|| unreachable!("reselected buffers"));
            assert_eq!(buffers.capacity(), capacity);
            assert_eq!(
                renderer.paint.selection_growths, growths,
                "clearing selection retains storage"
            );
        });
    }
    Ok(())
}

#[test]
fn plain_list_frames_do_not_prepare_selection_storage() -> TestResult {
    let mut plain = config(true, true);
    plain.selection = None;
    let mut harness = Harness::new(plain, 100, 10, Style::default())?;
    harness.read(|surface| {
        assert!(surface.renderer.pointer_selection.is_none());
        assert!(
            surface
                .renderer
                .pointer_selection
                .as_deref()
                .and_then(|state| state.paint.as_deref())
                .is_none()
        );
        assert_eq!(surface.renderer.paint.selection_growths, 0);
    });
    harness.update(|_, _| {});
    harness.read(|surface| {
        assert!(
            surface
                .renderer
                .pointer_selection
                .as_deref()
                .and_then(|state| state.paint.as_deref())
                .is_none()
        );
    });
    Ok(())
}

#[test]
fn quiet_selection_reuses_boxes_and_invalidates_native_and_core_changes() -> TestResult {
    let mut harness = Harness::new(config(true, true), 100, 0, Style::default())?;
    harness.select(vec![SelectionRange {
        start: 0,
        count: 100,
    }]);
    harness.update(|renderer, tree| {
        renderer.prepare_selection_highlights(tree);
        let preparations = renderer.paint.selection_preparations;
        for _ in 0..8 {
            renderer.prepare_selection_highlights(tree);
        }
        assert_eq!(renderer.paint.selection_preparations, preparations);
        // A native row-island recompute need not advance the outer generation.
        renderer.counters.layout_writes += 1;
        renderer.prepare_selection_highlights(tree);
        assert_eq!(renderer.paint.selection_preparations, preparations + 1);
        renderer.replace_selection(
            tree,
            id(LIST),
            vec![SelectionRange { start: 1, count: 2 }],
            None,
            None,
        );
        renderer.prepare_selection_highlights(tree);
        assert_eq!(renderer.paint.selection_preparations, preparations + 2);
    });
    assert_eq!(harness.quads(ACTIVE).len(), 2);
    let before_scroll = harness.read(|surface| surface.renderer.paint.selection_preparations);
    harness.update(|renderer, _| {
        assert!(renderer.scroll(
            gpui::point(px(50.0), px(50.0)),
            gpui::point(px(0.0), px(-40.0))
        ));
    });
    assert!(harness.read(|surface| surface.renderer.paint.selection_preparations) > before_scroll);
    harness.select(vec![SelectionRange {
        start: 0,
        count: 100,
    }]);
    let before_commit = harness.read(|surface| surface.renderer.paint.selection_preparations);
    harness.commit(vec![Op::Patch {
        id: id(LIST),
        props: tansy_core::PropsPatch {
            style: tansy_core::Patch::Set(
                Style {
                    width: Some(points(80.0)),
                    height: Some(points(100.0)),
                    ..Style::default()
                }
                .into(),
            ),
            ..tansy_core::PropsPatch::default()
        },
    }])?;
    assert!(harness.read(|surface| surface.renderer.paint.selection_preparations) > before_commit);
    for quad in harness.quads(ACTIVE) {
        assert_eq!(quad.bounds.size.width, gpui::ScaledPixels(80.0));
    }
    harness.update(|renderer, tree| renderer.window_active(tree, false));
    assert!(harness.quads(ACTIVE).is_empty());
    assert!(!harness.quads(INACTIVE).is_empty());
    Ok(())
}

#[test]
fn content_only_palette_change_notifies_once_and_repaints_without_layout() -> TestResult {
    let mut harness = Harness::new(config(true, true), 100_000, 0, Style::default())?;
    harness.select(vec![SelectionRange {
        start: 0,
        count: 100_000,
    }]);
    let reads = harness.reads.get();
    let notifications = Rc::new(Cell::new(0));
    let counted = notifications.clone();
    let observer = harness
        .cx
        .update(|_, cx| cx.observe(&harness.view, move |_, _| counted.set(counted.get() + 1)));
    let writes = harness.read(|surface| surface.renderer.counters().layout_writes);
    let replacement = gpui::hsla(0.2, 0.4, 0.6, 0.8);
    let inactive = gpui::hsla(0.3, 0.5, 0.7, 0.9);
    harness.palette.set(SelectionColors {
        content_active: replacement,
        content_inactive: inactive,
        ..harness.palette.get()
    });
    for _ in 0..2 {
        harness.cx.update(|window, cx| {
            harness.view.update(cx, |surface, cx| {
                surface.refresh_selection_colors(window, cx);
            });
        });
        harness.cx.run_until_parked();
    }
    assert_eq!(harness.reads.get(), reads + 2);
    assert_eq!(notifications.get(), 1);
    assert!(harness.quads(ACTIVE).is_empty());
    assert!(harness.quads(replacement).len() >= 5);
    assert_eq!(
        harness.read(|surface| surface.renderer.counters().layout_writes),
        writes
    );
    harness.update(|renderer, tree| renderer.change_focus(tree, Some(id(OTHER)), false));
    assert!(harness.quads(inactive).len() >= 5);
    drop(observer);
    Ok(())
}

//! Work counters prove that updates stay incremental: each test fails if an update
//! falls back to per-node work over the whole tree. Counts are deterministic.
use super::*;
use crate::{
    retained::Counters,
    shapes::{self, Mounted, Shape},
};

const NODES: usize = 5_000;

struct Mounted5k {
    cx: gpui::VisualTestContext,
    view: gpui::Entity<Surface>,
    mounted: Mounted,
}

fn mounted(shape: Shape) -> Result<Mounted5k, Box<dyn Error>> {
    let mut app = TestAppContext::single();
    let window = app.open_active_window(size(px(640.0), px(480.0)), |window, cx| {
        surface(Rc::new(|_| {}), window, cx)
    });
    let view = window.root(&mut app)?;
    let mut cx = gpui::VisualTestContext::from_window(window.into(), &app);
    let mounted = shapes::mount(shape, NODES, id(0))?;
    commit(&mut cx, &view, mounted.batch.ops.clone())?;
    Ok(Mounted5k { cx, view, mounted })
}

impl Mounted5k {
    fn counters(&mut self) -> Counters {
        let view = &self.view;
        self.cx.update(|_, cx| view.read(cx).renderer.counters())
    }

    /// Work done by one commit and the frame GPUI draws after it.
    fn work(&mut self, ops: Vec<Op>) -> Result<Counters, Box<dyn Error>> {
        let before = self.counters();
        commit(&mut self.cx, &self.view, ops)?;
        Ok(difference(before, self.counters()))
    }

    fn refresh(&mut self) -> Counters {
        let before = self.counters();
        self.cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        difference(before, self.counters())
    }

    /// The node an active frame's snapshot would publish for `node`.
    fn published(&mut self, node: NodeId) -> Option<gpui::accesskit::Node> {
        let view = &self.view;
        self.cx.update(|_, cx| {
            let surface = view.read(cx);
            surface.renderer.accessibility_node(
                surface.tree(cx),
                node,
                gpui::Bounds::default(),
                1.0,
            )
        })
    }

    fn visible(&mut self) -> u64 {
        let view = &self.view;
        self.cx.update(|_, cx| {
            let tree = view.read(cx).tree(cx);
            tree.roots().next().map_or(0, |root| {
                root.walk()
                    .filter(|node| {
                        !matches!(node.kind(), NodeKind::Element(Kind::Raw(_)))
                            && !matches!(
                                node.parent().map(NodeRef::kind),
                                Some(NodeKind::Element(Kind::Text(_)))
                            )
                    })
                    .count() as u64
            })
        })
    }
}

fn difference(before: Counters, after: Counters) -> Counters {
    Counters {
        split_computes: after.split_computes - before.split_computes,
        toolbar_computes: after.toolbar_computes - before.toolbar_computes,
        a11y_builds: after.a11y_builds - before.a11y_builds,
        a11y_listeners: after.a11y_listeners - before.a11y_listeners,
        styled: after.styled - before.styled,
        layout_writes: after.layout_writes - before.layout_writes,
        child_reads: after.child_reads - before.child_reads,
        paragraphs: after.paragraphs - before.paragraphs,
        shapes: after.shapes - before.shapes,
        measures: after.measures - before.measures,
        painted: after.painted - before.painted,
        growth: after.growth - before.growth,
        extent_reads: after.extent_reads - before.extent_reads,
        list_rebuilds: after.list_rebuilds - before.list_rebuilds,
        list_rows: after.list_rows - before.list_rows,
        growth_child_reads: after.growth_child_reads - before.growth_child_reads,
        input_reveals: after.input_reveals - before.input_reveals,
        layer_order_reads: after.layer_order_reads - before.layer_order_reads,
        scroll_requests: after.scroll_requests - before.scroll_requests,
        layout_events: after.layout_events - before.layout_events,
        recolored: after.recolored - before.recolored,
    }
}

const SHAPES: [Shape; 3] = [Shape::Siblings, Shape::App, Shape::Reflow];

#[::core::prelude::v1::test]
fn text_change_rebuilds_one_paragraph_and_measures_one_leaf() -> TestResult {
    for shape in SHAPES {
        let mut tree = mounted(shape)?;
        let visible = tree.visible();
        for text in [shapes::LONG_LABEL, shapes::SHORT_LABEL] {
            let work = tree.work(shapes::relabel(tree.mounted.label, text).ops)?;
            assert_eq!(work.paragraphs, 1, "{}: {work:?}", shape.name());
            assert_eq!(work.layout_writes, 1, "{}: {work:?}", shape.name());
            assert_eq!(work.styled, 0, "{}: {work:?}", shape.name());
            assert_eq!(work.child_reads, 0, "{}: {work:?}", shape.name());
            assert_eq!(work.growth, 0, "{}: {work:?}", shape.name());
            // Taffy asks only the dirty leaf, for seven constraint pairs at this Taffy
            // pin, and the memo shapes it once; a fallback would measure every leaf.
            assert!(work.measures <= 8, "{}: {work:?}", shape.name());
            assert_eq!(work.shapes, 1, "{}: {work:?}", shape.name());
            // The paint pass is the one per-frame walk, over visible nodes only.
            assert_eq!(work.painted, visible, "{}: {work:?}", shape.name());
        }
    }
    Ok(())
}

/// The wire carries less for a text that grows; what the frame does stays one read, one
/// shape and one layout write of its paragraph, and nothing of its neighbours.
#[::core::prelude::v1::test]
fn an_appended_piece_rebuilds_its_paragraph_as_a_whole_text_does() -> TestResult {
    for length in [10_000, 100_000] {
        let mut tree = mounted(Shape::App)?;
        let label = tree.mounted.label;
        let mut text = "word ".repeat(length / 5);
        tree.work(shapes::relabel(label, &text).ops)?;
        let piece = "and more ";
        let appended = tree.work(vec![Op::AppendText {
            id: label,
            text: piece.into(),
        }])?;
        text.push_str(piece);
        text.push_str(piece);
        let whole = tree.work(shapes::relabel(label, &text).ops)?;
        assert_eq!(appended, whole, "{length}");
        assert_eq!(
            (appended.paragraphs, appended.shapes, appended.layout_writes),
            (1, 1, 1),
            "{length}: {appended:?}"
        );
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn paint_only_change_skips_layout_and_text() -> TestResult {
    for shape in SHAPES {
        let mut tree = mounted(shape)?;
        let work = tree.work(shapes::recolour(&tree.mounted, 9).ops)?;
        assert_eq!(work.styled, 1, "{}: {work:?}", shape.name());
        assert_eq!(work.layout_writes, 0, "{}: {work:?}", shape.name());
        assert_eq!(work.measures, 0, "{}: {work:?}", shape.name());
        assert_eq!(work.shapes, 0, "{}: {work:?}", shape.name());
        assert_eq!(work.paragraphs, 0, "{}: {work:?}", shape.name());
        assert_eq!(work.child_reads, 0, "{}: {work:?}", shape.name());
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn frame_without_changes_only_paints() -> TestResult {
    for shape in SHAPES {
        let mut tree = mounted(shape)?;
        let visible = tree.visible();
        let work = tree.refresh();
        assert_eq!(
            work,
            Counters {
                painted: visible,
                ..Counters::default()
            },
            "{}",
            shape.name()
        );
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn accessibility_only_patches_skip_layout_text_and_paint_invalidation() -> TestResult {
    use dekto_core::{
        Accessibility, AccessibilityRole, AccessibilityText, ImageProps, ImageRequest,
        ImageRequestId, ImageSource, Patch, PropsPatch, ResizeMode,
    };
    let paragraph = id(1_000_000);
    let span = id(1_000_001);
    let input = id(1_000_003);
    let image = id(1_000_004);
    for shape in SHAPES {
        let mut tree = mounted(shape)?;
        tree.work(vec![
            Op::Create {
                id: paragraph,
                kind: Kind::Text(Props::default()),
            },
            Op::Create {
                id: span,
                kind: Kind::Text(Props::default()),
            },
            Op::Create {
                id: id(1_000_002),
                kind: Kind::Raw("span".into()),
            },
            Op::Create {
                id: input,
                kind: Kind::TextInput(Box::default()),
            },
            Op::Create {
                id: image,
                kind: Kind::Image(Box::new(ImageProps {
                    props: Props::default(),
                    source: ImageRequest {
                        request: ImageRequestId::new(1)?,
                        value: ImageSource::Bundle("a.png".into()),
                    }
                    .into(),
                    resize_mode: ResizeMode::Contain,
                    load_start: false,
                    load: false,
                    error: false,
                })),
            },
            Op::Append {
                parent: span,
                child: id(1_000_002),
            },
            Op::Append {
                parent: paragraph,
                child: span,
            },
            Op::Append {
                parent: id(0),
                child: paragraph,
            },
            Op::Append {
                parent: id(0),
                child: input,
            },
            Op::Append {
                parent: id(0),
                child: image,
            },
        ])?;
        // A frame without changes is the floor: one paint walk over visible nodes.
        let idle = tree.refresh();
        for node in [tree.mounted.tile, paragraph, span, input, image] {
            let declaration = Accessibility {
                role: Some(AccessibilityRole::Button),
                label: AccessibilityText::new(format!("node {}", node.get()))?,
                ..Accessibility::default()
            };
            let label = declaration.label.clone();
            for update in [Patch::Set(declaration), Patch::Reset] {
                let set = matches!(update, Patch::Set(_));
                let work = tree.work(vec![Op::Patch {
                    id: node,
                    props: PropsPatch {
                        accessibility: Some(Box::new(update)),
                        ..PropsPatch::default()
                    },
                }])?;
                assert_eq!(work, idle, "{} {node:?}", shape.name());
                // The next active frame's snapshot still sees the declaration without
                // derived-state work. Spans store it without effect.
                let published = tree.published(node);
                let published = published.as_ref().map(|node| (node.role(), node.label()));
                let expected = label.as_ref().map(AccessibilityText::as_str);
                if set && node != span {
                    let button = Some((gpui::accesskit::Role::Button, expected));
                    assert_eq!(published, button, "{} {node:?}", shape.name());
                } else {
                    assert_eq!(published.and_then(|(_, label)| label), None);
                }
            }
        }
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn structural_edits_reread_only_the_changed_child_list() -> TestResult {
    let mut tree = mounted(Shape::Reflow)?;
    let rows = tree.cx.update(|_, cx| {
        tree.view
            .read(cx)
            .tree(cx)
            .get(id(0))
            .map_or(0, |root| root.children().count() as u64)
    });
    let row = shapes::node(NODES + 10)?;
    let work = tree.work(vec![
        Op::Create {
            id: row,
            kind: Kind::View(Props::default()),
        },
        Op::Append {
            parent: id(0),
            child: row,
        },
    ])?;
    assert_eq!(work.child_reads, rows + 1, "{work:?}");
    assert_eq!(work.styled, 1, "{work:?}");
    assert_eq!(work.paragraphs, 0, "{work:?}");
    assert_eq!(work.measures, 0, "{work:?}");
    // Moving a whole row, paragraph included, between parents re-reads two child lists
    // and restyles nothing: its percentage growth does not change.
    let first = tree.mounted.tile;
    let work = tree.work(vec![
        Op::Remove {
            parent: id(0),
            child: first,
        },
        Op::Append {
            parent: row,
            child: first,
        },
    ])?;
    assert_eq!(work.child_reads, rows + 1, "{work:?}");
    assert_eq!(work.styled, 0, "{work:?}");
    assert_eq!(work.paragraphs, 0, "{work:?}");
    assert_eq!(work.growth, 1, "{work:?}");
    Ok(())
}

#[::core::prelude::v1::test]
fn unmount_frees_all_derived_state() -> TestResult {
    let mut tree = mounted(Shape::App)?;
    let top_level: Vec<NodeId> = tree.cx.update(|_, cx| {
        tree.view
            .read(cx)
            .tree(cx)
            .get(id(0))
            .map(|root| root.children().map(NodeRef::id).collect())
            .unwrap_or_default()
    });
    let mut ops: Vec<Op> = top_level
        .iter()
        .map(|&child| Op::Remove {
            parent: id(0),
            child,
        })
        .collect();
    ops.extend(top_level.iter().map(|&node| Op::Destroy { id: node }));
    tree.work(ops)?;
    let view = &tree.view;
    let derived = tree
        .cx
        .update(|_, cx| view.read(cx).renderer.derived_nodes());
    assert_eq!(derived, 1, "only the root keeps derived state");
    Ok(())
}

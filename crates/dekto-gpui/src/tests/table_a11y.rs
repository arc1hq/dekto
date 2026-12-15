//! Consumer-visible table names and unchanged list selection semantics.
use super::support::{TestWindow, test_window_harness};
use super::{fixtures::*, *};
use crate::retained::a11y::{AccessibilityAction, ActionTarget, SharedSnapshot};
use dekto_core::{
    Accessibility, AccessibilityText, Direction, ItemExtent, ListAxis, ListConfig, ListExtent,
    Overscan, Patch, PropsPatch, SelectionConfig, SelectionHighlight, SelectionMode, Split, Table,
    TableCell, ViewDeclarations,
};
use gpui::accesskit::{Action, Role};

const TABLE: u64 = 65_536;
const HEADER: u64 = 65_537;
const PANE: u64 = 65_540;
const BODY: u64 = 65_600;
const ROW: u64 = 100_000;

fn row(index: u64) -> u64 {
    ROW + index * 10_000
}
fn cell(index: u64, column: u64) -> u64 {
    row(index) + 1 + column * 1_000
}

fn label(value: &str) -> Result<Accessibility, Box<dyn Error>> {
    Ok(Accessibility {
        label: AccessibilityText::new(value.into())?,
        ..Default::default()
    })
}

fn fixture(
    titles: &[&str],
    values: &[&str],
    count: u64,
    table: bool,
) -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = vec![
        view(
            TABLE,
            Props {
                view: ViewDeclarations {
                    table: table.then(Table::default),
                    ..Default::default()
                }
                .into(),
                style: sized(600.0, 100.0).into(),
                ..Default::default()
            },
        ),
        append(0, TABLE),
        view(
            HEADER,
            Props {
                view: ViewDeclarations {
                    split: Some(Split {
                        direction: Direction::Row,
                        ..Default::default()
                    }),
                    ..Default::default()
                }
                .into(),
                style: sized(600.0, 28.0).into(),
                ..Default::default()
            },
        ),
        append(TABLE, HEADER),
    ];
    for (column, title) in (0_u64..).zip(titles) {
        let mut accessibility = label(title)?;
        accessibility.hint = AccessibilityText::new("Sorted ascending".into())?;
        ops.extend([
            view(
                PANE + column,
                Props {
                    press: true,
                    accessibility: Some(Box::new(accessibility)),
                    ..Default::default()
                },
            ),
            append(HEADER, PANE + column),
        ]);
    }
    ops.extend([
        view(
            BODY,
            Props {
                focusable: true.into(),
                list: Some(Box::new(ListConfig {
                    outline: false,
                    reorder: false,
                    selection: Some(SelectionConfig {
                        mode: SelectionMode::Multiple,
                        allow_empty: true,
                        highlight: SelectionHighlight::default(),
                    }),
                    axis: ListAxis::Vertical,
                    extent: ListExtent::Fixed(ItemExtent::new(24.0)?),
                    overscan: Some(Overscan::new(0.0)?),
                    windowed: false,
                    row_metadata: dekto_core::ListMetadata::default(),
                    stick_to_end: false,
                })),
                style: sized(600.0, 72.0).into(),
                ..Default::default()
            },
        ),
        append(TABLE, BODY),
    ]);
    append_rows(&mut ops, values, count)?;
    ops.push(Op::ListRows(Box::new(dekto_core::ListRowsRequest::new(
        id(BODY),
        1,
        u32::try_from(count)?,
        vec![dekto_core::ListRun {
            start: 0,
            count: u32::try_from(count)?,
        }]
        .into(),
        vec![dekto_core::ListSplice {
            at: 0,
            remove: 0,
            insert: u32::try_from(count)?,
        }]
        .into(),
    )?)));
    Ok(ops)
}

fn append_rows(ops: &mut Vec<Op>, values: &[&str], count: u64) -> TestResult {
    for index in 0..count {
        ops.extend([view(row(index), Props::default()), append(BODY, row(index))]);
        for (column, content) in (0_u64..).zip(values) {
            ops.extend([view(
                cell(index, column),
                Props {
                    view: ViewDeclarations {
                        table_cell: Some(TableCell::new(u32::try_from(column)?)?),
                        ..Default::default()
                    }
                    .into(),
                    style: Style {
                        overflow: Some(dekto_core::Overflow::Hidden),
                        ..Default::default()
                    }
                    .into(),
                    ..Default::default()
                },
            )]);
            ops.extend([
                text(cell(index, column) + 1, Props::default()),
                append(cell(index, column), cell(index, column) + 1),
                raw(cell(index, column) + 2, content),
                append(cell(index, column) + 1, cell(index, column) + 2),
            ]);
        }
        // Reverse core child order deliberately; the wire column is authoritative.
        for column in (0..u64::try_from(values.len())?).rev() {
            ops.push(append(row(index), cell(index, column)));
        }
    }
    Ok(())
}

struct Harness {
    base: TestWindow,
}

test_window_harness!(Harness);

impl Harness {
    fn new(app: &mut TestAppContext, ops: Vec<Op>) -> Result<Self, Box<dyn Error>> {
        let mut harness = Self {
            base: TestWindow::open(app),
        };
        harness.commit(ops)?;
        Ok(harness)
    }

    /// A consumer tree over the window's viewport, unlike [`TestWindow::accessibility`],
    /// whose viewport is empty.
    fn consumer(&mut self) -> accesskit_consumer::Tree {
        let entity = self.entity.clone();
        let update = self.cx.update(|window, cx| {
            let surface = entity.read(cx);
            surface.renderer.accessibility_update(
                surface.tree(cx),
                Bounds::new(point(px(0.0), px(0.0)), window.viewport_size()),
                window.scale_factor(),
            )
        });
        accesskit_consumer::Tree::new(update, true)
    }

    fn counts(&mut self) -> TableAccessibility {
        self.read(|surface| surface.renderer.table_accessibility_counts())
    }

    fn cache(&mut self, repeats: usize) -> (u64, String) {
        let entity = self.entity.clone();
        self.cx.update(|window, cx| {
            entity.update(cx, |surface, cx| {
                let shared = SharedSnapshot::default();
                let viewport = Bounds::new(point(px(0.0), px(0.0)), window.viewport_size());
                let before = surface.renderer.counters().a11y_builds;
                for _ in 0..repeats {
                    shared.build(
                        surface.tree(cx),
                        &mut surface.renderer,
                        viewport,
                        window.scale_factor(),
                    );
                }
                let node = surface
                    .renderer
                    .cached_accessibility_node(ActionTarget::Node(id(row(0))));
                (
                    surface.renderer.counters().a11y_builds - before,
                    node.and_then(|node| node.label().map(str::to_owned))
                        .unwrap_or_default(),
                )
            })
        })
    }
}

fn node(consumer: &accesskit_consumer::Tree, value: u64) -> accesskit_consumer::Node<'_> {
    consumer
        .state()
        .node_by_tree_local_id(
            gpui::accesskit::NodeId(value),
            gpui::accesskit::TreeId::ROOT,
        )
        .unwrap_or_else(|| unreachable!("published node {value}"))
}

#[test]
fn joined_names_preserve_children_headers_splitters_and_selection() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(
        &mut app,
        fixture(
            &["Name", "Size", "Kind"],
            &["report.pdf", "3 KB", "PDF"],
            1_000,
            true,
        )?,
    )?;
    let tree = harness.consumer();
    assert_eq!(
        node(&tree, row(0)).label().as_deref(),
        Some("Name: report.pdf, Size: 3 KB, Kind: PDF")
    );
    assert_eq!(node(&tree, row(0)).role(), Role::ListItem);
    assert!(node(&tree, row(0)).supports_action(Action::Click, &accesskit_consumer::common_filter));
    assert_eq!(node(&tree, row(0)).is_selected(), Some(false));
    assert_eq!(node(&tree, cell(0, 0)).role(), Role::Group);
    assert_eq!(node(&tree, cell(0, 0)).label().as_deref(), Some("Name"));
    assert_eq!(node(&tree, cell(0, 0)).children().count(), 1);
    assert_eq!(node(&tree, PANE).role(), Role::Button);
    assert_eq!(
        node(&tree, PANE).description().as_deref(),
        Some("Sorted ascending")
    );
    assert_eq!(
        node(&tree, 1)
            .children()
            .filter(|child| child.role() == Role::Splitter)
            .count(),
        2
    );
    let published = node(&tree, BODY).children().count();
    assert!(published < 10);
    assert_eq!(
        harness.counts(),
        TableAccessibility {
            titles: 1,
            rows: u64::try_from(published)?
        }
    );
    // The neighbour has no cell layout but receives the same joined name.
    assert_eq!(
        node(&tree, row(3)).label().as_deref(),
        Some("Name: report.pdf, Size: 3 KB, Kind: PDF")
    );
    assert_eq!(node(&tree, row(3)).children().count(), 0);
    let weak = harness.entity.downgrade();
    harness.cx.update(|window, cx| {
        crate::application::accessibility_action(
            &weak,
            id(row(0)),
            AccessibilityAction::Click,
            window,
            cx,
        );
    });
    let selected = harness.consumer();
    assert_eq!(node(&selected, row(0)).is_selected(), Some(true));
    assert_eq!(
        node(&selected, 1)
            .active_descendant()
            .map(|focus| focus.id()),
        Some(node(&selected, row(0)).id())
    );
    Ok(())
}

#[test]
fn empty_titles_cells_and_declared_row_names() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(
        &mut app,
        fixture(&["", "Skip", "Kind"], &["report.pdf", "", "PDF"], 2, true)?,
    )?;
    assert_eq!(
        node(&harness.consumer(), row(0)).label().as_deref(),
        Some("report.pdf, Kind: PDF")
    );
    harness.commit(vec![Op::Patch {
        id: id(row(0)),
        props: PropsPatch {
            accessibility: Some(Box::new(Patch::Set(label("Explicit")?))),
            ..Default::default()
        },
    }])?;
    assert_eq!(
        node(&harness.consumer(), row(0)).label().as_deref(),
        Some("Explicit")
    );
    Ok(())
}

#[test]
fn whole_row_byte_budget_cuts_multibyte_text() -> TestResult {
    let mut app = TestAppContext::single();
    for (first_bytes, accents, expected_bytes) in [(3_000, 544, 4_096), (3_001, 543, 4_095)] {
        let first = "a".repeat(first_bytes);
        let second = "é".repeat(2_000);
        let mut harness =
            Harness::new(&mut app, fixture(&["A", "B"], &[&first, &second], 1, true)?)?;
        let expected = format!("A: {first}, B: {}", "é".repeat(accents));
        let name = node(&harness.consumer(), row(0)).label().ok_or("name")?;
        assert_eq!(name, expected);
        assert_eq!(name.len(), expected_bytes);
    }
    Ok(())
}

#[test]
fn whole_row_node_budget_is_shared_between_cells() -> TestResult {
    let mut app = TestAppContext::single();
    let mut ops = fixture(&["A", "B"], &["", "late"], 1, true)?;
    // First cell costs 511 visits: cell + Text + Raw + 508 empty Views.
    for offset in 3..511 {
        ops.extend([
            view(50_000_000 + offset, Props::default()),
            append(cell(0, 0), 50_000_000 + offset),
        ]);
    }
    let mut harness = Harness::new(&mut app, ops)?;
    assert_eq!(node(&harness.consumer(), row(0)).label(), None);
    Ok(())
}

#[test]
fn title_patch_builds_once_and_only_names_published_rows() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app, fixture(&["Name"], &["file"], 1_000, true)?)?;
    let (builds, name) = harness.cache(2);
    assert_eq!(builds, 2);
    assert_eq!(name, "Name: file");
    let before = harness.counts();
    assert_eq!(harness.cache(1).0, 0);
    harness.commit(vec![Op::Patch {
        id: id(PANE),
        props: PropsPatch {
            accessibility: Some(Box::new(Patch::Set(label("Filename")?))),
            ..Default::default()
        },
    }])?;
    let (builds, _) = harness.cache(1);
    assert_eq!(builds, 1);
    let after = harness.counts();
    assert_eq!(after.titles - before.titles, 1);
    assert_eq!(after.rows - before.rows, 4);
    assert_eq!(
        node(&harness.consumer(), row(0)).label().as_deref(),
        Some("Filename: file")
    );
    Ok(())
}

#[test]
fn plain_list_does_no_table_naming_work() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app, fixture(&["Name"], &["file"], 10, false)?)?;
    assert_eq!(
        node(&harness.consumer(), row(3)).label().as_deref(),
        Some("file")
    );
    assert_eq!(harness.counts(), TableAccessibility { titles: 0, rows: 0 });
    Ok(())
}

#[test]
fn placeholders_remain_busy_unnamed_selectable_items() -> TestResult {
    let mut app = TestAppContext::single();
    let mut ops = fixture(&["Name"], &["file"], 1, true)?;
    for op in &mut ops {
        if let Op::Create {
            id: target,
            kind: Kind::View(props),
        } = op
            && *target == id(BODY)
        {
            props.list.as_mut().ok_or("list")?.windowed = true;
        }
    }
    ops.pop();
    ops.push(Op::ListRows(Box::new(dekto_core::ListRowsRequest::new(
        id(BODY),
        1,
        1_000,
        vec![dekto_core::ListRun { start: 0, count: 1 }].into(),
        vec![dekto_core::ListSplice {
            at: 0,
            remove: 0,
            insert: 1_000,
        }]
        .into(),
    )?)));
    let mut harness = Harness::new(&mut app, ops)?;
    let tree = harness.consumer();
    let rows: Vec<_> = node(&tree, BODY).children().collect();
    assert_eq!(rows.len(), 4);
    assert_eq!(
        rows.first().ok_or("mounted row")?.label().as_deref(),
        Some("Name: file")
    );
    for placeholder in rows.iter().skip(1) {
        assert!(placeholder.is_busy());
        assert_eq!(placeholder.role(), Role::ListItem);
        assert_eq!(placeholder.label(), None);
        assert!(placeholder.supports_action(Action::Click, &accesskit_consumer::common_filter));
        assert_eq!(placeholder.children().count(), 0);
    }
    assert_eq!(harness.counts(), TableAccessibility { titles: 1, rows: 1 });
    Ok(())
}

#[test]
fn header_subtree_titles_and_declared_cell_names() -> TestResult {
    let mut app = TestAppContext::single();
    let mut ops = fixture(&["Old"], &["file"], 1, true)?;
    ops.extend([
        Op::Patch {
            id: id(PANE),
            props: PropsPatch {
                accessibility: Some(Box::new(Patch::Set(Accessibility {
                    hint: AccessibilityText::new("Sorted descending".into())?,
                    ..Default::default()
                }))),
                ..Default::default()
            },
        },
        text(50_000_000, Props::default()),
        append(PANE, 50_000_000),
        raw(50_000_001, "Filename"),
        append(50_000_000, 50_000_001),
        Op::Patch {
            id: id(cell(0, 0)),
            props: PropsPatch {
                accessibility: Some(Box::new(Patch::Set(label("Declared cell")?))),
                ..Default::default()
            },
        },
    ]);
    let mut harness = Harness::new(&mut app, ops)?;
    let tree = harness.consumer();
    assert_eq!(
        node(&tree, row(0)).label().as_deref(),
        Some("Filename: Declared cell")
    );
    assert_eq!(
        node(&tree, cell(0, 0)).label().as_deref(),
        Some("Declared cell")
    );
    assert_eq!(
        node(&tree, PANE).description().as_deref(),
        Some("Sorted descending")
    );
    Ok(())
}

/// Neither a column's title nor a joined row name reads a secure input in the header
/// pane or cell, for a row with layout (0) and one without (3).
#[test]
fn table_titles_and_row_names_leave_out_secure_inputs() -> TestResult {
    let mut app = TestAppContext::single();
    let mut ops = fixture(&["Service", "Old"], &["mail", "set"], 10, true)?;
    ops.extend([
        Op::Patch {
            id: id(PANE + 1),
            props: PropsPatch {
                accessibility: Some(Box::new(Patch::Reset)),
                ..Default::default()
            },
        },
        text(50_000_000, Props::default()),
        append(PANE + 1, 50_000_000),
        raw(50_000_001, "Password"),
        append(50_000_000, 50_000_001),
    ]);
    for (field, parent) in [
        (50_000_002, PANE + 1),
        (50_000_003, cell(0, 1)),
        (50_000_004, cell(3, 1)),
    ] {
        ops.extend([
            Op::Create {
                id: id(field),
                kind: secure_input("hunter2", Props::default()),
            },
            append(parent, field),
        ]);
    }
    let mut harness = Harness::new(&mut app, ops)?;
    let tree = harness.consumer();
    for index in [0, 3] {
        assert_eq!(
            node(&tree, row(index)).label().as_deref(),
            Some("Service: mail, Password: set"),
            "row {index}"
        );
    }
    assert_eq!(node(&tree, cell(0, 1)).label().as_deref(), Some("Password"));
    Ok(())
}

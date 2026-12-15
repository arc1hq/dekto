//! List semantics: the snapshot a list publishes, loaded into the consumer AccessKit
//! tree, with roles, set sizes, positions and focus through the platform filter; and
//! input semantics.
use super::*;

// List semantics: the snapshot a list publishes, loaded into the consumer AccessKit
// runs. Every list below is 200 by 100 points with 20-point rows unless it says
// otherwise, so five rows fill the viewport.

const TEXT_LIST: u64 = 200_000;

const TEXT_ROW: u64 = 200_001;

/// Row `index`'s paragraph is `TEXT_PARAGRAPH + index`, reading "Item {index}".
const TEXT_PARAGRAPH: u64 = 300_000;

const TEXT_RAW: u64 = 400_000;

fn list_config(extent: f64, overscan: Option<f64>) -> Result<ListConfig, Box<dyn Error>> {
    Ok(ListConfig {
        outline: false,
        row_metadata: dekto_core::ListMetadata::default(),
        reorder: false,
        selection: None,
        windowed: false,
        axis: ListAxis::Vertical,
        extent: dekto_core::ListExtent::Fixed(ItemExtent::new(extent)?),
        overscan: overscan.map(Overscan::new).transpose()?,
        stick_to_end: false,
    })
}

/// `rows` rows under list `list`, row `index` being `first_row + index` holding one
/// paragraph that reads "Item {index}"; `row_props` gives each row its props.
fn text_rows(
    list: u64,
    first_row: u64,
    paragraphs: u64,
    raw_texts: u64,
    count: u64,
    row_props: impl Fn(u64) -> Props,
) -> Vec<Op> {
    // Identities are created in increasing order: every row, paragraph, then raw.
    let mut ops = Vec::new();
    for index in 0..count {
        ops.extend([
            view(first_row + index, row_props(index)),
            append(list, first_row + index),
        ]);
    }
    for index in 0..count {
        ops.extend([
            text(paragraphs + index, Props::default()),
            append(first_row + index, paragraphs + index),
        ]);
    }
    for index in 0..count {
        ops.extend([
            raw(raw_texts + index, &format!("Item {index}")),
            append(paragraphs + index, raw_texts + index),
        ]);
    }
    ops
}

fn text_list(
    rows: u64,
    overscan: Option<f64>,
    row_props: impl Fn(u64) -> Props,
) -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = vec![
        view(
            TEXT_LIST,
            Props {
                list: Some(Box::new(list_config(20.0, overscan)?)),
                style: (sized(200.0, 100.0)).into(),
                ..Props::default()
            },
        ),
        append(0, TEXT_LIST),
    ];
    ops.extend(text_rows(
        TEXT_LIST,
        TEXT_ROW,
        TEXT_PARAGRAPH,
        TEXT_RAW,
        rows,
        row_props,
    ));
    Ok(ops)
}

/// Whether `node` is in the hierarchy a platform adapter exposes: reachable from the
/// root through children that survive the common filter, as `accesskit_macos` walks
/// `AXChildren`.
fn reachable_through_filter(consumer: &accesskit_consumer::Tree, node: u64) -> bool {
    let mut pending = vec![consumer.state().root()];
    while let Some(current) = pending.pop() {
        if current.locate().0.0 == node {
            return true;
        }
        pending.extend(current.filtered_children(accesskit_consumer::common_filter));
    }
    false
}

/// Both host focus states: the focused node and the row holding it stay in the
/// adapter's hierarchy, wherever the row is.
fn assert_focus_survives_the_filter(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    nodes: &[u64],
) {
    for host_focused in [true, false] {
        let tree = consumer_with_host_focus(cx, entity, host_focused);
        for &node in nodes {
            assert!(
                reachable_through_filter(&tree, node),
                "{node} is filtered out (host focused: {host_focused})"
            );
        }
    }
}

fn is_published(consumer: &accesskit_consumer::Tree, node: u64) -> bool {
    consumer
        .state()
        .node_by_tree_local_id(gpui::accesskit::NodeId(node), gpui::accesskit::TreeId::ROOT)
        .is_some()
}

fn child_ids(consumer: &accesskit_consumer::Tree, node: u64) -> Vec<u64> {
    ak(consumer, node)
        .children()
        .map(|child| child.locate().0.0)
        .collect()
}

/// What `VoiceOver` counts: the children that survive the consumer's common filter.
fn filtered_child_ids(consumer: &accesskit_consumer::Tree, node: u64) -> Vec<u64> {
    ak(consumer, node)
        .filtered_children(accesskit_consumer::common_filter)
        .map(|child| child.locate().0.0)
        .collect()
}

fn position(consumer: &accesskit_consumer::Tree, node: u64) -> Option<usize> {
    ak(consumer, node).position_in_set()
}

fn rows(first: u64, range: std::ops::RangeInclusive<u64>) -> Vec<u64> {
    range.map(|index| first + index).collect()
}

#[test]
fn lists_and_rows_publish_roles_set_size_and_visible_positions() -> TestResult {
    use dekto_core::AccessibilityRole;
    let mut app = TestAppContext::single();
    let third = dekto_core::AccessibilityText::new("Third".into())?;
    let ops = text_list(200, Some(0.0), |index| match index {
        1 => declaring(Accessibility {
            role: Some(AccessibilityRole::Button),
            ..Accessibility::default()
        }),
        3 => declaring(Accessibility {
            label: third.clone(),
            ..Accessibility::default()
        }),
        5 => declaring(Accessibility {
            role: Some(AccessibilityRole::Link),
            ..Accessibility::default()
        }),
        _ => Props::default(),
    })?;
    let (entity, cx, _) = mounted(&mut app, ops)?;
    let tree = consumer(cx, &entity);
    let list = ak(&tree, TEXT_LIST);
    assert_eq!(list.role(), Role::List);
    assert_eq!(list.size_of_set(), Some(200));
    // Five rows in view and the estimated neighbour after them; nothing before row 0.
    assert_eq!(child_ids(&tree, TEXT_LIST), rows(TEXT_ROW, 0..=5));
    for index in 0..=5 {
        assert_eq!(
            position(&tree, TEXT_ROW + index),
            Some(usize::try_from(index)? + 1)
        );
    }
    assert_eq!(ak(&tree, TEXT_ROW).role(), Role::ListItem);
    // A declared row role wins, realized or estimated.
    assert_eq!(ak(&tree, TEXT_ROW + 1).role(), Role::Button);
    assert_eq!(ak(&tree, TEXT_ROW + 5).role(), Role::Link);
    assert_eq!(ak(&tree, TEXT_ROW + 5).data().label(), Some("Item 5"));
    assert!(child_ids(&tree, TEXT_ROW + 5).is_empty());

    // In one commit: hide row 1, accessibility-hide row 2, insert a row before row 0,
    // remove row 4 and move row 3 after row 6.
    let hidden_declaration = Accessibility {
        hidden: true,
        ..Accessibility::default()
    };
    commit(
        cx,
        &entity,
        vec![
            patch(
                TEXT_ROW + 1,
                PropsPatch {
                    hidden: Patch::Set(true),
                    ..PropsPatch::default()
                },
            ),
            patch(
                TEXT_ROW + 2,
                PropsPatch {
                    accessibility: Some(Box::new(Patch::Set(hidden_declaration))),
                    ..PropsPatch::default()
                },
            ),
            view(500_000, Props::default()),
            text(500_001, Props::default()),
            raw(500_002, "New"),
            append(500_000, 500_001),
            append(500_001, 500_002),
            Op::Insert {
                parent: id(TEXT_LIST),
                child: id(500_000),
                before: id(TEXT_ROW),
            },
            Op::Remove {
                parent: id(TEXT_LIST),
                child: id(TEXT_ROW + 4),
            },
            Op::Remove {
                parent: id(TEXT_LIST),
                child: id(TEXT_ROW + 3),
            },
            Op::Insert {
                parent: id(TEXT_LIST),
                child: id(TEXT_ROW + 3),
                before: id(TEXT_ROW + 7),
            },
        ],
    )?;
    let tree = consumer(cx, &entity);
    // Order: New, 0, (1 hidden), 2, 5, 6, 3, 7. Display-hidden and removed rows do not
    // count; the accessibility-hidden row is not published but keeps its place.
    assert_eq!(ak(&tree, TEXT_LIST).size_of_set(), Some(199));
    assert_eq!(
        child_ids(&tree, TEXT_LIST),
        [500_000, TEXT_ROW, TEXT_ROW + 5, TEXT_ROW + 6, TEXT_ROW + 3]
    );
    let positions: Vec<_> = child_ids(&tree, TEXT_LIST)
        .into_iter()
        .map(|row| position(&tree, row))
        .collect();
    assert_eq!(positions, [Some(1), Some(2), Some(4), Some(5), Some(6)]);
    // The moved row is now the estimated neighbour, named by its declared label.
    assert_eq!(ak(&tree, TEXT_ROW + 3).data().label(), Some("Third"));
    assert!(child_ids(&tree, TEXT_ROW + 3).is_empty());
    assert!(!is_published(&tree, TEXT_ROW + 1));
    assert!(!is_published(&tree, TEXT_ROW + 2));
    Ok(())
}

/// Lists A (no overscan) and B (40 points of overscan), both scrolled so rows 20 to
/// 24 are in view. Rows have cross-axis margins, which their boxes must keep.
fn twin_lists() -> Result<Vec<Op>, Box<dyn Error>> {
    let margined = |_| Props {
        style: Style {
            margin: Some(super::support::margins(
                [0.0, 7.0, 0.0, 5.0].map(|edge| dekto_core::Finite::new(edge).expect("finite")),
            )),
            ..Style::default()
        }
        .into(),
        ..Props::default()
    };
    let mut ops = text_list(100, Some(0.0), margined)?;
    ops.extend([
        view(
            600_000,
            Props {
                list: Some(Box::new(list_config(20.0, Some(40.0))?)),
                style: (sized(200.0, 100.0)).into(),
                ..Props::default()
            },
        ),
        append(0, 600_000),
    ]);
    ops.extend(text_rows(600_000, 600_001, 700_000, 800_000, 100, margined));
    Ok(ops)
}

#[test]
fn neighbours_have_index_bounds_text_labels_and_survive_the_consumer_filter() -> TestResult {
    use accesskit_consumer::{FilterResult, common_filter};
    let mut app = TestAppContext::single();
    let (entity, cx, _) = mounted(&mut app, twin_lists()?)?;
    act(cx, &entity, TEXT_ROW + 24, ScrollIntoView);
    act(cx, &entity, 600_001 + 24, ScrollIntoView);
    assert!((offset_y(cx, &entity, TEXT_LIST) - 400.0).abs() < 1e-9);
    assert!((offset_y(cx, &entity, 600_000) - 400.0).abs() < 1e-9);
    let tree = consumer(cx, &entity);
    // Overscan rows are not published: both lists show the same seven rows.
    assert_eq!(child_ids(&tree, TEXT_LIST), rows(TEXT_ROW, 19..=25));
    assert_eq!(child_ids(&tree, 600_000), rows(600_001, 19..=25));
    // VoiceOver counts what the filter keeps: every row in view and both neighbours.
    assert_eq!(
        filtered_child_ids(&tree, TEXT_LIST),
        rows(TEXT_ROW, 19..=25)
    );
    assert_eq!(filtered_child_ids(&tree, 600_000), rows(600_001, 19..=25));
    let relative = |list: u64, row: u64| {
        let list = ak(&tree, list).bounding_box().expect("lists have bounds");
        let row = ak(&tree, row).bounding_box().expect("rows have bounds");
        (
            row.x0 - list.x0,
            row.y0 - list.y0,
            row.x1 - list.x0,
            row.y1 - list.y0,
        )
    };
    for index in [19, 25] {
        let estimated = TEXT_ROW + index;
        assert!(
            child_ids(&tree, estimated).is_empty(),
            "A's row {index} is estimated"
        );
        assert_eq!(
            child_ids(&tree, 600_001 + index),
            [700_000 + index],
            "B's row {index} is laid out"
        );
        // Index arithmetic puts the estimate exactly where layout puts the row.
        assert_eq!(
            relative(TEXT_LIST, estimated),
            relative(600_000, 600_001 + index)
        );
        let node = ak(&tree, estimated);
        assert_eq!(node.data().label(), Some(format!("Item {index}").as_str()));
        assert!(node.data().supports_action(Action::ScrollIntoView));
        assert!(!node.data().supports_action(Action::Click));
        assert!(!node.data().supports_action(Action::Focus));
        assert_eq!(common_filter(&node), FilterResult::Include);
    }
    let scale = f64::from(cx.update(|window, _| window.scale_factor()));
    let physical =
        |x0: f64, y0: f64, x1: f64, y1: f64| (x0 * scale, y0 * scale, x1 * scale, y1 * scale);
    assert_eq!(
        relative(TEXT_LIST, TEXT_ROW + 19),
        physical(5.0, -20.0, 193.0, 0.0)
    );
    assert_eq!(
        relative(TEXT_LIST, TEXT_ROW + 25),
        physical(5.0, 100.0, 193.0, 120.0)
    );

    // ScrollIntoView on the trailing neighbour reveals it by index arithmetic, and the
    // next snapshot publishes the new window.
    act(cx, &entity, TEXT_ROW + 25, ScrollIntoView);
    assert!((offset_y(cx, &entity, TEXT_LIST) - 420.0).abs() < 1e-9);
    let tree = consumer(cx, &entity);
    assert_eq!(child_ids(&tree, TEXT_LIST), rows(TEXT_ROW, 20..=26));
    assert_eq!(child_ids(&tree, TEXT_ROW + 25), [TEXT_PARAGRAPH + 25]);
    assert!(child_ids(&tree, TEXT_ROW + 26).is_empty());
    assert_eq!(position(&tree, TEXT_ROW + 26), Some(27));
    // The leading one too.
    act(cx, &entity, TEXT_ROW + 20, ScrollIntoView);
    assert!((offset_y(cx, &entity, TEXT_LIST) - 400.0).abs() < 1e-9);
    Ok(())
}

#[test]
fn an_off_window_focused_row_is_published_and_is_the_consumer_focus() -> TestResult {
    use accesskit_consumer::{FilterResult, common_filter};
    let mut app = TestAppContext::single();
    let (entity, cx, _) = mounted(&mut app, list(20.0)?)?;
    // Focus a row's child, then scroll back to the top without moving focus.
    act(cx, &entity, ROW_CHILD + 150, Focus);
    act(cx, &entity, ROW, ScrollIntoView);
    assert_eq!(focus_target(cx, &entity), Some(id(ROW_CHILD + 150)));
    assert!(offset_y(cx, &entity, LIST).abs() < 1e-9);
    let tree = consumer(cx, &entity);
    let mut expected = rows(ROW, 0..=5);
    expected.push(ROW + 150);
    assert_eq!(child_ids(&tree, LIST), expected);
    assert_eq!(position(&tree, ROW + 150), Some(151));
    // The row has no layout; the focused node is published under it, at its box.
    assert_eq!(child_ids(&tree, ROW + 150), [ROW_CHILD + 150]);
    let focused = tree.state().focus().expect("the consumer has a focus");
    assert_eq!(focused.locate().0.0, ROW_CHILD + 150);
    assert_eq!(focused.role(), Role::Button);
    assert_eq!(focused.bounding_box(), ak(&tree, ROW + 150).bounding_box());
    for action in [Action::Click, Action::Focus, Action::ScrollIntoView] {
        assert!(focused.data().supports_action(action));
    }
    assert_eq!(common_filter(&focused), FilterResult::Include);
    // The row's box is outside the clipping list and so is its preceding sibling, the
    // after-window neighbour: only an unclipped list keeps the row and the focus in it.
    assert_focus_survives_the_filter(cx, &entity, &[ROW + 150, ROW_CHILD + 150]);
    assert!(!ak(&tree, LIST).clips_children());
    // Focus leaving the list restores the clip.
    act(cx, &entity, ROW_CHILD + 150, Blur);
    assert!(ak(&consumer(cx, &entity), LIST).clips_children());
    act(cx, &entity, ROW_CHILD + 150, Focus);
    act(cx, &entity, ROW, ScrollIntoView);

    // A focused row itself, after the window and then before it.
    commit(
        cx,
        &entity,
        vec![patch(
            ROW + 100,
            PropsPatch {
                focusable: Patch::Set(true.into()),
                ..PropsPatch::default()
            },
        )],
    )?;
    act(cx, &entity, ROW + 100, Focus);
    act(cx, &entity, ROW, ScrollIntoView);
    let tree = consumer(cx, &entity);
    let mut expected = rows(ROW, 0..=5);
    expected.push(ROW + 100);
    assert_eq!(child_ids(&tree, LIST), expected);
    assert!(child_ids(&tree, ROW + 100).is_empty());
    assert_eq!(
        tree.state().focus().map(|node| node.locate().0.0),
        Some(ROW + 100)
    );
    assert_focus_survives_the_filter(cx, &entity, &[ROW + 100]);
    act(cx, &entity, ROW + 199, ScrollIntoView);
    let tree = consumer(cx, &entity);
    let mut expected = vec![ROW + 100];
    expected.extend(rows(ROW, 194..=199));
    assert_eq!(child_ids(&tree, LIST), expected);
    assert_eq!(
        tree.state().focus().map(|node| node.locate().0.0),
        Some(ROW + 100)
    );
    assert_focus_survives_the_filter(cx, &entity, &[ROW + 100]);

    // A list declared `none` keeps its bare Group, so focus never re-parents its rows;
    // only the clip is waived.
    commit(
        cx,
        &entity,
        vec![patch(
            LIST,
            PropsPatch {
                accessibility: Some(Box::new(Patch::Set(Accessibility {
                    role: Some(dekto_core::AccessibilityRole::None),
                    ..Accessibility::default()
                }))),
                ..PropsPatch::default()
            },
        )],
    )?;
    let tree = consumer(cx, &entity);
    assert_eq!(ak(&tree, LIST).role(), Role::Group);
    assert!(!ak(&tree, LIST).clips_children());
    assert_eq!(child_ids(&tree, LIST), expected);
    assert_focus_survives_the_filter(cx, &entity, &[ROW + 100]);
    act(cx, &entity, ROW + 100, Blur);
    let tree = consumer(cx, &entity);
    assert_eq!(ak(&tree, LIST).role(), Role::Group);
    assert!(ak(&tree, LIST).clips_children());
    Ok(())
}

#[test]
fn twenty_thousand_rows_publish_only_the_rows_in_view() -> TestResult {
    let mut app = TestAppContext::single();
    // Default overscan: one viewport each side is laid out but never published.
    // Batches are limited in ops; pairs of create and append never straddle a chunk.
    let ops = text_list(20_000, None, |_| Props::default())?;
    let mut chunks = ops.chunks(50_000);
    let (entity, cx, _) = mounted(&mut app, chunks.next().unwrap_or_default().to_vec())?;
    for chunk in chunks {
        commit(cx, &entity, chunk.to_vec())?;
    }
    let published = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| {
            let surface = entity.read(cx);
            let update =
                surface
                    .renderer
                    .accessibility_update(surface.tree(cx), Bounds::default(), 1.0);
            // Less the Window root and the host.
            update.nodes.len() - 2
        })
    };
    let realized = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| entity.read(cx).renderer.list_window(id(TEXT_LIST)).len())
    };
    // The list, five rows in view and one neighbour, each row with its paragraph.
    assert_eq!(published(cx), 1 + 6 * 2);
    assert_eq!(realized(cx), 10);
    act(cx, &entity, TEXT_ROW + 10_000, ScrollIntoView);
    assert_eq!(published(cx), 1 + 7 * 2);
    assert!(realized(cx) > 7);
    let tree = consumer(cx, &entity);
    assert_eq!(child_ids(&tree, TEXT_LIST), rows(TEXT_ROW, 9_995..=10_001));
    assert_eq!(position(&tree, TEXT_ROW + 10_001), Some(10_002));
    assert_eq!(ak(&tree, TEXT_LIST).size_of_set(), Some(20_000));
    Ok(())
}

#[test]
fn rows_beyond_the_old_content_cap_are_published_and_focused() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx, _) = mounted(&mut app, list(16_777_216.0)?)?;
    let tree = consumer(cx, &entity);
    assert_eq!(child_ids(&tree, LIST), [ROW, ROW + 1]);
    assert_eq!(ak(&tree, LIST).size_of_set(), Some(200));
    key(cx, "tab");
    key(cx, "tab");
    assert_eq!(focus_target(cx, &entity), Some(id(ROW_CHILD + 1)));
    let tree = consumer(cx, &entity);
    assert_eq!(child_ids(&tree, LIST), [ROW, ROW + 1, ROW + 2]);
    assert!(is_published(&tree, ROW + 1));
    assert!(is_published(&tree, ROW_CHILD + 1));
    assert_eq!(
        tree.state().focus().map(|node| node.locate().0.0),
        Some(ROW_CHILD + 1)
    );
    Ok(())
}

#[test]
fn nested_lists_keep_independent_positions_and_set_sizes() -> TestResult {
    const OUTER: u64 = 900_000;
    const OUTER_ROW: u64 = 900_001;
    const INNER: u64 = 910_000;
    /// Inner row `column` of outer row `row` is `INNER_ROW + row * 100 + column`.
    const INNER_ROW: u64 = 920_000;
    let mut app = TestAppContext::single();
    let mut ops = vec![
        view(
            OUTER,
            Props {
                list: Some(Box::new(list_config(50.0, Some(0.0))?)),
                style: (sized(200.0, 100.0)).into(),
                ..Props::default()
            },
        ),
        append(0, OUTER),
    ];
    for row in 0..10 {
        ops.extend([
            view(OUTER_ROW + row, Props::default()),
            append(OUTER, OUTER_ROW + row),
        ]);
    }
    for row in 0..10 {
        let mut config = list_config(40.0, Some(0.0))?;
        config.axis = ListAxis::Horizontal;
        ops.extend([
            view(
                INNER + row,
                Props {
                    list: Some(Box::new(config)),
                    style: (sized(200.0, 50.0)).into(),
                    ..Props::default()
                },
            ),
            append(OUTER_ROW + row, INNER + row),
        ]);
    }
    for row in 0..10 {
        for column in 0..30 {
            let inner = INNER_ROW + row * 100 + column;
            ops.extend([view(inner, Props::default()), append(INNER + row, inner)]);
        }
    }
    let (entity, cx, _) = mounted(&mut app, ops)?;
    let check = |cx: &mut gpui::VisualTestContext, first_row_start: u64| {
        let tree = consumer(cx, &entity);
        assert_eq!(child_ids(&tree, OUTER), rows(OUTER_ROW, 0..=2));
        assert_eq!(ak(&tree, OUTER).size_of_set(), Some(10));
        for row in 0..=2 {
            assert_eq!(
                position(&tree, OUTER_ROW + row),
                usize::try_from(row + 1).ok()
            );
        }
        // Outer row 2 is an estimated neighbour: its inner list is not published.
        assert!(!is_published(&tree, INNER + 2));
        for (row, start) in [(0, first_row_start), (1, 0)] {
            let inner = INNER + row;
            let first = INNER_ROW + row * 100;
            assert_eq!(ak(&tree, inner).role(), Role::List);
            assert_eq!(
                ak(&tree, inner).size_of_set(),
                Some(30 - usize::try_from(start).unwrap_or(0))
            );
            assert_eq!(child_ids(&tree, inner), rows(first, start..=start + 5));
            for (offset, column) in (start..=start + 5).enumerate() {
                assert_eq!(position(&tree, first + column), Some(offset + 1));
            }
        }
    };
    check(cx, 0);
    // Hiding the first inner row of outer row 0 renumbers only that inner list.
    commit(
        cx,
        &entity,
        vec![patch(
            INNER_ROW,
            PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        )],
    )?;
    check(cx, 1);
    Ok(())
}

#[test]
fn off_screen_scroll_subtrees_keep_focus_through_the_platform_filter() -> TestResult {
    const TARGET: u64 = 71_000;
    const OUTSIDE: u64 = 72_000;
    let mut app = TestAppContext::single();
    let mut ops = scroller()?;
    ops.extend([
        view(TARGET, focusable_pressable()),
        append(SCROLLED + 8, TARGET),
        view(OUTSIDE, focusable_pressable()),
        append(0, OUTSIDE),
    ]);
    let (entity, cx, _) = mounted(&mut app, ops)?;
    assert!(ak(&consumer(cx, &entity), SCROLLER).clips_children());
    act(cx, &entity, TARGET, Focus);
    act(cx, &entity, SCROLLED, ScrollIntoView);
    assert_eq!(focus_target(cx, &entity), Some(id(TARGET)));
    assert!(offset_y(cx, &entity, SCROLLER).abs() < 1e-9);
    let tree = consumer(cx, &entity);
    assert!(
        ak(&tree, TARGET).bounding_box().expect("target bounds").y0
            > ak(&tree, SCROLLER)
                .bounding_box()
                .expect("scroll bounds")
                .y1
    );
    assert_focus_survives_the_filter(cx, &entity, &[SCROLLED + 8, TARGET]);
    assert!(!ak(&tree, SCROLLER).clips_children());
    commit(
        cx,
        &entity,
        vec![patch(
            SCROLLER,
            PropsPatch {
                accessibility: Some(Box::new(Patch::Set(Accessibility {
                    role: Some(dekto_core::AccessibilityRole::None),
                    ..Accessibility::default()
                }))),
                ..PropsPatch::default()
            },
        )],
    )?;
    let tree = consumer(cx, &entity);
    assert_eq!(ak(&tree, SCROLLER).role(), Role::Group);
    assert!(!ak(&tree, SCROLLER).clips_children());
    assert_focus_survives_the_filter(cx, &entity, &[SCROLLED + 8, TARGET]);
    act(cx, &entity, OUTSIDE, Focus);
    assert!(ak(&consumer(cx, &entity), SCROLLER).clips_children());
    act(cx, &entity, TARGET, Focus);
    assert!(!ak(&consumer(cx, &entity), SCROLLER).clips_children());
    // Accessibility-hidden focus is not published, so it must not waive a clip.
    commit(
        cx,
        &entity,
        vec![patch(
            TARGET,
            PropsPatch {
                accessibility: Some(Box::new(Patch::Set(Accessibility {
                    hidden: true,
                    ..Accessibility::default()
                }))),
                ..PropsPatch::default()
            },
        )],
    )?;
    assert!(!is_published(&consumer(cx, &entity), TARGET));
    assert!(ak(&consumer(cx, &entity), SCROLLER).clips_children());
    act(cx, &entity, OUTSIDE, Focus);
    assert!(ak(&consumer(cx, &entity), SCROLLER).clips_children());
    Ok(())
}

#[test]
fn input_read_only_semantics_follow_editable_patches_for_both_field_kinds() -> TestResult {
    const INPUT: u64 = 73_000;
    let mut app = TestAppContext::single();
    for multiline in [false, true] {
        for initially_editable in [false, true] {
            let input = TextInputProps {
                default_value: "draft".into(),
                editable: initially_editable,
                multiline: multiline
                    .then(|| dekto_core::Multiline::new(dekto_core::InputEnter::Newline, 1, None))
                    .transpose()?,
                ..TextInputProps::default()
            };
            let (entity, cx, _) = mounted(
                &mut app,
                vec![
                    Op::Create {
                        id: id(INPUT),
                        kind: Kind::TextInput(Box::new(input)),
                    },
                    append(0, INPUT),
                ],
            )?;
            for editable in [initially_editable, !initially_editable, initially_editable] {
                commit(
                    cx,
                    &entity,
                    vec![patch(
                        INPUT,
                        PropsPatch {
                            input: Some(Box::new(dekto_core::TextInputPatch {
                                editable: Patch::Set(editable),
                                ..dekto_core::TextInputPatch::default()
                            })),
                            ..PropsPatch::default()
                        },
                    )],
                )?;
                let tree = consumer(cx, &entity);
                let field = ak(&tree, INPUT);
                assert_eq!(
                    field.role(),
                    if multiline {
                        Role::MultilineTextInput
                    } else {
                        Role::TextInput
                    }
                );
                assert_eq!(field.data().is_read_only(), !editable);
                assert_eq!(field.is_read_only(), !editable);
                assert_eq!(field.value().as_deref(), Some("draft"));
                // Exactly Click and Focus, plus SetValue (a whole-text set) only while
                // editable: no ReplaceSelectedText, and nothing lets macOS set the
                // value of a read-only field.
                let mut expected = field.data().clone();
                expected.clear_actions();
                expected.add_action(Action::Click);
                expected.add_action(Action::Focus);
                if editable {
                    expected.add_action(Action::SetValue);
                }
                assert_eq!(field.data(), &expected);
            }
        }
    }
    Ok(())
}

#[test]
fn input_placeholders_are_separate_from_values_and_update_and_reset() -> TestResult {
    const INPUT: u64 = 73_000;
    let mut app = TestAppContext::single();
    let input = TextInputProps {
        default_value: "draft".into(),
        placeholder: "Enter name".into(),
        ..TextInputProps::default()
    };
    let (entity, cx, _) = mounted(
        &mut app,
        vec![
            Op::Create {
                id: id(INPUT),
                kind: Kind::TextInput(Box::new(input)),
            },
            append(0, INPUT),
        ],
    )?;
    for (placeholder, expected) in [
        (Patch::Keep, Some("Enter name")),
        (Patch::Set("Search".into()), Some("Search")),
        (Patch::Reset, None),
    ] {
        commit(
            cx,
            &entity,
            vec![patch(
                INPUT,
                PropsPatch {
                    input: Some(Box::new(dekto_core::TextInputPatch {
                        placeholder,
                        ..dekto_core::TextInputPatch::default()
                    })),
                    ..PropsPatch::default()
                },
            )],
        )?;
        let tree = consumer(cx, &entity);
        let field = ak(&tree, INPUT);
        assert_eq!(field.placeholder(), expected);
        assert_eq!(field.value().as_deref(), Some("draft"));
        assert_eq!(field.data().label(), None);
    }
    Ok(())
}

#[test]
fn an_unrealized_focused_input_keeps_its_placeholder() -> TestResult {
    let mut app = TestAppContext::single();
    let mut ops = list(20.0)?;
    let target = ROW_CHILD + 150;
    for op in &mut ops {
        if let Op::Create { id: node, kind } = op
            && *node == id(target)
        {
            *kind = Kind::TextInput(Box::new(TextInputProps {
                props: focusable_pressable(),
                default_value: "draft".into(),
                placeholder: "Off-screen field".into(),
                editable: false,
                ..TextInputProps::default()
            }));
        }
    }
    let (entity, cx, _) = mounted(&mut app, ops)?;
    act(cx, &entity, target, Focus);
    act(cx, &entity, ROW, ScrollIntoView);
    let tree = consumer(cx, &entity);
    assert_eq!(child_ids(&tree, ROW + 150), [target]);
    let input = ak(&tree, target);
    assert_eq!(input.placeholder(), Some("Off-screen field"));
    assert!(input.is_read_only());
    assert_eq!(input.value().as_deref(), Some("draft"));
    assert_focus_survives_the_filter(cx, &entity, &[ROW + 150, target]);
    Ok(())
}

/// Rows 0 to 4 have layout and row 5, their neighbour, does not. Such a
/// neighbour is named from what it shows, without the secure input in it.
#[test]
fn a_row_is_named_without_the_secure_input_in_it() -> TestResult {
    const FIELD: u64 = 500_000;
    let mut app = TestAppContext::single();
    let mut ops = text_list(200, Some(0.0), |_| Props::default())?;
    // Row 6 takes row 5's place as the neighbour once row 0 is hidden.
    for (row, label) in [(0, None), (5, None), (6, Some("API key"))] {
        let props = declaring(Accessibility {
            label: label
                .map(|label: &str| dekto_core::AccessibilityText::new(label.into()))
                .transpose()?
                .flatten(),
            ..Accessibility::default()
        });
        ops.extend([
            Op::Create {
                id: id(FIELD + row),
                kind: secure_input("hunter2", props),
            },
            append(TEXT_ROW + row, FIELD + row),
        ]);
    }
    let (entity, cx, _) = mounted(&mut app, ops)?;
    let tree = consumer(cx, &entity);
    let field = ak(&tree, FIELD);
    assert_eq!(field.role(), Role::PasswordInput);
    assert_eq!(field.value().as_deref(), Some(""));
    assert_eq!(child_ids(&tree, TEXT_ROW + 5), [] as [u64; 0]);
    assert_eq!(ak(&tree, TEXT_ROW + 5).label().as_deref(), Some("Item 5"));
    commit(cx, &entity, vec![hide(TEXT_ROW, true)])?;
    let tree = consumer(cx, &entity);
    // A plain input's declared label would be in the name; a secure one adds nothing.
    assert_eq!(ak(&tree, TEXT_ROW + 6).label().as_deref(), Some("Item 6"));
    Ok(())
}

/// A secure input that is itself a row, with layout (row 1) or without (row 5), is a
/// secure field in its place in the list, whatever it declares.
#[test]
fn a_secure_input_that_is_a_row_is_a_secure_field() -> TestResult {
    use dekto_core::AccessibilityRole;
    for role in [
        None,
        Some(AccessibilityRole::None),
        Some(AccessibilityRole::Text),
        Some(AccessibilityRole::Button),
    ] {
        let mut app = TestAppContext::single();
        let mut ops = vec![
            view(
                TEXT_LIST,
                Props {
                    list: Some(Box::new(list_config(20.0, Some(0.0))?)),
                    style: (sized(200.0, 100.0)).into(),
                    ..Props::default()
                },
            ),
            append(0, TEXT_LIST),
        ];
        for index in 0..200 {
            let kind = if index == 1 || index == 5 {
                secure_input(
                    "hunter2",
                    declaring(Accessibility {
                        role,
                        ..Accessibility::default()
                    }),
                )
            } else {
                Kind::View(Props::default())
            };
            ops.extend([
                Op::Create {
                    id: id(TEXT_ROW + index),
                    kind,
                },
                append(TEXT_LIST, TEXT_ROW + index),
            ]);
        }
        let (entity, cx, _) = mounted(&mut app, ops)?;
        let tree = consumer(cx, &entity);
        for index in [1, 5] {
            let field = ak(&tree, TEXT_ROW + index);
            assert_eq!(field.role(), Role::PasswordInput, "{role:?}");
            assert_eq!(field.value().as_deref(), Some(""), "{role:?}");
            assert_eq!(field.label(), None, "{role:?}");
            assert_eq!(
                field.position_in_set(),
                Some(usize::try_from(index)? + 1),
                "{role:?}"
            );
        }
    }
    Ok(())
}

/// The focused input of a row without layout is published from core state alone.
#[test]
fn an_unrealized_focused_secure_input_is_an_empty_secure_field() -> TestResult {
    use dekto_core::AccessibilityRole;
    for role in [
        None,
        Some(AccessibilityRole::None),
        Some(AccessibilityRole::Text),
    ] {
        let mut app = TestAppContext::single();
        let mut ops = list(20.0)?;
        let target = ROW_CHILD + 150;
        for op in &mut ops {
            if let Op::Create { id: node, kind } = op
                && *node == id(target)
            {
                *kind = secure_input(
                    "hunter2",
                    Props {
                        focusable: true.into(),
                        ..declaring(Accessibility {
                            role,
                            ..Accessibility::default()
                        })
                    },
                );
            }
        }
        let (entity, cx, _) = mounted(&mut app, ops)?;
        act(cx, &entity, target, Focus);
        act(cx, &entity, ROW, ScrollIntoView);
        let tree = consumer(cx, &entity);
        assert_eq!(child_ids(&tree, ROW + 150), [target], "{role:?}");
        assert_eq!(ak(&tree, ROW + 150).label(), None, "{role:?}");
        let field = ak(&tree, target);
        assert_eq!(field.role(), Role::PasswordInput, "{role:?}");
        assert_eq!(field.value().as_deref(), Some(""), "{role:?}");
        assert_focus_survives_the_filter(cx, &entity, &[ROW + 150, target]);
    }
    Ok(())
}

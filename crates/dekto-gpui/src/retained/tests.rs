//! Unit tests of renderer internals that have no window.
use super::focus_request::{Folded, fold};
use super::{hit::HitIndex, hit::RegionKind, input::InputState, layout, nodes::Content};
use dekto_core::{FocusRequest, Length, NodeId, NonNegative, Style};
use gpui::{Bounds, point, px, size};
use proptest::prelude::*;

use crate::tests::id;

mod text_handler;

/// Half-point coordinates, so regions and probes land on and between cell edges.
fn half(value: i16) -> gpui::Pixels {
    px(f32::from(value) / 2.0)
}

fn bounds() -> impl Strategy<Value = Bounds<gpui::Pixels>> {
    (-200_i16..900, -200_i16..700, 0_i16..800, 0_i16..600).prop_map(|(x, y, width, height)| {
        Bounds {
            origin: point(half(x), half(y)),
            size: size(half(width), half(height)),
        }
    })
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        rng_seed: proptest::test_runner::RngSeed::Fixed(0x6869_7473),
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    /// The grid returns exactly the regions a linear scan finds, topmost first, for
    /// regions of every size (including the large ones it scans on every query); hover
    /// by grid and by scan both resolve to the topmost region; a press-down marks and
    /// targets only pressable regions; a context-menu press resolves to the topmost
    /// region its live check accepts, passing through the rest, and marks nothing.
    #[test]
    fn grid_matches_linear_scan(
        regions in prop::collection::vec(
            (bounds(), prop::bool::ANY, prop::bool::ANY),
            0..300,
        ),
        probes in prop::collection::vec((-50_i16..1350, -50_i16..1010), 1..64),
    ) {
        let mut index = HitIndex::default();
        let viewport = Bounds {
            origin: point(px(0.0), px(0.0)),
            size: size(px(640.0), px(480.0)),
        };
        index.begin(viewport);
        let mut pressable = std::collections::HashSet::new();
        let mut interested = std::collections::HashSet::new();
        for (offset, (region, press, context_menu)) in regions.iter().enumerate() {
            let node = id(65_536 + u64::try_from(offset)?);
            if *press {
                pressable.insert(node);
            }
            if *context_menu {
                interested.insert(node);
            }
            index.push(node, *region, viewport, RegionKind::View, *press);
        }
        for (x, y) in probes {
            let position = point(half(x), half(y));
            let expected = index.brute_force(position);
            prop_assert_eq!(index.indexed(position), expected.clone());
            prop_assert_eq!(index.hover_target(position), expected.first().copied());
            prop_assert_eq!(index.hover_target_scan(position), expected.first().copied());
            let context_menu = expected.iter().copied().find(|node| interested.contains(node));
            prop_assert_eq!(
                index.context_target(position, |node| interested.contains(&node)),
                context_menu
            );
            // A target the live check rejects passes to the next interested region.
            let next = expected
                .iter()
                .copied()
                .filter(|node| interested.contains(node))
                .nth(1);
            prop_assert_eq!(
                index.context_target(position, |node| {
                    interested.contains(&node) && Some(node) != context_menu
                }),
                next
            );
            // A context-menu press marks nothing, so a release completes no press.
            prop_assert_eq!(index.release(position, true), None);
            let press = expected.iter().copied().find(|node| pressable.contains(node));
            prop_assert_eq!(index.press(position), press);
            // The release here delivers to the same target the press-down pressed.
            prop_assert_eq!(index.release(position, true), press);
        }
    }
}

#[test]
fn press_marks_survive_frames_and_clear_on_any_release() {
    let viewport = Bounds {
        origin: point(px(0.0), px(0.0)),
        size: size(px(640.0), px(480.0)),
    };
    let button = Bounds {
        origin: point(px(10.0), px(10.0)),
        size: size(px(50.0), px(40.0)),
    };
    let mut index = HitIndex::default();
    index.begin(viewport);
    index.push(id(65_536), button, viewport, RegionKind::View, true);
    index.press(point(px(20.0), px(20.0)));
    // A new frame repaints the same region; the press survives, as GPUI's element
    // state does, and the release completes it.
    index.begin(viewport);
    index.push(id(65_536), button, viewport, RegionKind::View, true);
    assert_eq!(
        index.release(point(px(30.0), px(30.0)), true),
        Some(id(65_536))
    );
    // A secondary release clears marks without delivering.
    index.press(point(px(20.0), px(20.0)));
    assert_eq!(index.release(point(px(20.0), px(20.0)), false), None);
    assert_eq!(index.release(point(px(20.0), px(20.0)), true), None);
    // Releasing outside the press region delivers nothing.
    index.press(point(px(20.0), px(20.0)));
    assert_eq!(index.release(point(px(200.0), px(200.0)), true), None);
}

#[test]
fn layout_style_maps_every_field_in_device_pixels() -> Result<(), Box<dyn std::error::Error>> {
    use taffy::style::{
        AlignItems, Dimension, FlexDirection, JustifyContent, LengthPercentage,
        LengthPercentageAuto,
    };
    let number = |value: f64| NonNegative::new(value);
    let style = Style {
        direction: Some(dekto_core::Direction::Row),
        justify: Some(dekto_core::Justify::SpaceEvenly),
        align: Some(dekto_core::Align::End),
        gap: Some(number(12.25)?),
        padding: Some([number(1.25)?; 4].into()),
        margin: Some(crate::tests::support::margins(
            [dekto_core::Finite::new(-2.25)?; 4],
        )),
        width: Some(Length::Points(number(20.25)?)),
        height: Some(Length::Percent(number(50.0)?)),
        min_width: Some(Length::Points(number(1.0)?)),
        min_height: Some(Length::Auto),
        max_width: Some(Length::Percent(number(300.0)?)),
        max_height: Some(Length::Points(number(50.0)?)),
        grow: Some(number(2.0)?),
        shrink: Some(number(0.5)?),
        basis: Some(Length::Points(number(12.0)?)),
        border_width: Some(dekto_core::Edges::all(number(0.25)?)),
        ..Style::default()
    };
    let visible = layout::Flow::from_parts(&Content::View, false, dekto_core::Scroll::None);
    let mapped = layout::container_style(&style, visible, 1.0, 2.0);
    assert_eq!(mapped.flex_direction, FlexDirection::Row);
    assert_eq!(mapped.justify_content, JustifyContent::SPACE_EVENLY);
    assert_eq!(mapped.align_items, AlignItems::FLEX_END);
    // Lengths round half toward zero in device pixels, as GPUI's `to_taffy` does.
    assert_eq!(mapped.gap.width, LengthPercentage::length(24.0));
    assert_eq!(mapped.padding.left, LengthPercentage::length(2.0));
    assert_eq!(mapped.margin.top, LengthPercentageAuto::length(-4.0));
    assert_eq!(mapped.size.width, Dimension::length(40.0));
    assert_eq!(mapped.size.height, Dimension::percent(0.5));
    assert_eq!(mapped.min_size.width, LengthPercentageAuto::length(2.0));
    assert_eq!(mapped.min_size.height, LengthPercentageAuto::auto());
    assert_eq!(mapped.max_size.width, LengthPercentageAuto::percent(3.0));
    assert_eq!(mapped.max_size.height, LengthPercentageAuto::length(100.0));
    assert_eq!(mapped.flex_basis, Dimension::length(24.0));
    assert!((mapped.flex_grow - 2.0).abs() < f32::EPSILON);
    assert!((mapped.flex_shrink - 0.5).abs() < f32::EPSILON);
    // A nonzero stroke never rounds below one device pixel.
    assert_eq!(mapped.border.left, LengthPercentage::length(1.0));
    let defaults = layout::container_style(&Style::default(), visible, 1.0, 2.0);
    assert_eq!(defaults.flex_direction, FlexDirection::Column);
    assert_eq!(defaults.align_items, AlignItems::STRETCH);
    assert!((defaults.flex_shrink - 1.0).abs() < f32::EPSILON);
    assert_eq!(defaults.border.left, LengthPercentage::length(0.0));
    // A percentage that would push path growth past 2^24 becomes 100%; one that would
    // not is kept.
    let bounded = layout::container_style(&style, visible, dekto_core::MAX_MAGNITUDE, 2.0);
    assert_eq!(bounded.max_size.width, LengthPercentageAuto::percent(1.0));
    assert_eq!(bounded.size.height, Dimension::percent(0.5));
    Ok(())
}

#[test]
fn only_a_view_or_image_that_does_not_scroll_wraps_and_packs_its_lines_at_the_start() {
    use dekto_core::Scroll;
    use taffy::style::{AlignContent, AlignItems, FlexWrap};
    let wrapping = Style {
        flex_wrap: Some(dekto_core::FlexWrap::Wrap),
        align_self: Some(dekto_core::AlignSelf::Center),
        ..Style::default()
    };
    let view = layout::Flow::from_parts(&Content::View, false, Scroll::None);
    for flow in [
        view,
        layout::Flow::from_parts(&Content::View, true, Scroll::None),
    ] {
        let mapped = layout::container_style(&wrapping, flow, 1.0, 2.0);
        assert_eq!(mapped.flex_wrap, FlexWrap::Wrap);
        assert_eq!(mapped.align_content, AlignContent::FLEX_START);
        assert_eq!(mapped.align_self, Some(AlignItems::CENTER));
    }
    // Scroll containers and inputs keep one line and single-line packing; their own
    // cross alignment still applies.
    for flow in [
        layout::Flow::from_parts(&Content::View, false, Scroll::Vertical),
        layout::Flow::from_parts(&Content::View, false, Scroll::Horizontal),
        layout::Flow::from_parts(&Content::View, true, Scroll::Both),
        layout::Flow::from_parts(
            &Content::Input(Box::new(InputState::new())),
            false,
            Scroll::None,
        ),
    ] {
        let mapped = layout::container_style(&wrapping, flow, 1.0, 2.0);
        assert_eq!(mapped.flex_wrap, FlexWrap::NoWrap, "{flow:?}");
        assert_eq!(mapped.align_content, AlignContent::default(), "{flow:?}");
        assert_eq!(mapped.align_self, Some(AlignItems::CENTER), "{flow:?}");
    }
    // `no_wrap` and `auto` map exactly as a style that leaves both unset.
    let unset = layout::container_style(&Style::default(), view, 1.0, 2.0);
    for explicit in [
        Style {
            flex_wrap: Some(dekto_core::FlexWrap::NoWrap),
            ..Style::default()
        },
        Style {
            align_self: Some(dekto_core::AlignSelf::Auto),
            ..Style::default()
        },
    ] {
        assert_eq!(layout::container_style(&explicit, view, 1.0, 2.0), unset);
    }
    for (align_self, expected) in [
        (dekto_core::AlignSelf::Start, AlignItems::FLEX_START),
        (dekto_core::AlignSelf::Center, AlignItems::CENTER),
        (dekto_core::AlignSelf::End, AlignItems::FLEX_END),
        (dekto_core::AlignSelf::Stretch, AlignItems::STRETCH),
    ] {
        let style = Style {
            align_self: Some(align_self),
            ..Style::default()
        };
        let mapped = layout::container_style(&style, view, 1.0, 2.0);
        assert_eq!(mapped.align_self, Some(expected));
    }
}

#[test]
fn line_packing_maps_only_where_lines_wrap_and_each_specific_gap_maps_to_its_axis()
-> Result<(), Box<dyn std::error::Error>> {
    use dekto_core::{AlignContent as Lines, Scroll};
    use taffy::style::{AlignContent, FlexWrap, LengthPercentage};
    let view = layout::Flow::from_parts(&Content::View, false, Scroll::None);
    let wrapping = |align_content| Style {
        flex_wrap: Some(dekto_core::FlexWrap::Wrap),
        align_content,
        ..Style::default()
    };
    for (declared, expected) in [
        (None, AlignContent::FLEX_START),
        (Some(Lines::Start), AlignContent::FLEX_START),
        (Some(Lines::Center), AlignContent::CENTER),
        (Some(Lines::End), AlignContent::FLEX_END),
        (Some(Lines::Stretch), AlignContent::STRETCH),
        (Some(Lines::SpaceBetween), AlignContent::SPACE_BETWEEN),
        (Some(Lines::SpaceAround), AlignContent::SPACE_AROUND),
        (Some(Lines::SpaceEvenly), AlignContent::SPACE_EVENLY),
    ] {
        let mapped = layout::container_style(&wrapping(declared), view, 1.0, 2.0);
        assert_eq!(
            (mapped.flex_wrap, mapped.align_content),
            (FlexWrap::Wrap, expected),
            "{declared:?}"
        );
        // A single line, and every kind kept on one line, maps exactly as a style that
        // declares no line packing: today's Taffy style, byte for byte.
        let unset = layout::container_style(&Style::default(), view, 1.0, 2.0);
        let single = Style {
            align_content: declared,
            ..Style::default()
        };
        assert_eq!(layout::container_style(&single, view, 1.0, 2.0), unset);
        let explicit = Style {
            flex_wrap: Some(dekto_core::FlexWrap::NoWrap),
            ..single
        };
        assert_eq!(layout::container_style(&explicit, view, 1.0, 2.0), unset);
        for flow in [
            layout::Flow::from_parts(&Content::View, false, Scroll::Vertical),
            layout::Flow::from_parts(&Content::View, true, Scroll::Horizontal),
            layout::Flow::from_parts(&Content::View, false, Scroll::Both),
            layout::Flow::from_parts(
                &Content::Input(Box::new(InputState::new())),
                false,
                Scroll::None,
            ),
        ] {
            let kept = layout::container_style(&wrapping(declared), flow, 1.0, 2.0);
            let plain = layout::container_style(&Style::default(), flow, 1.0, 2.0);
            assert_eq!(kept, plain, "{flow:?} {declared:?}");
        }
    }
    // The row gap is Taffy's height gap and the column gap its width gap, each falling
    // back to `gap`, in device pixels.
    let points = |value| dekto_core::NonNegative::new(value);
    for (gap, row_gap, column_gap, width, height) in [
        (Some(3.0), None, None, 6.0, 6.0),
        (Some(3.0), Some(5.0), None, 6.0, 10.0),
        (Some(3.0), None, Some(7.0), 14.0, 6.0),
        (None, Some(5.0), Some(7.0), 14.0, 10.0),
        (Some(3.0), Some(0.0), Some(0.0), 0.0, 0.0),
        (None, None, None, 0.0, 0.0),
    ] {
        let style = Style {
            gap: gap.map(points).transpose()?,
            row_gap: row_gap.map(points).transpose()?,
            column_gap: column_gap.map(points).transpose()?,
            ..Style::default()
        };
        let mapped = layout::container_style(&style, view, 1.0, 2.0);
        assert_eq!(
            mapped.gap,
            taffy::Size {
                width: LengthPercentage::length(width),
                height: LengthPercentage::length(height),
            },
            "{gap:?} {row_gap:?} {column_gap:?}"
        );
    }
    Ok(())
}

#[test]
fn a_list_view_keeps_one_line_as_the_scroll_container_it_is()
-> Result<(), Box<dyn std::error::Error>> {
    use dekto_core::{ItemExtent, ListAxis, ListConfig, ListExtent, Props};
    let wrapping = Style {
        flex_wrap: Some(dekto_core::FlexWrap::Wrap),
        ..Style::default()
    };
    for axis in [ListAxis::Vertical, ListAxis::Horizontal] {
        let props = Props {
            list: Some(Box::new(ListConfig {
                outline: false,
                row_metadata: dekto_core::ListMetadata::default(),
                reorder: false,
                selection: None,
                windowed: false,
                axis,
                extent: ListExtent::Fixed(ItemExtent::new(20.0)?),
                overscan: None,
                stick_to_end: false,
            })),
            ..Props::default()
        };
        let flow = layout::Flow::from_parts(&Content::View, true, super::scroll_axes(&props));
        let mapped = layout::container_style(&wrapping, flow, 1.0, 2.0);
        assert_eq!(mapped.flex_wrap, taffy::style::FlexWrap::NoWrap, "{axis:?}");
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, rng_seed: proptest::test_runner::RngSeed::Fixed(0x1157), failure_persistence: None, ..ProptestConfig::default() })]
    #[test]
    fn list_visibility_index_matches_naive(
        mut visible in prop::collection::vec(any::<bool>(), 1..500),
        edits in prop::collection::vec((0_usize..500, any::<bool>()), 0..100),
    ) {
        let mut index = super::list::RowIndex::build(visible.iter().enumerate().map(|(position, &shown)| (id(65_536 + u64::try_from(position).expect("small test index")), shown)));
        for (position, shown) in edits {
            let position = position % visible.len();
            *visible.get_mut(position).ok_or_else(|| TestCaseError::fail("test index"))? = shown;
            index.set_visible(id(65_536 + u64::try_from(position).expect("small test index")), shown);
            let expected: Vec<_> = visible.iter().enumerate().filter(|(_, shown)| **shown).map(|(position, _)| id(65_536 + u64::try_from(position).expect("small test index"))).collect();
            prop_assert_eq!(index.len(), expected.len());
            for end in 0..=visible.len() {
                prop_assert_eq!(index.prefix(end), visible.get(..end).ok_or_else(|| TestCaseError::fail("test prefix"))?.iter().filter(|&&shown| shown).count());
            }
            for (rank, &expected) in expected.iter().enumerate() {
                prop_assert_eq!(index.select(rank), Some(expected));
                prop_assert_eq!(index.rank(expected), rank);
            }
            prop_assert_eq!(index.select(expected.len()), None);
        }
    }
}

fn fixed_box(width: f32, height: f32) -> taffy::Style {
    taffy::Style {
        size: taffy::Size {
            width: taffy::Dimension::length(width),
            height: taffy::Dimension::length(height),
        },
        ..taffy::Style::default()
    }
}

/// Lays out a tree that holds no text leaves.
fn compute_boxes(tree: &mut layout::LayoutTree) {
    let root = tree.root();
    tree.compute(root, 200.0, 100.0, |_, _, _| taffy::Size::ZERO);
}

/// A tree that holds only its root is rebuilt with room for the coming nodes: the new
/// root is a window-filling column as before, geometry cached against the old root is
/// invalidated even at an unchanged size, and children under the new handle lay out.
#[test]
fn reserve_rebuilds_a_root_only_tree() {
    let mut tree = layout::LayoutTree::new();
    compute_boxes(&mut tree);
    let laid_out = tree.generation();
    let root = tree.reserve(64);
    assert_eq!(tree.root(), root);
    assert!(tree.dirty(root), "the rebuilt root has never been laid out");
    assert!(tree.generation() > laid_out);
    let first = tree.container();
    let second = tree.container();
    tree.set_style(first, fixed_box(30.0, 10.0));
    tree.set_style(second, fixed_box(40.0, 20.0));
    tree.set_children(root, &[first, second]);
    let before = tree.generation();
    compute_boxes(&mut tree);
    assert!(tree.generation() > before);
    let root_box = tree.placement(root);
    assert_eq!((root_box.width, root_box.height), (200.0, 100.0));
    let below = tree.placement(second);
    assert_eq!(
        (below.x, below.y, below.width, below.height),
        (0.0, 10.0, 40.0, 20.0)
    );
}

/// A populated tree, or a request that fits Taffy's default capacity, keeps its
/// storage: the root handle, every node and the cached geometry all stay valid.
#[test]
fn reserve_leaves_other_trees_alone() {
    let mut tree = layout::LayoutTree::new();
    let root = tree.root();
    compute_boxes(&mut tree);
    let generation = tree.generation();
    assert_eq!(tree.reserve(0), root);
    assert_eq!(tree.generation(), generation);
    // A small first commit must not swap the default tree for a smaller one.
    assert_eq!(tree.reserve(3), root);
    assert_eq!(tree.generation(), generation);
    let child = tree.container();
    tree.set_style(child, fixed_box(30.0, 10.0));
    tree.set_children(root, &[child]);
    compute_boxes(&mut tree);
    let generation = tree.generation();
    assert_eq!(tree.reserve(1_000), root);
    assert_eq!(tree.generation(), generation);
    assert!(!tree.dirty(root));
    let placed = tree.placement(child);
    assert_eq!((placed.width, placed.height), (30.0, 10.0));
}

#[test]
fn node_state_keeps_its_compact_size_with_list_placement() {
    // v63's per-side widths, per-corner radii and border style grow each node's
    // decoration from 52 to 80 bytes; v64's shadow flag to 84 (GPUI's `BorderStyle` is
    // four bytes, so no padding byte was left), which the node's own padding absorbs.
    assert_eq!(std::mem::size_of::<super::nodes::Decoration>(), 84);
    assert_eq!(std::mem::size_of::<super::nodes::NodeState>(), 232);
}

#[test]
fn logical_rows_with_accessibility_are_not_accessibility_only()
-> Result<(), Box<dyn std::error::Error>> {
    let mut tree = dekto_core::Tree::new();
    let mut changes = tree.apply(dekto_core::Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops: vec![dekto_core::Op::Create {
            id: NodeId::new(dekto_core::FIRST_NODE_ID)?,
            kind: dekto_core::Kind::View(dekto_core::Props::default()),
        }],
    })?;
    let change = changes.live.first_mut().ok_or("missing invalidation")?;
    change.created = false;
    change.accessibility = true;
    assert!(super::accessibility_only(change));
    change.list_rows = true;
    assert!(!super::accessibility_only(change));
    Ok(())
}

/// What `requests` do carried out one by one, from focus on `start`.
fn one_by_one(
    start: Option<NodeId>,
    requests: &[FocusRequest],
    eligible: impl Fn(NodeId) -> bool,
) -> Folded {
    let mut target = start;
    let mut acted = false;
    for &FocusRequest { id, focused } in requests {
        if focused && eligible(id) {
            target = Some(id);
            acted = true;
        } else if !focused && target == Some(id) {
            target = None;
            acted = true;
        }
    }
    match target {
        _ if !acted => Folded::Unchanged,
        Some(target) => Folded::Focused(target),
        None => Folded::Cleared,
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 2_048,
        rng_seed: proptest::test_runner::RngSeed::Fixed(0x666f_6375),
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    /// The fold reads from the back and stops early, yet ends where carrying out every
    /// request in order ends, and it judges no node twice. Dropping all but the last of
    /// equal requests, as JS does, changes nothing.
    #[test]
    fn focus_requests_fold_to_what_they_do_one_by_one(
        start in prop::option::of(0_u64..5),
        eligible in prop::array::uniform5(prop::bool::ANY),
        sequence in prop::collection::vec((0_u64..5, prop::bool::ANY), 0..12),
    ) {
        let node = |index: u64| id(65_536 + index);
        let start = start.map(node);
        let allowed: Vec<NodeId> = (0..5).map(node).zip(eligible)
            .filter_map(|(id, eligible)| eligible.then_some(id))
            .collect();
        let requests: Vec<FocusRequest> = sequence.iter()
            .map(|&(index, focused)| FocusRequest { id: node(index), focused })
            .collect();
        let expected = one_by_one(start, &requests, |id| allowed.contains(&id));
        let mut judged = Vec::new();
        let folded = fold(start, &requests, |id| {
            judged.push(id);
            allowed.contains(&id)
        });
        prop_assert_eq!(folded, expected);
        let unique: std::collections::HashSet<_> = judged.iter().collect();
        prop_assert_eq!(unique.len(), judged.len());

        let last_of_each: Vec<FocusRequest> = requests.iter().enumerate()
            .filter(|(index, request)| !requests.iter().skip(index + 1).any(|later| later == *request))
            .map(|(_, request)| *request)
            .collect();
        prop_assert_eq!(fold(start, &last_of_each, |id| allowed.contains(&id)), expected);
    }
}

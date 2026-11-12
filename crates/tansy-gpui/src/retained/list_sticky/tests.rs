use super::*;
use tansy_core::{ListRowMetadata, ValueError};

fn metadata(entries: &[(u32, ListRowKind, bool)]) -> Result<ListMetadata, ValueError> {
    let entries = entries
        .iter()
        .map(|&(row, kind, sticky)| ListRowMetadata::new(row, kind, sticky))
        .collect::<Result<Vec<_>, _>>()?;
    ListMetadata::new(&entries)
}

fn bounded<T>(count: usize, query: impl FnOnce() -> T) -> T {
    COMPARISONS.with(|steps| steps.set(0));
    let result = query();
    let logarithm = usize::BITS - count.leading_zeros();
    let bound = 2 * logarithm as usize + 4;
    COMPARISONS.with(|steps| assert!(steps.get() <= bound, "{} > {bound}", steps.get()));
    result
}

#[test]
fn empty_index_and_queries_outside_metadata() {
    let mut index = StickyIndex::new(&ListMetadata::default());
    for row in [0, 1, 1_000_000, u32::MAX] {
        let row = LogicalRow(row);
        assert_eq!(bounded(0, || index.active(row)), None);
        assert_eq!(bounded(0, || index.drawable_active(row)), None);
        assert_eq!(bounded(0, || index.next_boundary(row)), None);
        assert_eq!(bounded(0, || index.non_item_rank(row)), 0);
        assert_eq!(bounded(0, || index.item_rank(row)), ItemRank(row.0));
        assert!(!bounded(0, || index.set_drawable(row, false)));
    }
}

#[test]
fn headers_terminate_intervals_but_decorations_do_not() -> Result<(), ValueError> {
    use ListRowKind::{Decoration, Header, Item};
    let table = metadata(&[
        (0, Header, true),
        (3, Decoration, false),
        (5, Header, false),
        (6, Header, true),
        (7, Header, false),
        (9, Item, true),
        (12, Header, true),
    ])?;
    let mut index = StickyIndex::new(&table);
    assert_eq!(index.active(LogicalRow(0)), Some(LogicalRow(0)));
    assert_eq!(index.active(LogicalRow(4)), Some(LogicalRow(0)));
    assert_eq!(index.next_boundary(LogicalRow(0)), Some(LogicalRow(5)));
    assert_eq!(index.active(LogicalRow(5)), None);
    assert_eq!(index.active(LogicalRow(6)), Some(LogicalRow(6)));
    assert_eq!(index.active(LogicalRow(8)), None);
    assert_eq!(index.active(LogicalRow(11)), Some(LogicalRow(9)));
    assert_eq!(index.active(LogicalRow(1_000_000)), Some(LogicalRow(12)));
    assert_eq!(index.next_boundary(LogicalRow(12)), None);
    assert!(index.set_drawable(LogicalRow(5), false));
    assert_eq!(index.active(LogicalRow(5)), None);
    assert_eq!(index.next_boundary(LogicalRow(0)), Some(LogicalRow(5)));
    assert_eq!(index.non_item_rank(LogicalRow(9)), 5);
    assert_eq!(index.non_item_rank(LogicalRow(12)), 5);
    assert_eq!(index.item_rank(LogicalRow(12)), ItemRank(7));
    assert!(!index.set_drawable(LogicalRow(3), false));
    assert!(!index.set_drawable(LogicalRow(1_000_000), false));
    Ok(())
}

#[test]
fn sticky_items_have_predecessor_semantics_and_remain_items() -> Result<(), ValueError> {
    let table = metadata(&[(4, ListRowKind::Item, true), (8, ListRowKind::Item, true)])?;
    let mut index = StickyIndex::new(&table);
    assert_eq!(index.active(LogicalRow(3)), None);
    assert_eq!(index.active(LogicalRow(7)), Some(LogicalRow(4)));
    assert_eq!(index.next_boundary(LogicalRow(4)), Some(LogicalRow(8)));
    assert_eq!(index.non_item_rank(LogicalRow(100)), 0);
    assert_eq!(index.item_rank(LogicalRow(100)), ItemRank(100));
    assert!(index.set_drawable(LogicalRow(8), false));
    assert_eq!(index.active(LogicalRow(9)), Some(LogicalRow(8)));
    assert_eq!(index.drawable_active(LogicalRow(9)), None);
    assert!(index.set_drawable(LogicalRow(8), true));
    assert_eq!(index.drawable_active(LogicalRow(9)), Some(LogicalRow(8)));
    Ok(())
}

#[test]
fn ten_thousand_hidden_empty_boundaries_never_scan_or_resurrect_previous_header()
-> Result<(), ValueError> {
    let entries = (0..=10_001)
        .map(|row| ListRowMetadata::new(row, ListRowKind::Header, true))
        .collect::<Result<Vec<_>, _>>()?;
    let table = ListMetadata::new(&entries)?;
    let mut index = StickyIndex::new(&table);
    for row in 1..=10_000 {
        assert!(bounded(entries.len(), || index.set_drawable(LogicalRow(row), false)));
    }
    for row in 1..=10_000 {
        let row = LogicalRow(row);
        assert_eq!(bounded(entries.len(), || index.active(row)), Some(row));
        assert_eq!(bounded(entries.len(), || index.drawable_active(row)), None);
        assert_eq!(
            bounded(entries.len(), || index.next_boundary(row)),
            Some(LogicalRow(row.0 + 1))
        );
    }
    assert_eq!(
        index.drawable_active(LogicalRow(10_001)),
        Some(LogicalRow(10_001))
    );
    assert!(index.set_drawable(LogicalRow(5_000), true));
    assert_eq!(
        index.drawable_active(LogicalRow(5_000)),
        Some(LogicalRow(5_000))
    );
    assert_eq!(index.drawable_active(LogicalRow(5_001)), None);
    Ok(())
}

struct Random(u32);

impl Random {
    fn next(&mut self, limit: u32) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.0 % limit
    }
}

struct Reference {
    active: Option<LogicalRow>,
    drawable: Option<LogicalRow>,
    next: Option<LogicalRow>,
    non_items: u32,
}

fn reference(table: &ListMetadata, drawable: &[bool], row: LogicalRow) -> Reference {
    let mut result = Reference {
        active: None,
        drawable: None,
        next: None,
        non_items: 0,
    };
    for (entry, &draws) in table.entries().iter().zip(drawable) {
        if entry.index() < row.0 && entry.kind() != ListRowKind::Item {
            result.non_items += 1;
        }
        if entry.kind() == ListRowKind::Header || entry.sticky() {
            if entry.index() <= row.0 {
                result.active = entry.sticky().then_some(LogicalRow(entry.index()));
                result.drawable = result.active.filter(|_| draws);
            } else if result.next.is_none() {
                result.next = Some(LogicalRow(entry.index()));
            }
        }
    }
    result
}

#[test]
fn seeded_random_tables_match_linear_model_through_maximum_metadata_size() -> Result<(), ValueError>
{
    let mut random = Random(0x5ec4_1234);
    for count in [1, 2, 3, 17, 127, 1_000, 10_000, 65_536] {
        let mut entries = Vec::new();
        let mut drawable = Vec::new();
        let mut logical_row = 0;
        for _ in 0..count {
            logical_row += random.next(15) + 1;
            let kind = match random.next(3) {
                0 => ListRowKind::Item,
                1 => ListRowKind::Header,
                _ => ListRowKind::Decoration,
            };
            let sticky =
                kind == ListRowKind::Item || (kind == ListRowKind::Header && random.next(2) == 0);
            entries.push(ListRowMetadata::new(logical_row, kind, sticky)?);
            drawable.push(random.next(3) != 0);
        }
        let table = ListMetadata::new(&entries)?;
        let mut index = StickyIndex::new(&table);
        for (entry, &draws) in entries.iter().zip(&drawable) {
            let marker = entry.kind() == ListRowKind::Header || entry.sticky();
            assert_eq!(
                bounded(count, || index
                    .set_drawable(LogicalRow(entry.index()), draws)),
                marker
            );
        }
        let probes = entries
            .iter()
            .take(20)
            .flat_map(|entry| [entry.index() - 1, entry.index(), entry.index() + 1])
            .chain([0, 1_000_000])
            .chain((0..100).map(|_| random.next(1_000_001)))
            .collect::<Vec<_>>();
        for row in probes {
            let row = LogicalRow(row);
            let expected = reference(&table, &drawable, row);
            assert_eq!(bounded(count, || index.active(row)), expected.active);
            assert_eq!(
                bounded(count, || index.drawable_active(row)),
                expected.drawable
            );
            assert_eq!(bounded(count, || index.next_boundary(row)), expected.next);
            assert_eq!(
                bounded(count, || index.non_item_rank(row)),
                expected.non_items
            );
            assert_eq!(
                bounded(count, || index.item_rank(row)),
                ItemRank(row.0 - expected.non_items)
            );
        }
    }
    Ok(())
}

#[test]
fn placement_is_axis_agnostic_and_preserves_f64_precision() {
    let cases = [
        (100.0, 80.0, 20.0, Some(200.0), 20.0), // Before leading edge.
        (100.0, 120.0, 20.0, Some(200.0), 0.0), // Pinned.
        (100.0, 190.0, 20.0, Some(200.0), -10.0), // Pushed up.
        (100.0, 220.0, 20.0, None, 0.0),        // Last section.
        (100.0, 190.0, 0.0, Some(200.0), 0.0),  // Empty marker.
        (1_000_000_000_000.25, 1_000_000_000_000.0, 20.0, None, 0.25),
    ];
    for (start, offset, extent, next, expected) in cases {
        assert!((sticky_origin(start, offset, extent, next) - expected).abs() < f64::EPSILON);
    }
}

#[test]
fn occupied_rectangle_clips_cross_margins_in_both_axes() {
    let clip = OccupiedRect {
        x: 0.0,
        y: 0.0,
        width: 100.0,
        height: 100.0,
    };
    for horizontal in [false, true] {
        let mut placement =
            StickyPlacement::fixed(LogicalRow(0), None, -10.0, 20.0, clip, 100.0, horizontal);
        placement.clip_cross(10.0, 20.0, 100.0, clip, horizontal);
        let expected = if horizontal {
            OccupiedRect {
                x: 0.0,
                y: 10.0,
                width: 10.0,
                height: 70.0,
            }
        } else {
            OccupiedRect {
                x: 10.0,
                y: 0.0,
                width: 70.0,
                height: 10.0,
            }
        };
        assert_eq!(placement.occupied, expected);
        placement.clip_cross(-10.0, -20.0, 100.0, clip, horizontal);
        let expected = if horizontal {
            OccupiedRect {
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 100.0,
            }
        } else {
            OccupiedRect {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 10.0,
            }
        };
        assert_eq!(placement.occupied, expected);
    }
}

#[test]
fn pushed_header_clips_at_the_list_border_including_padding() {
    let clip = OccupiedRect {
        x: -8.0,
        y: -8.0,
        width: 100.0,
        height: 100.0,
    };
    for horizontal in [false, true] {
        let placement =
            StickyPlacement::fixed(LogicalRow(0), None, -10.0, 20.0, clip, 80.0, horizontal);
        let expected = if horizontal {
            OccupiedRect {
                x: -8.0,
                y: 0.0,
                width: 18.0,
                height: 80.0,
            }
        } else {
            OccupiedRect {
                x: 0.0,
                y: -8.0,
                width: 80.0,
                height: 18.0,
            }
        };
        assert_eq!(placement.occupied, expected);
    }
}

#[test]
fn interval_resolves_terminators_and_successors_with_two_search_selection_bound()
-> Result<(), ValueError> {
    let entries = (0..10_000)
        .map(|row| (row * 100, ListRowKind::Header, row % 3 != 0))
        .collect::<Vec<_>>();
    let index = StickyIndex::new(&metadata(&entries)?);
    for row in [0, 100, 199, 200, 300, 999_900, 1_000_000] {
        let before = comparison_count();
        let interval = index.interval(LogicalRow(row));
        let comparisons = comparison_count() - before;
        assert!(comparisons <= 15);
        assert_eq!(
            interval.as_ref().map(|interval| interval.row),
            index.active(LogicalRow(row))
        );
        if let Some(interval) = interval {
            assert_eq!(interval.next, index.next_boundary(interval.row));
        }
    }
    Ok(())
}

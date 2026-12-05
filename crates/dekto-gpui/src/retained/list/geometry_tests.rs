#![expect(
    clippy::float_cmp,
    reason = "expected values are short dyadic sums, so float equality is exact by design"
)]
use super::super::list_logical::{LogicalRow, LogicalRows, LogicalRowsError};
use super::geometry::{ListGeometry, row_extent, row_start};
use super::sticky::sticky_placement;
use super::*;
use crate::retained::layout;

const GAP: f64 = 4.0;
const PADDING: f32 = 8.0;
const ITEM: f64 = 20.0;

fn geometry(estimated: bool) -> ListGeometry {
    let none = taffy::Rect {
        left: 0.0,
        right: 0.0,
        top: 0.0,
        bottom: 0.0,
    };
    ListGeometry {
        axis: ListAxis::Vertical,
        horizontal: false,
        placement: layout::Placement {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        },
        padding: none,
        border: none,
        viewport: 100.0,
        start: PADDING,
        end: 0.0,
        gap: GAP,
        extent: ITEM,
        stride: ITEM + GAP,
        count: 0,
        length: 0.0,
        overscan: 0.0,
        estimated,
    }
}

#[test]
fn sticky_fixed_gap_hidden_and_zero_extent_do_not_resurrect() -> Result<(), dekto_core::ValueError>
{
    use super::super::list_sticky::StickyIndex;
    use dekto_core::{ListMetadata, ListRowKind, ListRowMetadata};
    let metadata = ListMetadata::new(&[
        ListRowMetadata::new(0, ListRowKind::Header, true)?,
        ListRowMetadata::new(3, ListRowKind::Header, true)?,
    ])?;
    let mut sticky = StickyIndex::new(&metadata);
    let mut index = RowIndex::build_extents((0..10).map(|row| (id(row), true, ITEM)));
    let geometry = geometry(false);
    let pushed = sticky_placement(&mut sticky, &index, None, geometry, 69.0, 1.0)
        .expect("expected test placement");
    assert_eq!(pushed.row, LogicalRow(0));
    assert_eq!(pushed.origin, -17.0);
    index.set_visible(id(3), false);
    assert!(sticky_placement(&mut sticky, &index, None, geometry, 72.0, 1.0).is_none());
    index.set_visible(id(3), true);
    assert_eq!(
        sticky_placement(&mut sticky, &index, None, geometry, 72.0, 1.0)
            .expect("expected test placement")
            .row,
        LogicalRow(3)
    );
    let mut zero = geometry;
    zero.extent = 0.0;
    assert!(sticky_placement(&mut sticky, &index, None, zero, 72.0, 1.0).is_none());
    assert!(sticky_placement(&mut sticky, &index, None, geometry, 72.0, 1.0).is_some());
    // Trailing padding can scroll the leading edge beyond every row's end.
    let mut padded = geometry;
    padded.end = 1_000.0;
    padded.length = 1_240.0;
    assert_eq!(
        sticky_placement(&mut sticky, &index, None, padded, 1_000.0, 1.0)
            .map(|placement| placement.row),
        Some(LogicalRow(3))
    );
    Ok(())
}

/// Hidden rows, and estimated-mode extents, of the shared row model.
fn model() -> Vec<(bool, f64)> {
    (0..40)
        .map(|row| (row % 7 != 3, 10.0 + f64::from(row % 5) * 2.5))
        .collect()
}

fn id(row: u32) -> NodeId {
    NodeId::new(u64::from(row) + 2).expect("bounded test id")
}

fn logical(estimated: bool) -> Result<LogicalRows, LogicalRowsError> {
    let model = model();
    let count = u32::try_from(model.len()).expect("40 rows");
    let mut rows = LogicalRows::new(count, ITEM)?;
    for (row, &(visible, extent)) in (0..).zip(&model) {
        if estimated {
            rows.set_extent(LogicalRow(row), extent)?;
        }
        rows.set_collapsed(LogicalRow(row), !visible)?;
    }
    Ok(rows)
}

fn mounted(estimated: bool) -> RowIndex {
    let mut index =
        RowIndex::build_extents((0..).zip(model()).map(|(row, (visible, extent))| {
            (id(row), visible, if estimated { extent } else { ITEM })
        }));
    index.mode = if estimated {
        ExtentMode::Estimated(ITEM)
    } else {
        ExtentMode::Fixed(ITEM)
    };
    index
}

#[test]
fn helpers_place_windowed_rows_as_mounted_rows_in_both_modes() -> Result<(), LogicalRowsError> {
    for estimated in [false, true] {
        let geometry = geometry(estimated);
        let rows = logical(estimated)?;
        let index = mounted(estimated);
        let mut expected_start = f64::from(PADDING);
        for (row, (visible, extent)) in (0..).zip(model()) {
            let extent = if estimated { extent } else { ITEM };
            let logical_start = row_start(&rows, LogicalRow(row), geometry);
            assert_eq!(
                logical_start, expected_start,
                "row {row} estimated {estimated}"
            );
            assert_eq!(row_start(&index, id(row), geometry), expected_start);
            assert_eq!(row_extent(&rows, LogicalRow(row), geometry), extent);
            assert_eq!(row_extent(&index, id(row), geometry), extent);
            // Fixed rank arithmetic and the logical index's own sums agree.
            assert_eq!(
                rows.start(LogicalRow(row), GAP, f64::from(PADDING))?,
                expected_start
            );
            if visible {
                expected_start += extent + GAP;
            }
        }
    }
    Ok(())
}

#[test]
fn fixed_mode_ignores_remembered_extents_and_estimated_mode_reads_them()
-> Result<(), LogicalRowsError> {
    let mut rows = LogicalRows::new(4, ITEM)?;
    rows.set_extent(LogicalRow(0), 50.0)?;
    rows.set_extent(LogicalRow(2), 30.0)?;
    let fixed = geometry(false);
    let estimated = geometry(true);
    assert_eq!(row_extent(&rows, LogicalRow(2), fixed), ITEM);
    assert_eq!(
        row_start(&rows, LogicalRow(2), fixed),
        8.0 + 2.0 * (ITEM + GAP)
    );
    assert_eq!(row_extent(&rows, LogicalRow(2), estimated), 30.0);
    assert_eq!(
        row_start(&rows, LogicalRow(2), estimated),
        8.0 + 50.0 + GAP + ITEM + GAP
    );
    Ok(())
}

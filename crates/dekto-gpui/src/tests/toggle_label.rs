//! A toggle's long label in a narrow window: the package's Checkbox and Switch row
//! (a pressable row, the 16 pt box and a row-direction label View around the app's
//! Text) and `RadioGroup`'s row (the circle and the group's own Text). A Text's
//! min-content width is its unwrapped line, as GPUI's text element measures it
//! (`paragraphs::a_row_label_wraps_only_without_its_min_content_floor`), so in a row
//! it wraps only where neither it nor any View between it and the row keeps that
//! floor as its automatic minimum width.
use super::{
    fixtures::{append, pressable, raw, sized, styled, text, view},
    support::TestWindow,
    *,
};
use dekto_core::{Align, Direction};
use gpui::{Pixels, TestAppContext};

const ROW: u64 = 65_536;

const BOX: u64 = 65_537;

const LABEL_VIEW: u64 = 65_538;

const LABEL: u64 = 65_539;

const CONTENT: u64 = 65_540;

const LONG: &str = "Long label that has to wrap onto a second line here (check)";

/// Where a case removes the min-content floor (`min_width: 0`).
#[derive(Clone, Copy, Debug)]
struct Floors {
    /// On the label View around the Text; `None` for a row with no label View.
    view: Option<bool>,
    /// On the label Text.
    text: bool,
}

/// How the label laid out: whether its lines wrapped and whether it stayed inside the
/// row.
#[derive(Debug, PartialEq)]
struct Laid {
    wrapped: bool,
    inside: bool,
    /// The box's painted width.
    box_width: Pixels,
}

fn floor(removed: bool) -> Option<Length> {
    removed.then(|| points(0.0))
}

/// The toggle row the package emits, in a 300 pt window: a pressable row (centred, an
/// 8 pt gap and the 2 pt ring border), a 16 pt box that never shrinks (look-3; it gave
/// its width to a long label before), then either the label View
/// (a centred row with an 8 pt gap) holding the Text, or the Text alone.
fn toggle_row(floors: Floors) -> Vec<Op> {
    let row = Style {
        direction: Some(Direction::Row),
        align: Some(Align::Center),
        gap: Some(NonNegative::new(8.0).unwrap()),
        border_width: Some(dekto_core::Edges::all(NonNegative::new(2.0).unwrap())),
        ..Style::default()
    };
    let mut ops = vec![
        view(ROW, pressable(row)),
        view(
            BOX,
            styled(Style {
                shrink: Some(NonNegative::new(0.0).unwrap()),
                ..sized(16.0, 16.0)
            }),
        ),
    ];
    if let Some(removed) = floors.view {
        ops.push(view(
            LABEL_VIEW,
            styled(Style {
                direction: Some(Direction::Row),
                align: Some(Align::Center),
                gap: Some(NonNegative::new(8.0).unwrap()),
                min_width: floor(removed),
                ..Style::default()
            }),
        ));
    }
    ops.extend([
        text(
            LABEL,
            styled(Style {
                min_width: floor(floors.text),
                ..Style::default()
            }),
        ),
        raw(CONTENT, LONG),
        append(LABEL, CONTENT),
        append(ROW, BOX),
    ]);
    if floors.view.is_some() {
        ops.extend([append(LABEL_VIEW, LABEL), append(ROW, LABEL_VIEW)]);
    } else {
        ops.push(append(ROW, LABEL));
    }
    ops.push(append(0, ROW));
    ops
}

fn laid_out(floors: Floors) -> Laid {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open_sized(&mut app, size(px(300.0), px(200.0)));
    window.commit(toggle_row(floors)).unwrap();
    window.draw();
    let row = window.bounds(ROW).unwrap();
    let label = window.bounds(LABEL).unwrap();
    let lines = window
        .read(|surface| surface.renderer.painted_lines(id(LABEL)))
        .expect("the label was painted");
    Laid {
        wrapped: lines
            .lines
            .iter()
            .any(|line| !line.wrap_boundaries.is_empty()),
        inside: label.right() <= row.right(),
        box_width: window.bounds(BOX).unwrap().size.width,
    }
}

/// The package removes the floor where it owns the node: Checkbox and Switch on their
/// label View, `RadioGroup` on its own Text. An app's Text in a Checkbox or Switch then
/// wraps with the same `minWidth: 0` it needs in any row; a plain one keeps its line.
#[test]
fn a_long_toggle_label_wraps_inside_its_row_where_no_floor_remains() {
    // The 16 pt box keeps its width whether the label wraps or overflows.
    let wraps = Laid {
        wrapped: true,
        inside: true,
        box_width: px(16.0),
    };
    let overflows = Laid {
        wrapped: false,
        inside: false,
        box_width: px(16.0),
    };
    for (floors, expected) in [
        // A label View that kept its floor (before look-3) blocks the app's
        // `minWidth: 0`: the View cannot shrink below the Text's line.
        (
            Floors {
                view: Some(false),
                text: false,
            },
            &overflows,
        ),
        (
            Floors {
                view: Some(false),
                text: true,
            },
            &overflows,
        ),
        // The shipped label View: a plain Text keeps its own floor; with `minWidth: 0`
        // it wraps inside the row.
        (
            Floors {
                view: Some(true),
                text: false,
            },
            &overflows,
        ),
        (
            Floors {
                view: Some(true),
                text: true,
            },
            &wraps,
        ),
        // RadioGroup's row: its own Text with a floor (before look-3), then as shipped.
        (
            Floors {
                view: None,
                text: false,
            },
            &overflows,
        ),
        (
            Floors {
                view: None,
                text: true,
            },
            &wraps,
        ),
    ] {
        assert_eq!(&laid_out(floors), expected, "{floors:?}");
    }
}

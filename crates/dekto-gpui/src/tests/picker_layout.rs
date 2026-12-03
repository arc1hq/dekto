//! The package's `Picker` trigger (`picker.ts`) laid out at the 2x scale of a Retina
//! display: a row trigger 24 pt tall, at least 100 pt wide, with 8 pt of padding inside
//! a 1 pt border, holding one content View with the value Text and the `up_down`
//! chevron View, 8 pt apart. The tree is written out here, so this test pins what the
//! layout makes of the declared geometry, not the package's values; `picker.test.ts`
//! pins those.
use super::{
    fixtures::{append, raw, styled, text, view},
    support::TestWindow,
    *,
};
use dekto_core::{
    Align, Chevron, ChevronDirection, Color, Direction, Finite, Justify, ViewDeclarations,
};
use gpui::TestAppContext;

/// A start-aligned row parent, so the trigger keeps its own width.
const PARENT: u64 = 65_536;

const TRIGGER: u64 = 65_537;

const CONTENT: u64 = 65_538;

const VALUE: u64 = 65_539;

const MARK: u64 = 65_541;

/// What the content View and the chevron View declare.
#[derive(Clone, Copy, Debug)]
struct Declared {
    /// The content View grows to the trigger's width and spreads its children apart.
    spread: bool,
    /// The chevron View's right margin.
    mark_margin: f64,
}

/// What the tree laid out to, in points.
#[derive(Debug, PartialEq)]
struct Laid {
    width: f32,
    /// The value Text's width. GPUI's test text system sets every character 0.6 em wide,
    /// so "Medium" at 14 pt is 51 pt here; the runner set it 52 pt wide on screen (desk-6).
    value: f32,
    /// The chevron View's right edge (its ink box's) inside the trigger's right edge.
    mark_end: f32,
}

fn number(value: f64) -> NonNegative {
    NonNegative::new(value).unwrap()
}

fn tree(declared: Declared, value: &str) -> Vec<Op> {
    let mut content = Style {
        direction: Some(Direction::Row),
        align: Some(Align::Center),
        gap: Some(number(8.0)),
        ..Style::default()
    };
    if declared.spread {
        content.grow = Some(number(1.0));
        content.justify = Some(Justify::SpaceBetween);
    }
    let at = |value: f64| Finite::new(value).unwrap();
    let mark = Props {
        style: Style {
            margin: Some(super::support::margins([
                at(0.0),
                at(declared.mark_margin),
                at(0.0),
                at(0.0),
            ])),
            ..Style::default()
        }
        .into(),
        view: ViewDeclarations {
            chevron: Some(Chevron {
                direction: ChevronDirection::UpDown,
                color: Color {
                    r: 0,
                    g: 0,
                    b: 0,
                    a: 216,
                },
                inactive_color: None,
            }),
            ..ViewDeclarations::default()
        }
        .into(),
        ..Props::default()
    };
    vec![
        view(
            PARENT,
            styled(Style {
                direction: Some(Direction::Row),
                align: Some(Align::Start),
                ..Style::default()
            }),
        ),
        view(
            TRIGGER,
            styled(Style {
                direction: Some(Direction::Row),
                align: Some(Align::Center),
                justify: Some(Justify::SpaceBetween),
                height: Some(points(24.0)),
                border_width: Some(dekto_core::Edges::all(number(1.0))),
                min_width: Some(points(100.0)),
                padding: Some([number(0.0), number(8.0), number(0.0), number(8.0)].into()),
                ..Style::default()
            }),
        ),
        view(CONTENT, styled(content)),
        text(VALUE, styled(Style::default())),
        raw(VALUE + 1, value),
        append(VALUE, VALUE + 1),
        append(CONTENT, VALUE),
        view(MARK, mark),
        append(CONTENT, MARK),
        append(TRIGGER, CONTENT),
        append(PARENT, TRIGGER),
        append(0, PARENT),
    ]
}

fn laid_out(declared: Declared, value: &str) -> Laid {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open_scaled(&mut app, 2.0);
    window.commit(tree(declared, value)).unwrap();
    window.draw();
    let trigger = window.bounds(TRIGGER).unwrap();
    let value = window.bounds(VALUE).unwrap();
    let mark = window.bounds(MARK).unwrap();
    Laid {
        width: f32::from(trigger.size.width),
        value: f32::from(value.size.width),
        mark_end: f32::from(trigger.right() - mark.right()),
    }
}

const BASE: Declared = Declared {
    spread: false,
    mark_margin: 0.0,
};

const SHIPPED: Declared = Declared {
    spread: true,
    mark_margin: 1.0,
};

/// The chevron mark's ink box, which is the chevron View's intrinsic width.
const MARK_WIDTH: f32 = 7.5;

/// `NSPopUpButton` right-aligns its chevrons: their ink ends 10 pt from the face's right
/// edge at 57, 97 and 163 pt wide (look-6's headless probe, at `sizeToFit` for "A",
/// "Medium" and "A much longer title"). Before look-6 the trigger's one child, the
/// content View, was content sized, so the trigger's `space-between` had nothing to
/// spread and `minWidth` left its slack after the chevrons, which sat 8 pt after the
/// value: 23.5 pt from the edge of a 100 pt "Medium" trigger on screen (desk-6, with a
/// 52 pt value), 24.5 pt here (a 51 pt value). The content View now grows and spreads
/// the value and chevrons apart, and a 1 pt margin on the chevron View ends its ink box
/// 10 pt from the edge (1 pt border, 8 pt padding) at any width.
#[test]
fn a_picker_trigger_ends_its_chevrons_10_pt_from_its_right_edge() {
    let base = laid_out(BASE, "Medium");
    assert!((base.width - 100.0).abs() < f32::EPSILON, "{base:?}");
    // Border and padding, the value, the 8 pt gap and the mark, then the slack.
    let after_value = base.width - (9.0 + base.value + 8.0 + MARK_WIDTH);
    assert!(
        (base.mark_end - after_value).abs() < f32::EPSILON,
        "{base:?}"
    );
    assert!(base.mark_end > 20.0, "{base:?}");

    let shipped = laid_out(SHIPPED, "Medium");
    assert!((shipped.width - 100.0).abs() < f32::EPSILON, "{shipped:?}");
    assert!(
        (shipped.mark_end - 10.0).abs() < f32::EPSILON,
        "{shipped:?}"
    );
    // A value wider than the minimum grows the trigger; the chevrons stay at the end,
    // 8 pt after the value.
    let long = laid_out(SHIPPED, "A much longer title");
    assert!(long.width > 100.0, "{long:?}");
    assert!((long.mark_end - 10.0).abs() < f32::EPSILON, "{long:?}");
    let natural = 9.0 + long.value + 8.0 + MARK_WIDTH + 10.0;
    assert!((long.width - natural).abs() < f32::EPSILON, "{long:?}");
}

//! pk-1: a package label squeezed below its one-line width stays inside its box. The
//! package's `ToolbarItem` (`toolbar.ts`) and `Table` header cell (`table.ts`) trees are
//! written out here and laid out at the 2x scale of a Retina display in GPUI's test
//! window, whose shaper advances every glyph 0.6 em: 7.8 pt at 13 pt, 6.6 pt at 11 pt and
//! 5.4 pt at 9 pt, each label sized to a whole point. They pin what the layout makes of
//! the declared geometry, before pk-1 and as shipped; `toolbar.test.ts` and
//! `table.test.ts` pin the package's values.
use super::{
    fixtures::{append, raw, styled, text, view},
    support::TestWindow,
    *,
};
use dekto_core::{Align, Direction, Edges, Finite, Justify, Overflow, TextAlign};
use gpui::TestAppContext;
use std::num::NonZeroU16;

/// A row as wide as the test declares, holding one toolbar item or one header pane.
const BAR: u64 = 65_536;

const ITEM: u64 = 65_537;

/// The icon's 16 x 16 pt box. A View that does not shrink stands in for the Image:
/// layout sees only its size, and a loaded image's natural size floors it.
const ICON: u64 = 65_538;

const LABEL: u64 = 65_539;

const LABEL_CONTENT: u64 = 65_540;

/// The header pane, which clips its cell as a split pane does.
const PANE: u64 = 65_541;

const CELL: u64 = 65_542;

const TITLE: u64 = 65_543;

const TITLE_CONTENT: u64 = 65_544;

const INDICATOR: u64 = 65_545;

const INDICATOR_CONTENT: u64 = 65_546;

fn number(value: f64) -> NonNegative {
    NonNegative::new(value).unwrap()
}

/// `side` points on the left and right, none above or below.
fn horizontal(side: f64) -> Edges<NonNegative> {
    [number(0.0), number(side), number(0.0), number(side)].into()
}

/// A node's left and right edges, in points from the item's or the cell's left edge.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Span {
    left: f32,
    right: f32,
}

impl Span {
    fn width(self) -> f32 {
        self.right - self.left
    }

    /// Whether `self` lies within `outer`, edges included.
    fn inside(self, outer: Self) -> bool {
        self.left >= outer.left && self.right <= outer.right
    }
}

/// What one frame laid out and painted for an item or a header cell.
#[derive(Debug)]
struct Laid {
    /// The item's or the cell's border box.
    outer: Span,
    /// The label's or the title's box.
    label: Span,
    /// The icon's or the sort indicator's box, when there is one.
    mark: Option<Span>,
    displayed: String,
}

fn bounds_from(window: &mut TestWindow, node: u64, left: f32) -> Span {
    let bounds = window.bounds(node).unwrap();
    Span {
        left: f32::from(bounds.origin.x) - left,
        right: f32::from(bounds.right()) - left,
    }
}

/// Lays `ops` out under a row `width` points wide and reads `outer`, `label` and `mark`.
fn lay_out(ops: Vec<Op>, width: f64, outer: u64, label: u64, mark: Option<u64>) -> Laid {
    let mut all = vec![view(
        BAR,
        styled(Style {
            direction: Some(Direction::Row),
            align: Some(Align::Center),
            width: Some(points(width)),
            ..Style::default()
        }),
    )];
    all.extend(ops);
    all.push(append(0, BAR));
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open_scaled(&mut app, 2.0);
    window.commit(all).unwrap();
    window.draw();
    let left = f32::from(window.bounds(outer).unwrap().origin.x);
    let displayed = window
        .read(|surface| surface.renderer.displayed_text(id(label)))
        .unwrap();
    Laid {
        outer: bounds_from(&mut window, outer, left),
        label: bounds_from(&mut window, label, left),
        mark: mark.map(|node| bounds_from(&mut window, node, left)),
        displayed,
    }
}

/// How a `ToolbarItem` declares its label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    /// Before pk-1, with or without an icon: 8 pt of item padding beside a label that
    /// keeps its whole one-line width as its floor.
    Before { icon: bool },
    /// pk-1's text item: no item padding, and a one-line label with 8 pt margins and
    /// the item's content box as its maximum.
    Text,
    /// pk-1's icon item: 8 pt of item padding beside a one-line label with no minimum.
    Icon,
}

impl Item {
    fn icon(self) -> bool {
        matches!(self, Self::Before { icon: true } | Self::Icon)
    }
}

/// A `ToolbarItem` showing `label` in a row `width` points wide, at the compact (30 pt
/// minimum, 24 pt tall) or unified (36 pt) size.
fn toolbar_item(item: Item, label: &str, width: f64, unified: bool) -> Laid {
    let mut ops = vec![view(
        ITEM,
        styled(Style {
            direction: Some(Direction::Row),
            align: Some(Align::Center),
            justify: Some(Justify::Center),
            gap: Some(number(8.0)),
            min_width: Some(points(if unified { 36.0 } else { 30.0 })),
            height: Some(points(if unified { 36.0 } else { 24.0 })),
            padding: Some(horizontal(if item == Item::Text { 0.0 } else { 8.0 })),
            border_width: Some(dekto_core::Edges::all(number(2.0))),
            ..Style::default()
        }),
    )];
    if item.icon() {
        ops.extend([
            view(
                ICON,
                styled(Style {
                    shrink: Some(number(0.0)),
                    ..fixtures::sized(16.0, 16.0)
                }),
            ),
            append(ITEM, ICON),
        ]);
    }
    let mut style = Style {
        font_size: Some(number(13.0)),
        ..Style::default()
    };
    match item {
        Item::Before { .. } => {}
        Item::Text => {
            let side = Finite::new(8.0).unwrap();
            let zero = Finite::new(0.0).unwrap();
            style.margin = Some(super::support::margins([zero, side, zero, side]));
            style.max_width = Some(Length::Percent(number(100.0)));
            style.text_align = Some(TextAlign::Center);
        }
        Item::Icon => style.min_width = Some(points(0.0)),
    }
    let mut props = styled(style);
    props.number_of_lines = (!matches!(item, Item::Before { .. })).then_some(NonZeroU16::MIN);
    ops.extend([
        text(LABEL, props),
        raw(LABEL_CONTENT, label),
        append(LABEL, LABEL_CONTENT),
        append(ITEM, LABEL),
        append(BAR, ITEM),
    ]);
    lay_out(ops, width, ITEM, LABEL, item.icon().then_some(ICON))
}

/// Room enough for every item and header here at its natural width.
const WIDE: f64 = 400.0;

/// Narrower than any item's minimum, so the row squeezes the item to it.
const SQUEEZED: f64 = 10.0;

/// At its natural width a text item is as wide as before pk-1: the label's margins
/// count where the item's padding did, and its percentage maximum does not bound the
/// item's content size. Its label is the same box, whole.
#[test]
fn a_text_toolbar_item_keeps_its_natural_width() {
    for unified in [false, true] {
        for label in ["Pin", "Count", "Share", "Duplicate selection"] {
            let before = toolbar_item(Item::Before { icon: false }, label, WIDE, unified);
            let shipped = toolbar_item(Item::Text, label, WIDE, unified);
            assert_eq!(shipped.outer, before.outer, "{label}: {shipped:?}");
            assert_eq!(shipped.label, before.label, "{label}: {shipped:?}");
            assert_eq!(shipped.displayed, label);
        }
    }
    // "Count" is 39 pt: the 2 pt border and 8 pt beside it on each side make 59.
    let count = toolbar_item(Item::Text, "Count", WIDE, false);
    assert_eq!(
        count.outer,
        Span {
            left: 0.0,
            right: 59.0
        }
    );
}

/// Squeezed to its 30 pt minimum, a text item's label ran past both of its sides before
/// pk-1 ("Count", 39 pt, by 4.5 pt here; the gallery's 3.5 pt under `CoreText`). It is now
/// cut to the item's 26 pt inner width, the item's 2 pt border on each side, and centred
/// there; a label that fits that width ("Pin", 24 pt) keeps its box and shows whole,
/// as before, where the item's 10 pt content box alone would have cut it to nothing.
/// The unified item's minimum is 36 pt, so its label has 32.
#[test]
fn a_squeezed_text_toolbar_item_cuts_its_label_inside_its_border() {
    let before = toolbar_item(Item::Before { icon: false }, "Count", SQUEEZED, false);
    assert_eq!(
        before.outer,
        Span {
            left: 0.0,
            right: 30.0
        }
    );
    assert_eq!(
        before.label,
        Span {
            left: -4.5,
            right: 34.5
        }
    );

    let inner = Span {
        left: 2.0,
        right: 28.0,
    };
    let count = toolbar_item(Item::Text, "Count", SQUEEZED, false);
    assert_eq!(count.outer, before.outer, "{count:?}");
    assert_eq!(count.label, inner, "{count:?}");
    assert_eq!(count.displayed, "Co…");

    let pin = toolbar_item(Item::Text, "Pin", SQUEEZED, false);
    let pin_before = toolbar_item(Item::Before { icon: false }, "Pin", SQUEEZED, false);
    assert_eq!(pin.label, pin_before.label, "{pin:?}");
    assert!(pin.label.inside(inner), "{pin:?}");
    assert_eq!(pin.displayed, "Pin");

    let unified = toolbar_item(Item::Text, "Count", SQUEEZED, true);
    assert_eq!(
        unified.outer,
        Span {
            left: 0.0,
            right: 36.0
        }
    );
    assert_eq!(
        unified.label,
        Span {
            left: 2.0,
            right: 34.0
        }
    );
    assert_eq!(unified.displayed, "Cou…");
}

/// Beside an icon a label has no room left at the 30 pt minimum (the icon and the 8 pt
/// gap take 24 of the item's 26 pt inner width). Before pk-1 the icon, gap and whole
/// label ran 16.5 pt past each side of the item; the label is now cut to nothing and
/// the icon stays inside the item's border. At its natural width the item is as before.
#[test]
fn a_squeezed_icon_toolbar_item_keeps_icon_and_label_inside_it() {
    let before = toolbar_item(Item::Before { icon: true }, "Count", SQUEEZED, false);
    assert_eq!(
        before.mark.unwrap(),
        Span {
            left: -16.5,
            right: -0.5
        }
    );
    assert_eq!(
        before.label,
        Span {
            left: 7.5,
            right: 46.5
        }
    );

    let squeezed = toolbar_item(Item::Icon, "Count", SQUEEZED, false);
    assert_eq!(squeezed.outer, before.outer, "{squeezed:?}");
    let border = Span {
        left: 2.0,
        right: 28.0,
    };
    assert!(squeezed.mark.unwrap().inside(border), "{squeezed:?}");
    assert!(squeezed.label.inside(border), "{squeezed:?}");
    assert!(squeezed.label.width() < f32::EPSILON, "{squeezed:?}");
    assert_eq!(squeezed.displayed, "");

    let natural = toolbar_item(Item::Icon, "Count", WIDE, false);
    let natural_before = toolbar_item(Item::Before { icon: true }, "Count", WIDE, false);
    assert_eq!(natural.outer, natural_before.outer, "{natural:?}");
    assert_eq!(natural.label, natural_before.label, "{natural:?}");
    assert_eq!(natural.mark, natural_before.mark, "{natural:?}");
    assert_eq!(natural.displayed, "Count");
}

/// A `Table` header pane `width` points wide holding `title`, after pk-1 (`shipped`: one
/// line, no minimum) or before, with the 9 pt sort indicator when `sorted`.
fn header(shipped: bool, title: &str, width: f64, sorted: bool) -> Laid {
    let mut ops = vec![
        view(
            PANE,
            styled(Style {
                width: Some(points(width)),
                shrink: Some(number(0.0)),
                overflow: Some(Overflow::Hidden),
                ..Style::default()
            }),
        ),
        view(
            CELL,
            styled(Style {
                grow: Some(number(1.0)),
                direction: Some(Direction::Row),
                align: Some(Align::Center),
                padding: Some(horizontal(8.0)),
                gap: Some(number(4.0)),
                ..Style::default()
            }),
        ),
    ];
    let mut props = styled(Style {
        grow: Some(number(1.0)),
        shrink: Some(number(1.0)),
        min_width: shipped.then(|| points(0.0)),
        font_size: Some(number(11.0)),
        text_align: Some(TextAlign::Start),
        ..Style::default()
    });
    props.number_of_lines = shipped.then_some(NonZeroU16::MIN);
    ops.extend([
        text(TITLE, props),
        raw(TITLE_CONTENT, title),
        append(TITLE, TITLE_CONTENT),
        append(CELL, TITLE),
    ]);
    if sorted {
        ops.extend([
            text(
                INDICATOR,
                styled(Style {
                    shrink: Some(number(0.0)),
                    font_size: Some(number(9.0)),
                    ..Style::default()
                }),
            ),
            raw(INDICATOR_CONTENT, "▲"),
            append(INDICATOR, INDICATOR_CONTENT),
            append(CELL, INDICATOR),
        ]);
    }
    ops.extend([append(PANE, CELL), append(BAR, PANE)]);
    lay_out(ops, WIDE, CELL, TITLE, sorted.then_some(INDICATOR))
}

/// A header title wider than its column ran into the cell's padding and past its pane,
/// which clipped it ("Date Modified", 86 pt here, in an 80 pt column's 64 pt of room);
/// it is now cut with a tail ellipsis to the cell's content box, as `NSTableHeaderCell`
/// cuts its title. The sort indicator keeps its width and the 4 pt gap, and the title
/// takes the shortfall. A title that fits lays out as before.
#[test]
fn a_header_title_is_cut_inside_its_cell() {
    let content = Span {
        left: 8.0,
        right: 72.0,
    };
    let before = header(false, "Date Modified", 80.0, false);
    assert_eq!(
        before.label,
        Span {
            left: 8.0,
            right: 94.0
        }
    );
    assert!(before.label.right > before.outer.right, "{before:?}");

    let cut = header(true, "Date Modified", 80.0, false);
    assert_eq!(cut.outer, before.outer, "{cut:?}");
    assert_eq!(cut.label, content, "{cut:?}");
    assert_eq!(cut.displayed, "Date Mod…");

    let sorted = header(true, "Date Modified", 80.0, true);
    let indicator = sorted.mark.unwrap();
    assert_eq!(
        indicator,
        Span {
            left: 66.0,
            right: 72.0
        }
    );
    assert!(sorted.label.right <= indicator.left - 4.0, "{sorted:?}");
    assert!(sorted.label.inside(content), "{sorted:?}");
    assert_eq!(sorted.displayed, "Date Mo…");

    for sorted in [false, true] {
        let fits = header(true, "Date Modified", 200.0, sorted);
        let fits_before = header(false, "Date Modified", 200.0, sorted);
        assert_eq!(fits.label, fits_before.label, "{fits:?}");
        assert_eq!(fits.mark, fits_before.mark, "{fits:?}");
        assert_eq!(fits.displayed, "Date Modified");
    }
}

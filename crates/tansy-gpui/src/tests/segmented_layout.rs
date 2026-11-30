//! The package's `SegmentedControl` tree (`segmented-control.ts`) laid out at the 2x
//! scale of a Retina display: a row track, segments sized from their labels with the 2 pt
//! ring border, one label Text each, and an absolute 1 pt separator inside every segment
//! but the last, inset from the segment's padding box. `Tabs` (`tabs.ts`) wraps the same
//! track in a View bounded by its parent's width and lets its segments shrink below
//! their labels. The trees are written out here, so these tests pin what the layout
//! makes of the declared geometry, not the package's values; `segmented-control.test.ts`
//! and `tabs.test.ts` pin those.
use super::{
    fixtures::{append, raw, styled, text, view},
    support::TestWindow,
    *,
};
use gpui::{Bounds, Pixels, TestAppContext};
use std::num::NonZeroU16;
use tansy_core::{Align, Direction, Edges, Finite, Justify, Position, SignedLength};

const TRACK: u64 = 65_536;

/// Each segment takes four node numbers: the segment, its Text, the Text's content and
/// its separator.
const SEGMENT_NODES: u64 = 4;

/// The declared chrome of one tree.
#[derive(Clone, Copy, Debug)]
struct Chrome {
    /// The track's padding on every side.
    track_padding: f64,
    /// A segment's vertical padding, inside its 2 pt ring border.
    segment_padding: f64,
    /// The labels' font size; `None` is the default 14 pt.
    font_size: Option<f64>,
    /// Every segment declares a shrink of one and a minimum width of zero instead of
    /// its label's unwrapped width.
    shrinks: bool,
    /// Every label keeps one line, cut with the default tail ellipsis.
    one_line: bool,
    /// Every segment's flex basis is its content's width (`auto`) instead of zero.
    content_basis: bool,
}

/// The chrome `segmented-control.ts` ships for a standalone control.
const SHIPPED: Chrome = Chrome {
    track_padding: 0.0,
    segment_padding: 1.5,
    font_size: None,
    shrinks: false,
    one_line: false,
    content_basis: true,
};

/// The chrome `tabs.ts` asks `segmented-control.ts` for.
const TAB_BAR: Chrome = Chrome {
    shrinks: true,
    one_line: true,
    content_basis: true,
    ..SHIPPED
};

/// What the tree laid out to, in points.
#[derive(Debug, PartialEq)]
struct Laid {
    height: f32,
    /// The first separator's top edge below the track's top edge.
    separator_top: f32,
    separator_length: f32,
}

fn number(value: f64) -> NonNegative {
    NonNegative::new(value).unwrap()
}

fn at(value: f64) -> SignedLength {
    SignedLength::Points(Finite::new(value).unwrap())
}

fn segment(index: u64) -> u64 {
    TRACK + 1 + index * SEGMENT_NODES
}

/// The track of `labels` and its segments, not yet appended to a parent.
fn track(chrome: Chrome, labels: &[&str]) -> Vec<Op> {
    let mut ops = vec![view(
        TRACK,
        styled(Style {
            direction: Some(Direction::Row),
            border_radius: Some(number(6.0)),
            padding: Some([number(chrome.track_padding); 4].into()),
            ..Style::default()
        }),
    )];
    let count: u64 = labels.len().try_into().unwrap();
    for (index, label) in (0..).zip(labels) {
        let node = segment(index);
        let mut label_props = styled(Style {
            font_size: chrome.font_size.map(number),
            ..Style::default()
        });
        label_props.number_of_lines = chrome.one_line.then_some(NonZeroU16::MIN);
        ops.extend([
            view(
                node,
                styled(Style {
                    grow: Some(number(1.0)),
                    shrink: chrome.shrinks.then(|| number(1.0)),
                    basis: Some(if chrome.content_basis {
                        tansy_core::Length::Auto
                    } else {
                        points(0.0)
                    }),
                    min_width: chrome.shrinks.then(|| points(0.0)),
                    align: Some(Align::Center),
                    justify: Some(Justify::Center),
                    border_width: Some(number(2.0)),
                    padding: Some(
                        [
                            number(chrome.segment_padding),
                            number(8.0),
                            number(chrome.segment_padding),
                            number(8.0),
                        ]
                        .into(),
                    ),
                    ..Style::default()
                }),
            ),
            text(node + 1, label_props),
            raw(node + 2, label),
            append(node + 1, node + 2),
            append(node, node + 1),
        ]);
        if index + 1 < count {
            ops.extend([
                view(
                    node + 3,
                    styled(Style {
                        position: Some(Position::Absolute),
                        inset: Some(Edges::from([
                            at(3.0),
                            at(-1.0),
                            at(3.0),
                            SignedLength::Auto,
                        ])),
                        width: Some(points(1.0)),
                        ..Style::default()
                    }),
                ),
                append(node, node + 3),
            ]);
        }
        ops.push(append(TRACK, node));
    }
    ops
}

fn tree(chrome: Chrome) -> Vec<Op> {
    let mut ops = track(chrome, &["Medium"; 3]);
    ops.push(append(0, TRACK));
    ops
}

fn laid_out(chrome: Chrome) -> Laid {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open_scaled(&mut app, 2.0);
    window.commit(tree(chrome)).unwrap();
    window.draw();
    let track = window.bounds(TRACK).unwrap();
    let separator = window.bounds(segment(0) + 3).unwrap();
    Laid {
        height: f32::from(track.size.height),
        separator_top: f32::from(separator.origin.y - track.origin.y),
        separator_length: f32::from(separator.size.height),
    }
}

/// `NSSegmentedControl` is 24 pt tall at `sizeToFit` with 14 pt separators 5 pt from its
/// top (look-5's headless probe; its accessibility frame adds 1 pt on each side). The
/// control's height is its chrome around one label line and nothing else: no minimum
/// height applies, and the default 14 pt label lays out on a 17 pt line (16.8 snapped
/// to whole device pixels at 2x). Before look-5 the package declared 2 pt of track
/// padding and 3 pt of segment padding, 31 pt in all with 17 pt separators; it now
/// declares none and 1.5 pt, `AppKit`'s 24 and 14. An app font still sizes the control.
#[test]
fn a_segmented_control_is_its_chrome_around_one_label_line() {
    for (chrome, expected) in [
        (
            Chrome {
                track_padding: 2.0,
                segment_padding: 3.0,
                ..SHIPPED
            },
            Laid {
                height: 31.0,
                separator_top: 7.0,
                separator_length: 17.0,
            },
        ),
        (
            SHIPPED,
            Laid {
                height: 24.0,
                separator_top: 5.0,
                separator_length: 14.0,
            },
        ),
        // A 20 pt label lays out on a 24 pt line and grows the control by 7 pt.
        (
            Chrome {
                font_size: Some(20.0),
                ..SHIPPED
            },
            Laid {
                height: 31.0,
                separator_top: 5.0,
                separator_length: 21.0,
            },
        ),
    ] {
        assert_eq!(laid_out(chrome), expected, "{chrome:?}");
    }
}

/// The parent a Tabs box sits in. Core takes new node numbers in rising order, so the
/// wrappers are created after the track and its segments.
const BOX: u64 = 131_072;

/// The Tabs outer View.
const TABS: u64 = 131_073;

/// A sibling beside the Tabs in its parent.
const SIBLING: u64 = 131_074;

/// A centring column around the parent, which then has no definite width.
const OUTSIDE: u64 = 131_075;

/// The style `tabs.ts` declares on its outer View before the app's `style`, so an app
/// key replaces it: `maxWidth: "100%"` and `minWidth: 0` (tz-2), which keep the Tabs box
/// no wider than its parent and let a row shrink it.
fn tabs_default() -> Style {
    Style {
        max_width: Some(tansy_core::Length::Percent(number(100.0))),
        min_width: Some(points(0.0)),
        ..Style::default()
    }
}

/// Where a Tabs box's width comes from.
#[derive(Clone, Copy, Debug)]
enum Parent {
    /// A 220 pt column: the outer View and the bar stretch to it, so the bar's width is
    /// definite (desk-6's narrow Tabs).
    Narrow,
    /// A column as wide as the window that stretches its children.
    Wide,
    /// A 600 pt column that stretches its children.
    Medium,
    /// A 220 pt row: the outer View takes its content's width unless its style gives it
    /// one.
    NarrowRow,
    /// A 220 pt column that centres its children.
    NarrowCentred,
    /// A 220 pt column that aligns its children to its start.
    NarrowStart,
    /// A row as wide as the window: the outer View takes its content's width unless its
    /// style gives it one.
    Row,
    /// A column as wide as the window that centres its children, so the outer View takes
    /// no width from it.
    Centred,
    /// A column as wide as the window that aligns its children to its start.
    Start,
    /// A centring column inside another, so the parent is as wide as its content.
    Shrunk,
}

/// A segment's or label's left and right edge, in points from the track's left edge.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Span {
    left: f32,
    right: f32,
}

impl Span {
    fn width(self) -> f32 {
        self.right - self.left
    }
}

/// A Tabs box laid out, in points.
#[derive(Debug)]
struct Bar {
    /// The parent's width.
    parent_width: f32,
    /// The track's left edge, in points from the parent's left edge.
    track_offset: f32,
    track_width: f32,
    track_height: f32,
    segments: Vec<Span>,
    labels: Vec<Span>,
    label_heights: Vec<f32>,
    /// The sibling's width, when there is one.
    sibling_width: Option<f32>,
}

impl Bar {
    fn label_widths(&self) -> Vec<f32> {
        self.labels.iter().map(|label| label.width()).collect()
    }
}

/// Tabs' tree: the track of `labels` in an outer View that declares `outer`, in
/// `parent`, followed there by a View that declares `sibling` when one is given.
fn tabs_laid_out(
    chrome: Chrome,
    parent: Parent,
    outer: Style,
    sibling: Option<Style>,
    labels: &[&str],
) -> Bar {
    laid_out_in(chrome, parent, Some(outer), sibling, labels)
}

/// A standalone control's tree: the shipped track of `labels` directly in `parent`,
/// followed there by a View that declares `sibling` when one is given.
fn standalone_laid_out(parent: Parent, sibling: Option<Style>, labels: &[&str]) -> Bar {
    laid_out_in(SHIPPED, parent, None, sibling, labels)
}

/// The track of `labels` in `parent`, inside an outer View that declares `outer` when
/// one is given, followed there by a View that declares `sibling` when one is given.
fn laid_out_in(
    chrome: Chrome,
    parent: Parent,
    outer: Option<Style>,
    sibling: Option<Style>,
    labels: &[&str],
) -> Bar {
    let centred = Style {
        align: Some(Align::Center),
        ..Style::default()
    };
    let parent_style = match parent {
        Parent::Narrow => Style {
            width: Some(points(220.0)),
            ..Style::default()
        },
        Parent::Wide => Style::default(),
        Parent::Medium => Style {
            width: Some(points(600.0)),
            ..Style::default()
        },
        Parent::NarrowRow => Style {
            width: Some(points(220.0)),
            direction: Some(Direction::Row),
            ..Style::default()
        },
        Parent::NarrowCentred => Style {
            width: Some(points(220.0)),
            align: Some(Align::Center),
            ..Style::default()
        },
        Parent::NarrowStart => Style {
            width: Some(points(220.0)),
            align: Some(Align::Start),
            ..Style::default()
        },
        Parent::Row => Style {
            direction: Some(Direction::Row),
            ..Style::default()
        },
        Parent::Centred | Parent::Shrunk => centred.clone(),
        Parent::Start => Style {
            align: Some(Align::Start),
            ..Style::default()
        },
    };
    let mut ops = track(chrome, labels);
    ops.push(view(BOX, styled(parent_style)));
    if let Some(outer) = outer {
        ops.extend([
            view(TABS, styled(outer)),
            append(TABS, TRACK),
            append(BOX, TABS),
        ]);
    } else {
        ops.push(append(BOX, TRACK));
    }
    if let Some(sibling) = sibling.clone() {
        ops.extend([view(SIBLING, styled(sibling)), append(BOX, SIBLING)]);
    }
    if matches!(parent, Parent::Shrunk) {
        ops.extend([
            view(OUTSIDE, styled(centred)),
            append(OUTSIDE, BOX),
            append(0, OUTSIDE),
        ]);
    } else {
        ops.push(append(0, BOX));
    }
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open_scaled(&mut app, 2.0);
    window.commit(ops).unwrap();
    window.draw();
    let track = window.bounds(TRACK).unwrap();
    let left = track.origin.x;
    let relative = |bounds: Bounds<Pixels>| Span {
        left: f32::from(bounds.origin.x - left),
        right: f32::from(bounds.right() - left),
    };
    let parent_bounds = window.bounds(BOX).unwrap();
    let mut bar = Bar {
        parent_width: f32::from(parent_bounds.size.width),
        track_offset: f32::from(left - parent_bounds.origin.x),
        track_width: f32::from(track.size.width),
        track_height: f32::from(track.size.height),
        segments: Vec::new(),
        labels: Vec::new(),
        label_heights: Vec::new(),
        sibling_width: sibling.map(|_| f32::from(window.bounds(SIBLING).unwrap().size.width)),
    };
    for index in (0..).take(labels.len()) {
        let frame = window.bounds(segment(index)).unwrap();
        let label = window.bounds(segment(index) + 1).unwrap();
        bar.segments.push(relative(frame));
        bar.labels.push(relative(label));
        bar.label_heights.push(f32::from(label.size.height));
    }
    bar
}

fn span(left: f32, right: f32) -> Span {
    Span { left, right }
}

/// A segment's chrome around its label: its 2 pt ring border and 8 pt padding on each
/// side.
const SEGMENT_CHROME: f32 = 20.0;

/// The three titles `segmented_layout`'s Tabs tests lay out, and their whole one-line
/// widths in the 0.6 em test font.
const TITLES: [&str; 3] = ["Draft", "Preview", "Settings"];

const WHOLE: [f32; 3] = [42.0, 59.0, 68.0];

/// desk-6's pair of titles, the second longer than a 220 pt bar's half, and their whole
/// one-line widths.
const LONG: [&str; 2] = ["General", "A much longer tab title"];

const LONG_WHOLE: [f32; 2] = [59.0, 194.0];

/// Every label lies inside its segment's ring border and padding.
fn assert_inside(bar: &Bar) {
    for (segment, label) in bar.segments.iter().zip(&bar.labels) {
        assert!(label.left >= segment.left + 10.0, "{bar:?}");
        assert!(label.right <= segment.right - 10.0, "{bar:?}");
    }
}

/// The bar is `width` wide and 24 pt tall, its segments tile it, every label is `whole`
/// on one 17 pt line, and each segment is its label and chrome plus an equal share of the
/// width the labels leave, to within the half point (one device pixel at 2x) that
/// snapping moves an edge.
fn assert_label_sized(bar: &Bar, width: f32, whole: &[f32]) {
    assert!((bar.track_width - width).abs() < f32::EPSILON, "{bar:?}");
    assert!((bar.track_height - 24.0).abs() < f32::EPSILON, "{bar:?}");
    assert_eq!(bar.label_widths(), whole, "{bar:?}");
    assert_eq!(bar.label_heights, vec![17.0; whole.len()], "{bar:?}");
    let count = f32::from(u8::try_from(whole.len()).unwrap());
    let labels: f32 = whole.iter().map(|label| label + SEGMENT_CHROME).sum();
    let share = (width - labels) / count;
    let mut left = 0.0;
    for (segment, label) in bar.segments.iter().zip(whole) {
        assert!((segment.left - left).abs() < f32::EPSILON, "{bar:?}");
        assert!(
            (segment.width() - (label + SEGMENT_CHROME + share)).abs() <= 0.5,
            "{bar:?}"
        );
        left = segment.right;
    }
    assert!((left - width).abs() < f32::EPSILON, "{bar:?}");
}

/// `NSSegmentedControl` narrower than its labels keeps each label inside its segment and
/// cuts it with a tail ellipsis (look-6's headless probe: "A much long…" in a 100 pt
/// segment). A Text's min-content width is its unwrapped width (`retained::text`
/// measures `MinContent` without a wrap width), so a segment's automatic minimum is its
/// whole label: in a 220 pt column the standalone control's segments end at 293 pt
/// here (desk-6 read the long title's ink about 7 pt past the track on screen). A zero
/// minimum alone over zero bases (look-7's first bar) keeps equal 110 pt shares but wraps
/// the long label onto three lines and grows the bar to 58 pt. Tabs' bar sizes its
/// segments from their labels (79 and 214 pt) with no minimum and one-line labels, so
/// the 73 pt the box lacks comes off both segments in proportion to their labels:
/// "General" shows 34 of its 59 pt and the long title 135 of its 194, each on one 17 pt
/// line inside its segment, in a 24 pt bar. Three short titles only 9 pt too wide
/// together are each cut a little.
#[test]
fn a_long_tab_title_is_cut_inside_a_narrow_tab_bar() {
    let standalone = standalone_laid_out(Parent::Narrow, None, &LONG);
    assert_eq!(
        standalone.segments,
        [span(0.0, 79.0), span(79.0, 293.0)],
        "{standalone:?}"
    );
    assert!(standalone.labels[1].right > 220.0, "{standalone:?}");

    let shrink_only = Chrome {
        shrinks: true,
        content_basis: false,
        ..SHIPPED
    };
    let wrapped = tabs_laid_out(shrink_only, Parent::Narrow, Style::default(), None, &LONG);
    assert_eq!(wrapped.label_heights, [17.0, 51.0], "{wrapped:?}");
    assert!(
        (wrapped.track_height - 58.0).abs() < f32::EPSILON,
        "{wrapped:?}"
    );

    let bar = tabs_laid_out(TAB_BAR, Parent::Narrow, tabs_default(), None, &LONG);
    assert!((bar.track_width - 220.0).abs() < f32::EPSILON, "{bar:?}");
    assert!((bar.track_height - 24.0).abs() < f32::EPSILON, "{bar:?}");
    assert_eq!(
        bar.segments,
        [span(0.0, 62.0), span(62.0, 220.0)],
        "{bar:?}"
    );
    assert_inside(&bar);
    assert_eq!(bar.label_widths(), [34.0, 135.0], "{bar:?}");
    assert_eq!(bar.label_heights, [17.0, 17.0], "{bar:?}");

    let titles = tabs_laid_out(TAB_BAR, Parent::Narrow, tabs_default(), None, &TITLES);
    assert_eq!(
        titles.segments,
        [span(0.0, 60.0), span(60.0, 135.5), span(135.5, 220.0)],
        "{titles:?}"
    );
    assert_inside(&titles);
    assert_eq!(titles.label_widths(), [34.0, 51.0, 59.0], "{titles:?}");
    assert_eq!(titles.label_heights, [17.0; 3], "{titles:?}");
}

/// In a stretching column wider than its titles the bar is as wide as the column, and
/// each segment is its label plus an equal share of the rest, not an equal share of the
/// whole (look-7b's 640 pt thirds), as `NSTabView` sizes its tabs to their labels:
/// 625.5, 643 and 651.5 pt for "Draft", "Preview" and "Settings", every label whole.
#[test]
fn a_tab_bar_in_a_wide_stretching_column_gives_each_label_an_equal_share_of_the_rest() {
    let bar = tabs_laid_out(TAB_BAR, Parent::Wide, tabs_default(), None, &TITLES);
    assert!((bar.parent_width - 1920.0).abs() < f32::EPSILON, "{bar:?}");
    assert_eq!(
        bar.segments,
        [span(0.0, 625.5), span(625.5, 1268.5), span(1268.5, 1920.0)],
        "{bar:?}"
    );
    assert_label_sized(&bar, 1920.0, &WHOLE);

    let long = tabs_laid_out(TAB_BAR, Parent::Wide, tabs_default(), None, &LONG);
    assert_eq!(
        long.segments,
        [span(0.0, 892.5), span(892.5, 1920.0)],
        "{long:?}"
    );
    assert_label_sized(&long, 1920.0, &LONG_WHOLE);
}

/// A row gives a Tabs no width of its own, and Taffy 0.15 sizes a row from its items'
/// max-content contributions (`determine_container_main_size`), here each segment's
/// label and chrome, so the bar is as wide as its labels together (229 pt, the
/// standalone control's width) and does not fill the row; every label is whole. An app
/// `flexGrow: 1` fills the row and an app width sizes the bar, each segment then taking
/// an equal share of the rest.
#[test]
fn a_tab_bar_in_a_row_is_as_wide_as_its_labels_unless_the_app_sizes_it() {
    let standalone = standalone_laid_out(Parent::Row, None, &TITLES);
    assert!(
        (standalone.track_width - 229.0).abs() < f32::EPSILON,
        "{standalone:?}"
    );
    assert_eq!(standalone.label_widths(), WHOLE, "{standalone:?}");

    let bar = tabs_laid_out(TAB_BAR, Parent::Row, tabs_default(), None, &TITLES);
    assert!((bar.parent_width - 1920.0).abs() < f32::EPSILON, "{bar:?}");
    assert_eq!(
        bar.segments,
        [span(0.0, 62.0), span(62.0, 141.0), span(141.0, 229.0)],
        "{bar:?}"
    );
    assert_label_sized(&bar, 229.0, &WHOLE);

    let grow = Style {
        grow: Some(number(1.0)),
        ..tabs_default()
    };
    let grown = tabs_laid_out(TAB_BAR, Parent::Row, grow, None, &TITLES);
    assert_label_sized(&grown, 1920.0, &WHOLE);

    let app_width = Style {
        width: Some(points(300.0)),
        ..tabs_default()
    };
    let narrowed = tabs_laid_out(TAB_BAR, Parent::Row, app_width, None, &TITLES);
    assert_eq!(
        narrowed.segments,
        [span(0.0, 85.5), span(85.5, 188.5), span(188.5, 300.0)],
        "{narrowed:?}"
    );
    assert_label_sized(&narrowed, 300.0, &WHOLE);
}

/// The bar's labels are its flex basis in a row, so a 200 pt sibling beside it keeps its
/// width (look-7b's 100 % basis squeezed it to 181 pt), and an app `flexGrow: 1` takes
/// only the room the sibling leaves.
#[test]
fn a_tab_bar_in_a_row_leaves_a_sibling_its_width() {
    let sibling = Style {
        width: Some(points(200.0)),
        height: Some(points(10.0)),
        ..Style::default()
    };
    let with =
        |outer: Style| tabs_laid_out(TAB_BAR, Parent::Row, outer, Some(sibling.clone()), &TITLES);

    let bar = with(tabs_default());
    assert_eq!(bar.sibling_width, Some(200.0), "{bar:?}");
    assert_label_sized(&bar, 229.0, &WHOLE);

    let grown = with(Style {
        grow: Some(number(1.0)),
        ..tabs_default()
    });
    assert_eq!(grown.sibling_width, Some(200.0), "{grown:?}");
    assert_label_sized(&grown, 1720.0, &WHOLE);
}

/// A column that centres its children, or aligns them to its start, gives a Tabs no
/// width of its own either. Taffy 0.15 sizes such an auto-width track from its segments'
/// flex bases floored by their padding and borders (`determine_container_main_size`, the
/// definite-space arm). Tabs' bases are its labels, so its bar is their 229 pt, every
/// label whole, and the 100 % bound on its outer View does not narrow it.
#[test]
fn a_tab_bar_in_a_centring_or_start_aligned_column_shows_every_title_whole() {
    for (parent, offset) in [(Parent::Centred, 845.5), (Parent::Start, 0.0)] {
        let bar = tabs_laid_out(TAB_BAR, parent, tabs_default(), None, &TITLES);
        assert!(
            (bar.track_offset - offset).abs() < f32::EPSILON,
            "{parent:?} {bar:?}"
        );
        assert_label_sized(&bar, 229.0, &WHOLE);
    }
}

/// In a parent that is as wide as its content (here a centring column inside another)
/// the bar is its labels' 229 pt too, every title whole, and a narrower sibling (200 pt)
/// does not narrow it: the parent takes the bar's width.
#[test]
fn a_tab_bar_in_a_parent_as_wide_as_its_content_shows_every_title_whole() {
    let alone = tabs_laid_out(TAB_BAR, Parent::Shrunk, tabs_default(), None, &TITLES);
    assert!(
        (alone.parent_width - 229.0).abs() < f32::EPSILON,
        "{alone:?}"
    );
    assert_label_sized(&alone, 229.0, &WHOLE);

    let sibling = Style {
        width: Some(points(200.0)),
        height: Some(points(10.0)),
        ..Style::default()
    };
    let beside = tabs_laid_out(
        TAB_BAR,
        Parent::Shrunk,
        tabs_default(),
        Some(sibling),
        &TITLES,
    );
    assert!(
        (beside.parent_width - 229.0).abs() < f32::EPSILON,
        "{beside:?}"
    );
    assert_eq!(beside.sibling_width, Some(200.0), "{beside:?}");
    assert_label_sized(&beside, 229.0, &WHOLE);
}

/// Stretching sizes a child to its parent less its margins, so a Tabs with 10 pt
/// horizontal margins in the 220 pt column is 200 pt wide from 10 pt in, inside the
/// column (look-7b's 100 % width ended it 10 pt past the column). The outer View's zero
/// minimum lets a 220 pt row shrink it the same way (it ended 83 pt past the row before
/// tz-2). Its titles, 229 pt together, are each cut a little inside their segments. A
/// 100 % maximum excludes the margins, as in CSS, so in a 220 pt column that aligns its
/// children to its start the bar is 220 pt from 10 pt in, 10 pt past the column, and a
/// centring column centres the margins around the column instead.
#[test]
fn a_tab_bar_with_horizontal_margins_stays_inside_a_narrow_column_or_row() {
    let margins = Style {
        margin: Some(Edges::from([
            Finite::new(0.0).unwrap(),
            Finite::new(10.0).unwrap(),
            Finite::new(0.0).unwrap(),
            Finite::new(10.0).unwrap(),
        ])),
        ..tabs_default()
    };
    for parent in [Parent::Narrow, Parent::NarrowRow] {
        let bar = tabs_laid_out(TAB_BAR, parent, margins.clone(), None, &TITLES);
        assert!(
            (bar.parent_width - 220.0).abs() < f32::EPSILON,
            "{parent:?} {bar:?}"
        );
        assert!(
            (bar.track_width - 200.0).abs() < f32::EPSILON,
            "{parent:?} {bar:?}"
        );
        assert!(
            (bar.track_offset - 10.0).abs() < f32::EPSILON,
            "{parent:?} {bar:?}"
        );
        assert!(
            (bar.track_height - 24.0).abs() < f32::EPSILON,
            "{parent:?} {bar:?}"
        );
        assert_eq!(
            bar.segments,
            [span(0.0, 55.0), span(55.0, 123.5), span(123.5, 200.0)],
            "{parent:?} {bar:?}"
        );
        assert_inside(&bar);
        assert_eq!(bar.label_widths(), [34.0, 42.0, 51.0], "{parent:?} {bar:?}");
        assert_eq!(bar.label_heights, [17.0; 3], "{parent:?} {bar:?}");
    }

    for (parent, offset) in [(Parent::NarrowStart, 10.0), (Parent::NarrowCentred, 0.0)] {
        let bar = tabs_laid_out(TAB_BAR, parent, margins.clone(), None, &TITLES);
        assert!(
            (bar.track_width - 220.0).abs() < f32::EPSILON,
            "{parent:?} {bar:?}"
        );
        assert!(
            (bar.track_offset - offset).abs() < f32::EPSILON,
            "{parent:?} {bar:?}"
        );
        assert_eq!(bar.label_widths(), [34.0, 51.0, 59.0], "{parent:?} {bar:?}");
    }
}

/// A one-line label's min-content width is its whole width, so a Tabs with no bound of
/// its own is as wide as its titles, 293 pt for the long pair, even in a narrower parent
/// that does not stretch it, as CSS sizes it: in a 220 pt row its automatic minimum is
/// its labels, and in a 220 pt column that centres or start-aligns its children its
/// width is its fit-content width, which is never below its min-content width (tz-1).
/// The outer View's `maxWidth: "100%"` clamps both, and its `minWidth: 0` lets the row
/// shrink it below that, so the bar fits all three parents at 220 pt from their left
/// edge and cuts its titles as the stretching column does. An app `flexGrow: 1` in the
/// row keeps it there.
#[test]
fn a_tab_bar_fits_a_narrow_row_or_aligned_column() {
    for parent in [
        Parent::NarrowRow,
        Parent::NarrowCentred,
        Parent::NarrowStart,
    ] {
        let bar = tabs_laid_out(TAB_BAR, parent, tabs_default(), None, &LONG);
        assert!(
            (bar.parent_width - 220.0).abs() < f32::EPSILON,
            "{parent:?} {bar:?}"
        );
        assert!(bar.track_offset.abs() < f32::EPSILON, "{parent:?} {bar:?}");
        assert!(
            (bar.track_width - 220.0).abs() < f32::EPSILON,
            "{parent:?} {bar:?}"
        );
        assert!(
            (bar.track_height - 24.0).abs() < f32::EPSILON,
            "{parent:?} {bar:?}"
        );
        assert_eq!(
            bar.segments,
            [span(0.0, 62.0), span(62.0, 220.0)],
            "{parent:?} {bar:?}"
        );
        assert_inside(&bar);
        assert_eq!(bar.label_widths(), [34.0, 135.0], "{parent:?} {bar:?}");
        assert_eq!(bar.label_heights, [17.0; 2], "{parent:?} {bar:?}");

        let titles = tabs_laid_out(TAB_BAR, parent, tabs_default(), None, &TITLES);
        assert!(
            titles.track_offset.abs() < f32::EPSILON,
            "{parent:?} {titles:?}"
        );
        assert_eq!(
            titles.segments,
            [span(0.0, 60.0), span(60.0, 135.5), span(135.5, 220.0)],
            "{parent:?} {titles:?}"
        );
        assert_inside(&titles);
        assert_eq!(
            titles.label_widths(),
            [34.0, 51.0, 59.0],
            "{parent:?} {titles:?}"
        );
        assert_eq!(titles.label_heights, [17.0; 3], "{parent:?} {titles:?}");
    }

    let grow = Style {
        grow: Some(number(1.0)),
        ..tabs_default()
    };
    let grown = tabs_laid_out(TAB_BAR, Parent::NarrowRow, grow, None, &LONG);
    assert_eq!(
        grown.segments,
        [span(0.0, 62.0), span(62.0, 220.0)],
        "{grown:?}"
    );
}

/// The app's `style` comes after the bound, so its keys replace it. `"auto"` for both
/// `maxWidth` and `minWidth` lifts it: the long pair's bar is its labels' 293 pt again
/// and overflows a 220 pt row or start column, and a centring column centres it 36.5 pt
/// past each side. `maxWidth: "auto"` alone leaves the zero minimum, which fits the
/// row but not the columns, where the fit-content width holds the bar at its labels.
#[test]
fn an_app_lifts_the_tab_bar_s_bound_with_auto_maximum_and_minimum_widths() {
    let lifted = Style {
        max_width: Some(tansy_core::Length::Auto),
        min_width: Some(tansy_core::Length::Auto),
        ..tabs_default()
    };
    let no_maximum = Style {
        max_width: Some(tansy_core::Length::Auto),
        ..tabs_default()
    };
    for (parent, offset, row) in [
        (Parent::NarrowRow, 0.0, true),
        (Parent::NarrowCentred, -36.5, false),
        (Parent::NarrowStart, 0.0, false),
    ] {
        let bar = tabs_laid_out(TAB_BAR, parent, lifted.clone(), None, &LONG);
        assert!(
            (bar.track_offset - offset).abs() < f32::EPSILON,
            "{parent:?} {bar:?}"
        );
        assert_label_sized(&bar, 293.0, &LONG_WHOLE);

        let half = tabs_laid_out(TAB_BAR, parent, no_maximum.clone(), None, &LONG);
        if row {
            assert_eq!(
                half.segments,
                [span(0.0, 62.0), span(62.0, 220.0)],
                "{parent:?} {half:?}"
            );
        } else {
            assert!(
                (half.track_offset - offset).abs() < f32::EPSILON,
                "{parent:?} {half:?}"
            );
            assert_label_sized(&half, 293.0, &LONG_WHOLE);
        }
    }
}

/// The zero minimum lets a row narrower than the titles shrink the bar with its
/// siblings, each by flex-shrink in proportion to its basis, as CSS does: beside a
/// 200 pt sibling in a 220 pt row the long pair's bar is 131 pt and the sibling 89 pt,
/// the titles cut to 17 and 68 pt. Before tz-2 the bar held its 293 pt and squeezed the
/// sibling to nothing.
#[test]
fn a_tab_bar_in_a_narrow_row_shares_the_shortfall_with_a_sibling() {
    let sibling = Style {
        width: Some(points(200.0)),
        height: Some(points(10.0)),
        ..Style::default()
    };
    let bar = tabs_laid_out(
        TAB_BAR,
        Parent::NarrowRow,
        tabs_default(),
        Some(sibling.clone()),
        &LONG,
    );
    assert_eq!(bar.sibling_width, Some(89.0), "{bar:?}");
    assert!((bar.track_width - 131.0).abs() < f32::EPSILON, "{bar:?}");
    assert_eq!(
        bar.segments,
        [span(0.0, 41.0), span(41.0, 131.0)],
        "{bar:?}"
    );
    assert_inside(&bar);
    assert_eq!(bar.label_widths(), [17.0, 68.0], "{bar:?}");
    assert_eq!(bar.label_heights, [17.0; 2], "{bar:?}");

    let titles = tabs_laid_out(
        TAB_BAR,
        Parent::NarrowRow,
        tabs_default(),
        Some(sibling),
        &TITLES,
    );
    assert_eq!(titles.sibling_width, Some(102.5), "{titles:?}");
    assert!(
        (titles.track_width - 117.5).abs() < f32::EPSILON,
        "{titles:?}"
    );
    assert_eq!(titles.label_widths(), [9.0, 17.0, 17.0], "{titles:?}");
}

/// A standalone control's segments size from their labels too (an auto basis that may
/// grow), so wherever its parent does not stretch it the track is as wide as its labels
/// together, 229 pt with every label whole: in a centring or start-aligned column, a
/// row, and a parent as wide as its content, which a 200 pt sibling does not narrow.
/// Over zero bases Taffy 0.15 sized the track in those columns from the bases floored by
/// padding and borders (`determine_container_main_size`, the definite-space arm), a
/// 60 pt track that its segments overflowed at their labels' widths (tz-1). Each
/// segment's minimum is still its label's one-line width, so a 220 pt parent that does
/// not stretch it cannot hold it: the track overflows at 229 pt, centred 4.5 pt past
/// each side of a centring column (look-7's decision).
#[test]
fn a_standalone_segmented_control_is_as_wide_as_its_labels_where_its_parent_does_not_stretch_it() {
    for (parent, offset) in [
        (Parent::Centred, 845.5),
        (Parent::Start, 0.0),
        (Parent::Row, 0.0),
        (Parent::NarrowRow, 0.0),
        (Parent::NarrowCentred, -4.5),
        (Parent::NarrowStart, 0.0),
    ] {
        let control = standalone_laid_out(parent, None, &TITLES);
        assert!(
            (control.track_offset - offset).abs() < f32::EPSILON,
            "{parent:?} {control:?}"
        );
        assert_eq!(
            control.segments,
            [span(0.0, 62.0), span(62.0, 141.0), span(141.0, 229.0)],
            "{parent:?} {control:?}"
        );
        assert_label_sized(&control, 229.0, &WHOLE);
    }

    let alone = standalone_laid_out(Parent::Shrunk, None, &TITLES);
    assert!(
        (alone.parent_width - 229.0).abs() < f32::EPSILON,
        "{alone:?}"
    );
    assert_label_sized(&alone, 229.0, &WHOLE);

    let sibling = Style {
        width: Some(points(200.0)),
        height: Some(points(10.0)),
        ..Style::default()
    };
    let beside = standalone_laid_out(Parent::Shrunk, Some(sibling), &TITLES);
    assert!(
        (beside.parent_width - 229.0).abs() < f32::EPSILON,
        "{beside:?}"
    );
    assert_eq!(beside.sibling_width, Some(200.0), "{beside:?}");
    assert_label_sized(&beside, 229.0, &WHOLE);
}

/// In a stretching column wider than its labels the standalone control is as wide as the
/// column and each segment is its label plus an equal share of the rest, as Tabs' bar
/// is: 185.5, 203 and 211.5 pt in 600 pt. Zero bases gave equal thirds (200 pt each),
/// but no Tansy style keeps equal segments and sizes a track that its parent does not
/// stretch from its labels under Taffy 0.15 (tz-1).
#[test]
fn a_standalone_segmented_control_in_a_wide_stretching_column_gives_each_label_an_equal_share_of_the_rest()
 {
    let control = standalone_laid_out(Parent::Medium, None, &TITLES);
    assert!(
        (control.parent_width - 600.0).abs() < f32::EPSILON,
        "{control:?}"
    );
    assert_eq!(
        control.segments,
        [span(0.0, 185.5), span(185.5, 388.5), span(388.5, 600.0)],
        "{control:?}"
    );
    assert_label_sized(&control, 600.0, &WHOLE);
}

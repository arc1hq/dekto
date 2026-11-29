//! The package's `SegmentedControl` tree (`segmented-control.ts`) laid out at the 2x
//! scale of a Retina display: a row track, segments that share its width with the 2 pt
//! ring border, one label Text each, and an absolute 1 pt separator inside every segment
//! but the last, inset from the segment's padding box. The tree is written out here, so
//! this test pins what the layout makes of the declared geometry, not the package's
//! values; `segmented-control.test.ts` pins those.
use super::{
    fixtures::{append, raw, styled, text, view},
    support::TestWindow,
    *,
};
use gpui::TestAppContext;
use tansy_core::{Align, Direction, Edges, Finite, Justify, Position, SignedLength};

const TRACK: u64 = 65_536;

/// Each segment takes four node numbers: the segment, its Text, the Text's content and
/// its separator.
const SEGMENT_NODES: u64 = 4;

const SEGMENTS: u64 = 3;

/// The declared chrome of one tree.
#[derive(Clone, Copy, Debug)]
struct Chrome {
    /// The track's padding on every side.
    track_padding: f64,
    /// A segment's vertical padding, inside its 2 pt ring border.
    segment_padding: f64,
    /// The labels' font size; `None` is the default 14 pt.
    font_size: Option<f64>,
}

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

fn tree(chrome: Chrome) -> Vec<Op> {
    let mut ops = vec![view(
        TRACK,
        styled(Style {
            direction: Some(Direction::Row),
            border_radius: Some(number(6.0)),
            padding: Some([number(chrome.track_padding); 4].into()),
            ..Style::default()
        }),
    )];
    for index in 0..SEGMENTS {
        let node = segment(index);
        ops.extend([
            view(
                node,
                styled(Style {
                    grow: Some(number(1.0)),
                    basis: Some(points(0.0)),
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
            text(
                node + 1,
                styled(Style {
                    font_size: chrome.font_size.map(number),
                    ..Style::default()
                }),
            ),
            raw(node + 2, "Medium"),
            append(node + 1, node + 2),
            append(node, node + 1),
        ]);
        if index + 1 < SEGMENTS {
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
                font_size: None,
            },
            Laid {
                height: 31.0,
                separator_top: 7.0,
                separator_length: 17.0,
            },
        ),
        (
            Chrome {
                track_padding: 0.0,
                segment_padding: 1.5,
                font_size: None,
            },
            Laid {
                height: 24.0,
                separator_top: 5.0,
                separator_length: 14.0,
            },
        ),
        // A 20 pt label lays out on a 24 pt line and grows the control by 7 pt.
        (
            Chrome {
                track_padding: 0.0,
                segment_padding: 1.5,
                font_size: Some(20.0),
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

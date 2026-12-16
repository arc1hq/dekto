//! The `chevron` View declaration (protocol v50) through the production element in
//! GPUI's scale-2 test window: intrinsic size on auto axes, one cached path in the
//! declared ink centred in the content box, patches that change or remove the mark,
//! and accessibility that sees nothing of it.
use super::color_pairs::{flip, notice};
use super::system_colors::{ACCENT, PURPLE, open_with_accent};
use super::{
    fixtures::*,
    support::{TestWindow, hsla},
    *,
};
use crate::tests::support::bounds;
use dekto_core::{
    Accessibility, AccessibilityRole, Align, Chevron, ChevronDirection, Color, ColorScheme,
    ColorValue, Edges, Opacity, Patch, PropsPatch, ViewDeclarations, ViewPatch,
};
use gpui::accesskit;

/// A row parent that starts its children, so they keep their own sizes.
const PARENT: u64 = 65_536;

const MARK: u64 = 65_537;

const OTHER: u64 = 65_538;

/// The ink `ComboBox` declares in Light.
const INK: Color = Color {
    r: 34,
    g: 34,
    b: 34,
    a: 255,
};

fn chevron(direction: ChevronDirection, color: Color) -> Chevron {
    Chevron {
        direction,
        color: color.into(),
        inactive_color: None,
    }
}

fn declaring(chevron: Chevron, style: Style) -> Props {
    Props {
        style: style.into(),
        view: ViewDeclarations {
            chevron: Some(chevron),
            ..ViewDeclarations::default()
        }
        .into(),
        ..Props::default()
    }
}

fn patch(update: Patch<Chevron>) -> Op {
    Op::Patch {
        id: id(MARK),
        props: PropsPatch {
            view: ViewPatch {
                chevron: update,
                ..ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    }
}

/// `PARENT` at the window's origin with 10 points of padding, holding `children`.
fn parent(style: &Style) -> Result<Op, Box<dyn Error>> {
    let edge = NonNegative::new(10.0)?;
    Ok(view(
        PARENT,
        styled(Style {
            direction: Some(dekto_core::Direction::Row),
            align: Some(Align::Start),
            padding: Some(Edges {
                top: edge,
                right: edge,
                bottom: edge,
                left: edge,
            }),
            ..style.clone()
        }),
    ))
}

fn mounted(app: &mut TestAppContext, mark: Props) -> Result<TestWindow, Box<dyn Error>> {
    TestWindow::new(
        app,
        vec![
            parent(&Style::default())?,
            view(MARK, mark),
            append(PARENT, MARK),
            append(0, PARENT),
        ],
    )
}

#[test]
fn auto_sides_take_the_mark_and_declared_sides_win() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::new(
        &mut app,
        vec![
            parent(&Style::default())?,
            view(
                MARK,
                declaring(chevron(ChevronDirection::Down, INK), Style::default()),
            ),
            view(
                OTHER,
                declaring(
                    chevron(ChevronDirection::UpDown, INK),
                    Style {
                        width: Some(points(20.0)),
                        ..Style::default()
                    },
                ),
            ),
            append(PARENT, MARK),
            append(PARENT, OTHER),
            append(0, PARENT),
        ],
    )?;
    // No font: a childless View is 7.5 x 4.5 or 7.5 x 10.5 from the mark alone.
    assert_eq!(window.painted(MARK), Some(bounds(10.0, 10.0, 7.5, 4.5)));
    assert_eq!(window.painted(OTHER), Some(bounds(17.5, 10.0, 20.0, 10.5)));
    Ok(())
}

#[test]
fn paint_records_one_cached_path_in_the_declared_ink_centred_in_the_content_box() -> TestResult {
    let mut app = TestAppContext::single();
    let pad = NonNegative::new(4.0)?;
    let zero = NonNegative::new(0.0)?;
    let mut window = mounted(
        &mut app,
        declaring(
            chevron(ChevronDirection::Down, INK),
            Style {
                // The ComboBox button's size, with padding only on the left so the
                // content box is offset from the border box.
                padding: Some(Edges {
                    top: zero,
                    right: zero,
                    bottom: zero,
                    left: pad,
                }),
                background: Some(
                    Color {
                        r: 236,
                        g: 236,
                        b: 236,
                        a: 255,
                    }
                    .into(),
                ),
                ..sized(23.5, 17.5)
            },
        ),
    )?;
    let window_bounds = window.cx.update(|window, _| window.bounds());
    let viewport = Bounds::new(point(px(0.0), px(0.0)), window_bounds.size);
    // Content box (14, 10) 19.5 x 17.5: centre (23.75, 18.75), so the 7.5 x 4.5 box
    // starts at (20, 16.5), whole device pixels at 2x.
    assert_eq!(
        window.paths(),
        vec![RecordedPath {
            bounds: bounds(20.0, 16.5, 7.5, 4.5),
            clip: viewport,
            color: crate::style::color(INK),
        }]
    );
    Ok(())
}

#[test]
fn inherited_opacity_scales_the_ink_and_a_zero_opacity_mark_records_nothing() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::new(
        &mut app,
        vec![
            parent(&Style {
                opacity: Some(Opacity::new(0.5)?),
                ..Style::default()
            })?,
            view(
                MARK,
                declaring(chevron(ChevronDirection::Down, INK), Style::default()),
            ),
            append(PARENT, MARK),
            append(0, PARENT),
        ],
    )?;
    let paths = window.paths();
    assert_eq!(paths.len(), 1);
    assert_eq!(
        paths.first().map(|path| path.color),
        Some(crate::style::color(INK).opacity(0.5))
    );
    window.commit(vec![Op::Patch {
        id: id(PARENT),
        props: PropsPatch {
            style: Patch::Set(
                Style {
                    opacity: Some(Opacity::new(0.0)?),
                    ..Style::default()
                }
                .into(),
            ),
            ..PropsPatch::default()
        },
    }])?;
    assert_eq!(window.paths(), vec![]);
    Ok(())
}

#[test]
fn patches_change_the_ink_and_mark_and_reset_removes_both_paint_and_size() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = mounted(
        &mut app,
        declaring(chevron(ChevronDirection::Down, INK), Style::default()),
    )?;
    let white = Color {
        r: 230,
        g: 230,
        b: 230,
        a: 255,
    };
    window.commit(vec![patch(Patch::Set(chevron(
        ChevronDirection::Down,
        white,
    )))])?;
    let colors = window
        .paths()
        .into_iter()
        .map(|path| (path.bounds, path.color))
        .collect::<Vec<_>>();
    assert_eq!(
        colors,
        vec![(bounds(10.0, 10.0, 7.5, 4.5), crate::style::color(white))]
    );
    // A new mark is a new intrinsic size, so layout follows the patch.
    window.commit(vec![patch(Patch::Set(chevron(
        ChevronDirection::UpDown,
        white,
    )))])?;
    assert_eq!(window.painted(MARK), Some(bounds(10.0, 10.0, 7.5, 10.5)));
    assert_eq!(
        window
            .paths()
            .into_iter()
            .map(|path| path.bounds)
            .collect::<Vec<_>>(),
        vec![bounds(10.0, 10.0, 7.5, 10.5)]
    );
    window.commit(vec![patch(Patch::Reset)])?;
    assert_eq!(window.paths(), vec![]);
    assert_eq!(window.painted(MARK), Some(bounds(10.0, 10.0, 0.0, 0.0)));
    // And a set on a View that had none adds both back.
    window.commit(vec![patch(Patch::Set(chevron(
        ChevronDirection::Down,
        INK,
    )))])?;
    assert_eq!(window.painted(MARK), Some(bounds(10.0, 10.0, 7.5, 4.5)));
    assert_eq!(window.paths().len(), 1);
    Ok(())
}

#[test]
fn the_mark_paints_under_children_and_takes_no_hit_region() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::new(
        &mut app,
        vec![
            parent(&Style::default())?,
            view(
                MARK,
                declaring(chevron(ChevronDirection::Down, INK), sized(20.0, 20.0)),
            ),
            view(OTHER, styled(sized(5.0, 5.0))),
            append(MARK, OTHER),
            append(PARENT, MARK),
            append(0, PARENT),
        ],
    )?;
    assert_eq!(window.paths().len(), 1);
    assert_eq!(window.painted(OTHER), Some(bounds(10.0, 10.0, 5.0, 5.0)));
    // A plain chevron View is paint only: it adds no hit region.
    assert_eq!(window.read(|surface| surface.renderer.hit_regions()), 0);
    Ok(())
}

#[test]
fn accessibility_publishes_nothing_for_the_mark() -> TestResult {
    let mut app = TestAppContext::single();
    let button = Props {
        press: true,
        accessibility: Some(Box::new(Accessibility {
            role: Some(AccessibilityRole::Button),
            label: dekto_core::AccessibilityText::new("Show suggestions".into())?,
            ..Accessibility::default()
        })),
        style: sized(23.5, 17.5).into(),
        ..Props::default()
    };
    let mut window = TestWindow::new(
        &mut app,
        vec![
            parent(&Style::default())?,
            view(MARK, button),
            view(
                OTHER,
                declaring(chevron(ChevronDirection::Down, INK), Style::default()),
            ),
            append(MARK, OTHER),
            append(PARENT, MARK),
            append(0, PARENT),
        ],
    )?;
    let update = window.accessibility();
    assert!(
        update
            .nodes
            .iter()
            .all(|(node, _)| *node != accesskit::NodeId(OTHER)),
        "the chevron View is never published"
    );
    let Some((_, published)) = update
        .nodes
        .iter()
        .find(|(node, _)| *node == accesskit::NodeId(MARK))
    else {
        unreachable!("the button is published");
    };
    assert_eq!(published.role(), accesskit::Role::Button);
    assert_eq!(published.label(), Some("Show suggestions"));
    assert!(published.children().is_empty(), "the mark adds no child");
    assert_eq!(published.value(), None);
    Ok(())
}

/// The ink desk-16 measured on `NSToolbar`'s overflow button in a Light window that is
/// not key, which `Toolbar`'s » declares as its `inactive_color`.
const INACTIVE: Color = Color {
    r: 181,
    g: 181,
    b: 181,
    a: 255,
};

fn dimming(direction: ChevronDirection) -> Chevron {
    Chevron {
        inactive_color: Some(INACTIVE.into()),
        ..chevron(direction, INK)
    }
}

fn inks(window: &mut TestWindow) -> Vec<gpui::Hsla> {
    window.paths().into_iter().map(|path| path.color).collect()
}

fn activate(window: &mut TestWindow) {
    window
        .cx
        .update(|gpui_window, _| gpui_window.activate_window());
    window.cx.run_until_parked();
}

fn deactivate(window: &mut TestWindow) {
    window.cx.deactivate_window();
    window.cx.run_until_parked();
}

#[test]
fn an_inactive_window_draws_the_inactive_ink_and_activation_restores_the_ink() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::new(
        &mut app,
        vec![
            parent(&Style::default())?,
            view(
                MARK,
                declaring(dimming(ChevronDirection::DoubleRight), Style::default()),
            ),
            view(
                OTHER,
                declaring(chevron(ChevronDirection::Down, INK), Style::default()),
            ),
            append(PARENT, MARK),
            append(PARENT, OTHER),
            append(0, PARENT),
        ],
    )?;
    activate(&mut window);
    let ink = crate::style::color(INK);
    assert_eq!(inks(&mut window), [ink, ink]);
    // No node declares `inactive_style` and nothing has focus, so the activation change
    // restyles nothing: its notify alone repaints, with no commit. A mark that declares
    // no inactive ink keeps its ink.
    assert_eq!(window.read(|surface| surface.renderer.inactive_styled()), 0);
    deactivate(&mut window);
    assert_eq!(inks(&mut window), [crate::style::color(INACTIVE), ink]);
    // The ink is paint only: the mark keeps its box.
    assert_eq!(window.painted(MARK), Some(bounds(10.0, 10.0, 15.5, 14.0)));
    activate(&mut window);
    assert_eq!(inks(&mut window), [ink, ink]);
    Ok(())
}

#[test]
fn patches_of_the_inactive_ink_repaint_an_inactive_window_under_inherited_opacity() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::new(
        &mut app,
        vec![
            parent(&Style {
                opacity: Some(Opacity::new(0.5)?),
                ..Style::default()
            })?,
            view(
                MARK,
                declaring(chevron(ChevronDirection::Down, INK), Style::default()),
            ),
            append(PARENT, MARK),
            append(0, PARENT),
        ],
    )?;
    activate(&mut window);
    deactivate(&mut window);
    let half = |color: Color| vec![crate::style::color(color).opacity(0.5)];
    assert_eq!(inks(&mut window), half(INK));
    window.commit(vec![patch(Patch::Set(dimming(ChevronDirection::Down)))])?;
    assert_eq!(inks(&mut window), half(INACTIVE));
    // Removing the inactive ink alone draws the ink again, still inactive.
    window.commit(vec![patch(Patch::Set(chevron(
        ChevronDirection::Down,
        INK,
    )))])?;
    assert_eq!(inks(&mut window), half(INK));
    Ok(())
}

#[test]
fn a_flip_and_a_new_accent_redraw_both_inks_with_no_batch_no_event_and_no_layout() -> TestResult {
    let mut app = TestAppContext::single();
    let (mut window, accent) = open_with_accent(&mut app);
    let mark = Chevron {
        color: ColorValue::Pair {
            light: INK,
            dark: INACTIVE,
        },
        inactive_color: Some(ACCENT),
        ..chevron(ChevronDirection::Down, INK)
    };
    window.commit(vec![
        view(MARK, declaring(mark, Style::default())),
        append(0, MARK),
    ])?;
    activate(&mut window);
    assert_eq!(inks(&mut window), [hsla(INK)]);
    window.take_events();

    let before = window.counters();
    flip(&mut window, ColorScheme::Dark);
    assert_eq!(inks(&mut window), [hsla(INACTIVE)]);
    deactivate(&mut window);
    accent.set(Some(PURPLE));
    notice(&mut window);
    assert_eq!(inks(&mut window), [hsla(PURPLE)]);
    let work = window.counters() - before;
    assert_eq!(work.styled, 0);
    assert_eq!(work.layout_writes, 0);
    assert_eq!(work.measures, 0);
    assert!(window.take_events().is_empty(), "JS is told nothing");
    Ok(())
}

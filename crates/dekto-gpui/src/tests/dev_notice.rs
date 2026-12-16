//! The strip over an app that runs on while its build fails (`crate::dev_notice`): what it
//! says, where it is drawn, what it takes from the app and what ends it.
use super::{
    fixtures::*,
    session_support::{BLOCK, Stage, first_batch},
    support::{TestSystemColors, TestWindow, contrast},
    windows::{SECOND, SECOND_BOX, second_window},
    *,
};
use crate::dev_notice::{DevNotice, MAX_NOTICE_CHARACTERS, STRIP, StripInks, announce};
use crate::selection_colors::{SelectionColors, TestReader};
use crate::system_colors::SystemColors;
use dekto_core::{ColorScheme, Overflow, Scroll, SliderProps, SystemColor};
use gpui::{
    Hsla, WindowAppearance,
    accesskit::{self, Live, Role},
};
use std::cell::Cell;

const TEXT: &str = "Build failed: src/app.tsx:12:5: Expected \";\" but found \"x\"";

/// A pressable box over the whole window, so every click outside the strip is the app's.
const APP: u64 = 80_000;

const SLIDER: u64 = 80_001;

const FIELD: u64 = 80_002;

fn says(text: &str) -> Option<DevNotice> {
    DevNotice::new(text)
}

fn full() -> Style {
    let whole = Length::Percent(NonNegative::new(100.0).unwrap());
    Style {
        width: Some(whole),
        height: Some(whole),
        ..Style::default()
    }
}

fn app_box() -> Vec<Op> {
    vec![view(APP, pressable(full())), append(0, APP)]
}

fn show(window: &mut TestWindow, notice: Option<DevNotice>) {
    window.handler(|surface, _, cx| surface.show_dev_notice(notice, cx));
}

/// The strip's bounds in the latest drawn frame.
fn drawn(window: &mut TestWindow) -> Option<Bounds<gpui::Pixels>> {
    window.draw();
    window.cx.debug_bounds(STRIP)
}

/// Whether the stage's window draws the strip now.
fn is_up(stage: &mut Stage) -> bool {
    stage.redraw();
    stage.park();
    stage.cx.debug_bounds(STRIP).is_some()
}

fn viewport(window: &mut TestWindow) -> gpui::Size<gpui::Pixels> {
    window.cx.update(|window, _| window.viewport_size())
}

/// A stage whose first session has mounted its first batch.
fn mounted() -> Result<Stage, Box<dyn Error>> {
    let mut stage = Stage::open()?;
    stage.commit(first_batch().ops);
    Ok(stage)
}

#[test]
fn a_notice_is_one_drawable_line_of_a_bounded_length() {
    let text = |text: &str| says(text).map(|notice| notice.text().to_owned());
    assert_eq!(text(TEXT).as_deref(), Some(TEXT));
    for blank in ["", "  ", "\n\t\r\n", "\u{2028}"] {
        assert_eq!(text(blank), None, "{blank:?}");
    }
    // Each is one character of the text as sent, and none can end or turn the line.
    for hostile in [
        '\0', '\n', '\r', '\t', '\u{1b}', '\u{7f}', '\u{85}', '\u{9b}', '\u{2028}', '\u{2029}',
        '\u{202a}', '\u{202e}', '\u{2066}', '\u{2069}',
    ] {
        assert_eq!(
            text(&format!("a{hostile}b")).as_deref(),
            Some("a\u{fffd}b"),
            "{hostile:?}"
        );
    }
    let scripts = "é e\u{301} 日本語 مرحبا עברית हिन्दी 👩‍👩‍👧 ";
    assert_eq!(text(scripts).as_deref(), Some(scripts.trim()));
    // The bound counts characters, so no length of one ends inside it.
    for character in ["x", "é", "語", "😀"] {
        let whole = character.repeat(MAX_NOTICE_CHARACTERS);
        assert_eq!(text(&whole), Some(whole.clone()));
        assert_eq!(text(&format!("{whole}y")), Some(format!("{whole}…")));
    }
}

#[test]
fn the_strip_is_drawn_near_the_bottom_and_moves_nothing_in_the_app() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::new(&mut app, app_box())?;
    assert_eq!(drawn(&mut window), None);
    let frame = window.bounds(APP)?;
    let written = window.counters().layout_writes;
    show(&mut window, says(TEXT));
    let strip = drawn(&mut window).ok_or("the strip was not drawn")?;
    assert_eq!(window.bounds(APP)?, frame);
    assert_eq!(window.counters().layout_writes, written);
    let viewport = viewport(&mut window);
    assert_eq!(strip.bottom(), viewport.height - px(12.0));
    assert!((strip.center().x - viewport.width / 2.0).abs() < px(1.0));
    // One 16 point line, its padding and its border.
    assert_eq!(strip.size.height, px(30.0));
    show(&mut window, None);
    assert_eq!(drawn(&mut window), None);
    Ok(())
}

#[test]
fn any_text_stays_one_line_inside_any_window() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::new(&mut app, app_box())?;
    let marks = format!("a{}", "\u{301}".repeat(10_000));
    for text in [
        "x".repeat(10_000),
        "two\nlines".into(),
        "日本語".repeat(500),
        "مرحبا ".repeat(500),
        "👩‍👩‍👧".repeat(500),
        marks,
    ] {
        show(&mut window, says(&text));
        for (width, height) in [(1200.0, 800.0), (300.0, 200.0), (40.0, 20.0), (1.0, 1.0)] {
            window.cx.simulate_resize(size(px(width), px(height)));
            let strip = drawn(&mut window).ok_or("the strip was not drawn")?;
            assert_eq!(strip.size.height, px(30.0), "{width}: {text:.20}");
            if width >= 300.0 {
                assert!(
                    strip.left() >= px(12.0) && strip.right() <= px(width - 12.0),
                    "{strip:?} in {width}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn a_press_on_the_strip_is_not_the_app_s_and_one_beside_it_is() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::new(&mut app, app_box())?;
    show(&mut window, says(TEXT));
    let strip = drawn(&mut window).ok_or("the strip was not drawn")?;
    window.take_events();
    for button in [MouseButton::Left, MouseButton::Right] {
        window.press_with(strip.center(), 1, Modifiers::default(), button);
        window.release_with(strip.center(), button, Modifiers::default());
    }
    assert_eq!(window.take_events(), []);
    // The app fills the window, so all around the box the press is its own.
    for beside in [
        point(strip.left() - px(1.0), strip.center().y),
        point(strip.right() + px(1.0), strip.center().y),
        point(strip.center().x, strip.top() - px(1.0)),
        point(strip.center().x, strip.bottom() + px(1.0)),
    ] {
        window.click(beside);
        let pressed = window.take_events();
        assert!(
            pressed.iter().any(|event| event.node == id(APP)),
            "{beside:?}: {pressed:?}"
        );
    }
    Ok(())
}

#[test]
fn the_strip_takes_neither_the_focus_nor_a_key() -> TestResult {
    let mut app = TestAppContext::single();
    let mut ops = app_box();
    ops.extend([
        Op::Create {
            id: id(FIELD),
            kind: Kind::TextInput(Box::new(dekto_core::TextInputProps {
                props: Props {
                    focusable: true.into(),
                    ..styled(sized(100.0, 20.0))
                },
                ..dekto_core::TextInputProps::default()
            })),
        },
        append(APP, FIELD),
    ]);
    let mut window = TestWindow::new(&mut app, ops)?.parking();
    window.commit(vec![focus(FIELD, true)])?;
    assert_eq!(window.focus_target(), Some(id(FIELD)));
    show(&mut window, says(TEXT));
    let strip = drawn(&mut window).ok_or("the strip was not drawn")?;
    window.take_events();
    window.click(strip.center());
    assert_eq!(window.focus_target(), Some(id(FIELD)));
    assert!(window.handler(|surface, window, _| surface.focus_handle.is_focused(window)));
    assert_eq!(window.take_events(), []);
    window.typed("a", Modifiers::default(), false);
    assert_ne!(window.take_events(), [], "the field takes the key");
    Ok(())
}

#[test]
fn a_drag_of_the_app_ends_over_the_strip() -> TestResult {
    let mut app = TestAppContext::single();
    let mut props = SliderProps {
        max: 10.0,
        step: 1.0,
        slide: true,
        ..SliderProps::default()
    };
    *props.props.style = sized(100.0, 20.0);
    let mut window = TestWindow::new(
        &mut app,
        vec![
            Op::Create {
                id: id(SLIDER),
                kind: Kind::Slider(Box::new(props)),
            },
            append(0, SLIDER),
        ],
    )?;
    show(&mut window, says(TEXT));
    let strip = drawn(&mut window).ok_or("the strip was not drawn")?;
    let slider = window.bounds(SLIDER)?;
    let starts_and_ends = |window: &TestWindow| {
        let events = window.take_events();
        let of = |wanted: &EventKind| events.iter().filter(|event| event.kind == *wanted).count();
        (of(&EventKind::SlideStart), of(&EventKind::SlideEnd))
    };
    window.press(slider.center());
    window.drag(strip.center());
    assert_eq!(starts_and_ends(&window), (1, 0));
    window.release(strip.center());
    assert_eq!(starts_and_ends(&window), (0, 1));
    Ok(())
}

#[test]
fn a_scroll_over_the_strip_is_the_app_s() -> TestResult {
    let mut app = TestAppContext::single();
    let viewport = Props {
        scroll: Scroll::Vertical,
        style: Style {
            overflow: Some(Overflow::Hidden),
            ..full()
        }
        .into(),
        ..Props::default()
    };
    let content = styled(Style {
        shrink: Some(number(0.0)),
        ..sized(100.0, 5_000.0)
    });
    let mut window = TestWindow::new(
        &mut app,
        vec![
            view(APP, viewport),
            view(SLIDER, content),
            append(APP, SLIDER),
            append(0, APP),
        ],
    )?;
    show(&mut window, says(TEXT));
    let strip = drawn(&mut window).ok_or("the strip was not drawn")?;
    window.wheel(strip.center(), -40.0);
    let offset = window.read(|surface| surface.renderer.scroll_offset(id(APP)));
    assert_eq!(offset.map(|offset| offset.y), Some(px(40.0)));
    Ok(())
}

#[test]
fn the_inks_are_the_system_s_and_readable_in_light_and_dark() {
    for scheme in [ColorScheme::Light, ColorScheme::Dark] {
        let colors = SystemColors::measured(scheme);
        let inks = StripInks::of(&colors);
        assert_eq!(inks.panel, colors.get(SystemColor::WindowBackground));
        assert_eq!(inks.border, colors.get(SystemColor::Separator));
        assert_eq!(inks.mark, colors.get(SystemColor::Destructive));
        let text = contrast(inks.text, inks.panel);
        // WCAG AA for body text, and for a graphic.
        assert!(text >= 4.5, "{scheme:?}: {text}");
        let mark = contrast(inks.mark, inks.panel);
        assert!(mark >= 3.0, "{scheme:?}: {mark}");
    }
}

#[test]
fn the_strip_follows_an_appearance_change() -> TestResult {
    let appearance = Rc::new(Cell::new(WindowAppearance::Light));
    let read = appearance.clone();
    let mut app = TestAppContext::single();
    app.update(|cx| {
        let system = read.clone();
        cx.set_global(TestSystemColors(Rc::new(move |_| {
            SystemColors::measured(crate::appearance::scheme(system.get()))
        })));
        cx.set_global(TestReader(Rc::new(move |_, _| {
            SelectionColors::FALLBACK.with_appearance(read.get())
        })));
    });
    let mut window = TestWindow::new(&mut app, app_box())?;
    show(&mut window, says(TEXT));
    for (now, scheme) in [
        (WindowAppearance::Light, ColorScheme::Light),
        (WindowAppearance::Dark, ColorScheme::Dark),
    ] {
        appearance.set(now);
        window.handler(|surface, window, cx| surface.refresh_selection_colors(window, cx));
        let strip = drawn(&mut window).ok_or("the strip was not drawn")?;
        let panel = SystemColors::measured(scheme).get(SystemColor::WindowBackground);
        assert_eq!(fills(&mut window, strip), [panel], "{scheme:?}");
    }
    Ok(())
}

/// The solid fills of the latest frame's quads with exactly `bounds`, in paint order,
/// without those that only draw a border.
fn fills(window: &mut TestWindow, bounds: Bounds<gpui::Pixels>) -> Vec<Hsla> {
    window.cx.update(|window, _| {
        let scaled = bounds.scale(window.scale_factor());
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.bounds == scaled)
            .filter_map(|quad| quad.background.as_solid())
            .filter(|fill| fill.a > 0.0)
            .collect()
    })
}

#[test]
fn only_the_main_window_has_the_strip() -> TestResult {
    let mut stage = mounted()?;
    stage.commit(second_window());
    stage.handle().show_dev_notice(says(TEXT));
    stage.park();
    assert!(is_up(&mut stage));
    let beside = stage.read_with(|surface, cx| {
        let core = surface.core.read(cx);
        let window = core.windows.iter().find(|window| window.root == id(SECOND));
        window.map(|window| window.window)
    });
    let beside = beside.ok_or("the commit opened a window")?;
    let mut beside = VisualTestContext::from_window(beside, &stage.cx.cx);
    beside.update(|window, _| window.refresh());
    beside.run_until_parked();
    assert_eq!(beside.debug_bounds(STRIP), None);
    assert!(stage.read_with(|surface, cx| surface.tree(cx).get(id(SECOND_BOX)).is_some()));
    Ok(())
}

#[test]
fn a_stop_takes_the_place_of_the_strip_for_good() -> TestResult {
    let mut stage = mounted()?;
    let handle = stage.handle();
    handle.show_dev_notice(says(TEXT));
    stage.park();
    assert!(is_up(&mut stage));
    handle.try_show_stopped()?;
    stage.park();
    assert!(!is_up(&mut stage));
    assert!(stage.cx.debug_bounds(crate::stopped::NOTICE).is_some());
    handle.show_dev_notice(says("Build failed: again"));
    stage.park();
    assert!(!is_up(&mut stage));
    Ok(())
}

#[test]
fn a_session_change_ends_the_strip_at_once() -> TestResult {
    let mut stage = mounted()?;
    let replaced = stage.handle();
    replaced.show_dev_notice(says(TEXT));
    stage.park();
    assert!(is_up(&mut stage));
    stage.replace();
    // The frame of the old session is held, without what was said over it.
    assert!(stage.held().is_some());
    assert!(!is_up(&mut stage));
    stage.commit(first_batch().ops);
    assert!(stage.held().is_none());
    assert!(!is_up(&mut stage));
    replaced.show_dev_notice(says(TEXT));
    stage.park();
    assert!(!is_up(&mut stage));
    Ok(())
}

#[test]
fn a_notice_that_comes_before_its_session_is_shown_is_shown_with_it() -> TestResult {
    let mut stage = mounted()?;
    stage.replace();
    stage.handle().show_dev_notice(says("Build failed: first"));
    stage.park();
    stage.handle().show_dev_notice(says(TEXT));
    stage.park();
    assert!(stage.held().is_some());
    assert!(!is_up(&mut stage));
    stage.commit(first_batch().ops);
    assert!(stage.held().is_none());
    assert!(is_up(&mut stage));
    assert_eq!(stage.read(|surface| surface.dev_notice.clone()), says(TEXT));
    stage.handle().show_dev_notice(None);
    stage.park();
    assert!(!is_up(&mut stage));
    assert!(stage.read_with(|surface, cx| surface.tree(cx).get(id(BLOCK)).is_some()));
    Ok(())
}

/// What the macOS adapter asks of a node before it announces it
/// (`accesskit_macos` 0.26.3 event.rs).
#[derive(Default)]
struct Announced(Vec<String>);

impl accesskit_consumer::TreeChangeHandler for Announced {
    fn node_added(&mut self, node: &accesskit_consumer::Node<'_>) {
        if node.live() != Live::Off {
            self.0.extend(node.value());
        }
    }

    fn node_updated(
        &mut self,
        old: &accesskit_consumer::Node<'_>,
        new: &accesskit_consumer::Node<'_>,
    ) {
        if new.live() != Live::Off && new.value() != old.value() {
            self.0.extend(new.value());
        }
    }

    fn focus_moved(
        &mut self,
        _: Option<&accesskit_consumer::Node<'_>>,
        _: Option<&accesskit_consumer::Node<'_>>,
    ) {
    }

    fn node_removed(&mut self, _: &accesskit_consumer::Node<'_>) {}
}

#[test]
fn each_text_is_announced_once() {
    const WINDOW: accesskit::NodeId = accesskit::NodeId(0);
    const NODE: accesskit::NodeId = accesskit::NodeId(1);
    // GPUI makes the node with the strip's role and bounds, then runs the hook on it.
    let frame = |text: Option<&str>| {
        let mut root = accesskit::Node::new(Role::Window);
        let mut nodes = Vec::new();
        if let Some(text) = text {
            root.set_children(vec![NODE]);
            let mut strip = accesskit::Node::new(Role::Status);
            announce(&mut strip, text);
            nodes.push((NODE, strip));
        }
        nodes.push((WINDOW, root));
        accesskit::TreeUpdate {
            nodes,
            tree: Some(accesskit::Tree::new(WINDOW)),
            tree_id: accesskit::TreeId::ROOT,
            focus: WINDOW,
        }
    };
    let mut tree = accesskit_consumer::Tree::new(frame(None), true);
    let mut announced = Announced::default();
    for text in [Some(TEXT), Some(TEXT), Some("Build failed"), None] {
        tree.update_and_process_changes(frame(text), &mut announced);
    }
    assert_eq!(announced.0, [TEXT, "Build failed"]);
}

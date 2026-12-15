//! Protocol v51: text that declares no colour paints in the window's label ink, an editable
//! value too (CUA-6: `AppKit`'s editable field draws `labelColor`, not `textColor`) and its
//! placeholder in the placeholder ink, all re-resolved natively on an appearance change without a
//! commit, while any explicit colour (black included) wins at every nesting depth. A window
//! whose options set no background fills with the system window colour of the same palette
//! (DARK-TEXT-2), so the fill and the ink flip together. An editable input's caret takes
//! the insertion point colour instead (CARET-1, `input_caret.rs`).
use super::{fixtures::*, *};
use crate::selection_colors::{INSERTION_POINT, SelectionColors, TestReader, TextInks};
use dekto_core::{Color, EllipsizeMode, Patch, PropsPatch, TextInputProps};
use gpui::{Entity, Hsla, WindowAppearance};
use std::cell::Cell;

const PARAGRAPH: u64 = 65546;
const PARAGRAPH_TEXT: u64 = 65547;
const BLACK: u64 = 65556;
const BLACK_TEXT: u64 = 65557;
const PARENT: u64 = 65566;
const UNSET_CHILD: u64 = 65567;
const UNSET_CHILD_TEXT: u64 = 65568;
const RED_CHILD: u64 = 65569;
const RED_CHILD_TEXT: u64 = 65570;
const CHAIN: u64 = 65576;
const CHAIN_CHILD: u64 = 65577;
const CHAIN_TEXT: u64 = 65578;
const HIDDEN_BOX: u64 = 65586;
const HIDDEN_TEXT: u64 = 65587;
const HIDDEN_RAW: u64 = 65588;
const TRUNCATED: u64 = 65596;
const TRUNCATED_TEXT: u64 = 65597;
const INPUT: u64 = 65607;
const BLACK_INPUT: u64 = 65608;
const MULTILINE: u64 = 65606;
const PLACEHOLDER_INPUT: u64 = 65620;
const RED_PLACEHOLDER_INPUT: u64 = 65621;
const LAUNCH_TEXT: u64 = 65600;
const LAUNCH_RAW: u64 = 65601;

const RED: Color = Color {
    r: 255,
    g: 0,
    b: 0,
    a: 255,
};

const OPAQUE_BLACK: Color = Color {
    r: 0,
    g: 0,
    b: 0,
    a: 255,
};

fn dark() -> SelectionColors {
    SelectionColors::FALLBACK.with_appearance(WindowAppearance::Dark)
}

fn colored(color: Color) -> Props {
    Props {
        style: Style {
            color: Some(color.into()),
            ..Style::default()
        }
        .into(),
        ..Props::default()
    }
}

/// A window whose palette reader returns whatever `palette` holds when asked.
fn window<'app>(
    app: &'app mut TestAppContext,
    palette: &Rc<Cell<SelectionColors>>,
) -> (Entity<Surface>, &'app mut VisualTestContext) {
    let read = palette.clone();
    app.update(|cx| cx.set_global(TestReader(Rc::new(move |_, _| read.get()))));
    app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx))
}

/// Re-resolves the palette through the callback `observe_window_appearance` runs; the
/// pinned test window cannot dispatch its private platform appearance callback.
fn flip(cx: &mut VisualTestContext, entity: &Entity<Surface>) {
    cx.update(|window, cx| {
        entity.update(cx, |surface, cx| {
            surface.refresh_selection_colors(window, cx);
        });
    });
}

/// Each painted paragraph's underline colours (the probe underlines every run), keyed by
/// the paragraph's painted top so tests can name a paragraph by its node.
fn inks(cx: &mut VisualTestContext, entity: &Entity<Surface>, node: u64) -> Vec<Hsla> {
    let Some(bounds) = painted(cx, entity, id(node)) else {
        return Vec::new();
    };
    cx.update(|window, _| {
        let bounds = bounds.scale(window.scale_factor());
        window
            .painted_underlines()
            .iter()
            .filter(|underline| bounds.contains(&underline.bounds.origin))
            .map(|underline| underline.color)
            .collect()
    })
}

fn truncated() -> Props {
    let mut props = Props {
        style: Style {
            width: Some(points(40.0)),
            ..Style::default()
        }
        .into(),
        ..Props::default()
    };
    props.number_of_lines = Some(std::num::NonZeroU16::MIN);
    props.ellipsize_mode = EllipsizeMode::Tail;
    props
}

/// Whether `colors` is non-empty and every one is `ink`. GPUI merges adjacent runs of
/// one colour into a single underline, so a paragraph's count is not its span count.
fn only(colors: &[Hsla], ink: Hsla) -> bool {
    !colors.is_empty() && colors.iter().all(|color| *color == ink)
}

fn paragraphs() -> Vec<Op> {
    vec![
        // An unset root paragraph.
        text(PARAGRAPH, Props::default()),
        raw(PARAGRAPH_TEXT, "unset"),
        append(PARAGRAPH, PARAGRAPH_TEXT),
        append(0, PARAGRAPH),
        // An explicit black paragraph.
        text(BLACK, colored(OPAQUE_BLACK)),
        raw(BLACK_TEXT, "black"),
        append(BLACK, BLACK_TEXT),
        append(0, BLACK),
        // An explicit red parent: its unset child inherits red; a red child stays red.
        text(PARENT, colored(RED)),
        text(UNSET_CHILD, Props::default()),
        raw(UNSET_CHILD_TEXT, "inherits"),
        append(UNSET_CHILD, UNSET_CHILD_TEXT),
        append(PARENT, UNSET_CHILD),
        text(RED_CHILD, colored(RED)),
        raw(RED_CHILD_TEXT, "own"),
        append(RED_CHILD, RED_CHILD_TEXT),
        append(PARENT, RED_CHILD),
        append(0, PARENT),
        // An unset chain: only its root takes the label ink, and the child follows it.
        text(CHAIN, Props::default()),
        text(CHAIN_CHILD, Props::default()),
        raw(CHAIN_TEXT, "chain"),
        append(CHAIN_CHILD, CHAIN_TEXT),
        append(CHAIN, CHAIN_CHILD),
        append(0, CHAIN),
        // A capped unset paragraph that truncates, so its display is a separate shaping.
        text(TRUNCATED, truncated()),
        raw(
            TRUNCATED_TEXT,
            "a long label that cannot fit in forty points",
        ),
        append(TRUNCATED, TRUNCATED_TEXT),
        append(0, TRUNCATED),
    ]
}

#[::core::prelude::v1::test]
fn unset_text_paints_the_label_ink_of_each_appearance() -> TestResult {
    let _probe = probe::enable();
    let mut app = TestAppContext::single();
    let palette = Rc::new(Cell::new(SelectionColors::FALLBACK));
    let (entity, cx) = window(&mut app, &palette);
    commit(cx, &entity, paragraphs())?;
    let light = TextInks::LIGHT.label;
    let dark_label = TextInks::DARK.label;
    assert_ne!(light, dark_label);
    assert_eq!(
        gpui::Rgba::from(light).a.to_bits(),
        (216.0_f32 / 255.0).to_bits()
    );
    assert_eq!(inks(cx, &entity, PARAGRAPH), [light]);
    assert_eq!(inks(cx, &entity, BLACK), [gpui::black()]);
    assert!(only(&inks(cx, &entity, PARENT), gpui::red()));
    assert_eq!(inks(cx, &entity, CHAIN), [light]);
    assert!(only(&inks(cx, &entity, TRUNCATED), light));

    palette.set(dark());
    let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
    flip(cx, &entity);
    let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
    assert_eq!(inks(cx, &entity, PARAGRAPH), [dark_label]);
    // An app that wrote black keeps black in Dark.
    assert_eq!(inks(cx, &entity, BLACK), [gpui::black()]);
    // An explicit ancestor colour wins over the label ink for its unset descendants.
    assert!(only(&inks(cx, &entity, PARENT), gpui::red()));
    assert_eq!(inks(cx, &entity, CHAIN), [dark_label]);
    assert!(only(&inks(cx, &entity, TRUNCATED), dark_label));
    // Ink re-resolves by recolouring: shapes again, never relays out.
    assert!(after.shapes > before.shapes);
    assert_eq!(after.layout_writes, before.layout_writes);
    assert_eq!(after.measures, before.measures);
    Ok(())
}

#[::core::prelude::v1::test]
fn an_appearance_flip_without_new_inks_rebuilds_nothing() -> TestResult {
    let mut app = TestAppContext::single();
    let palette = Rc::new(Cell::new(SelectionColors::FALLBACK));
    let (entity, cx) = window(&mut app, &palette);
    commit(cx, &entity, paragraphs())?;
    palette.set(SelectionColors {
        active: gpui::hsla(0.3, 0.5, 0.5, 0.5),
        ..SelectionColors::FALLBACK
    });
    let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
    flip(cx, &entity);
    let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
    assert_eq!(after.paragraphs, before.paragraphs);
    assert_eq!(after.shapes, before.shapes);
    Ok(())
}

#[::core::prelude::v1::test]
fn a_paragraph_hidden_during_the_flip_shows_the_new_ink() -> TestResult {
    let _probe = probe::enable();
    let mut app = TestAppContext::single();
    let palette = Rc::new(Cell::new(SelectionColors::FALLBACK));
    let (entity, cx) = window(&mut app, &palette);
    commit(
        cx,
        &entity,
        vec![
            view(
                HIDDEN_BOX,
                Props {
                    hidden: true,
                    ..Props::default()
                },
            ),
            text(HIDDEN_TEXT, Props::default()),
            raw(HIDDEN_RAW, "later"),
            append(HIDDEN_TEXT, HIDDEN_RAW),
            append(HIDDEN_BOX, HIDDEN_TEXT),
            append(0, HIDDEN_BOX),
        ],
    )?;
    assert_eq!(inks(cx, &entity, HIDDEN_TEXT), []);
    palette.set(dark());
    flip(cx, &entity);
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(HIDDEN_BOX),
            props: PropsPatch {
                hidden: Patch::Set(false),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(inks(cx, &entity, HIDDEN_TEXT), [TextInks::DARK.label]);
    Ok(())
}

fn input(node: u64, color: Option<Color>, multiline: bool) -> Op {
    let mut props = TextInputProps::default();
    *props.props.style = Style {
        color: color.map(Into::into),
        ..sized(200.0, 40.0)
    };
    props.default_value = "value".into();
    if multiline {
        props.multiline = dekto_core::Multiline::new(dekto_core::InputEnter::Newline, 1, None).ok();
    }
    Op::Create {
        id: id(node),
        kind: Kind::TextInput(Box::new(props)),
    }
}

fn input_ink(cx: &mut VisualTestContext, entity: &Entity<Surface>, node: u64) -> Option<Hsla> {
    cx.update(|_, cx| entity.read(cx).renderer.painted_input(id(node)))
        .map(|painted| painted.color)
}

/// The multiline input's caret quad colour: an editable caret paints in the palette's
/// insertion point, not the value's ink (CARET-1).
fn caret_ink(cx: &mut VisualTestContext, entity: &Entity<Surface>) -> Option<Hsla> {
    let caret = cx
        .update(|_, cx| {
            entity
                .read(cx)
                .renderer
                .painted_multiline_selection(id(MULTILINE))
        })?
        .caret?;
    cx.update(|window, _| {
        let caret = caret.scale(window.scale_factor());
        window
            .painted_quads()
            .into_iter()
            .find(|quad| quad.bounds == caret)
            .and_then(|quad| quad.background.as_solid())
    })
}

#[::core::prelude::v1::test]
fn editable_text_follows_the_label_ink_and_an_explicit_colour_wins() -> TestResult {
    let mut app = TestAppContext::single();
    let palette = Rc::new(Cell::new(SelectionColors::FALLBACK));
    let (entity, cx) = window(&mut app, &palette);
    commit(
        cx,
        &entity,
        vec![
            input(MULTILINE, None, true),
            append(0, MULTILINE),
            input(INPUT, None, false),
            append(0, INPUT),
            input(BLACK_INPUT, Some(OPAQUE_BLACK), false),
            append(0, BLACK_INPUT),
        ],
    )?;
    // Tab focuses the first input, the multiline one, so it paints a caret.
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    assert_eq!(input_ink(cx, &entity, INPUT), Some(TextInks::LIGHT.label));
    assert_eq!(input_ink(cx, &entity, BLACK_INPUT), Some(gpui::black()));
    assert_eq!(caret_ink(cx, &entity), Some(INSERTION_POINT));
    palette.set(dark());
    flip(cx, &entity);
    assert_eq!(input_ink(cx, &entity, INPUT), Some(TextInks::DARK.label));
    assert_ne!(TextInks::DARK.label, TextInks::LIGHT.label);
    assert_eq!(input_ink(cx, &entity, BLACK_INPUT), Some(gpui::black()));
    assert_eq!(caret_ink(cx, &entity), Some(INSERTION_POINT));
    Ok(())
}

#[test]
fn the_appearance_picks_the_measured_inks_and_system_members_replace_them() {
    assert_eq!(SelectionColors::FALLBACK.ink, TextInks::LIGHT);
    assert_eq!(
        SelectionColors::FALLBACK
            .with_appearance(WindowAppearance::Dark)
            .ink,
        TextInks::DARK
    );
    assert_eq!(
        SelectionColors::FALLBACK
            .with_appearance(WindowAppearance::VibrantDark)
            .ink,
        TextInks::DARK
    );
    assert_eq!(
        dark().with_appearance(WindowAppearance::Light).ink,
        TextInks::LIGHT
    );
    let rgba = gpui::Rgba::from(TextInks::DARK.label);
    assert_eq!((rgba.r, rgba.g, rgba.b), (1.0, 1.0, 1.0));
    // CUA-6: `AppKit`'s Dark placeholder is white at 140/255 (154 on 30); Light keeps
    // the pre-v51 black at 0.5.
    let placeholder = gpui::Rgba::from(TextInks::DARK.placeholder);
    assert_eq!(
        (placeholder.r, placeholder.g, placeholder.b),
        (1.0, 1.0, 1.0)
    );
    assert!((placeholder.a - 140.0 / 255.0).abs() < 1e-6);
    let light_placeholder = gpui::Rgba::from(TextInks::LIGHT.placeholder);
    assert_eq!(
        (
            light_placeholder.r,
            light_placeholder.g,
            light_placeholder.b
        ),
        (0.0, 0.0, 0.0)
    );
    assert!((light_placeholder.a - 0.5).abs() < 1e-6);
}

fn placeholder_input(node: u64, color: Option<Color>) -> Op {
    let mut props = TextInputProps::default();
    *props.props.style = Style {
        color: color.map(Into::into),
        ..sized(200.0, 40.0)
    };
    props.placeholder = "hint".into();
    Op::Create {
        id: id(node),
        kind: Kind::TextInput(Box::new(props)),
    }
}

/// A window that is already Dark before its first commit resolves every new node in
/// Dark inks; nothing waits for an appearance change.
#[::core::prelude::v1::test]
fn a_window_launched_in_dark_creates_text_in_dark_inks() -> TestResult {
    let _probe = probe::enable();
    let mut app = TestAppContext::single();
    let palette = Rc::new(Cell::new(dark()));
    let (entity, cx) = window(&mut app, &palette);
    commit(
        cx,
        &entity,
        vec![
            text(LAUNCH_TEXT, Props::default()),
            raw(LAUNCH_RAW, "dark"),
            append(LAUNCH_TEXT, LAUNCH_RAW),
            append(0, LAUNCH_TEXT),
            input(INPUT, None, false),
            append(0, INPUT),
            placeholder_input(PLACEHOLDER_INPUT, None),
            append(0, PLACEHOLDER_INPUT),
        ],
    )?;
    assert_eq!(inks(cx, &entity, LAUNCH_TEXT), [TextInks::DARK.label]);
    assert_eq!(input_ink(cx, &entity, INPUT), Some(TextInks::DARK.label));
    assert_eq!(
        input_ink(cx, &entity, PLACEHOLDER_INPUT),
        Some(TextInks::DARK.placeholder)
    );
    Ok(())
}

/// An unset placeholder paints in the placeholder ink of each appearance and follows a
/// flip; an explicit colour's placeholder stays that colour at half alpha in both.
#[::core::prelude::v1::test]
fn a_placeholder_follows_the_placeholder_ink_across_a_flip() -> TestResult {
    let mut app = TestAppContext::single();
    let palette = Rc::new(Cell::new(SelectionColors::FALLBACK));
    let (entity, cx) = window(&mut app, &palette);
    commit(
        cx,
        &entity,
        vec![
            placeholder_input(PLACEHOLDER_INPUT, None),
            append(0, PLACEHOLDER_INPUT),
            placeholder_input(RED_PLACEHOLDER_INPUT, Some(RED)),
            append(0, RED_PLACEHOLDER_INPUT),
        ],
    )?;
    let painted = |cx: &mut VisualTestContext, node: u64| {
        cx.update(|_, cx| entity.read(cx).renderer.painted_input(id(node)))
    };
    let red_muted = crate::style::color(RED).opacity(0.5);
    let light = painted(cx, PLACEHOLDER_INPUT).ok_or("placeholder painted")?;
    assert!(light.placeholder);
    assert_eq!(light.color, TextInks::LIGHT.placeholder);
    let light_red = painted(cx, RED_PLACEHOLDER_INPUT).ok_or("red placeholder painted")?;
    assert_eq!(light_red.color, red_muted);
    palette.set(dark());
    flip(cx, &entity);
    let dark_painted = painted(cx, PLACEHOLDER_INPUT).ok_or("placeholder repainted")?;
    assert!(dark_painted.placeholder);
    assert_eq!(dark_painted.color, TextInks::DARK.placeholder);
    let dark_red = painted(cx, RED_PLACEHOLDER_INPUT).ok_or("red placeholder repainted")?;
    assert_eq!(dark_red.color, red_muted);
    Ok(())
}

/// A window over `background` whose palette reader returns whatever `palette` holds.
fn window_over<'app>(
    app: &'app mut TestAppContext,
    palette: &Rc<Cell<SelectionColors>>,
    background: Option<Color>,
) -> (Entity<Surface>, &'app mut VisualTestContext) {
    let read = palette.clone();
    app.update(|cx| cx.set_global(TestReader(Rc::new(move |_, _| read.get()))));
    app.add_active_window_view(|window, cx| {
        Surface::new(
            rooted_tree(),
            id(0),
            background,
            Rc::new(|_| {}),
            window,
            cx,
        )
    })
}

/// The latest frame's window fill, rounded to 8-bit sRGB: the earliest quad that covers
/// the whole viewport with no border. Nothing else in these trees paints one.
fn window_fill(cx: &mut VisualTestContext) -> Option<[u8; 4]> {
    cx.update(|window, _| {
        let viewport = Bounds {
            origin: gpui::Point::default(),
            size: window.viewport_size(),
        }
        .scale(window.scale_factor());
        let quad = window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.bounds == viewport && quad.border_widths == gpui::Edges::default())
            .min_by_key(|quad| quad.order)?;
        let rgba = gpui::Rgba::from(quad.background.as_solid()?);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "rounded channels in [0, 1] fit a byte"
        )]
        let byte = |channel: f32| (channel * 255.0).round() as u8;
        Some([byte(rgba.r), byte(rgba.g), byte(rgba.b), byte(rgba.a)])
    })
}

fn label() -> Vec<Op> {
    vec![
        text(PARAGRAPH, Props::default()),
        raw(PARAGRAPH_TEXT, "unset"),
        append(PARAGRAPH, PARAGRAPH_TEXT),
        append(0, PARAGRAPH),
    ]
}

const WHITE_WINDOW: [u8; 4] = [255, 255, 255, 255];

const DARK_WINDOW: [u8; 4] = [30, 30, 30, 255];

/// An app with no background fills with the system window colour, and an appearance
/// change repaints the fill and the unset ink in the same frame with no commit and no
/// relayout.
#[::core::prelude::v1::test]
fn an_unset_window_background_follows_the_appearance_with_the_ink() -> TestResult {
    let _probe = probe::enable();
    let mut app = TestAppContext::single();
    let palette = Rc::new(Cell::new(SelectionColors::FALLBACK));
    let (entity, cx) = window_over(&mut app, &palette, None);
    commit(cx, &entity, label())?;
    assert_eq!(window_fill(cx), Some(WHITE_WINDOW));
    assert_eq!(inks(cx, &entity, PARAGRAPH), [TextInks::LIGHT.label]);

    palette.set(dark());
    let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
    flip(cx, &entity);
    let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
    assert_eq!(window_fill(cx), Some(DARK_WINDOW));
    assert_eq!(inks(cx, &entity, PARAGRAPH), [TextInks::DARK.label]);
    assert_eq!(after.layout_writes, before.layout_writes);
    assert_eq!(after.measures, before.measures);

    palette.set(SelectionColors::FALLBACK.with_appearance(WindowAppearance::Light));
    flip(cx, &entity);
    assert_eq!(window_fill(cx), Some(WHITE_WINDOW));
    assert_eq!(inks(cx, &entity, PARAGRAPH), [TextInks::LIGHT.label]);
    Ok(())
}

/// A window that opens in Dark paints its first frame on the Dark window colour.
#[::core::prelude::v1::test]
fn a_window_launched_in_dark_fills_with_the_dark_window_colour() -> TestResult {
    let mut app = TestAppContext::single();
    let palette = Rc::new(Cell::new(dark()));
    let (entity, cx) = window_over(&mut app, &palette, None);
    commit(cx, &entity, label())?;
    assert_eq!(window_fill(cx), Some(DARK_WINDOW));
    Ok(())
}

/// An explicit background, white included, is the fill in every appearance.
#[::core::prelude::v1::test]
fn an_explicit_window_background_never_follows_the_appearance() -> TestResult {
    for explicit in [WHITE_WINDOW, [12, 80, 160, 255]] {
        let mut app = TestAppContext::single();
        let palette = Rc::new(Cell::new(SelectionColors::FALLBACK));
        let (entity, cx) = window_over(&mut app, &palette, Some(Color::from(explicit)));
        commit(cx, &entity, label())?;
        assert_eq!(window_fill(cx), Some(explicit));
        palette.set(dark());
        flip(cx, &entity);
        assert_eq!(window_fill(cx), Some(explicit));
        palette.set(SelectionColors::FALLBACK.with_appearance(WindowAppearance::Light));
        flip(cx, &entity);
        assert_eq!(window_fill(cx), Some(explicit));
    }
    // The same holds for a window that opens in Dark.
    let mut app = TestAppContext::single();
    let palette = Rc::new(Cell::new(dark()));
    let (entity, cx) = window_over(&mut app, &palette, Some(Color::from(WHITE_WINDOW)));
    commit(cx, &entity, label())?;
    assert_eq!(window_fill(cx), Some(WHITE_WINDOW));
    Ok(())
}

/// A window whose palette reader resolves the measured fallbacks of the appearance it
/// is given, as the platform reader does, so the effective appearance decides the inks.
fn following_window(app: &mut TestAppContext) -> (Entity<Surface>, &mut VisualTestContext) {
    app.update(|cx| {
        cx.set_global(TestReader(Rc::new(|_, appearance| {
            SelectionColors::FALLBACK.with_appearance(appearance)
        })));
    });
    app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx))
}

/// The main-thread step of `Appearance.setColorScheme` re-resolves the palette under
/// the forced appearance, as a system switch does, and repaints unset text without a
/// commit; following the system again brings the test window's Light back.
#[::core::prelude::v1::test]
fn a_forced_appearance_paints_unset_text_in_its_label_ink() -> TestResult {
    let _probe = probe::enable();
    let mut app = TestAppContext::single();
    let (entity, cx) = following_window(&mut app);
    commit(cx, &entity, paragraphs())?;
    assert_eq!(inks(cx, &entity, PARAGRAPH), [TextInks::LIGHT.label]);
    let window = cx
        .update(|window, _| window.window_handle())
        .downcast::<Surface>()
        .expect("a surface window");
    let force = |cx: &mut VisualTestContext, scheme| {
        cx.cx
            .update(|cx| crate::appearance::apply(window, scheme, cx));
    };
    force(cx, Some(dekto_core::ColorScheme::Dark));
    assert_eq!(inks(cx, &entity, PARAGRAPH), [TextInks::DARK.label]);
    assert_eq!(inks(cx, &entity, BLACK), [gpui::black()]);
    force(cx, None);
    assert_eq!(inks(cx, &entity, PARAGRAPH), [TextInks::LIGHT.label]);
    Ok(())
}

/// A surface made while Dark is forced resolves Dark from its install. It replaces the
/// window's root, as a session replacement does: GPUI notifies appearance observers once
/// when a window opens, but not when its root is replaced, so only the install reads it.
#[::core::prelude::v1::test]
fn a_surface_made_while_dark_is_forced_creates_text_in_dark_inks() -> TestResult {
    let _probe = probe::enable();
    let mut app = TestAppContext::single();
    let (_, cx) = following_window(&mut app);
    cx.run_until_parked();
    cx.cx
        .update(|cx| crate::appearance::force(cx, Some(WindowAppearance::Dark)));
    let entity = cx.update(|window, cx| {
        window.replace_root(cx, |window, cx| surface(Rc::new(|_| {}), window, cx))
    });
    cx.run_until_parked();
    commit(cx, &entity, paragraphs())?;
    assert_eq!(inks(cx, &entity, PARAGRAPH), [TextInks::DARK.label]);
    Ok(())
}

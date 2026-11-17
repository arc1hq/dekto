//! Date field accessibility (DP-5) through the production surface in GPUI's test
//! window: a date Stepper publishes one `DateInput` whose value is the locale's long
//! date, advertises Increment and Decrement only, steps its selected segment for them,
//! and refreshes that value in place after native edits. No test commits a reply
//! batch, so every native edit here runs with JS blocked: the event callback only
//! records.
use super::{fixtures::*, *};
use crate::application::environment::NativeLocale;
use crate::locale::Captured;
use crate::retained::a11y::{AccessibilityAction, ActionTarget, SharedSnapshot};
use gpui::VisualTestContext;
use gpui::accesskit::{Action, Node, Role};
use std::sync::Arc;
use std::time::Duration;
use tansy_core::{
    Accessibility, AccessibilityText, AccessibilityValue, CivilDate, DateMode, DateSegment, Locale,
    StepperProps,
};

/// Creation order is identity order: the column, a focusable before the field, the
/// field, a numeric Stepper after it.
const COLUMN: u64 = 65_536;

const BEFORE: u64 = 65_537;

const DATE: u64 = 65_538;

const NUMERIC: u64 = 65_539;

fn epoch(year: i32, month: i32, day: i32) -> i32 {
    tansy_core::days_from_civil(CivilDate { year, month, day })
        .unwrap_or_else(|error| unreachable!("test date: {error}"))
}

/// A date value as an epoch day: core keeps date values integral and in range.
fn day(value: f64) -> i32 {
    assert!(value.fract().abs() < f64::EPSILON, "{value}");
    // Integral and within the civil range, so the cast is exact.
    #[allow(clippy::cast_possible_truncation)]
    let day = value as i32;
    day
}

/// An uncontrolled, labelled, focusable date field subscribed to `value_change`.
fn date(value: i32) -> Result<StepperProps, Box<dyn Error>> {
    Ok(StepperProps {
        date: Some(Box::new(DateMode { arrows: true })),
        min: f64::from(tansy_core::MIN_DAY),
        max: f64::from(tansy_core::MAX_DAY),
        default_value: Some(f64::from(value)),
        value_change: true,
        props: Props {
            focusable: true,
            accessibility: Some(Box::new(Accessibility {
                label: AccessibilityText::new("Start date".into())?,
                // A native control owns its value; a declared one is ignored.
                value: AccessibilityText::new("Ignored".into())?.map(AccessibilityValue::text),
                ..Accessibility::default()
            })),
            ..Props::default()
        },
        ..StepperProps::default()
    })
}

/// `en_US@rg=bdzzzz` as A13 describes it: English names in day/month/year order.
fn region_override() -> Result<Arc<Locale>, Box<dyn Error>> {
    let mut locale = Locale::en_us();
    locale.tag = "en-US-u-rg-bdzzzz".into();
    locale.date_pattern = "d/M/y".into();
    locale.long_date_pattern = "EEEE, d MMMM y".into();
    locale.validate()?;
    Ok(Arc::new(locale))
}

/// An Arabic locale with `arab` digits, right-to-left marks and Arabic names.
fn arabic() -> Result<Arc<Locale>, Box<dyn Error>> {
    let mut locale = Locale::en_us();
    locale.tag = "ar-EG".into();
    locale.date_pattern = "d\u{200f}/M\u{200f}/y".into();
    locale.long_date_pattern = "EEEE، d MMMM y".into();
    locale.digits = ["٠", "١", "٢", "٣", "٤", "٥", "٦", "٧", "٨", "٩"].map(Box::from);
    locale.months = [
        "يناير",
        "فبراير",
        "مارس",
        "أبريل",
        "مايو",
        "يونيو",
        "يوليو",
        "أغسطس",
        "سبتمبر",
        "أكتوبر",
        "نوفمبر",
        "ديسمبر",
    ]
    .map(Box::from);
    locale.weekdays = [
        "الأحد",
        "الاثنين",
        "الثلاثاء",
        "الأربعاء",
        "الخميس",
        "الجمعة",
        "السبت",
    ]
    .map(Box::from);
    locale.validate()?;
    Ok(Arc::new(locale))
}

struct Field {
    view: gpui::Entity<Surface>,
    cx: VisualTestContext,
    events: Rc<RefCell<Vec<Event>>>,
}

impl Field {
    /// A field at `value` in a column with a focusable before it and a numeric Stepper
    /// after it, in `locale` (en-US for `None`).
    fn new(
        app: &mut TestAppContext,
        props: StepperProps,
        locale: Option<&Arc<Locale>>,
    ) -> Result<Self, Box<dyn Error>> {
        let events = Rc::new(RefCell::new(Vec::new()));
        let emitted = events.clone();
        let (entity, cx) = app.add_window_view(move |window, cx| {
            surface(
                Rc::new(move |event| emitted.borrow_mut().push(event)),
                window,
                cx,
            )
        });
        let mut cx = cx.clone();
        cx.update(|window, _| window.activate_window());
        let mut ops = vec![
            view(
                COLUMN,
                styled(Style {
                    align: Some(tansy_core::Align::Start),
                    ..Style::default()
                }),
            ),
            tansy_core::Op::Create {
                id: id(BEFORE),
                kind: Kind::View(Props {
                    focusable: true,
                    style: sized(40.0, 20.0).into(),
                    ..Props::default()
                }),
            },
            tansy_core::Op::Create {
                id: id(DATE),
                kind: Kind::Stepper(Box::new(props)),
            },
            tansy_core::Op::Create {
                id: id(NUMERIC),
                kind: Kind::Stepper(Box::new(StepperProps {
                    default_value: Some(3.0),
                    max: 10.0,
                    ..StepperProps::default()
                })),
            },
        ];
        ops.extend([
            append(COLUMN, BEFORE),
            append(COLUMN, DATE),
            append(COLUMN, NUMERIC),
            append(0, COLUMN),
        ]);
        commit(&mut cx, &entity, ops)?;
        let mut field = Self {
            view: entity,
            cx,
            events,
        };
        field.install()?;
        if let Some(locale) = locale {
            field.publish(locale);
        }
        field.redraw();
        field.events.borrow_mut().clear();
        Ok(field)
    }

    /// Gives the surface its environment, as the application does, with en-US.
    fn install(&mut self) -> Result<(), Box<dyn Error>> {
        let view = self.view.clone();
        self.cx.update(|window, cx| {
            view.update(cx, |surface, cx| {
                surface.install_environment(
                    window,
                    cx,
                    Rc::new(|_| {}),
                    Rc::new(|_| unreachable!("valid native sample")),
                    crate::Titlebar::Standard,
                    NativeLocale::fixed(Captured::en_us()),
                )
            })
        })?;
        Ok(())
    }

    /// A live locale change, as the native observer delivers it.
    fn publish(&mut self, locale: &Arc<Locale>) {
        let captured = Captured {
            locale: Arc::clone(locale),
            fallback: None,
        };
        let view = self.view.clone();
        self.cx.update(|_, cx| {
            view.update(cx, |surface, cx| surface.locale_changed(captured, cx));
        });
        self.cx.run_until_parked();
    }

    fn redraw(&mut self) {
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
    }

    fn read<R>(&mut self, read: impl FnOnce(&Surface) -> R) -> R {
        self.cx.update(|_, cx| read(self.view.read(cx)))
    }

    /// The node a fresh snapshot publishes for `target`.
    fn node(&mut self, target: u64) -> Result<Node, Box<dyn Error>> {
        let view = self.view.clone();
        self.cx
            .update(|window, cx| {
                let surface = view.read(cx);
                surface.renderer.accessibility_node(
                    &surface.tree,
                    id(target),
                    Bounds::new(point(px(0.0), px(0.0)), window.viewport_size()),
                    window.scale_factor(),
                )
            })
            .ok_or_else(|| format!("no published node {target}").into())
    }

    /// Two frames' builds, as the host runs them; returns the cached node quiet frames
    /// publish for `target` and the snapshot builds so far.
    fn cache(&mut self, target: u64) -> (Node, u64) {
        let view = self.view.clone();
        self.cx.update(|window, cx| {
            view.update(cx, |surface, _| {
                let shared = SharedSnapshot::default();
                let viewport = Bounds::new(point(px(0.0), px(0.0)), window.viewport_size());
                for _ in 0..2 {
                    shared.build(
                        &surface.tree,
                        &mut surface.renderer,
                        viewport,
                        window.scale_factor(),
                    );
                }
                (
                    surface
                        .renderer
                        .cached_accessibility_node(ActionTarget::Node(id(target)))
                        .unwrap_or_else(|| unreachable!("cached node")),
                    surface.renderer.counters().a11y_builds,
                )
            })
        })
    }

    fn act(&mut self, target: u64, action: AccessibilityAction) {
        let weak = self.view.downgrade();
        self.cx.update(|window, cx| {
            crate::application::accessibility_action(&weak, id(target), action, window, cx);
        });
        self.cx.run_until_parked();
    }

    fn keys(&mut self, names: &[&str]) {
        for name in names {
            let mut characters = name.chars();
            let key_char = match (characters.next(), characters.next()) {
                (Some(_), None) => Some((*name).to_owned()),
                _ => None,
            };
            let keystroke = gpui::Keystroke {
                modifiers: Modifiers::default(),
                key: (*name).to_owned(),
                key_char,
            };
            self.cx.simulate_event(gpui::KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            self.cx.simulate_event(gpui::KeyUpEvent { keystroke });
        }
    }

    fn wake(&mut self, millis: u64) {
        self.cx
            .executor()
            .advance_clock(Duration::from_millis(millis));
        self.cx.run_until_parked();
    }

    fn value(&mut self) -> i32 {
        let value = self
            .read(|surface| {
                surface
                    .tree
                    .stepper_state(id(DATE))
                    .map(tansy_core::StepperState::value)
            })
            .unwrap_or_else(|| unreachable!("the field is mounted"));
        day(value)
    }

    fn target(&mut self) -> Option<NodeId> {
        self.read(|surface| surface.renderer.focus_target())
    }

    fn segment(&mut self) -> Option<DateSegment> {
        self.read(|surface| surface.renderer.date_cursor(id(DATE)))
            .map(|(segment, _)| segment)
    }

    fn formats(&mut self) -> usize {
        self.read(|surface| surface.renderer.date_spoken_formats())
    }

    fn revision(&mut self) -> u64 {
        self.read(|surface| surface.tree.revision())
    }

    /// The field's value changes since the log was last read, as (epoch day, sync).
    fn changes(&mut self) -> Vec<(i32, bool)> {
        self.events
            .borrow_mut()
            .drain(..)
            .filter_map(|event| match event.kind {
                EventKind::ValueChange(change) if event.node == id(DATE) => {
                    Some((day(change.value()), change.sync()))
                }
                _ => None,
            })
            .collect()
    }
}

#[test]
fn a_date_field_is_one_date_input_and_a_numeric_stepper_stays_a_spin_button() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::new(&mut app, date(epoch(2026, 11, 15))?, None)?;
    let node = field.node(DATE)?;
    assert_eq!(node.role(), Role::DateInput);
    assert_eq!(node.label(), Some("Start date"));
    assert_eq!(node.value(), Some("Sunday, November 15, 2026"));
    // Epoch days mean nothing to a listener.
    assert_eq!(node.numeric_value(), None);
    assert_eq!(node.min_numeric_value(), None);
    assert_eq!(node.max_numeric_value(), None);
    assert_eq!(node.numeric_value_step(), None);
    // No per-segment children (A12).
    assert!(node.children().is_empty());
    assert!(!node.is_disabled());
    for action in [Action::Increment, Action::Decrement, Action::Focus] {
        assert!(node.supports_action(action), "{action:?}");
    }
    for action in [Action::SetValue, Action::Click] {
        assert!(!node.supports_action(action), "{action:?}");
    }
    // The whole field, not only its arrow face.
    let (painted, scale) = field.cx.update(|window, cx| {
        (
            field.view.read(cx).renderer.painted_bounds(id(DATE)),
            f64::from(window.scale_factor()),
        )
    });
    let painted = painted.ok_or("painted field")?;
    let width = f64::from(f32::from(painted.size.width)) * scale;
    let published = node.bounds().ok_or("published bounds")?;
    assert!(
        (published.width() - width).abs() < 0.01,
        "{published:?} against {painted:?}"
    );
    // A rebuild on a settled frame (focus moved, nothing dirty) reads the painted
    // geometry, where a numeric Stepper takes its arrows' box.
    let _ = field.cache(DATE);
    field.act(DATE, AccessibilityAction::Focus);
    let (focused, _) = field.cache(DATE);
    let published = focused.bounds().ok_or("published bounds")?;
    assert!(
        (published.width() - width).abs() < 0.01,
        "{published:?} against {painted:?}"
    );
    let numeric = field.node(NUMERIC)?;
    assert_eq!(numeric.role(), Role::SpinButton);
    assert_eq!(numeric.value(), None);
    assert_eq!(numeric.numeric_value(), Some(3.0));
    assert_eq!(numeric.max_numeric_value(), Some(10.0));
    // A refused SetValue and Click change nothing.
    let before = field.value();
    field.act(DATE, AccessibilityAction::SetValue(0.0));
    field.act(DATE, AccessibilityAction::Click);
    assert_eq!(field.value(), before);
    assert!(field.changes().is_empty());
    Ok(())
}

#[test]
fn the_long_value_follows_the_locale_pattern_names_and_digits() -> TestResult {
    let cases = [
        (None, "Sunday, November 15, 2026"),
        (Some(region_override()?), "Sunday, 15 November 2026"),
        (Some(arabic()?), "الأحد، ١٥ نوفمبر ٢٠٢٦"),
    ];
    for (locale, expected) in cases {
        let mut app = TestAppContext::single();
        let mut field = Field::new(&mut app, date(epoch(2026, 11, 15))?, locale.as_ref())?;
        assert_eq!(field.node(DATE)?.value(), Some(expected));
    }
    Ok(())
}

#[test]
fn a_disabled_field_publishes_disabled_without_step_actions() -> TestResult {
    let mut app = TestAppContext::single();
    let mut props = date(epoch(2026, 1, 31))?;
    props.disabled = true;
    let mut field = Field::new(&mut app, props, None)?;
    let node = field.node(DATE)?;
    assert_eq!(node.role(), Role::DateInput);
    assert!(node.is_disabled());
    assert_eq!(node.value(), Some("Saturday, January 31, 2026"));
    for action in [
        Action::Increment,
        Action::Decrement,
        Action::SetValue,
        Action::Focus,
    ] {
        assert!(!node.supports_action(action), "{action:?}");
    }
    let before = field.value();
    field.act(DATE, AccessibilityAction::Increment);
    field.act(DATE, AccessibilityAction::Decrement);
    assert_eq!(field.value(), before);
    assert!(field.changes().is_empty());
    Ok(())
}

#[test]
fn increment_steps_the_selected_segment_after_committing_pending_digits() -> TestResult {
    let mut app = TestAppContext::single();
    // d/M/y: the first segment is the day, so a month step proves the cursor is read.
    let mut field = Field::new(
        &mut app,
        date(epoch(2026, 1, 31))?,
        Some(&region_override()?),
    )?;
    field.keys(&["tab", "tab", "right"]);
    assert_eq!(field.target(), Some(id(DATE)));
    assert_eq!(field.segment(), Some(DateSegment::Month));
    field.events.borrow_mut().clear();
    field.act(DATE, AccessibilityAction::Increment);
    // Month + 1 with the day clamp, one change, no focus move.
    let feb_28 = epoch(2026, 2, 28);
    assert_eq!(field.value(), feb_28);
    assert_eq!(field.changes(), vec![(feb_28, false)]);
    assert_eq!(field.target(), Some(id(DATE)));
    assert_eq!(field.segment(), Some(DateSegment::Month));
    assert_eq!(
        field.node(DATE)?.value(),
        Some("Saturday, 28 February 2026")
    );
    // A pending month digit (`1` may still become 10–12) commits first, to January,
    // then the same segment steps.
    field.keys(&["1"]);
    assert!(field.changes().is_empty(), "the digit is pending");
    field.act(DATE, AccessibilityAction::Increment);
    let jan_28 = epoch(2026, 1, 28);
    assert_eq!(field.value(), feb_28);
    assert_eq!(field.changes(), vec![(jan_28, false), (feb_28, false)]);
    field.act(DATE, AccessibilityAction::Decrement);
    assert_eq!(field.value(), jan_28);
    assert_eq!(field.changes(), vec![(jan_28, false)]);
    assert_eq!(field.target(), Some(id(DATE)));
    assert_eq!(field.segment(), Some(DateSegment::Month));
    Ok(())
}

#[test]
fn an_unfocused_field_steps_its_first_segment_and_takes_no_focus() -> TestResult {
    // en-US starts at the month, the d/M/y override at the day.
    let cases = [
        (None, epoch(2026, 2, 28)),
        (Some(region_override()?), epoch(2026, 2, 1)),
    ];
    for (locale, expected) in cases {
        let mut app = TestAppContext::single();
        let mut field = Field::new(&mut app, date(epoch(2026, 1, 31))?, locale.as_ref())?;
        field.act(DATE, AccessibilityAction::Increment);
        assert_eq!(field.value(), expected);
        assert_eq!(field.changes(), vec![(expected, false)]);
        assert_eq!(field.target(), None);
    }
    Ok(())
}

#[test]
fn a_step_at_a_bound_posts_nothing() -> TestResult {
    let mut app = TestAppContext::single();
    let today = epoch(2026, 11, 15);
    let mut props = date(today)?;
    props.max = f64::from(today);
    let mut field = Field::new(&mut app, props, None)?;
    let (_, builds) = field.cache(DATE);
    let formats = field.formats();
    field.act(DATE, AccessibilityAction::Increment);
    assert_eq!(field.value(), today);
    assert!(field.changes().is_empty());
    let (node, after) = field.cache(DATE);
    assert_eq!(node.value(), Some("Sunday, November 15, 2026"));
    assert_eq!(after, builds);
    assert_eq!(
        field.formats(),
        formats,
        "an unchanged value formats nothing"
    );
    // Unfocused en-US steps its first segment, the month.
    field.act(DATE, AccessibilityAction::Decrement);
    assert_eq!(field.changes(), vec![(epoch(2026, 10, 15), false)]);
    Ok(())
}

#[test]
fn native_edits_refresh_the_cached_value_in_place_with_no_js_responder() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::new(&mut app, date(epoch(2026, 11, 15))?, None)?;
    field.keys(&["tab", "tab"]);
    assert_eq!(field.segment(), Some(DateSegment::Month));
    let (node, builds) = field.cache(DATE);
    assert_eq!(node.value(), Some("Sunday, November 15, 2026"));
    let revision = field.revision();
    // Up: the month steps natively.
    field.keys(&["up"]);
    let (node, after) = field.cache(DATE);
    assert_eq!(node.value(), Some("Tuesday, December 15, 2026"));
    assert_eq!(node.numeric_value(), None);
    assert_eq!(after, builds, "a refresh, not a rebuild");
    // A month digit that cannot grow (`3`) commits at once.
    field.keys(&["3"]);
    let (node, after) = field.cache(DATE);
    assert_eq!(node.value(), Some("Sunday, March 15, 2026"));
    assert_eq!(after, builds);
    // A pending digit stores nothing yet.
    field.keys(&["1"]);
    let (node, after) = field.cache(DATE);
    assert_eq!(node.value(), Some("Sunday, March 15, 2026"));
    assert_eq!(after, builds);
    // The 500 ms timer commits it.
    field.wake(500);
    let (node, after) = field.cache(DATE);
    assert_eq!(node.value(), Some("Thursday, January 15, 2026"));
    assert_eq!(after, builds);
    // An AT action refreshes the same way.
    field.act(DATE, AccessibilityAction::Decrement);
    let (node, after) = field.cache(DATE);
    assert_eq!(node.value(), Some("Monday, December 15, 2025"));
    assert_eq!(node.numeric_value(), None);
    assert_eq!(after, builds);
    assert_eq!(field.revision(), revision, "no batch was applied");
    assert_eq!(
        field.changes().len(),
        4,
        "Up, the typed commit, the timer commit and the AT step each posted once"
    );
    Ok(())
}

#[test]
fn quiet_frames_and_unchanged_values_format_nothing() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::new(&mut app, date(epoch(2026, 11, 15))?, None)?;
    let _ = field.cache(DATE);
    let formats = field.formats();
    let (_, builds) = field.cache(DATE);
    assert_eq!(field.formats(), formats);
    // Focus rebuilds the snapshot; the leaf's cached long date is reused.
    field.keys(&["tab", "tab"]);
    let (node, after) = field.cache(DATE);
    assert!(after > builds);
    assert_eq!(node.value(), Some("Sunday, November 15, 2026"));
    assert_eq!(field.formats(), formats);
    field.keys(&["down"]);
    let _ = field.cache(DATE);
    assert_eq!(field.formats(), formats + 1);
    Ok(())
}

#[test]
fn a_locale_change_refreshes_the_value_and_leaves_numeric_steppers_alone() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::new(&mut app, date(epoch(2026, 11, 15))?, None)?;
    assert_eq!(
        field.cache(DATE).0.value(),
        Some("Sunday, November 15, 2026")
    );
    field.publish(&region_override()?);
    field.redraw();
    assert_eq!(
        field.cache(DATE).0.value(),
        Some("Sunday, 15 November 2026")
    );
    let numeric = field.cache(NUMERIC).0;
    assert_eq!(numeric.numeric_value(), Some(3.0));
    assert_eq!(numeric.value(), None);
    field.publish(&arabic()?);
    field.redraw();
    assert_eq!(field.cache(DATE).0.value(), Some("الأحد، ١٥ نوفمبر ٢٠٢٦"));
    Ok(())
}

/// A focused date field in a list row outside the realized window publishes through
/// the estimated path, which reaches no renderer locale; its value still comes from
/// the snapshot, and a locale change still reaches it, although no leaf restyles.
#[test]
fn an_estimated_list_row_field_publishes_its_long_date_and_follows_the_locale() -> TestResult {
    let mut app = TestAppContext::single();
    let list = 70_000;
    let row = 70_001;
    let field_id = 71_000;
    let events = Rc::new(RefCell::new(Vec::new()));
    let emitted = events.clone();
    let (entity, cx) = app.add_window_view(move |window, cx| {
        surface(
            Rc::new(move |event| emitted.borrow_mut().push(event)),
            window,
            cx,
        )
    });
    let mut cx = cx.clone();
    let mut ops = vec![
        view(
            list,
            Props {
                list: Some(Box::new(tansy_core::ListConfig {
                    axis: tansy_core::ListAxis::Vertical,
                    extent: tansy_core::ListExtent::Fixed(tansy_core::ItemExtent::new(30.0)?),
                    overscan: Some(tansy_core::Overscan::new(0.0)?),
                    row_metadata: tansy_core::ListMetadata::default(),
                    windowed: false,
                    outline: false,
                    reorder: false,
                    selection: None,
                })),
                style: sized(200.0, 100.0).into(),
                ..Props::default()
            },
        ),
        append(0, list),
    ];
    for index in 0..100 {
        ops.extend([
            view(row + index, Props::default()),
            append(list, row + index),
        ]);
    }
    ops.extend([
        tansy_core::Op::Create {
            id: id(field_id),
            kind: Kind::Stepper(Box::new(date(epoch(2026, 11, 15))?)),
        },
        append(row + 90, field_id),
    ]);
    commit(&mut cx, &entity, ops)?;
    let mut field = Field {
        view: entity,
        cx,
        events: events.clone(),
    };
    field.install()?;
    field.act(field_id, AccessibilityAction::Focus);
    field.act(row, AccessibilityAction::ScrollIntoView);
    assert!(painted(&mut field.cx, &field.view, id(field_id)).is_none());
    let node = field.node(field_id)?;
    assert_eq!(node.role(), Role::DateInput);
    assert_eq!(node.value(), Some("Sunday, November 15, 2026"));
    assert_eq!(node.numeric_value(), None);
    let (node, builds) = field.cache(field_id);
    assert_eq!(node.value(), Some("Sunday, November 15, 2026"));
    field.act(field_id, AccessibilityAction::Increment);
    let (node, after) = field.cache(field_id);
    assert_eq!(node.value(), Some("Tuesday, December 15, 2026"));
    assert_eq!(after, builds);
    field.publish(&region_override()?);
    field.redraw();
    assert_eq!(
        field.cache(field_id).0.value(),
        Some("Tuesday, 15 December 2026")
    );
    Ok(())
}

/// The platform's view: the published update loaded into `accesskit_consumer`, which
/// counts `DateInput` as a text input and reads text ranges only from `TextRun`
/// children, so the plain string value is what a platform adapter sees.
#[test]
fn the_consumer_reads_a_text_input_with_a_plain_string_value_and_step_actions() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::new(&mut app, date(epoch(2026, 11, 15))?, None)?;
    let view = field.view.clone();
    let update = field.cx.update(|window, cx| {
        let surface = view.read(cx);
        surface.renderer.accessibility_update(
            &surface.tree,
            Bounds::new(point(px(0.0), px(0.0)), window.viewport_size()),
            window.scale_factor(),
        )
    });
    let consumer = accesskit_consumer::Tree::new(update, true);
    let node = consumer
        .state()
        .node_by_tree_local_id(gpui::accesskit::NodeId(DATE), gpui::accesskit::TreeId::ROOT)
        .ok_or("published date field")?;
    let include = |_: &accesskit_consumer::Node<'_>| accesskit_consumer::FilterResult::Include;
    assert_eq!(node.role(), Role::DateInput);
    assert!(node.is_text_input());
    assert!(!node.supports_text_ranges());
    assert_eq!(node.label().as_deref(), Some("Start date"));
    assert_eq!(node.value().as_deref(), Some("Sunday, November 15, 2026"));
    assert_eq!(node.numeric_value(), None);
    assert!(node.supports_increment(&include));
    assert!(node.supports_decrement(&include));
    assert!(!node.supports_action(Action::SetValue, &include));
    assert!(node.children().next().is_none());
    Ok(())
}

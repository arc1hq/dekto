//! An assistive `SetValue` that carries text (macOS sets `AXValue` with a string) on a
//! `TextInput`: one native edit that replaces the whole text, advertised exactly where
//! it applies. Requests go through the listener body GPUI runs, decoding included. Also
//! what a `secure` input publishes (PWD-1).
use super::{
    fixtures::*,
    support::{TestWindow, published},
    *,
};
use dekto_core::{
    Accessibility, AccessibilityLive, AccessibilityRole, AccessibilityState, AccessibilityText,
    ItemExtent, ListAxis, ListConfig, ListExtent, ListMetadata, Overscan, Patch, PropsPatch,
    TextChange, TextInputPatch, TextInputProps, TextSelection, editing::Utf16Offset,
};
use gpui::accesskit::{Action, ActionData, Role, TreeUpdate};

const INPUT: u64 = 74_000;
const OTHER: u64 = 74_001;

/// Text, UTF-8 selection (anchor, head) and UTF-8 mark of the input.
type State = (String, (usize, usize), Option<(usize, usize)>);

/// An unfocused 200×30 input holding `text` (its props adjusted by `configure`) and a
/// focusable view, drawn, with the events so far cleared.
fn open(
    app: &mut TestAppContext,
    text: &str,
    configure: impl FnOnce(&mut TextInputProps),
) -> Result<TestWindow, Box<dyn Error>> {
    let mut props = TextInputProps::default();
    *props.props.style = sized(200.0, 30.0);
    props.default_value = text.into();
    props.change_text = true;
    configure(&mut props);
    let window = TestWindow::new(
        app,
        vec![
            Op::Create {
                id: id(INPUT),
                kind: Kind::TextInput(Box::new(props)),
            },
            append(0, INPUT),
            view(
                OTHER,
                Props {
                    focusable: true.into(),
                    style: sized(100.0, 40.0).into(),
                    ..Props::default()
                },
            ),
            append(0, OTHER),
        ],
    )?;
    window.take_events();
    Ok(window)
}

/// `SetValue` with `text` on `node`, as macOS sends it for a string `AXValue`.
fn set_text(window: &mut TestWindow, node: u64, text: &str) {
    window.request(
        node,
        Action::SetValue,
        Some(&ActionData::Value(text.into())),
    );
}

fn state(window: &mut TestWindow) -> State {
    window.read_with(|surface, cx| {
        let edit = surface
            .tree(cx)
            .edit_state(id(INPUT))
            .expect("a live input");
        let selection = edit.selection();
        (
            edit.text().to_owned(),
            (selection.anchor.0, selection.head.0),
            edit.marked_range()
                .map(|range| (range.start.0, range.end.0)),
        )
    })
}

fn revision(window: &mut TestWindow) -> u64 {
    window.read_with(|surface, cx| {
        surface
            .tree(cx)
            .edit_state(id(INPUT))
            .expect("a live input")
            .revision()
    })
}

/// Every event since the last take, each of which must be the input's `change_text`.
fn changes(window: &mut TestWindow) -> Vec<TextChange> {
    window
        .take_events()
        .into_iter()
        .map(|event| match event.kind {
            EventKind::ChangeText(change) if event.node == id(INPUT) => change,
            other => panic!(
                "only the input's change_text, got {other:?} on {:?}",
                event.node
            ),
        })
        .collect()
}

/// Turns the input's `secure` flag on or off.
fn set_secure(window: &mut TestWindow, secure: bool) -> TestResult {
    window.commit(vec![Op::Patch {
        id: id(INPUT),
        props: PropsPatch {
            input: Some(Box::new(TextInputPatch {
                secure: Patch::Set(secure),
                ..TextInputPatch::default()
            })),
            ..PropsPatch::default()
        },
    }])?;
    Ok(())
}

fn caret(utf16: usize) -> TextSelection {
    TextSelection {
        anchor: Utf16Offset(utf16),
        head: Utf16Offset(utf16),
    }
}

fn advertises_set_value(window: &mut TestWindow) -> bool {
    window
        .accessibility_node(INPUT)
        .expect("the input is published")
        .supports_action(Action::SetValue)
}

#[test]
fn a_text_set_value_replaces_the_whole_text_as_one_edit_with_one_change_text() -> TestResult {
    let mut app = TestAppContext::single();
    for multiline in [false, true] {
        let mut window = open(&mut app, "draft", |props| {
            props.multiline = multiline.then(|| {
                dekto_core::Multiline::new(dekto_core::InputEnter::Newline, 1, None)
                    .expect("one line minimum")
            });
        })?;
        let before = revision(&mut window);
        assert!(advertises_set_value(&mut window), "multiline: {multiline}");
        set_text(&mut window, INPUT, "Hello wörld");
        // The whole text is replaced and the caret sits at its end, with no focus move.
        assert_eq!(state(&mut window), ("Hello wörld".into(), (12, 12), None));
        assert_eq!(window.focus_target(), None);
        let changes = changes(&mut window);
        assert_eq!(changes.len(), 1, "{changes:?}");
        let change = &changes[0];
        assert_eq!(change.text(), "Hello wörld");
        assert_eq!(change.selection(), caret(11));
        assert_eq!(change.composing(), None);
        assert!(!change.sync());
        assert_eq!(change.revision(), before + 1);
        // The published value is the new text.
        window.redraw();
        let published = window.accessibility_node(INPUT).expect("published");
        assert_eq!(published.value(), Some("Hello wörld"));
        // The same text with the caret already at its end changes nothing.
        set_text(&mut window, INPUT, "Hello wörld");
        assert!(window.take_events().is_empty());
        assert_eq!(revision(&mut window), before + 1);
    }
    Ok(())
}

#[test]
fn a_text_set_value_normalizes_line_breaks_as_paste_does() -> TestResult {
    let mut app = TestAppContext::single();
    for (multiline, expected) in [(false, "a b c d e"), (true, "a\nb\nc\nd\ne")] {
        let mut window = open(&mut app, "", |props| {
            props.multiline = multiline.then(|| {
                dekto_core::Multiline::new(dekto_core::InputEnter::Newline, 1, None)
                    .expect("one line minimum")
            });
        })?;
        set_text(&mut window, INPUT, "a\nb\r\nc\rd\u{2028}e");
        assert_eq!(state(&mut window).0, expected);
        assert_eq!(changes(&mut window).len(), 1);
    }
    Ok(())
}

#[test]
fn a_text_set_value_obeys_max_length_by_refusing_as_paste_does() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = open(&mut app, "ab", |props| props.max_length_utf16 = Some(4))?;
    // Over the limit in UTF-16 units: refused whole, never cut.
    for refused in ["Hello", "😀😀😀"] {
        set_text(&mut window, INPUT, refused);
        assert_eq!(state(&mut window), ("ab".into(), (2, 2), None), "{refused}");
        assert!(window.take_events().is_empty());
    }
    set_text(&mut window, INPUT, "😀😀");
    assert_eq!(state(&mut window), ("😀😀".into(), (8, 8), None));
    assert_eq!(changes(&mut window).len(), 1);
    // Live text over a lowered limit: a result that fits applies, and so does an empty
    // text, which inserts nothing.
    let mut window = open(&mut app, "toolong", |props| {
        props.max_length_utf16 = Some(3);
    })?;
    set_text(&mut window, INPUT, "four");
    assert_eq!(state(&mut window).0, "toolong");
    assert!(window.take_events().is_empty());
    set_text(&mut window, INPUT, "abc");
    assert_eq!(state(&mut window).0, "abc");
    set_text(&mut window, INPUT, "");
    assert_eq!(state(&mut window), (String::new(), (0, 0), None));
    assert_eq!(changes(&mut window).len(), 2);
    Ok(())
}

#[test]
fn a_focused_input_undoes_a_text_set_value_in_one_step_apart_from_typing() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = open(&mut app, "draft", |_| {})?;
    window.key("tab");
    assert_eq!(window.focus_target(), Some(id(INPUT)));
    window.cx.simulate_input("s");
    set_text(&mut window, INPUT, "Hello");
    window.cx.simulate_input("!");
    assert_eq!(state(&mut window).0, "Hello!");
    let command = Modifiers {
        platform: true,
        ..Modifiers::default()
    };
    // Typing after the set is its own unit, the set is one, and typing before it
    // another: the set never merges with the typing around it.
    for expected in ["Hello", "drafts", "draft"] {
        window.key_with("z", command);
        assert_eq!(state(&mut window).0, expected);
    }
    let redo = Modifiers {
        shift: true,
        ..command
    };
    window.key_with("z", redo);
    window.key_with("z", redo);
    assert_eq!(state(&mut window), ("Hello".into(), (5, 5), None));
    Ok(())
}

#[test]
fn a_read_only_or_disabled_input_neither_advertises_nor_applies_a_text_set_value() -> TestResult {
    let mut app = TestAppContext::single();
    let disabled = |props: &mut TextInputProps| {
        props.props.accessibility = Some(Box::new(Accessibility {
            state: AccessibilityState {
                disabled: true,
                ..AccessibilityState::default()
            },
            ..Accessibility::default()
        }));
    };
    let read_only = |props: &mut TextInputProps| props.editable = false;
    for configure in [&disabled as &dyn Fn(&mut TextInputProps), &read_only] {
        let mut window = open(&mut app, "draft", configure)?;
        assert!(!advertises_set_value(&mut window));
        set_text(&mut window, INPUT, "Hello");
        assert_eq!(state(&mut window), ("draft".into(), (5, 5), None));
        assert!(window.take_events().is_empty());
    }
    // An editable patch turns the action on and off in the commit that makes it.
    let mut window = open(&mut app, "draft", read_only)?;
    for editable in [true, false] {
        window.commit(vec![Op::Patch {
            id: id(INPUT),
            props: PropsPatch {
                input: Some(Box::new(TextInputPatch {
                    editable: Patch::Set(editable),
                    ..TextInputPatch::default()
                })),
                ..PropsPatch::default()
            },
        }])?;
        assert_eq!(advertises_set_value(&mut window), editable);
    }
    Ok(())
}

#[test]
fn a_text_set_value_on_anything_but_a_live_input_and_a_numeric_one_on_an_input_do_nothing()
-> TestResult {
    let mut app = TestAppContext::single();
    let mut window = open(&mut app, "draft", |_| {})?;
    let other = window
        .accessibility_node(OTHER)
        .expect("the view is published");
    assert!(!other.supports_action(Action::SetValue));
    set_text(&mut window, OTHER, "Hello");
    set_text(&mut window, 99_999, "Hello");
    window.request(
        INPUT,
        Action::SetValue,
        Some(&ActionData::NumericValue(3.0)),
    );
    window.request(INPUT, Action::SetValue, None);
    assert_eq!(state(&mut window), ("draft".into(), (5, 5), None));
    assert!(window.take_events().is_empty());
    // An accessibility-hidden input is no target, though it is editable.
    let mut window = open(&mut app, "draft", |props| {
        props.props.accessibility = Some(Box::new(Accessibility {
            hidden: true,
            ..Accessibility::default()
        }));
    })?;
    set_text(&mut window, INPUT, "Hello");
    assert_eq!(state(&mut window), ("draft".into(), (5, 5), None));
    assert!(window.take_events().is_empty());
    Ok(())
}

#[test]
fn set_value_requires_numeric_data_and_other_requests_ignore_theirs() {
    use crate::retained::a11y::AccessibilityAction;
    let request = AccessibilityAction::request;
    assert_eq!(
        request(Action::SetValue, Some(&ActionData::NumericValue(5.0))),
        Some(AccessibilityAction::SetValue(5.0))
    );
    assert_eq!(request(Action::SetValue, None), None);
    // A string value is no `AccessibilityAction`: `accessibility_request` routes it to
    // a text set instead, which the tests above drive.
    assert_eq!(
        request(Action::SetValue, Some(&ActionData::Value("5".into()))),
        None
    );
    assert_eq!(
        request(Action::Increment, None),
        Some(AccessibilityAction::Increment)
    );
    assert_eq!(
        request(Action::Decrement, Some(&ActionData::NumericValue(1.0))),
        Some(AccessibilityAction::Decrement)
    );
    assert_eq!(
        request(Action::Click, None),
        Some(AccessibilityAction::Click)
    );
    assert_eq!(
        request(Action::Focus, None),
        Some(AccessibilityAction::Focus)
    );
    assert_eq!(request(Action::Blur, None), Some(AccessibilityAction::Blur));
    assert_eq!(
        request(Action::ScrollIntoView, None),
        Some(AccessibilityAction::ScrollIntoView)
    );
    // Outline rows take Expand and Collapse (O-A1); unhandled actions stay `None`.
    assert_eq!(
        request(Action::Expand, None),
        Some(AccessibilityAction::Expand)
    );
    assert_eq!(request(Action::ShowTooltip, None), None);
}

#[test]
fn an_unfocused_multiline_input_relayouts_to_a_text_set_value() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = open(&mut app, "one", |props| {
        props.props.style.height = None;
        props.multiline = Some(
            dekto_core::Multiline::new(dekto_core::InputEnter::Newline, 1, None)
                .expect("one line minimum"),
        );
    })?;
    let one_line = window.bounds(INPUT)?.size.height;
    set_text(&mut window, INPUT, "1\n2\n3\n4\n5");
    window.redraw();
    assert_eq!(window.focus_target(), None);
    let five_lines = window.bounds(INPUT)?.size.height;
    assert!(
        five_lines > one_line * 4.0,
        "{one_line:?} -> {five_lines:?}"
    );
    set_text(&mut window, INPUT, "x");
    window.redraw();
    assert_eq!(window.bounds(INPUT)?.size.height, one_line);
    Ok(())
}

#[test]
fn the_cached_accessibility_node_publishes_a_text_set_value() -> TestResult {
    let mut app = TestAppContext::single();
    for multiline in [false, true] {
        let mut window = open(&mut app, "draft", |props| {
            props.multiline = multiline.then(|| {
                dekto_core::Multiline::new(dekto_core::InputEnter::Newline, 1, None)
                    .expect("one line minimum")
            });
        })?;
        assert_eq!(window.cached_node(INPUT).0.value(), Some("draft"));
        set_text(&mut window, INPUT, "Hello");
        window.redraw();
        // An assistive client reads the value back right after setting it.
        assert_eq!(
            window.cached_node(INPUT).0.value(),
            Some("Hello"),
            "multiline: {multiline}"
        );
    }
    Ok(())
}

#[test]
fn a_text_set_value_on_a_secure_input_applies_and_reads_back_empty() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = open(&mut app, "draft", |props| props.secure = true)?;
    assert!(advertises_set_value(&mut window));
    set_text(&mut window, INPUT, "hunter2");
    assert_eq!(state(&mut window), ("hunter2".into(), (7, 7), None));
    let changes = changes(&mut window);
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].text(), "hunter2", "the app gets the real text");
    window.redraw();
    let field = window.cached_node(INPUT).0;
    assert_eq!(field.role(), Role::PasswordInput);
    assert_eq!(field.value(), Some(""));
    Ok(())
}

/// "Show password": the cached node, which quiet frames reuse, follows the toggle both
/// ways although the text and its revision stay.
#[test]
fn a_secure_toggle_updates_the_cached_accessibility_node() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = open(&mut app, "hunter2", |_| {})?;
    let before = revision(&mut window);
    for (secure, role, value) in [
        (false, Role::TextInput, "hunter2"),
        (true, Role::PasswordInput, ""),
        (false, Role::TextInput, "hunter2"),
        (true, Role::PasswordInput, ""),
    ] {
        set_secure(&mut window, secure)?;
        let field = window.cached_node(INPUT).0;
        assert_eq!(
            (field.role(), field.value()),
            (role, Some(value)),
            "{secure}"
        );
        assert_eq!(revision(&mut window), before);
    }
    Ok(())
}

/// Every place an input's text could reach the published tree from, each holding a
/// secure input with `text`: containers named from content, with and without other
/// content, a live region, an inline tooltip, a list row with layout, its neighbour
/// without, and the field itself.
fn secure_inputs_everywhere(text: &str) -> Result<Vec<Op>, Box<dyn Error>> {
    const CONTAINERS: u64 = 75_000;
    const LIST: u64 = 76_000;
    const ROWS: u64 = 76_001;
    const FIELDS: u64 = 77_000;
    let declaring = |declaration: Accessibility| Props {
        accessibility: Some(Box::new(declaration)),
        ..Props::default()
    };
    let mut ops = Vec::new();
    let mut fields = FIELDS..;
    let mut field =
        |parent: u64, role: Option<AccessibilityRole>| -> Result<Vec<Op>, Box<dyn Error>> {
            let field = fields.next().ok_or("an id")?;
            Ok(vec![
                Op::Create {
                    id: id(field),
                    kind: secure_input(
                        text,
                        Props {
                            style: sized(100.0, 20.0).into(),
                            ..declaring(Accessibility {
                                role,
                                live: Some(AccessibilityLive::Polite),
                                ..Accessibility::default()
                            })
                        },
                    ),
                },
                append(parent, field),
            ])
        };
    let containers = [
        Some(AccessibilityRole::Switch),
        Some(AccessibilityRole::Header),
        Some(AccessibilityRole::Button),
        Some(AccessibilityRole::Alert),
        None,
    ];
    for (container, role) in (CONTAINERS..).zip(containers) {
        ops.extend([
            view(
                container,
                declaring(Accessibility {
                    role,
                    live: Some(AccessibilityLive::Polite),
                    tooltip: AccessibilityText::new("Key".into())?,
                    ..Accessibility::default()
                }),
            ),
            append(0, container),
        ]);
    }
    ops.extend([
        view(
            LIST,
            Props {
                list: Some(Box::new(ListConfig {
                    outline: false,
                    row_metadata: ListMetadata::default(),
                    reorder: false,
                    selection: None,
                    windowed: false,
                    axis: ListAxis::Vertical,
                    extent: ListExtent::Fixed(ItemExtent::new(20.0)?),
                    overscan: Some(Overscan::new(0.0)?),
                    stick_to_end: false,
                })),
                style: sized(200.0, 40.0).into(),
                ..Props::default()
            },
        ),
        append(0, LIST),
    ]);
    // Rows 0 and 1 have layout and row 2 does not.
    for row in ROWS..ROWS + 20 {
        ops.extend([view(row, Props::default()), append(LIST, row)]);
    }
    for container in 0..u64::try_from(containers.len())? {
        ops.extend(field(CONTAINERS + container, None)?);
        ops.extend(field(
            CONTAINERS + container,
            Some(AccessibilityRole::Text),
        )?);
    }
    for row in 0..3 {
        ops.extend(field(ROWS + row, None)?);
    }
    ops.extend(field(0, None)?);
    Ok(ops)
}

/// The whole published tree is the same whether a secure input holds nothing, one
/// character or many, so no name, value, count, box or set position tells its length.
#[test]
fn the_published_tree_does_not_depend_on_a_secure_inputs_text() -> TestResult {
    let mut app = TestAppContext::single();
    let mut published_for = |text: &str| -> Result<TreeUpdate, Box<dyn Error>> {
        Ok(TestWindow::new(&mut app, secure_inputs_everywhere(text)?)?.accessibility())
    };
    let empty = published_for("")?;
    let consumer = accesskit_consumer::Tree::new(empty.clone(), true);
    let secure = |node| published(&consumer, node).map(|field| field.role());
    // Ten in containers, two in rows with layout, none in the neighbour, one alone.
    for field in (77_000..77_012).chain([77_013]) {
        assert_eq!(secure(field), Some(Role::PasswordInput), "{field}");
    }
    assert_eq!(secure(77_012), None);
    assert!(published(&consumer, 76_003).is_some(), "the neighbour row");
    for text in ["h", "hunter2 hunter2 hunter2 hunter2 hunter2 hunter2"] {
        assert_eq!(published_for(text)?, empty);
    }
    Ok(())
}

/// Typing into a focused secure input leaves its node as it was, so the platform posts
/// no value change for a key.
#[test]
fn typing_into_a_secure_input_leaves_its_node_unchanged() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = open(&mut app, "", |props| props.secure = true)?;
    window.key("tab");
    assert_eq!(window.focus_target(), Some(id(INPUT)));
    window.redraw();
    let empty = window.cached_node(INPUT).0;
    for length in 1..=3 {
        window.cx.simulate_input("x");
        window.redraw();
        assert_eq!(state(&mut window).0.len(), length);
        assert_eq!(window.cached_node(INPUT).0, empty);
    }
    Ok(())
}

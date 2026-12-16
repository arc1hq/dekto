//! The default button (HUE-1) through the production surface: which Enter presses it, what
//! has a better claim to the key, which of several buttons answers, and the window's index
//! of the declarations. The index of a subtree that moves between windows is tested beside
//! the other moves, in `support/tests.rs`.
use super::{fixtures::*, support::TestWindow, *};
use dekto_core::{
    Combobox, DateMode, Focusable, InputEnter, ItemExtent, Layer, ListAxis, ListConfig, ListExtent,
    ListMetadata, ListRowsRequest, ListRun, ListSplice, Multiline, Patch, PopoverAlign,
    PopoverAnchor, PopoverInitialFocus, PopoverLayer, PopoverNavigation, PopoverSide, PropsPatch,
    SelectionConfig, SelectionHighlight, SelectionMode, StepperProps, TextInputProps,
    ViewDeclarations, ViewPatch,
};
use gpui::{EntityInputHandler, Modifiers};

/// The default button of every window below, first in its tree.
const DEFAULT: u64 = 65_536;
/// The node a test focuses.
const FOCUSED: u64 = 65_537;
const OTHER: u64 = 65_538;
const LAYER: u64 = 65_540;
const INSIDE: u64 = 65_541;
const INSIDE_OTHER: u64 = 65_542;
const LIST: u64 = 65_550;
const ROW: u64 = 65_551;

/// The declaration alone, on a View that cannot be pressed.
fn declaring() -> Props {
    Props {
        view: ViewDeclarations {
            default_action: true,
            ..ViewDeclarations::default()
        }
        .into(),
        ..Props::default()
    }
}

/// What Button declares for `isDefault` while it is enabled.
fn default_button() -> Props {
    Props {
        focusable: Focusable::Keyboard,
        press: true,
        style: sized(80.0, 24.0).into(),
        ..declaring()
    }
}

fn input(props: TextInputProps) -> Kind {
    Kind::TextInput(Box::new(TextInputProps {
        props: Props {
            focusable: Focusable::Yes,
            style: sized(200.0, 30.0).into(),
            ..Props::default()
        },
        ..props
    }))
}

/// A window with the default button and, when given, `kind` beside it with the focus.
fn window(kind: Option<Kind>) -> Result<TestWindow, Box<dyn Error>> {
    let mut ops = vec![view(DEFAULT, default_button()), append(0, DEFAULT)];
    if let Some(kind) = kind {
        ops.extend([
            Op::Create {
                id: id(FOCUSED),
                kind,
            },
            append(0, FOCUSED),
            focus(FOCUSED, true),
        ]);
    }
    TestWindow::committed(ops)
}

/// Every event but keys and focus that one Enter posts, in order.
fn enter(window: &mut TestWindow) -> Vec<(NodeId, EventKind)> {
    enter_with(window, Modifiers::default(), false)
}

fn enter_with(
    window: &mut TestWindow,
    modifiers: Modifiers,
    held: bool,
) -> Vec<(NodeId, EventKind)> {
    window.take_events();
    window.typed("enter", modifiers, held);
    window
        .take_events()
        .into_iter()
        .map(|event| (event.node, event.kind))
        .filter(|(_, kind)| {
            !matches!(
                kind,
                EventKind::KeyDown { .. }
                    | EventKind::KeyUp { .. }
                    | EventKind::Focus
                    | EventKind::Blur
            )
        })
        .collect()
}

fn press_of(node: u64) -> Vec<(NodeId, EventKind)> {
    vec![(id(node), EventKind::Press)]
}

/// Whether native navigation consumed an Enter, so that no later stage saw it.
fn consumed(window: &mut TestWindow) -> bool {
    let mut consumed = false;
    window.update(|renderer, tree| {
        consumed = renderer.key(tree, "enter", dekto_core::Modifiers::default(), true, false);
    });
    consumed
}

fn set_default(node: u64, default_action: Patch<bool>) -> Op {
    patch(
        node,
        PropsPatch {
            view: ViewPatch {
                default_action,
                ..ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    )
}

/// Declared default buttons the window's renderer tracks.
fn indexed(window: &mut TestWindow) -> usize {
    window.read(|surface| surface.renderer.default_actions())
}

fn destroy(node: u64) -> Vec<Op> {
    vec![remove(0, node), Op::Destroy { id: id(node) }]
}

#[test]
fn enter_with_no_focus_or_a_focus_that_does_not_take_it_presses_the_button_once() -> TestResult {
    let plain = Kind::View(Props {
        focusable: Focusable::Yes,
        ..styled(sized(80.0, 24.0))
    });
    let number = Kind::Stepper(Box::default());
    for kind in [
        None,
        Some(plain),
        Some(input(TextInputProps::default())),
        Some(number),
    ] {
        let case = format!("{kind:?}");
        let mut window = window(kind)?;
        assert_eq!(enter(&mut window), press_of(DEFAULT), "{case}");
        // The focused node still hears the key first, and the focus stays where it was.
        if let Some(target) = window.focus_target() {
            assert_eq!(target, id(FOCUSED));
            window.typed("enter", Modifiers::default(), false);
            let events = window.take_events();
            let nodes: Vec<_> = events.iter().map(|event| event.node).collect();
            assert_eq!(nodes, [id(FOCUSED), id(DEFAULT), id(FOCUSED)], "{case}");
            assert!(matches!(events[0].kind, EventKind::KeyDown { .. }));
            assert_eq!(events[1].kind, EventKind::Press);
        }
        assert!(consumed(&mut window), "{case}");
    }
    Ok(())
}

#[test]
fn a_modifier_or_a_repeat_presses_nothing() -> TestResult {
    let mut window = window(None)?;
    for modifiers in [
        Modifiers::shift(),
        Modifiers::control(),
        Modifiers::alt(),
        Modifiers::command(),
        Modifiers::function(),
    ] {
        assert_eq!(enter_with(&mut window, modifiers, false), []);
    }
    assert_eq!(enter_with(&mut window, Modifiers::default(), true), []);
    window.typed("space", Modifiers::default(), false);
    assert_eq!(window.take_events(), []);
    assert_eq!(enter(&mut window), press_of(DEFAULT));
    Ok(())
}

#[test]
fn a_focused_control_presses_itself() -> TestResult {
    let mut window = window(Some(Kind::View(control())))?;
    assert_eq!(enter(&mut window), press_of(FOCUSED));
    assert!(!consumed(&mut window));
    // A focused default button answers once, not twice.
    window.commit(vec![focus(DEFAULT, true)])?;
    assert_eq!(enter(&mut window), press_of(DEFAULT));
    Ok(())
}

#[test]
fn a_field_keeps_enter_when_it_breaks_a_line_submits_or_composes() -> TestResult {
    for (enter_key, submits) in [(InputEnter::Newline, false), (InputEnter::Submit, true)] {
        let mut multiline = window(Some(input(TextInputProps {
            multiline: Some(Multiline::new(enter_key, 1, None)?),
            change_text: true,
            submit: submits,
            ..TextInputProps::default()
        })))?;
        let events = enter(&mut multiline);
        assert!(
            matches!(
                &events[..],
                [(node, EventKind::ChangeText(_) | EventKind::Submit)] if *node == id(FOCUSED)
            ),
            "{events:?}"
        );
    }

    let mut submitting = window(Some(input(TextInputProps {
        submit: true,
        ..TextInputProps::default()
    })))?;
    let events = enter(&mut submitting);
    assert!(
        matches!(&events[..], [(node, EventKind::Submit)] if *node == id(FOCUSED)),
        "{events:?}"
    );

    // The input method's Enter ends the composition; the one after it is the button's.
    let mut composing = window(Some(input(TextInputProps::default())))?;
    composing.handler(|surface, window, cx| {
        surface.replace_and_mark_text_in_range(None, "に", Some(1..1), window, cx);
    });
    assert!(!consumed(&mut composing));
    assert_eq!(
        composing
            .take_events()
            .iter()
            .filter(|event| event.kind == EventKind::Press)
            .count(),
        0
    );
    composing.handler(EntityInputHandler::unmark_text);
    assert_eq!(enter(&mut composing), press_of(DEFAULT));
    Ok(())
}

fn list_ops(parent: u64) -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = vec![
        view(
            LIST,
            Props {
                focusable: Focusable::Yes,
                list: Some(Box::new(ListConfig {
                    outline: false,
                    reorder: false,
                    selection: Some(SelectionConfig {
                        mode: SelectionMode::Single,
                        allow_empty: true,
                        highlight: SelectionHighlight::Native,
                    }),
                    row_metadata: ListMetadata::default(),
                    windowed: false,
                    axis: ListAxis::Vertical,
                    extent: ListExtent::Fixed(ItemExtent::new(30.0)?),
                    overscan: None,
                    stick_to_end: false,
                })),
                ..styled(sized(200.0, 60.0))
            },
        ),
        append(parent, LIST),
    ];
    for row in [ROW, ROW + 1] {
        ops.extend([view(row, Props::default()), append(LIST, row)]);
    }
    ops.push(Op::ListRows(Box::new(ListRowsRequest::new(
        id(LIST),
        1,
        2,
        vec![ListRun { start: 0, count: 2 }].into(),
        vec![ListSplice {
            at: 0,
            remove: 0,
            insert: 2,
        }]
        .into(),
    )?)));
    Ok(ops)
}

/// `List` runs `onRowAction` in JS from the `key_down`, for the row its cursor is on.
#[test]
fn a_list_keeps_enter_for_its_cursor_row() -> TestResult {
    let mut window = window(None)?;
    let mut ops = list_ops(0)?;
    ops.push(focus(LIST, true));
    window.commit(ops)?;
    assert_eq!(enter(&mut window), press_of(DEFAULT));
    window.key("down");
    assert_eq!(enter(&mut window), []);
    assert!(!consumed(&mut window));
    // Without the focus the list has no claim, whatever its cursor.
    window.commit(vec![focus(LIST, false)])?;
    assert_eq!(enter(&mut window), press_of(DEFAULT));
    Ok(())
}

/// `DatePicker` opens its calendar in JS from the `key_down`.
#[test]
fn a_date_field_keeps_enter() -> TestResult {
    let mut window = window(Some(Kind::Stepper(Box::new(StepperProps {
        date: Some(Box::new(DateMode { arrows: true })),
        min: f64::from(dekto_core::MIN_DAY),
        max: f64::from(dekto_core::MAX_DAY),
        ..StepperProps::default()
    }))))?;
    assert_eq!(window.focus_target(), Some(id(FOCUSED)));
    assert_eq!(enter(&mut window), []);
    Ok(())
}

fn popover(navigation: PopoverNavigation) -> Props {
    Props {
        view: Layer::Popover(PopoverLayer {
            anchor: PopoverAnchor::Node(id(FOCUSED)),
            navigation,
            side: PopoverSide::Bottom,
            align: PopoverAlign::Start,
            offset: NonNegative::ZERO,
            match_width: false,
            initial_focus: PopoverInitialFocus::First,
        })
        .into(),
        ..Props::default()
    }
}

/// An open popup takes Enter for its cursor row. With no such row a `ComboBox` submits,
/// and the window's default button is not pressed either way.
#[test]
fn an_open_combobox_popup_comes_first() -> TestResult {
    let field = input(TextInputProps {
        combobox: Some(Box::new(Combobox {
            list: Some(id(LIST)),
            button: None,
        })),
        submit: true,
        ..TextInputProps::default()
    });
    let mut window = window(Some(field))?;
    let mut ops = vec![
        view(LAYER, popover(PopoverNavigation::None)),
        append(0, LAYER),
    ];
    ops.extend(list_ops(LAYER)?);
    window.commit(ops)?;
    let has_press =
        |events: &[(NodeId, EventKind)]| events.iter().any(|(_, kind)| *kind == EventKind::Press);
    window.key("down");
    let events = enter(&mut window);
    assert!(!events.is_empty() && !has_press(&events), "{events:?}");
    let events = enter(&mut window);
    assert!(
        !has_press(&events)
            && events
                .iter()
                .any(|(node, kind)| *node == id(FOCUSED) && matches!(kind, EventKind::Submit)),
        "{events:?}"
    );
    Ok(())
}

#[test]
fn the_first_button_that_can_be_pressed_answers() -> TestResult {
    let mut window = window(None)?;
    window.commit(vec![
        view(OTHER, Props::default()),
        append(0, OTHER),
        view(INSIDE, default_button()),
        append(OTHER, INSIDE),
        view(INSIDE_OTHER, default_button()),
        append(0, INSIDE_OTHER),
    ])?;
    assert_eq!(enter(&mut window), press_of(DEFAULT));
    // Without `press`, as Button sends while it has no `onPress`, the next one answers.
    let press = |value| {
        patch(
            DEFAULT,
            PropsPatch {
                press: Patch::Set(value),
                ..PropsPatch::default()
            },
        )
    };
    window.commit(vec![press(false)])?;
    assert_eq!(enter(&mut window), press_of(INSIDE));
    // Tree order decides, not the order of declaration or of creation.
    window.commit(vec![
        press(true),
        remove(0, DEFAULT),
        append(0, DEFAULT),
        hide(OTHER, true),
    ])?;
    assert_eq!(enter(&mut window), press_of(INSIDE_OTHER));
    window.commit(vec![hide(INSIDE_OTHER, true)])?;
    assert_eq!(enter(&mut window), press_of(DEFAULT));
    // A detached button is in no window.
    window.commit(vec![remove(0, DEFAULT)])?;
    assert_eq!(enter(&mut window), []);
    assert!(!consumed(&mut window));
    Ok(())
}

/// A layer that blocks the window is a scope of its own: the window's default button never
/// answers behind it, whether or not the layer has one.
#[test]
fn an_open_layer_is_the_whole_scope_until_it_closes() -> TestResult {
    let closed = |layer: Layer| {
        patch(
            LAYER,
            PropsPatch {
                view: Patch::Set(layer).into(),
                ..PropsPatch::default()
            },
        )
    };
    let shut_modal = dekto_core::ModalLayer {
        open: false,
        ..dekto_core::ModalLayer::default()
    };
    let shut_sheet = dekto_core::SheetLayer { open: false };
    for (layer, close) in [
        (modal(true), closed(Layer::Modal(shut_modal))),
        (sheet(true), closed(Layer::Sheet(shut_sheet))),
        (popover(PopoverNavigation::Tab), hide(LAYER, true)),
        (popover(PopoverNavigation::Menu), hide(LAYER, true)),
    ] {
        let case = format!("{:?}", layer.layer);
        let mut window = window(Some(Kind::View(styled(sized(80.0, 24.0)))))?;
        window.commit(vec![view(LAYER, layer), append(0, LAYER)])?;
        assert_eq!(enter(&mut window), [], "{case}");
        assert!(!consumed(&mut window), "{case}");
        window.commit(vec![view(INSIDE, default_button()), append(LAYER, INSIDE)])?;
        assert_eq!(enter(&mut window), press_of(INSIDE), "{case}");
        // From the commit that closes it, also while it fades out, the window answers.
        window.commit(vec![close])?;
        assert_eq!(enter(&mut window), press_of(DEFAULT), "{case}");
    }
    Ok(())
}

/// A sheet starts the focus on its first focusable node. When that is a button, Enter is that
/// button's, as for any focused control, and not the default one's.
#[test]
fn in_a_sheet_of_buttons_only_the_first_one_has_the_focus_and_the_key() -> TestResult {
    let cancel = Props {
        focusable: Focusable::Keyboard,
        ..pressable(sized(80.0, 24.0))
    };
    let mut window = window(None)?;
    window.commit(vec![
        view(LAYER, sheet(true)),
        append(0, LAYER),
        view(INSIDE, cancel),
        append(LAYER, INSIDE),
        view(INSIDE_OTHER, default_button()),
        append(LAYER, INSIDE_OTHER),
    ])?;
    assert_eq!(window.focus_target(), Some(id(INSIDE)));
    assert_eq!(enter(&mut window), press_of(INSIDE));
    window.commit(vec![focus(INSIDE, false)])?;
    assert_eq!(enter(&mut window), press_of(INSIDE_OTHER));
    Ok(())
}

#[test]
fn of_two_sheets_only_the_topmost_answers() -> TestResult {
    const UPPER: u64 = 65_560;
    const UPPER_INSIDE: u64 = 65_561;
    let mut window = window(None)?;
    window.commit(vec![
        view(LAYER, sheet(true)),
        append(0, LAYER),
        view(INSIDE, default_button()),
        append(LAYER, INSIDE),
        view(UPPER, sheet(true)),
        append(0, UPPER),
    ])?;
    assert_eq!(enter(&mut window), []);
    window.commit(vec![
        view(UPPER_INSIDE, default_button()),
        append(UPPER, UPPER_INSIDE),
    ])?;
    assert_eq!(enter(&mut window), press_of(UPPER_INSIDE));
    window.commit(destroy(UPPER))?;
    assert_eq!(enter(&mut window), press_of(INSIDE));
    Ok(())
}

/// A popover without navigation, such as a combobox popup, blocks nothing, so the window
/// answers; a default button inside it does not, even when it is the only one.
#[test]
fn a_button_in_a_passive_layer_is_not_the_windows() -> TestResult {
    let mut window = window(Some(Kind::View(styled(sized(80.0, 24.0)))))?;
    window.commit(vec![
        view(LAYER, popover(PopoverNavigation::None)),
        append(0, LAYER),
        view(INSIDE, default_button()),
        append(LAYER, INSIDE),
    ])?;
    assert_eq!(enter(&mut window), press_of(DEFAULT));
    window.commit(destroy(DEFAULT))?;
    assert_eq!(indexed(&mut window), 1);
    assert_eq!(enter(&mut window), []);
    Ok(())
}

/// A popover whose anchor is gone is declared open and not drawn, so it neither blocks the
/// window nor answers with a button nobody sees.
#[test]
fn a_button_in_a_popover_that_is_not_drawn_does_not_answer() -> TestResult {
    let mut window = window(Some(Kind::View(styled(sized(80.0, 24.0)))))?;
    window.commit(vec![
        view(LAYER, popover(PopoverNavigation::Tab)),
        append(0, LAYER),
        view(INSIDE, default_button()),
        append(LAYER, INSIDE),
    ])?;
    assert_eq!(enter(&mut window), press_of(INSIDE));
    window.commit(vec![hide(FOCUSED, true)])?;
    assert_eq!(enter(&mut window), press_of(DEFAULT));
    window.commit(destroy(DEFAULT))?;
    assert_eq!(enter(&mut window), []);
    Ok(())
}

#[test]
fn the_declaration_comes_and_goes_with_patches_and_nodes() -> TestResult {
    let mut window = window(None)?;
    assert_eq!(indexed(&mut window), 1);
    for (value, count) in [
        (Patch::Set(false), 0),
        (Patch::Set(true), 1),
        (Patch::Keep, 1),
        (Patch::Reset, 0),
        (Patch::Set(true), 1),
    ] {
        window.commit(vec![set_default(DEFAULT, value)])?;
        assert_eq!(indexed(&mut window), count);
        let expected = if count == 1 {
            press_of(DEFAULT)
        } else {
            vec![]
        };
        assert_eq!(enter(&mut window), expected);
    }
    window.commit(vec![view(OTHER, default_button()), append(DEFAULT, OTHER)])?;
    assert_eq!(indexed(&mut window), 2);
    // Destroying the parent destroys both.
    window.commit(destroy(DEFAULT))?;
    assert_eq!(indexed(&mut window), 0);
    assert_eq!(enter(&mut window), []);
    Ok(())
}

/// An Enter reads the scope's nodes once, however many buttons declare the default, and
/// none of them in a window where none does.
#[test]
fn ten_thousand_declarations_cost_one_walk() -> TestResult {
    const COUNT: u64 = 10_000;
    let mut ops = Vec::new();
    for node in (70_000..).take(usize::try_from(COUNT)?) {
        // None can be pressed, so the walk runs to the end.
        ops.extend([view(node, declaring()), append(0, node)]);
    }
    let mut window = TestWindow::committed(ops)?;
    let visits = |window: &mut TestWindow| window.read(|surface| surface.renderer.focus_visits());
    let before = visits(&mut window);
    assert_eq!(enter(&mut window), []);
    assert_eq!(visits(&mut window) - before, COUNT);

    let none = (70_000..).take(usize::try_from(COUNT)?);
    window.commit(none.map(|node| set_default(node, Patch::Reset)).collect())?;
    let before = visits(&mut window);
    assert_eq!(enter(&mut window), []);
    assert_eq!(visits(&mut window), before);
    Ok(())
}

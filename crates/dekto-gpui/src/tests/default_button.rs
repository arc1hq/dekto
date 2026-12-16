//! The default button (HUE-1) through the production surface: which Enter presses it, which
//! focused nodes keep the key, which of several buttons answers, and the window's index
//! of the declarations. The index of a subtree that moves between windows is tested beside
//! the other moves, in `support/tests.rs`.
use super::{fixtures::*, support::TestWindow, *};
use dekto_core::{
    Accessibility, AccessibilityRole, Combobox, DateMode, FocusGroup, FocusGroupActivation,
    FocusGroupOrientation, Focusable, InputEnter, ItemExtent, Layer, ListAxis, ListConfig,
    ListExtent, ListMetadata, ListRowsRequest, ListRun, ListSplice, Multiline, Patch, PopoverAlign,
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

/// What a Button declares while it is not the default one.
fn button() -> Props {
    Props {
        focusable: Focusable::Keyboard,
        ..pressable(sized(80.0, 24.0))
    }
}

fn with_role(role: AccessibilityRole, props: Props) -> Props {
    Props {
        accessibility: Some(Box::new(Accessibility {
            role: Some(role),
            ..Accessibility::default()
        })),
        ..props
    }
}

/// Gives `node` its `press` or takes it, as Button does when it is disabled.
fn can_press(node: u64, value: bool) -> Op {
    patch(
        node,
        PropsPatch {
            press: Patch::Set(value),
            ..PropsPatch::default()
        },
    )
}

/// One half of an Enter, which [`TestWindow::typed`] sends whole.
fn half_enter(window: &mut TestWindow, down: bool, held: bool) {
    let keystroke = gpui::Keystroke {
        key: "enter".to_owned(),
        ..gpui::Keystroke::default()
    };
    if down {
        window.cx.simulate_event(gpui::KeyDownEvent {
            keystroke,
            is_held: held,
            prefer_character_input: false,
        });
    } else {
        window.cx.simulate_event(gpui::KeyUpEvent { keystroke });
    }
}

/// The presses among the events since the last take.
fn presses(window: &TestWindow) -> Vec<NodeId> {
    window
        .take_events()
        .into_iter()
        .filter(|event| event.kind == EventKind::Press)
        .map(|event| event.node)
        .collect()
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

/// A group as `RadioGroup` (automatic) or a toolbar (manual) declares, or with `columns` a grid.
fn group(activation: FocusGroupActivation, columns: Option<u16>) -> Result<Props, Box<dyn Error>> {
    let group = FocusGroup::new(FocusGroupOrientation::Both, true, activation);
    Ok(Props {
        focus_group: Some(match columns {
            Some(columns) => group.with_columns(columns)?,
            None => group,
        }),
        ..Props::default()
    })
}

/// [`window`] with `props` on a View that has the focus inside a `group`.
fn window_with_member(group: Props, props: Props) -> Result<TestWindow, Box<dyn Error>> {
    let mut window = window(None)?;
    window.commit(vec![
        view(FOCUSED, props),
        view(OTHER, group),
        append(0, OTHER),
        append(OTHER, FOCUSED),
        focus(FOCUSED, true),
    ])?;
    Ok(window)
}

/// Return is the default button's while a control that it would only press has the focus.
/// Space still presses that control, and so does Return once no default button is there.
#[test]
fn a_focused_control_leaves_enter_to_the_button_and_keeps_space() -> TestResult {
    use AccessibilityRole as Role;
    use FocusGroupActivation::{Automatic, Manual};
    let mut windows = vec![
        ("View", window(Some(Kind::View(control())))?),
        ("Text", window(Some(Kind::Text(control())))?),
    ];
    for (case, role) in [
        ("Button", Role::Button),
        ("Checkbox", Role::CheckBox),
        ("Switch", Role::Switch),
        ("Picker", Role::ComboBox),
    ] {
        let kind = Kind::View(with_role(role, button()));
        windows.push((case, window(Some(kind))?));
    }
    for (case, role, group) in [
        ("RadioGroup", Role::Radio, group(Automatic, None)?),
        ("SegmentedControl", Role::Radio, group(Manual, None)?),
        ("Tabs", Role::Tab, group(Automatic, None)?),
        ("DateCalendar", Role::Button, group(Automatic, Some(7))?),
    ] {
        windows.push((case, window_with_member(group, with_role(role, button()))?));
    }
    for (case, mut window) in windows {
        assert_eq!(window.focus_target(), Some(id(FOCUSED)), "{case}");
        window.take_events();
        half_enter(&mut window, true, false);
        assert_eq!(window.pressed(), [], "{case}");
        half_enter(&mut window, false, false);
        // The control hears the key, and nothing presses it, at the release either.
        let events = window.take_events();
        assert!(
            matches!(
                &events[..],
                [down, press, up] if down.node == id(FOCUSED)
                    && matches!(down.kind, EventKind::KeyDown { .. })
                    && (press.node, &press.kind) == (id(DEFAULT), &EventKind::Press)
                    && up.node == id(FOCUSED)
                    && matches!(up.kind, EventKind::KeyUp { .. })
            ),
            "{case}: {events:?}"
        );
        assert!(consumed(&mut window), "{case}");
        assert_eq!(window.focus_target(), Some(id(FOCUSED)), "{case}");
        window.take_events();
        window.key("space");
        assert_eq!(presses(&window), [id(FOCUSED)], "{case}");

        window.commit(vec![can_press(DEFAULT, false)])?;
        assert_eq!(enter(&mut window), [], "{case}");
        window.commit(destroy(DEFAULT))?;
        assert_eq!(enter(&mut window), press_of(FOCUSED), "{case}");
        assert!(!consumed(&mut window), "{case}");
    }
    Ok(())
}

/// `Activation` reads no modifier, so such an Enter is not the button's and presses the
/// focused control, as it does in a window without a default button.
#[test]
fn an_enter_the_button_does_not_take_presses_the_focused_control() -> TestResult {
    let mut window = window(Some(Kind::View(button())))?;
    for modifiers in [Modifiers::shift(), Modifiers::command()] {
        assert_eq!(enter_with(&mut window, modifiers, false), press_of(FOCUSED));
    }
    assert_eq!(enter_with(&mut window, Modifiers::default(), true), []);
    Ok(())
}

#[test]
fn a_focused_default_button_is_pressed_once() -> TestResult {
    let mut window = window(Some(Kind::View(button())))?;
    window.commit(vec![focus(DEFAULT, true)])?;
    assert_eq!(enter(&mut window), press_of(DEFAULT));
    // Of several, the first that can be pressed answers also when a later one has the focus.
    window.commit(vec![
        set_default(FOCUSED, Patch::Set(true)),
        focus(FOCUSED, true),
    ])?;
    assert_eq!(enter(&mut window), press_of(DEFAULT));
    window.commit(vec![can_press(DEFAULT, false)])?;
    assert_eq!(enter(&mut window), press_of(FOCUSED));
    Ok(())
}

/// Return is the key of a link on the Mac and on the web.
#[test]
fn a_focused_link_keeps_enter() -> TestResult {
    let link = || with_role(AccessibilityRole::Link, control());
    for kind in [Kind::View(link()), Kind::Text(link())] {
        let mut window = window(Some(kind))?;
        for button_answers in [true, false] {
            window.commit(vec![can_press(DEFAULT, button_answers)])?;
            assert_eq!(enter(&mut window), press_of(FOCUSED));
            assert!(!consumed(&mut window));
        }
    }
    // One without `press` has nothing to do with the key.
    let dead = Props {
        press: false,
        ..link()
    };
    let mut window = window(Some(Kind::View(dead)))?;
    assert_eq!(enter(&mut window), press_of(DEFAULT));
    Ok(())
}

/// `isDefault` on a disabled Button: no `press` beside the declaration. Return then presses
/// nothing that it would only press, so that the second Return on a sheet whose OK the first
/// one disabled does not cancel it. Space still presses the focused control.
#[test]
fn a_disabled_default_button_keeps_enter_from_a_focused_control() -> TestResult {
    let mut window = window_with_disabled_default()?;
    assert_eq!(enter(&mut window), []);
    assert!(consumed(&mut window));
    assert_eq!(window.focus_target(), Some(id(FOCUSED)));
    window.take_events();
    window.key("space");
    assert_eq!(presses(&window), [id(FOCUSED)]);
    // Another one that can be pressed answers, after it or before it in the tree.
    window.commit(vec![view(OTHER, default_button()), append(0, OTHER)])?;
    assert_eq!(enter(&mut window), press_of(OTHER));
    window.commit(vec![remove(0, DEFAULT), append(0, DEFAULT)])?;
    assert_eq!(enter(&mut window), press_of(OTHER));
    window.commit(destroy(OTHER))?;
    assert_eq!(enter(&mut window), []);
    // Hidden, or no longer declaring, it keeps nothing.
    window.commit(vec![hide(DEFAULT, true)])?;
    assert_eq!(enter(&mut window), press_of(FOCUSED));
    assert!(!consumed(&mut window));
    window.commit(vec![hide(DEFAULT, false)])?;
    assert_eq!(enter(&mut window), []);
    window.commit(vec![set_default(DEFAULT, Patch::Set(false))])?;
    assert_eq!(enter(&mut window), press_of(FOCUSED));
    Ok(())
}

fn window_with_disabled_default() -> Result<TestWindow, Box<dyn Error>> {
    window_where(false, Kind::View(button()))
}

/// With nothing that Return would press, a disabled default button has no say in the key.
#[test]
fn a_disabled_default_button_leaves_other_enters_alone() -> TestResult {
    let plain = Kind::View(Props {
        focusable: Focusable::Yes,
        ..styled(sized(80.0, 24.0))
    });
    for kind in [plain, input(TextInputProps::default())] {
        let mut window = window_where(false, kind)?;
        assert_eq!(enter(&mut window), []);
        assert!(!consumed(&mut window));
    }
    // A modified Return is not the button's, so it presses the focused control as ever.
    let mut window = window_with_disabled_default()?;
    assert_eq!(
        enter_with(&mut window, Modifiers::shift(), false),
        press_of(FOCUSED)
    );
    Ok(())
}

/// The highlight of an open menu is what Return takes, also beside a default button in the
/// menu. A popover that is no menu is a scope like a sheet.
#[test]
fn a_menu_item_keeps_enter_and_a_popovers_control_does_not() -> TestResult {
    for (navigation, answers) in [
        (PopoverNavigation::Menu, INSIDE),
        (PopoverNavigation::Tab, INSIDE_OTHER),
    ] {
        let mut window = window(Some(Kind::View(button())))?;
        window.commit(vec![
            view(LAYER, popover(navigation)),
            append(0, LAYER),
            view(INSIDE, button()),
            append(LAYER, INSIDE),
        ])?;
        window.commit(vec![focus(INSIDE, true)])?;
        assert_eq!(window.focus_target(), Some(id(INSIDE)));
        // The window's button is out of reach behind the layer.
        assert_eq!(enter(&mut window), press_of(INSIDE));
        window.commit(vec![
            view(INSIDE_OTHER, default_button()),
            append(LAYER, INSIDE_OTHER),
        ])?;
        assert_eq!(enter(&mut window), press_of(answers), "{navigation:?}");
    }
    Ok(())
}

/// [`window`] with a focused `kind`, whose default button can be pressed or not.
fn window_where(button_answers: bool, kind: Kind) -> Result<TestWindow, Box<dyn Error>> {
    let mut window = window(Some(kind))?;
    window.commit(vec![can_press(DEFAULT, button_answers)])?;
    Ok(window)
}

#[test]
fn a_field_keeps_enter_when_it_breaks_a_line_submits_or_composes() -> TestResult {
    for button_answers in [true, false] {
        for (enter_key, submits) in [(InputEnter::Newline, false), (InputEnter::Submit, true)] {
            let field = input(TextInputProps {
                multiline: Some(Multiline::new(enter_key, 1, None)?),
                change_text: true,
                submit: submits,
                ..TextInputProps::default()
            });
            let events = enter(&mut window_where(button_answers, field)?);
            assert!(
                matches!(
                    &events[..],
                    [(node, EventKind::ChangeText(_) | EventKind::Submit)] if *node == id(FOCUSED)
                ),
                "{events:?}"
            );
        }

        let field = input(TextInputProps {
            submit: true,
            ..TextInputProps::default()
        });
        let events = enter(&mut window_where(button_answers, field)?);
        assert!(
            matches!(&events[..], [(node, EventKind::Submit)] if *node == id(FOCUSED)),
            "{events:?}"
        );

        // The input method's Enter ends the composition; the one after it is the button's.
        let field = input(TextInputProps::default());
        let mut composing = window_where(button_answers, field)?;
        composing.handler(|surface, window, cx| {
            surface.replace_and_mark_text_in_range(None, "に", Some(1..1), window, cx);
        });
        assert!(!consumed(&mut composing));
        assert_eq!(presses(&composing), []);
        composing.handler(EntityInputHandler::unmark_text);
        let after = if button_answers {
            press_of(DEFAULT)
        } else {
            vec![]
        };
        assert_eq!(enter(&mut composing), after);
    }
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
    window.commit(vec![can_press(DEFAULT, false)])?;
    assert_eq!(enter(&mut window), []);
    window.commit(vec![can_press(DEFAULT, true)])?;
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
    window.commit(vec![can_press(DEFAULT, false)])?;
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
    let has_press =
        |events: &[(NodeId, EventKind)]| events.iter().any(|(_, kind)| *kind == EventKind::Press);
    for button_answers in [true, false] {
        let field = input(TextInputProps {
            combobox: Some(Box::new(Combobox {
                list: Some(id(LIST)),
                button: None,
            })),
            submit: true,
            ..TextInputProps::default()
        });
        let mut window = window_where(button_answers, field)?;
        let mut ops = vec![
            view(LAYER, popover(PopoverNavigation::None)),
            append(0, LAYER),
        ];
        ops.extend(list_ops(LAYER)?);
        window.commit(ops)?;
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
    }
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
    window.commit(vec![can_press(DEFAULT, false)])?;
    assert_eq!(enter(&mut window), press_of(INSIDE));
    // Tree order decides, not the order of declaration or of creation.
    window.commit(vec![
        can_press(DEFAULT, true),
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

/// A window with a default button under a sheet of Cancel, which has the focus as the first
/// node of the sheet that can, and the sheet's own default button.
fn sheet_of_buttons() -> Result<TestWindow, Box<dyn Error>> {
    let mut window = window(Some(Kind::View(button())))?;
    window.commit(vec![
        view(LAYER, sheet(true)),
        append(0, LAYER),
        view(INSIDE, button()),
        append(LAYER, INSIDE),
        view(INSIDE_OTHER, default_button()),
        append(LAYER, INSIDE_OTHER),
    ])?;
    assert_eq!(window.focus_target(), Some(id(INSIDE)));
    Ok(window)
}

/// As in a sheet of `AppKit`'s: Return is OK's while Cancel has the focus ring.
#[test]
fn in_a_sheet_of_buttons_the_first_one_has_the_focus_and_the_default_one_the_key() -> TestResult {
    let mut window = sheet_of_buttons()?;
    assert_eq!(enter(&mut window), press_of(INSIDE_OTHER));
    window.key("space");
    assert_eq!(presses(&window), [id(INSIDE)]);
    window.commit(vec![focus(INSIDE, false)])?;
    assert_eq!(enter(&mut window), press_of(INSIDE_OTHER));
    // While OK is disabled Return presses neither Cancel nor the window's button, and
    // without an OK it is Cancel's.
    window.commit(vec![focus(INSIDE, true), can_press(INSIDE_OTHER, false)])?;
    assert_eq!(enter(&mut window), []);
    window.commit(vec![remove(LAYER, INSIDE_OTHER)])?;
    assert_eq!(enter(&mut window), press_of(INSIDE));
    // The window's own disabled one is behind the sheet, and says nothing in it.
    window.commit(vec![can_press(DEFAULT, false)])?;
    assert_eq!(enter(&mut window), press_of(INSIDE));
    Ok(())
}

/// The button answers at the key-down. What JS then does to it, or to the sheet, makes
/// neither the repeats nor the release of that key press anything else.
#[test]
fn a_held_enter_presses_nothing_more_when_its_button_is_disabled_or_gone() -> TestResult {
    for (reply, focused, next) in [
        (vec![can_press(INSIDE_OTHER, false)], INSIDE, vec![]),
        (destroy(LAYER), FOCUSED, press_of(DEFAULT)),
    ] {
        let mut window = sheet_of_buttons()?;
        window.take_events();
        half_enter(&mut window, true, false);
        assert_eq!(presses(&window), [id(INSIDE_OTHER)]);
        window.commit(reply)?;
        assert_eq!(window.focus_target(), Some(id(focused)));
        half_enter(&mut window, true, true);
        half_enter(&mut window, false, false);
        assert_eq!(presses(&window), []);
        assert_eq!(window.pressed(), []);
        // The next Return is a key of its own, and does not cancel what OK is busy with.
        assert_eq!(enter(&mut window), next);
    }
    Ok(())
}

/// Native decides alone. Nothing answers the events here, as while the JS thread is blocked:
/// every Return still goes to the button, and the focus stays where it is.
#[test]
fn enter_finds_the_button_while_js_is_blocked() -> TestResult {
    let mut window = sheet_of_buttons()?;
    window.take_events();
    for _ in 0..3 {
        window.key("enter");
        assert_eq!(window.blocking_focus_target(), Some(id(INSIDE)));
        assert_eq!(window.pressed(), []);
    }
    assert_eq!(presses(&window), [id(INSIDE_OTHER); 3]);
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
    let mut window = window(Some(Kind::View(button())))?;
    window.commit(vec![
        view(LAYER, popover(PopoverNavigation::None)),
        append(0, LAYER),
        view(INSIDE, default_button()),
        append(LAYER, INSIDE),
    ])?;
    assert_eq!(enter(&mut window), press_of(DEFAULT));
    window.commit(destroy(DEFAULT))?;
    assert_eq!(indexed(&mut window), 1);
    // Nor does it keep the key from the window's focused control while it is disabled.
    for answers in [true, false] {
        window.commit(vec![can_press(INSIDE, answers)])?;
        assert_eq!(enter(&mut window), press_of(FOCUSED), "{answers}");
    }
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

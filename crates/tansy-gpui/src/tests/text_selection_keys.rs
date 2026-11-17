//! Copy and Select All on a selectable-Text selection, by key and by Edit menu item,
//! through GPUI's real key dispatch and the test platform's clipboard. A key is
//! consumed exactly when `Window::dispatch_keystroke` reports that propagation stopped.
use super::{fixtures::*, *};
use crate::app_menu::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use gpui::{Action, Keystroke, MouseDownEvent, Pixels, Point, VisualTestContext};
use std::ops::Range;
use tansy_core::{
    Finite, Layer, PopoverAlign, PopoverAnchor, PopoverInitialFocus, PopoverLayer,
    PopoverNavigation, PopoverSide, TextInputProps,
};

// A batch must create IDs in increasing order.
const PRESSABLE: u64 = 65_536;
const OWNER: u64 = 65_537;
const SPAN: u64 = 65_539;
const INPUT: u64 = 65_542;
const MENU: u64 = 65_543;
const ITEM: u64 = 65_544;

/// The owner's flattened content: a plain run, a nested span, then an LF and a run.
const CONTENT: &str = "alpha beta\ngamma";

const INPUT_TEXT: &str = "input text";

/// Availability in menu order: Undo, Redo, Cut, Copy, Paste, Select All.
type Items = [bool; 6];

const ITEMS: [&dyn Action; 6] = [&Undo, &Redo, &Cut, &Copy, &Paste, &SelectAll];

const NONE: Items = [false; 6];

const SELECT_ALL_ONLY: Items = [false, false, false, false, false, true];

const COPY_AND_SELECT_ALL: Items = [false, false, false, true, false, true];

const SENTINEL: &str = "clipboard before";

struct Harness {
    entity: gpui::Entity<Surface>,
    cx: VisualTestContext,
    events: Rc<RefCell<Vec<Event>>>,
}

impl Harness {
    /// A focusable Pressable, the selectable owner and a `TextInput`, in Tab order.
    fn new(app: &mut TestAppContext) -> Result<Self, Box<dyn Error>> {
        let events = Rc::new(RefCell::new(Vec::new()));
        let recorded = events.clone();
        let (entity, cx) = app.add_active_window_view(move |window, cx| {
            surface(
                Rc::new(move |event| recorded.borrow_mut().push(event)),
                window,
                cx,
            )
        });
        let mut input = TextInputProps::default();
        *input.props.style = sized(200.0, 30.0);
        input.default_value = INPUT_TEXT.into();
        let mut harness = Self {
            entity,
            cx: cx.clone(),
            events,
        };
        harness.commit(vec![
            view(
                PRESSABLE,
                Props {
                    focusable: true,
                    ..pressable(sized(100.0, 30.0))
                },
            ),
            text(
                OWNER,
                Props {
                    selectable: true,
                    ..Props::default()
                },
            ),
            raw(65_538, "alpha "),
            text(SPAN, Props::default()),
            raw(65_540, "beta"),
            raw(65_541, "\ngamma"),
            Op::Create {
                id: id(INPUT),
                kind: Kind::TextInput(Box::new(input)),
            },
            append(SPAN, 65_540),
            append(OWNER, 65_538),
            append(OWNER, SPAN),
            append(OWNER, 65_541),
            append(0, PRESSABLE),
            append(0, OWNER),
            append(0, INPUT),
        ])?;
        harness.cx.update(|window, _| window.activate_window());
        harness.cx.run_until_parked();
        harness.set_clipboard(SENTINEL);
        Ok(harness)
    }

    fn commit(&mut self, ops: Vec<Op>) -> Result<(), tansy_core::ApplyError> {
        commit(&mut self.cx, &self.entity, ops)
    }

    fn painted(&mut self, node: u64) -> Result<Bounds<Pixels>, Box<dyn Error>> {
        painted(&mut self.cx, &self.entity, id(node))
            .ok_or_else(|| format!("node {node} was not painted").into())
    }

    fn down(&mut self, position: Point<Pixels>, clicks: usize) {
        self.cx.simulate_event(MouseDownEvent {
            position,
            click_count: clicks,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            first_mouse: false,
        });
    }

    fn drag(&mut self, position: Point<Pixels>) {
        self.cx
            .simulate_mouse_move(position, Some(MouseButton::Left), Modifiers::default());
        self.cx
            .simulate_mouse_up(position, MouseButton::Left, Modifiers::default());
    }

    /// Selects from inside the first row to inside the second, so the range starts
    /// after the first boundary, crosses the span and the LF, and ends before the end.
    fn select_partial(&mut self) -> Result<Range<usize>, Box<dyn Error>> {
        let owner = self.painted(OWNER)?;
        self.down(point(owner.left() + px(20.0), owner.top() + px(4.0)), 1);
        self.drag(point(owner.left() + px(20.0), owner.bottom() - px(4.0)));
        let (_, range, _) = self.selection().ok_or("no selection after a drag")?;
        Ok(range)
    }

    /// A plain click in the owner: a collapsed selection that still has an owner.
    fn click_owner(&mut self) -> Result<(), Box<dyn Error>> {
        let owner = self.painted(OWNER)?;
        let position = point(owner.left() + px(20.0), owner.top() + px(4.0));
        self.down(position, 1);
        self.cx
            .simulate_mouse_up(position, MouseButton::Left, Modifiers::default());
        Ok(())
    }

    fn selection(&mut self) -> Option<(NodeId, Range<usize>, String)> {
        self.cx
            .update(|_, cx| self.entity.read(cx).renderer.selected_text())
    }

    /// Dispatches one key-down as the platform does and returns whether it was
    /// consumed (propagation stopped), then its key-up.
    fn key(&mut self, source: &'static str) -> Result<bool, Box<dyn Error>> {
        let keystroke = Keystroke::parse(source)?;
        let up = keystroke.clone();
        let consumed = self
            .cx
            .update(|window, cx| window.dispatch_keystroke(keystroke, cx));
        self.cx.simulate_event(gpui::KeyUpEvent { keystroke: up });
        self.cx.run_until_parked();
        Ok(consumed)
    }

    fn set_clipboard(&mut self, text: &str) {
        self.cx
            .update(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.into())));
    }

    fn clipboard(&mut self) -> Option<String> {
        self.cx
            .update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
    }

    fn focused_input(&mut self) -> Option<NodeId> {
        self.cx.update(|_, cx| {
            let surface = self.entity.read(cx);
            surface.renderer.focused_input(&surface.tree)
        })
    }

    /// Whether each Edit item is available, asked as `AppKit`'s validation asks.
    fn available(&mut self) -> Items {
        self.cx
            .cx
            .update(|cx| ITEMS.map(|action| cx.is_action_available(action)))
    }

    /// Chooses an Edit item as `AppKit` does after validating it.
    fn choose(&mut self, action: impl Action) {
        self.cx.dispatch_action(action);
        self.cx.run_until_parked();
    }

    /// The `(node, key, down)` of every key event so far.
    fn key_events(&self) -> Vec<(NodeId, String, bool)> {
        self.events
            .borrow()
            .iter()
            .filter_map(|event| match &event.kind {
                EventKind::KeyDown { key, .. } => Some((event.node, key.as_str().to_owned(), true)),
                EventKind::KeyUp { key, .. } => Some((event.node, key.as_str().to_owned(), false)),
                _ => None,
            })
            .collect()
    }
}

fn content(range: &Range<usize>) -> Result<&'static str, Box<dyn Error>> {
    CONTENT
        .get(range.clone())
        .ok_or_else(|| format!("{range:?} is not a range of the content").into())
}

#[test]
fn cmd_c_copies_exactly_the_selected_content_across_spans_and_lfs() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app)?;
    let range = harness.select_partial()?;
    assert!(range.start > 0 && range.end < CONTENT.len(), "{range:?}");
    let expected = content(&range)?;
    assert!(expected.contains("beta\n"), "{expected:?}");
    assert!(harness.key("cmd-c")?);
    assert_eq!(harness.clipboard().as_deref(), Some(expected));
    // Copy leaves the selection as it was; nothing reaches JS without a focus target.
    assert_eq!(harness.selection().map(|(_, range, _)| range), Some(range));
    assert!(harness.events.borrow().is_empty());
    // Cut, Paste and a shifted Copy are not the selection's keys.
    harness.set_clipboard(SENTINEL);
    for source in ["cmd-x", "cmd-v", "cmd-shift-c", "ctrl-c"] {
        assert!(!harness.key(source)?, "{source}");
    }
    assert_eq!(harness.clipboard().as_deref(), Some(SENTINEL));
    Ok(())
}

#[test]
fn collapsed_or_absent_selection_writes_nothing_and_is_not_consumed() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app)?;
    assert!(harness.selection().is_none());
    assert!(!harness.key("cmd-c")?);
    assert!(!harness.key("cmd-a")?);
    assert!(harness.selection().is_none());
    harness.click_owner()?;
    let collapsed = harness
        .selection()
        .map(|(owner, range, _)| (owner, range.is_empty()));
    assert_eq!(collapsed, Some((id(OWNER), true)));
    assert!(!harness.key("cmd-c")?);
    assert_eq!(harness.clipboard().as_deref(), Some(SENTINEL));
    Ok(())
}

#[test]
fn cmd_a_selects_all_of_the_owner_from_a_click_or_a_partial_range() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app)?;
    harness.click_owner()?;
    assert!(harness.key("cmd-a")?);
    let all = Some((id(OWNER), 0..CONTENT.len(), CONTENT.to_owned()));
    assert_eq!(harness.selection(), all);
    harness.select_partial()?;
    assert!(harness.key("cmd-a")?);
    assert_eq!(harness.selection(), all);
    assert!(harness.key("cmd-c")?);
    assert_eq!(harness.clipboard().as_deref(), Some(CONTENT));
    // Select All ended the gesture: a later held move does not shrink it.
    let owner = harness.painted(OWNER)?;
    harness.cx.simulate_mouse_move(
        point(owner.left(), owner.top()),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    assert_eq!(harness.selection(), all);
    assert!(harness.events.borrow().is_empty());
    Ok(())
}

#[test]
fn a_focused_text_input_keeps_cmd_c_and_cmd_a() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app)?;
    let range = harness.select_partial()?;
    // Tab moves focus without touching the selection: Pressable, then the input.
    harness.cx.simulate_keystrokes("tab tab");
    assert_eq!(harness.focused_input(), Some(id(INPUT)));
    assert!(harness.key("cmd-a")?);
    assert_eq!(
        harness.selection().map(|(_, range, _)| range),
        Some(range.clone())
    );
    assert!(harness.key("cmd-c")?);
    assert_eq!(harness.clipboard().as_deref(), Some(INPUT_TEXT));
    // The Edit menu is the input's too, and acts on it.
    assert_eq!(harness.available(), [true; 6]);
    harness.set_clipboard(SENTINEL);
    harness.choose(Copy);
    assert_eq!(harness.clipboard().as_deref(), Some(INPUT_TEXT));
    assert_eq!(harness.selection().map(|(_, range, _)| range), Some(range));
    Ok(())
}

#[test]
fn a_focused_pressable_still_gets_its_key_events_while_copy_runs() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app)?;
    let range = harness.select_partial()?;
    harness.cx.simulate_keystrokes("tab");
    assert_eq!(harness.focused_input(), None);
    harness.events.borrow_mut().clear();
    assert!(harness.key("cmd-c")?);
    assert_eq!(harness.clipboard().as_deref(), Some(content(&range)?));
    assert_eq!(
        harness.key_events(),
        [
            (id(PRESSABLE), "c".to_owned(), true),
            (id(PRESSABLE), "c".to_owned(), false)
        ]
    );
    Ok(())
}

#[test]
fn cmd_c_under_an_open_menu_copies() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app)?;
    let range = harness.select_partial()?;
    open_menu(&mut harness)?;
    // Down moves the menu's highlight (its focus) onto the item.
    harness.cx.simulate_keystrokes("down");
    harness.events.borrow_mut().clear();
    assert!(harness.key("cmd-c")?);
    assert_eq!(harness.clipboard().as_deref(), Some(content(&range)?));
    // The menu's item received the key, and the menu stayed open.
    assert_eq!(
        harness.key_events(),
        [
            (id(ITEM), "c".to_owned(), true),
            (id(ITEM), "c".to_owned(), false)
        ]
    );
    assert!(harness.painted(MENU).is_ok());
    Ok(())
}

/// Opens a Menu popover holding one focusable item.
fn open_menu(harness: &mut Harness) -> Result<(), Box<dyn Error>> {
    harness.commit(vec![
        view(
            MENU,
            Props {
                view: Layer::Popover(PopoverLayer {
                    anchor: PopoverAnchor::Point([Finite::new(300.0)?, Finite::new(200.0)?]),
                    side: PopoverSide::Bottom,
                    align: PopoverAlign::Start,
                    offset: NonNegative::ZERO,
                    match_width: false,
                    navigation: PopoverNavigation::Menu,
                    initial_focus: PopoverInitialFocus::First,
                })
                .into(),
                style: sized(100.0, 80.0).into(),
                ..Props::default()
            },
        ),
        view(
            ITEM,
            Props {
                focusable: true,
                ..pressable(sized(100.0, 20.0))
            },
        ),
        append(MENU, ITEM),
        append(0, MENU),
    ])?;
    harness.cx.run_until_parked();
    Ok(())
}

#[test]
fn edit_menu_targets_the_text_selection_without_a_focused_input() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app)?;
    assert_eq!(harness.available(), NONE);
    harness.choose(Copy);
    harness.choose(SelectAll);
    assert!(harness.selection().is_none());
    assert_eq!(harness.clipboard().as_deref(), Some(SENTINEL));
    harness.click_owner()?;
    assert_eq!(harness.available(), SELECT_ALL_ONLY);
    let range = harness.select_partial()?;
    assert_eq!(harness.available(), COPY_AND_SELECT_ALL);
    harness.choose(Copy);
    assert_eq!(harness.clipboard().as_deref(), Some(content(&range)?));
    // Items without a listener do nothing, as a disabled item would.
    harness.set_clipboard(SENTINEL);
    harness.choose(Cut);
    harness.choose(Paste);
    harness.choose(Undo);
    harness.choose(Redo);
    assert_eq!(harness.clipboard().as_deref(), Some(SENTINEL));
    assert_eq!(harness.selection().map(|(_, range, _)| range), Some(range));
    harness.choose(SelectAll);
    assert_eq!(
        harness.selection().map(|(_, range, _)| range),
        Some(0..CONTENT.len())
    );
    // Menu items are not keys: no key events, and nothing else, reaches JS.
    assert!(harness.events.borrow().is_empty());
    Ok(())
}

#[test]
fn an_alert_sheet_withdraws_the_text_selection_items() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app)?;
    let range = harness.select_partial()?;
    let gate = harness
        .cx
        .update(|_, cx| harness.entity.read(cx).alert_open.clone());
    let redraw = |harness: &mut Harness| {
        harness.cx.update(|window, _| window.refresh());
        harness.cx.run_until_parked();
    };
    gate.set(true);
    redraw(&mut harness);
    assert_eq!(harness.available(), NONE);
    gate.set(false);
    redraw(&mut harness);
    assert_eq!(harness.available(), COPY_AND_SELECT_ALL);
    // A listener from a frame drawn before the sheet opened re-checks the gate.
    gate.set(true);
    harness.choose(Copy);
    harness.choose(SelectAll);
    assert_eq!(harness.clipboard().as_deref(), Some(SENTINEL));
    assert_eq!(harness.selection().map(|(_, range, _)| range), Some(range));
    Ok(())
}

#[test]
fn a_press_in_a_popover_box_clears_the_drawn_selection_in_the_next_frame() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app)?;
    harness.select_partial()?;
    open_menu(&mut harness)?;
    let drawn = |harness: &mut Harness| {
        harness.cx.update(|_, cx| {
            harness
                .entity
                .read(cx)
                .renderer
                .painted_lines(id(OWNER))
                .and_then(|lines| lines.selection)
                .map_or(0, |selection| selection.rects.len())
        })
    };
    assert!(drawn(&mut harness) > 0);
    let menu = harness.painted(MENU)?;
    // Below the item, inside the box: the popover consumes the press.
    harness.down(point(menu.left() + px(10.0), menu.bottom() - px(10.0)), 1);
    assert!(harness.selection().is_none());
    // No explicit refresh: the frame the press caused no longer draws the selection.
    assert_eq!(drawn(&mut harness), 0);
    Ok(())
}

#[test]
fn valid_text_gesture_takes_responder_from_input_for_keys_and_edit_copy() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app)?;
    harness.key("tab")?;
    harness.key("tab")?;
    assert_eq!(harness.focused_input(), Some(id(INPUT)));
    harness.key("cmd-a")?;
    harness.events.borrow_mut().clear();
    let range = harness.select_partial()?;
    assert_eq!(harness.focused_input(), None);
    assert_eq!(
        harness
            .events
            .borrow()
            .iter()
            .filter(|event| event.kind == EventKind::Blur)
            .map(|event| event.node)
            .collect::<Vec<_>>(),
        vec![id(INPUT)]
    );
    assert_eq!(harness.available(), COPY_AND_SELECT_ALL);
    assert!(harness.key("cmd-c")?);
    assert_eq!(harness.clipboard().as_deref(), Some(content(&range)?));
    harness.set_clipboard(SENTINEL);
    harness.choose(Copy);
    assert_eq!(harness.clipboard().as_deref(), Some(content(&range)?));
    Ok(())
}

#[test]
fn nonselectable_text_gesture_does_not_take_responder_from_input() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app)?;
    harness.key("tab")?;
    harness.key("tab")?;
    harness.commit(vec![Op::Patch {
        id: id(OWNER),
        props: tansy_core::PropsPatch {
            selectable: tansy_core::Patch::Set(false),
            ..Default::default()
        },
    }])?;
    harness.events.borrow_mut().clear();
    harness.click_owner()?;
    assert_eq!(harness.focused_input(), Some(id(INPUT)));
    assert!(
        !harness
            .events
            .borrow()
            .iter()
            .any(|event| event.kind == EventKind::Blur)
    );
    Ok(())
}

#[test]
fn selectable_text_keeps_its_eligible_ancestor_as_responder() -> TestResult {
    const WRAPPER: u64 = 80_000;
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app)?;
    harness.commit(vec![
        view(
            WRAPPER,
            Props {
                focusable: true,
                ..Props::default()
            },
        ),
        append(0, WRAPPER),
        Op::Remove {
            parent: id(0),
            child: id(OWNER),
        },
        append(WRAPPER, OWNER),
    ])?;
    harness.key("tab")?;
    harness.key("tab")?;
    assert_eq!(harness.focused_input(), Some(id(INPUT)));
    harness.events.borrow_mut().clear();
    harness.select_partial()?;
    let changes: Vec<_> = harness
        .events
        .borrow()
        .iter()
        .filter(|event| matches!(event.kind, EventKind::Focus | EventKind::Blur))
        .cloned()
        .collect();
    assert_eq!(
        changes,
        vec![
            Event {
                node: id(INPUT),
                kind: EventKind::Blur
            },
            Event {
                node: id(WRAPPER),
                kind: EventKind::Focus
            }
        ]
    );
    Ok(())
}

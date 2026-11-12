//! Context-menu input through the production element: secondary and Control + primary
//! press-down, target resolution, blocking layers and the `ShowContextMenu` action.
use super::{fixtures::*, *};
use crate::retained::a11y::AccessibilityAction;
use gpui::VisualTestContext;
use tansy_core::{
    Edges, Finite, Layer, ModalLayer, Patch, PopoverAlign, PopoverAnchor, PopoverLayer,
    PopoverNavigation, PopoverSide, PropsPatch, TextInputProps, WindowPoint,
};

const PAGE: u64 = 65_536;
const INNER: u64 = 65_537;
const LAYER: u64 = 65_539;
const ITEM: u64 = 65_540;

struct Window {
    entity: gpui::Entity<Surface>,
    cx: VisualTestContext,
    events: Rc<RefCell<Vec<Event>>>,
}

impl Window {
    fn open(ops: Vec<Op>) -> Result<Self, Box<dyn Error>> {
        let events = Rc::new(RefCell::new(Vec::new()));
        let recorded = events.clone();
        let mut app = TestAppContext::single();
        let (entity, cx) = app.add_window_view(move |window, cx| {
            surface(
                Rc::new(move |event| recorded.borrow_mut().push(event)),
                window,
                cx,
            )
        });
        let mut window = Self {
            entity,
            cx: cx.clone(),
            events,
        };
        window.commit(ops)?;
        Ok(window)
    }

    fn commit(&mut self, ops: Vec<Op>) -> Result<(), tansy_core::ApplyError> {
        commit(&mut self.cx, &self.entity, ops)?;
        self.events.borrow_mut().clear();
        Ok(())
    }

    fn take(&self) -> Vec<Event> {
        std::mem::take(&mut *self.events.borrow_mut())
    }

    fn down(&mut self, (x, y): (f32, f32), button: MouseButton, modifiers: Modifiers) {
        self.cx
            .simulate_mouse_down(point(px(x), px(y)), button, modifiers);
    }

    fn up(&mut self, (x, y): (f32, f32), button: MouseButton, modifiers: Modifiers) {
        self.cx
            .simulate_mouse_up(point(px(x), px(y)), button, modifiers);
    }

    /// A full right-click: press-down and release with the secondary button.
    fn right_click(&mut self, at: (f32, f32)) -> Vec<Event> {
        self.down(at, MouseButton::Right, Modifiers::default());
        self.up(at, MouseButton::Right, Modifiers::default());
        self.take()
    }

    fn focus_target(&mut self) -> Option<NodeId> {
        self.cx
            .update(|_, cx| self.entity.read(cx).renderer.focus_target())
    }

    fn pressed(&mut self) -> Vec<NodeId> {
        self.cx
            .update(|_, cx| self.entity.read(cx).renderer.pressed())
    }

    fn hovered(&mut self) -> Vec<NodeId> {
        self.cx
            .update(|_, cx| self.entity.read(cx).renderer.hovered())
    }

    fn painted(&mut self, node: u64) -> Result<Bounds<gpui::Pixels>, Box<dyn Error>> {
        painted(&mut self.cx, &self.entity, id(node))
            .ok_or_else(|| format!("{node} was not painted").into())
    }

    fn action(&mut self, node: u64) -> Vec<Event> {
        let entity = self.entity.downgrade();
        self.cx.update(|window, cx| {
            crate::application::accessibility_action(
                &entity,
                id(node),
                AccessibilityAction::ShowContextMenu,
                window,
                cx,
            );
        });
        self.take()
    }
}

fn finite(value: f64) -> Finite {
    Finite::new(value).unwrap_or_else(|error| unreachable!("fixture coordinate: {error}"))
}

fn context_menu(node: u64, x: f64, y: f64) -> Event {
    Event {
        node: id(node),
        kind: EventKind::ContextMenu(WindowPoint {
            x: finite(x),
            y: finite(y),
        }),
    }
}

/// A `width` x `height` View that declares `context_menu`, plus `extra`.
fn interested(width: f64, height: f64, extra: Props) -> Props {
    Props {
        context_menu: true,
        style: sized(width, height).into(),
        ..extra
    }
}

/// Press, focus and a pressed overlay, so any press or focus change is observable.
fn control() -> Props {
    Props {
        press: true,
        focusable: true,
        pressed_style: Style {
            background: Some(tansy_core::Color::from([255, 0, 0, 255])),
            ..Style::default()
        }
        .into(),
        ..Props::default()
    }
}

/// A 300x300 page padded by 10 points, holding a 100x50 `INNER` at window (10, 10).
fn padded_page(page: Props, inner: Props) -> Vec<Op> {
    let ten = finite(10.0);
    let padding = NonNegative::new(10.0).unwrap_or_else(|error| unreachable!("{error}"));
    let mut page_style = sized(300.0, 300.0);
    page_style.padding = Some(Edges {
        top: padding,
        right: padding,
        bottom: padding,
        left: padding,
    });
    // Keeps the page's own origin away from the window's, so the reported point is
    // in window coordinates rather than local ones.
    page_style.margin = Some(Edges {
        top: ten,
        right: ten,
        bottom: ten,
        left: ten,
    });
    vec![
        view(
            PAGE,
            Props {
                style: page_style.into(),
                ..page
            },
        ),
        view(
            INNER,
            Props {
                style: sized(100.0, 50.0).into(),
                ..inner
            },
        ),
        append(PAGE, INNER),
        append(0, PAGE),
    ]
}

#[test]
fn right_click_posts_one_event_in_window_coordinates_without_press_or_focus() -> TestResult {
    let mut window = Window::open(padded_page(
        Props::default(),
        Props {
            context_menu: true,
            ..control()
        },
    ))?;
    assert_eq!(window.painted(INNER)?.origin, point(px(20.0), px(20.0)));
    window.down((30.5, 40.25), MouseButton::Right, Modifiers::default());
    assert_eq!(window.take(), [context_menu(INNER, 30.5, 40.25)]);
    assert!(window.pressed().is_empty());
    assert_eq!(window.focus_target(), None);
    window.up((30.5, 40.25), MouseButton::Right, Modifiers::default());
    assert!(window.take().is_empty());
    // Outside every interested node nothing is posted, as before context menus.
    assert!(window.right_click((250.0, 250.0)).is_empty());
    Ok(())
}

#[test]
fn control_click_posts_context_menu_and_never_presses() -> TestResult {
    let mut window = Window::open(padded_page(
        Props::default(),
        Props {
            context_menu: true,
            ..control()
        },
    ))?;
    window.down((25.0, 30.0), MouseButton::Left, Modifiers::control());
    assert_eq!(window.take(), [context_menu(INNER, 25.0, 30.0)]);
    assert!(window.pressed().is_empty());
    assert_eq!(window.focus_target(), None);
    window.up((25.0, 30.0), MouseButton::Left, Modifiers::control());
    assert!(window.take().is_empty());
    // Without interest a Control-click does nothing at all, where it used to press.
    window.commit(vec![Op::Patch {
        id: id(INNER),
        props: PropsPatch {
            context_menu: Patch::Reset,
            ..PropsPatch::default()
        },
    }])?;
    window.down((25.0, 30.0), MouseButton::Left, Modifiers::control());
    window.up((25.0, 30.0), MouseButton::Left, Modifiers::control());
    assert!(window.take().is_empty());
    assert_eq!(window.focus_target(), None);
    // An ordinary click still focuses and presses.
    window
        .cx
        .simulate_click(point(px(25.0), px(30.0)), Modifiers::default());
    assert_eq!(
        window.take(),
        [
            Event {
                node: id(INNER),
                kind: EventKind::Focus
            },
            Event {
                node: id(INNER),
                kind: EventKind::Press
            }
        ]
    );
    Ok(())
}

#[test]
fn nested_interest_resolves_to_the_innermost_node() -> TestResult {
    let mut window = Window::open(padded_page(
        Props {
            context_menu: true,
            ..Props::default()
        },
        Props {
            context_menu: true,
            ..Props::default()
        },
    ))?;
    assert_eq!(
        window.right_click((30.0, 30.0)),
        [context_menu(INNER, 30.0, 30.0)]
    );
    assert_eq!(
        window.right_click((200.0, 200.0)),
        [context_menu(PAGE, 200.0, 200.0)]
    );
    Ok(())
}

#[test]
fn uninterested_regions_pass_through_and_an_occluder_stops_the_walk() -> TestResult {
    // The pressable, focusable child has a region of its own but no interest.
    let mut window = Window::open(padded_page(
        Props {
            context_menu: true,
            ..Props::default()
        },
        control(),
    ))?;
    assert_eq!(
        window.right_click((30.0, 30.0)),
        [context_menu(PAGE, 30.0, 30.0)]
    );
    assert!(window.pressed().is_empty());
    assert_eq!(window.focus_target(), None);
    // An open modal occludes the page; inside it an interested node takes the event.
    window.commit(vec![
        view(
            LAYER,
            Props {
                layer: Some(Box::new(Layer::Modal(ModalLayer::default()))),
                ..Props::default()
            },
        ),
        view(ITEM, interested(40.0, 40.0, Props::default())),
        append(LAYER, ITEM),
        append(0, LAYER),
    ])?;
    assert_eq!(window.painted(ITEM)?.origin, point(px(0.0), px(0.0)));
    assert_eq!(
        window.right_click((20.0, 20.0)),
        [context_menu(ITEM, 20.0, 20.0)]
    );
    assert!(window.right_click((200.0, 200.0)).is_empty());
    Ok(())
}

fn popover(anchor: PopoverAnchor) -> Props {
    Props {
        layer: Some(Box::new(Layer::Popover(PopoverLayer {
            anchor,
            side: PopoverSide::Bottom,
            align: PopoverAlign::Start,
            offset: NonNegative::ZERO,
            match_width: false,
            navigation: PopoverNavigation::Tab,
            initial_focus: tansy_core::PopoverInitialFocus::First,
        }))),
        style: sized(100.0, 80.0).into(),
        ..Props::default()
    }
}

#[test]
fn an_open_popover_closes_on_an_outside_right_click_and_routes_inside_ones() -> TestResult {
    let mut window = Window::open(vec![
        view(PAGE, interested(640.0, 480.0, Props::default())),
        append(0, PAGE),
        view(
            LAYER,
            popover(PopoverAnchor::Point([finite(20.0), finite(20.0)])),
        ),
        view(ITEM, interested(100.0, 20.0, Props::default())),
        append(LAYER, ITEM),
        append(0, LAYER),
    ])?;
    assert_eq!(window.painted(ITEM)?.origin, point(px(20.0), px(20.0)));
    let closed = [Event {
        node: id(LAYER),
        kind: EventKind::RequestClose,
    }];
    assert_eq!(window.right_click((400.0, 400.0)), closed);
    window.down((400.0, 400.0), MouseButton::Left, Modifiers::control());
    window.up((400.0, 400.0), MouseButton::Left, Modifiers::control());
    assert_eq!(window.take(), closed);
    assert_eq!(
        window.right_click((30.0, 25.0)),
        [context_menu(ITEM, 30.0, 25.0)]
    );
    // Menu padding below the item consumes the press without reaching the page.
    assert!(window.right_click((30.0, 70.0)).is_empty());
    Ok(())
}

#[test]
fn an_interested_span_wins_and_other_text_falls_through_to_the_view() -> TestResult {
    const PARAGRAPH: u64 = 65_537;
    const SPAN: u64 = 65_539;
    let font = NonNegative::new(50.0)?;
    let mut window = Window::open(vec![
        view(
            PAGE,
            Props {
                context_menu: true,
                style: Style {
                    font_size: Some(font),
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            },
        ),
        text(PARAGRAPH, Props::default()),
        raw(65_538, "é"),
        text(
            SPAN,
            Props {
                context_menu: true,
                ..Props::default()
            },
        ),
        raw(65_540, "猫"),
        append(SPAN, 65_540),
        append(PARAGRAPH, 65_538),
        append(PARAGRAPH, SPAN),
        append(PAGE, PARAGRAPH),
        append(0, PAGE),
    ])?;
    // The test shaper advances each BMP glyph by 0.6 em, as the press span test uses.
    assert_eq!(
        window.right_click((12.0, 8.0)),
        [context_menu(SPAN, 12.0, 8.0)]
    );
    assert_eq!(
        window.right_click((2.0, 8.0)),
        [context_menu(PAGE, 2.0, 8.0)]
    );
    // The paragraph's own interest comes after its interested span.
    window.commit(vec![Op::Patch {
        id: id(PARAGRAPH),
        props: PropsPatch {
            context_menu: Patch::Set(true),
            ..PropsPatch::default()
        },
    }])?;
    assert_eq!(
        window.right_click((2.0, 8.0)),
        [context_menu(PARAGRAPH, 2.0, 8.0)]
    );
    assert_eq!(
        window.right_click((12.0, 8.0)),
        [context_menu(SPAN, 12.0, 8.0)]
    );
    Ok(())
}

#[test]
fn context_presses_on_a_text_input_keep_its_caret_selection_and_focus() -> TestResult {
    let mut input = TextInputProps::default();
    *input.props.style = sized(200.0, 30.0);
    input.default_value = "hello world".into();
    let mut window = Window::open(vec![
        view(PAGE, interested(300.0, 100.0, Props::default())),
        Op::Create {
            id: id(INNER),
            kind: Kind::TextInput(Box::new(input)),
        },
        append(PAGE, INNER),
        append(0, PAGE),
    ])?;
    let selection = |window: &mut Window| {
        window.cx.update(|_, cx| {
            window
                .entity
                .read(cx)
                .tree
                .edit_state(id(INNER))
                .map(tansy_core::editing::EditState::selection)
        })
    };
    // Focus the field with a click at its start: caret at offset 0.
    window
        .cx
        .simulate_click(point(px(1.0), px(15.0)), Modifiers::default());
    window.take();
    assert_eq!(window.focus_target(), Some(id(INNER)));
    let before = selection(&mut window);
    assert!(before.is_some());
    // The field has no interest; the request reaches the View around it.
    assert_eq!(
        window.right_click((150.0, 15.0)),
        [context_menu(PAGE, 150.0, 15.0)]
    );
    window.down((150.0, 15.0), MouseButton::Left, Modifiers::control());
    window.cx.simulate_mouse_move(
        point(px(190.0), px(15.0)),
        Some(MouseButton::Left),
        Modifiers::control(),
    );
    window.up((190.0, 15.0), MouseButton::Left, Modifiers::control());
    assert_eq!(window.take(), [context_menu(PAGE, 150.0, 15.0)]);
    assert_eq!(selection(&mut window), before);
    assert_eq!(window.focus_target(), Some(id(INNER)));
    Ok(())
}

#[test]
fn show_context_menu_posts_at_the_painted_bottom_left_and_ignores_stale_targets() -> TestResult {
    let mut window = Window::open(padded_page(
        Props::default(),
        Props {
            context_menu: true,
            ..Props::default()
        },
    ))?;
    let bounds = window.painted(INNER)?;
    assert_eq!(
        bounds,
        Bounds::new(point(px(20.0), px(20.0)), size(px(100.0), px(50.0)))
    );
    assert_eq!(window.action(INNER), [context_menu(INNER, 20.0, 70.0)]);
    // No interest on the target itself: the page View declares none.
    assert!(window.action(PAGE).is_empty());
    // Behind a topmost modal the target is outside the focus scope.
    window.commit(vec![
        view(
            LAYER,
            Props {
                layer: Some(Box::new(Layer::Modal(ModalLayer::default()))),
                ..Props::default()
            },
        ),
        append(0, LAYER),
    ])?;
    assert!(window.action(INNER).is_empty());
    window.commit(vec![
        Op::Remove {
            parent: id(0),
            child: id(LAYER),
        },
        Op::Destroy { id: id(LAYER) },
    ])?;
    assert_eq!(window.action(INNER), [context_menu(INNER, 20.0, 70.0)]);
    // Interest withdrawn, then the node hidden, then destroyed: each is a no-op.
    window.commit(vec![Op::Patch {
        id: id(INNER),
        props: PropsPatch {
            context_menu: Patch::Reset,
            ..PropsPatch::default()
        },
    }])?;
    assert!(window.action(INNER).is_empty());
    window.commit(vec![Op::Patch {
        id: id(INNER),
        props: PropsPatch {
            context_menu: Patch::Set(true),
            hidden: Patch::Set(true),
            ..PropsPatch::default()
        },
    }])?;
    assert!(window.action(INNER).is_empty());
    window.commit(vec![
        Op::Remove {
            parent: id(PAGE),
            child: id(INNER),
        },
        Op::Destroy { id: id(INNER) },
    ])?;
    assert!(window.action(INNER).is_empty());
    Ok(())
}

#[test]
fn a_context_menu_only_view_blocks_hover_and_cursor_below() -> TestResult {
    let pointer = Props {
        press: true,
        hover_style: Style {
            cursor: Some(tansy_core::Cursor::Pointer),
            ..Style::default()
        }
        .into(),
        style: sized(200.0, 200.0).into(),
        ..Props::default()
    };
    let lift = finite(-200.0);
    let zero = finite(0.0);
    let mut cover = sized(100.0, 100.0);
    // Pulled up over the earlier sibling, so it paints on top of it.
    cover.margin = Some(Edges {
        top: lift,
        right: zero,
        bottom: zero,
        left: zero,
    });
    let mut window = Window::open(vec![
        view(PAGE, pointer),
        append(0, PAGE),
        view(
            INNER,
            Props {
                context_menu: true,
                style: cover.into(),
                ..Props::default()
            },
        ),
        append(0, INNER),
    ])?;
    assert_eq!(window.painted(INNER)?.origin, point(px(0.0), px(0.0)));
    window
        .cx
        .simulate_mouse_move(point(px(50.0), px(50.0)), None, Modifiers::default());
    assert_eq!(window.hovered(), [id(0), id(INNER)]);
    let cursor = window
        .cx
        .update(|_, cx| window.entity.read(cx).renderer.cursor());
    assert_eq!(cursor, tansy_core::Cursor::Default);
    window
        .cx
        .simulate_mouse_move(point(px(150.0), px(150.0)), None, Modifiers::default());
    assert_eq!(window.hovered(), [id(0), id(PAGE)]);
    Ok(())
}

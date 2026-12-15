//! The platform text handler of a focused input: whether a held letter may open the
//! system's accent popup, and that everything else is the inner handler's answer.
use crate::retained::text_handler::TextHandler;
use crate::tests::support::TestWindow;
use crate::tests::{fixtures::*, id};
use dekto_core::{Kind, NodeId, Op, Patch, Props, PropsPatch, TextInputPatch, TextInputProps};
use gpui::{
    App, Bounds, ClipboardItem, InputHandler, Pixels, Point, TestAppContext,
    TextInputConfiguration, UTF16Selection, Window, point, px, size,
};
use std::{cell::RefCell, ops::Range, rc::Rc};

const SECRET: u64 = 65_700;
const PLAIN: u64 = 65_701;

fn answer() -> Bounds<Pixels> {
    Bounds::new(point(px(1.0), px(2.0)), size(px(3.0), px(4.0)))
}

fn configuration() -> TextInputConfiguration {
    TextInputConfiguration {
        autocorrect: true,
        ..TextInputConfiguration::default()
    }
}

/// Records each call with its arguments and answers it unlike the trait's default body.
struct Inner(Rc<RefCell<Vec<String>>>);

impl Inner {
    fn saw(&self, call: String) {
        self.0.borrow_mut().push(call);
    }
}

impl InputHandler for Inner {
    fn selected_text_range(
        &mut self,
        ignore_disabled: bool,
        _: &mut Window,
        _: &mut App,
    ) -> Option<UTF16Selection> {
        self.saw(format!("selected {ignore_disabled}"));
        Some(UTF16Selection {
            range: 1..2,
            reversed: true,
        })
    }

    fn marked_text_range(&mut self, _: &mut Window, _: &mut App) -> Option<Range<usize>> {
        self.saw("marked".into());
        Some(2..3)
    }

    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<String> {
        self.saw(format!("text {range:?}"));
        *adjusted = Some(3..4);
        Some("text".into())
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        _: &mut App,
    ) {
        self.saw(format!("replace {range:?} {text}"));
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        _: &mut App,
    ) {
        self.saw(format!("mark {range:?} {text} {selected:?}"));
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut App) {
        self.saw("unmark".into());
    }

    fn paste(&mut self, item: ClipboardItem, _: &mut Window, _: &mut App) {
        self.saw(format!("paste {:?}", item.text()));
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<Bounds<Pixels>> {
        self.saw(format!("bounds {range:?}"));
        Some(answer())
    }

    fn selection_bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        _: &mut App,
    ) -> Vec<Bounds<Pixels>> {
        self.saw(format!("selection bounds {range:?}"));
        vec![answer()]
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<usize> {
        self.saw(format!("character {point:?}"));
        Some(5)
    }

    fn set_selected_text_range(&mut self, range: Range<usize>, _: &mut Window, _: &mut App) {
        self.saw(format!("select {range:?}"));
    }

    fn element_bounds(&mut self, _: &mut Window, _: &mut App) -> Option<Bounds<Pixels>> {
        Some(answer())
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut App) -> Option<usize> {
        Some(6)
    }

    fn accepts_text_input(&mut self, _: &mut Window, _: &mut App) -> bool {
        false
    }

    fn text_input_editable_range(&mut self, _: &mut Window, _: &mut App) -> Option<Range<usize>> {
        Some(7..8)
    }

    fn prefers_ime_for_printable_keys(&mut self, _: &mut Window, _: &mut App) -> bool {
        true
    }

    fn text_input_configuration(&mut self, _: &mut Window, _: &mut App) -> TextInputConfiguration {
        configuration()
    }
}

#[gpui::test]
fn every_other_question_is_the_inner_handler_s(app: &mut TestAppContext) {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let mut handler = TextHandler {
        inner: Inner(calls.clone()),
        press_and_hold: false,
    };
    assert!(!handler.apple_press_and_hold_enabled());
    let mut window = TestWindow::open(app);
    window.cx.update(|window, cx| {
        let selected = handler.selected_text_range(true, window, cx).unwrap();
        assert_eq!((selected.range, selected.reversed), (1..2, true));
        assert_eq!(handler.marked_text_range(window, cx), Some(2..3));
        let mut adjusted = None;
        let text = handler.text_for_range(10..11, &mut adjusted, window, cx);
        assert_eq!((text.as_deref(), adjusted), (Some("text"), Some(3..4)));
        handler.replace_text_in_range(Some(12..13), "a", window, cx);
        handler.replace_and_mark_text_in_range(Some(14..15), "b", Some(16..17), window, cx);
        handler.unmark_text(window, cx);
        handler.paste(ClipboardItem::new_string("c".into()), window, cx);
        assert_eq!(handler.bounds_for_range(18..19, window, cx), Some(answer()));
        assert_eq!(
            handler.selection_bounds_for_range(20..21, window, cx),
            [answer()]
        );
        let at = point(px(22.0), px(23.0));
        assert_eq!(handler.character_index_for_point(at, window, cx), Some(5));
        handler.set_selected_text_range(24..25, window, cx);
        assert_eq!(handler.element_bounds(window, cx), Some(answer()));
        assert_eq!(handler.text_length_utf16(window, cx), Some(6));
        assert!(!handler.accepts_text_input(window, cx));
        assert_eq!(handler.text_input_editable_range(window, cx), Some(7..8));
        assert!(handler.prefers_ime_for_printable_keys(window, cx));
        assert_eq!(
            handler.text_input_configuration(window, cx),
            configuration()
        );
    });
    assert_eq!(
        *calls.borrow(),
        [
            "selected true",
            "marked",
            "text 10..11",
            "replace Some(12..13) a",
            "mark Some(14..15) b Some(16..17)",
            "unmark",
            "paste Some(\"c\")",
            "bounds 18..19",
            "selection bounds 20..21",
            "character Point { x: 22px, y: 23px }",
            "select 24..25",
        ]
    );
}

/// Whether the handler the focused input registers lets a held letter open the popup.
fn press_and_hold(window: &mut TestWindow) -> bool {
    let surface = window.entity.clone();
    let text = window.read_with(|surface, cx| {
        surface
            .renderer
            .platform_text(surface.tree(cx), Bounds::default())
    });
    TextHandler::of_surface(text.expect("an input has focus"), surface)
        .apple_press_and_hold_enabled()
}

/// The system's accent popup shows the letter a person holds.
#[gpui::test]
fn only_a_secure_field_turns_the_accent_popup_off(app: &mut TestAppContext) {
    let props = || Props {
        focusable: true.into(),
        ..Props::default()
    };
    let secure = |secure| {
        patch(
            SECRET,
            PropsPatch {
                input: Some(Box::new(TextInputPatch {
                    secure: Patch::Set(secure),
                    ..TextInputPatch::default()
                })),
                ..PropsPatch::default()
            },
        )
    };
    let input = |node: NodeId, kind| Op::Create { id: node, kind };
    let mut window = TestWindow::new(
        app,
        vec![
            input(id(SECRET), secure_input("", props())),
            append(0, SECRET),
            input(
                id(PLAIN),
                Kind::TextInput(Box::new(TextInputProps {
                    props: props(),
                    ..TextInputProps::default()
                })),
            ),
            append(0, PLAIN),
            focus(SECRET, true),
        ],
    )
    .unwrap();
    assert!(!press_and_hold(&mut window));
    window.commit(vec![secure(false)]).unwrap();
    assert!(press_and_hold(&mut window));
    window.commit(vec![secure(true)]).unwrap();
    assert!(!press_and_hold(&mut window));
    window.commit(vec![focus(PLAIN, true)]).unwrap();
    assert!(press_and_hold(&mut window));
}

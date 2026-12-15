//! Focus requests in the commit that opens or closes a modal, sheet or popover: the
//! layer's own choice gives way before any event is posted, and the layer still returns
//! focus to where it was when it opened.
use super::*;

/// The layer of a test, over [`controls`].
const LAYER: u64 = 65_640;
/// The layer's first focusable element, which it focuses itself.
const FIRST: u64 = 65_641;
/// A later element, which the app asks for.
const WANTED: u64 = 65_642;
const UPPER: u64 = 65_650;
const UPPER_CHILD: u64 = 65_651;

/// Opens `layer` holding a control and then a text field.
fn open(layer: Props) -> Vec<Op> {
    vec![
        view(LAYER, layer),
        view(FIRST, control()),
        append(LAYER, FIRST),
        field(WANTED),
        append(LAYER, WANTED),
        append(0, LAYER),
    ]
}

fn close() -> Vec<Op> {
    vec![remove(0, LAYER)]
}

fn layers() -> [(&'static str, Props); 4] {
    [
        ("modal", modal(true)),
        ("sheet", sheet(true)),
        ("popover", popover(A, PopoverNavigation::Tab)),
        ("menu", popover(A, PopoverNavigation::Menu)),
    ]
}

#[gpui::test]
fn a_request_in_the_opening_commit_replaces_the_layer_s_choice(app: &mut TestAppContext) {
    for (name, layer) in layers() {
        let mut window = focused_on(app, A);
        // `autoFocus` queues its op when the element is created, before it is attached.
        let mut ops = open(layer);
        ops.insert(4, focus(WANTED, true));
        window.commit(ops).unwrap();
        assert_eq!(window.focus_target(), Some(id(WANTED)), "{name}");
        assert_eq!(
            window.focus_and_closes(),
            ["blur:65600", "focus:65642"],
            "{name}: one pair, and the layer's own choice is never reported"
        );
        // The layer remembers the element that had focus before it opened.
        window.commit(close()).unwrap();
        assert_eq!(window.focus_target(), Some(id(A)), "{name}");
        assert_eq!(
            window.focus_and_closes(),
            ["blur:65642", "focus:65600"],
            "{name}"
        );
    }
}

#[gpui::test]
fn a_refused_request_leaves_the_layer_s_choice(app: &mut TestAppContext) {
    for (name, layer) in layers() {
        let mut window = focused_on(app, A);
        window.commit(open(layer.clone())).unwrap();
        let alone = (window.focus_target(), window.focus_and_closes());
        assert_ne!(alone.0, Some(id(A)), "{name}");

        // B is behind the layer, and nothing the layer would pick is blurred.
        let mut window = focused_on(app, A);
        let mut ops = open(layer);
        ops.extend([focus(B, true), focus(A, false)]);
        window.commit(ops).unwrap();
        let refused = (window.focus_target(), window.focus_and_closes());
        assert_eq!(refused, alone, "{name}");
    }
}

#[gpui::test]
fn a_target_behind_an_open_layer_is_ignored(app: &mut TestAppContext) {
    for (name, layer) in layers() {
        let mut window = focused_on(app, A);
        window.commit(open(layer)).unwrap();
        let inside = window.focus_target();
        window.take_events();
        window.commit(vec![focus(B, true)]).unwrap();
        window.commit(vec![focus(A, false)]).unwrap();
        assert_eq!(window.focus_target(), inside, "{name}");
        assert_eq!(window.focus_and_closes(), NONE, "{name}");
        // Inside it, a request moves focus as anywhere else.
        window.commit(vec![focus(WANTED, true)]).unwrap();
        assert_eq!(window.focus_target(), Some(id(WANTED)), "{name}");
        window.commit(vec![focus(WANTED, false)]).unwrap();
        assert_eq!(window.focus_target(), None, "{name}");
    }
}

#[gpui::test]
fn a_blur_of_the_layer_s_choice_opens_it_without_focus(app: &mut TestAppContext) {
    let mut window = focused_on(app, A);
    let mut ops = open(modal(true));
    ops.push(focus(FIRST, false));
    window.commit(ops).unwrap();
    assert_eq!(window.focus_target(), None);
    assert_eq!(window.focus_and_closes(), ["blur:65600"]);
    window.commit(close()).unwrap();
    assert_eq!(window.focus_target(), Some(id(A)));
}

#[gpui::test]
fn a_layer_that_is_closing_takes_no_focus(app: &mut TestAppContext) {
    let fading = |open| {
        Layer::Modal(dekto_core::ModalLayer {
            animation: dekto_core::LayerAnimation::Fade,
            open,
        })
    };
    let sliding = |open| Layer::Sheet(dekto_core::SheetLayer { open });
    for (name, opened, closed) in [
        ("modal", fading(true), fading(false)),
        ("sheet", sliding(true), sliding(false)),
    ] {
        let mut window = focused_on(app, A);
        let layer = Props {
            view: opened.into(),
            ..styled(sized(200.0, 100.0))
        };
        window.commit(open(layer)).unwrap();
        window.advance(1_000);
        window.take_events();
        // In the commit that closes it, and while it animates away.
        let close = patch(
            LAYER,
            PropsPatch {
                view: Patch::Set(closed).into(),
                ..PropsPatch::default()
            },
        );
        window.commit(vec![focus(WANTED, true), close]).unwrap();
        assert_eq!(window.focus_target(), Some(id(A)), "{name}");
        assert_eq!(
            window.focus_and_closes(),
            ["blur:65641", "focus:65600"],
            "{name}"
        );
        window.commit(vec![focus(WANTED, true)]).unwrap();
        assert_eq!(window.focus_target(), Some(id(A)), "{name}");
        assert_eq!(window.focus_and_closes(), NONE, "{name}");
    }
}

#[gpui::test]
fn a_request_in_the_closing_commit_replaces_the_returned_focus(app: &mut TestAppContext) {
    let mut window = focused_on(app, A);
    window.commit(open(modal(true))).unwrap();
    window.take_events();
    window
        .commit(vec![remove(0, LAYER), focus(C, true)])
        .unwrap();
    assert_eq!(window.focus_target(), Some(id(C)));
    assert_eq!(window.focus_and_closes(), ["blur:65641", "focus:65602"]);
}

/// Two layers opened in one commit, each asking for its own element: only the upper
/// one's can take focus, though the lower one's request comes last.
#[gpui::test]
fn stacked_layers_opened_at_once_focus_the_upper_request(app: &mut TestAppContext) {
    let mut window = focused_on(app, A);
    let mut ops = open(modal(true));
    ops.extend([
        view(UPPER, modal(true)),
        view(UPPER_CHILD, control()),
        append(UPPER, UPPER_CHILD),
        append(0, UPPER),
        focus(UPPER_CHILD, true),
        focus(WANTED, true),
    ]);
    window.commit(ops).unwrap();
    assert_eq!(window.focus_target(), Some(id(UPPER_CHILD)));
    assert_eq!(window.focus_and_closes(), ["blur:65600", "focus:65651"]);
}

/// The keyboard look in a layer: the opener's, as the layer's own choice would have, and
/// a text area a sheet opens on always shows it, whoever chose it.
#[gpui::test]
fn a_requested_focus_in_a_layer_looks_as_the_layer_s_own_choice_would(app: &mut TestAppContext) {
    let ring =
        |window: &mut TestWindow| window.read(|surface| surface.renderer.focus_ring_on(id(WANTED)));
    let text_area = || Op::Create {
        id: id(WANTED),
        kind: Kind::TextInput(Box::new(TextInputProps {
            multiline: Some(
                dekto_core::Multiline::new(dekto_core::InputEnter::Newline, 1, None).unwrap(),
            ),
            props: Props {
                focusable: true.into(),
                ..styled(sized(80.0, 30.0))
            },
            ..TextInputProps::default()
        })),
    };
    for (layer, keyboard, wanted, shown) in [
        (modal(true), false, view(WANTED, control()), false),
        (modal(true), true, view(WANTED, control()), true),
        (sheet(true), false, view(WANTED, control()), false),
        (sheet(true), true, view(WANTED, control()), true),
        (modal(true), false, text_area(), false),
        (sheet(true), false, text_area(), true),
    ] {
        let case = format!("{keyboard} {wanted:?}");
        let mut window = TestWindow::new(app, controls()).unwrap();
        if keyboard {
            window.key("tab");
        } else {
            window.click((20.0, 15.0));
        }
        assert_eq!(window.focus_target(), Some(id(A)));
        let mut ops = open(layer);
        ops[3] = wanted;
        ops.push(focus(WANTED, true));
        window.commit(ops).unwrap();
        assert_eq!(window.focus_target(), Some(id(WANTED)), "{case}");
        assert_eq!(ring(&mut window), shown, "{case}");
    }
}

/// A request for the element the layer picks itself changes nothing, its look included. A
/// modal that a shortcut opens with nothing focused shows no ring on its choice, though
/// the last input was a key and any other request would show one.
#[gpui::test]
fn asking_for_the_layer_s_own_choice_changes_nothing(app: &mut TestAppContext) {
    let mut rings = Vec::new();
    for (name, layer) in layers() {
        for start in ["click", "tab", "shortcut"] {
            let mut opened = |requested: Option<NodeId>| {
                let mut window = TestWindow::new(app, controls()).unwrap();
                match start {
                    "click" => window.click((20.0, 15.0)),
                    "tab" => window.key("tab"),
                    _ => window.key("f5"),
                }
                assert_eq!(window.focus_target().is_none(), start == "shortcut");
                window.take_events();
                let mut ops = open(layer.clone());
                ops.extend(requested.map(|node| focus(node.get(), true)));
                window.commit(ops).unwrap();
                let target = window.focus_target();
                let ring = target.is_some_and(|node| {
                    window.read(|surface| surface.renderer.focus_ring_on(node))
                });
                (target, ring, window.focus_and_closes())
            };
            let alone = opened(None);
            // A menu opened by a click picks nothing here.
            if alone.0.is_some() {
                assert_eq!(opened(alone.0), alone, "{name} after a {start}");
                rings.push((name, start, alone.1));
            }
        }
    }
    assert!(rings.contains(&("modal", "tab", true)));
    assert!(rings.contains(&("modal", "shortcut", false)));
}

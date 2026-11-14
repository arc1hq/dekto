//! Keyboard reorder uses the native queue and final committed identity, without JS.
use super::*;
use tansy_core::{Batch, ItemExtent, Kind, ListAxis, ListConfig, ListExtent, Op, Props};

type TestResult = Result<(), Box<dyn std::error::Error>>;
const LIST: u64 = 65536;
const FIRST: u64 = 65537;
const MIDDLE: u64 = 65538;
const LAST: u64 = 65539;

fn id(value: u64) -> NodeId {
    NodeId::new(value).unwrap_or_else(|error| unreachable!("fixture ID: {error}"))
}

fn batch(ops: Vec<Op>) -> Batch {
    Batch {
        version: tansy_core::PROTOCOL_VERSION,
        ops,
    }
}

fn create(value: u64, kind: Kind) -> Op {
    Op::Create {
        id: id(value),
        kind,
    }
}

fn append(parent: u64, child: u64) -> Op {
    Op::Append {
        parent: id(parent),
        child: id(child),
    }
}

fn configuration(axis: ListAxis) -> Result<ListConfig, Box<dyn std::error::Error>> {
    Ok(ListConfig {
        outline: false,
        axis,
        extent: ListExtent::Fixed(ItemExtent::new(20.0)?),
        reorder: true,
        selection: None,
        windowed: false,
        overscan: None,
        row_metadata: tansy_core::ListMetadata::default(),
    })
}

fn setup(
    config: ListConfig,
    middle: Props,
) -> Result<(Tree, Renderer), Box<dyn std::error::Error>> {
    let mut tree = Tree::default();
    tree.add_root(id(0))?;
    let mut renderer = Renderer::new(&tree, id(0));
    let changes = tree.apply(batch(vec![
        create(
            LIST,
            Kind::View(Props {
                list: Some(Box::new(config)),
                ..Props::default()
            }),
        ),
        append(0, LIST),
        create(FIRST, Kind::View(member())),
        append(LIST, FIRST),
        create(MIDDLE, Kind::View(middle)),
        append(LIST, MIDDLE),
        create(LAST, Kind::View(member())),
        append(LIST, LAST),
    ]))?;
    renderer.apply(&tree, &changes);
    renderer.change_focus(&tree, Some(id(MIDDLE)), true);
    renderer.focus.reveal = None;
    renderer.focus_events();
    Ok((tree, renderer))
}

fn member() -> Props {
    Props {
        focusable: true,
        ..Props::default()
    }
}

fn option_key(renderer: &mut Renderer, tree: &mut Tree, name: &str, repeat: bool) -> bool {
    let modifiers = Modifiers {
        alt: true,
        ..Modifiers::default()
    };
    let consumed = renderer.key(tree, name, modifiers, true, repeat);
    renderer.key(tree, name, modifiers, false, false);
    consumed
}

fn moves(renderer: &mut Renderer) -> Vec<tansy_core::Reorder> {
    renderer
        .focus_events()
        .into_iter()
        .filter_map(|event| match event.kind {
            EventKind::Reorder(reorder) => {
                assert_eq!(event.node, id(LIST));
                assert_eq!(reorder.input, tansy_core::ReorderInput::Keyboard);
                Some(reorder)
            }
            _ => None,
        })
        .collect()
}

#[test]
fn axes_ends_repeats_and_key_events_without_responder() -> TestResult {
    for (axis, back, forward, wrong) in [
        (ListAxis::Vertical, "up", "down", "right"),
        (ListAxis::Horizontal, "left", "right", "down"),
    ] {
        let (mut tree, mut renderer) = setup(configuration(axis)?, member())?;
        assert!(!option_key(&mut renderer, &mut tree, wrong, false));
        assert!(moves(&mut renderer).is_empty());
        assert!(option_key(&mut renderer, &mut tree, back, false));
        let events = renderer.focus_events();
        assert!(matches!(
            events.first().map(|event| &event.kind),
            Some(EventKind::KeyDown { .. })
        ));
        assert!(matches!(
            events.last().map(|event| &event.kind),
            Some(EventKind::KeyUp { .. })
        ));
        assert!(events.iter().any(|event| matches!(
            event.kind,
            EventKind::Reorder(tansy_core::Reorder { from: 1, to: 0, .. })
        )));
        for repeat in [false, true] {
            assert!(option_key(&mut renderer, &mut tree, forward, repeat));
            let posted = moves(&mut renderer);
            assert_eq!(posted.len(), 1);
            assert_eq!(
                (
                    posted.first().ok_or("missing reorder")?.from,
                    posted.first().ok_or("missing reorder")?.to
                ),
                (1, 2)
            );
        }
        for (target, key) in [(FIRST, back), (LAST, forward)] {
            renderer.change_focus(&tree, Some(id(target)), true);
            assert!(option_key(&mut renderer, &mut tree, key, false));
            assert!(moves(&mut renderer).is_empty());
        }
    }
    Ok(())
}

#[test]
fn skips_hidden_and_metadata_with_true_logical_destination() -> TestResult {
    for kind in [
        None,
        Some(tansy_core::ListRowKind::Header),
        Some(tansy_core::ListRowKind::Decoration),
    ] {
        let mut config = configuration(ListAxis::Vertical)?;
        if let Some(kind) = kind {
            config.row_metadata =
                tansy_core::ListMetadata::new(&[tansy_core::ListRowMetadata::new(
                    1, kind, false,
                )?])?;
        }
        let middle = Props {
            hidden: kind.is_none(),
            ..member()
        };
        let (mut tree, mut renderer) = setup(config, middle)?;
        for (target, key, from, to) in [(FIRST, "down", 0, 2), (LAST, "up", 2, 0)] {
            renderer.change_focus(&tree, Some(id(target)), true);
            assert!(option_key(&mut renderer, &mut tree, key, false));
            let posted = moves(&mut renderer);
            assert_eq!(posted.len(), 1);
            assert_eq!(
                (
                    posted.first().ok_or("missing reorder")?.from,
                    posted.first().ok_or("missing reorder")?.to
                ),
                (from, to)
            );
        }
        if kind.is_some() {
            renderer.change_focus(&tree, Some(id(MIDDLE)), true);
            option_key(&mut renderer, &mut tree, "down", false);
            assert!(moves(&mut renderer).is_empty());
        }
    }
    Ok(())
}

#[test]
fn disabled_list_and_editing_controls_keep_keys() -> TestResult {
    let mut config = configuration(ListAxis::Vertical)?;
    config.reorder = false;
    let (mut tree, mut renderer) = setup(config, member())?;
    assert!(!option_key(&mut renderer, &mut tree, "down", false));
    assert!(moves(&mut renderer).is_empty());
    for kind in [
        Kind::TextInput(Box::new(tansy_core::TextInputProps {
            props: member(),
            ..tansy_core::TextInputProps::default()
        })),
        Kind::Slider(Box::new(tansy_core::SliderProps {
            props: member(),
            ..tansy_core::SliderProps::default()
        })),
    ] {
        let (mut tree, mut renderer) = setup(configuration(ListAxis::Vertical)?, member())?;
        let changes = tree.apply(batch(vec![create(65540, kind), append(MIDDLE, 65540)]))?;
        renderer.apply(&tree, &changes);
        renderer.change_focus(&tree, Some(id(65540)), true);
        assert_eq!(renderer.focus.target, Some(id(65540)));
        assert!(!option_key(&mut renderer, &mut tree, "down", false));
        assert!(moves(&mut renderer).is_empty());
    }
    Ok(())
}

#[test]
fn move_keeps_descendant_focus_and_reveals_once_after_touching_commit() -> TestResult {
    let (mut tree, mut renderer) = setup(configuration(ListAxis::Vertical)?, member())?;
    let changes = tree.apply(batch(vec![
        create(65540, Kind::View(member())),
        append(MIDDLE, 65540),
    ]))?;
    renderer.apply(&tree, &changes);
    renderer.change_focus(&tree, Some(id(65540)), true);
    renderer.focus.reveal = None;
    option_key(&mut renderer, &mut tree, "down", false);
    assert_eq!(
        moves(&mut renderer).first().ok_or("missing reorder")?.row,
        id(MIDDLE)
    );
    assert!(renderer.focus.reveal.is_none());
    let changes = tree.apply(batch(vec![
        create(65541, Kind::View(Props::default())),
        append(0, 65541),
    ]))?;
    renderer.apply(&tree, &changes);
    assert!(renderer.focus.reorder_reveal.is_some());
    let changes = tree.apply(batch(vec![
        Op::Remove {
            parent: id(LIST),
            child: id(MIDDLE),
        },
        append(LIST, MIDDLE),
    ]))?;
    renderer.apply(&tree, &changes);
    assert_eq!(renderer.focus.target, Some(id(65540)));
    assert_eq!(renderer.focus.reveal, Some(id(65540)));
    assert!(renderer.focus.reorder_reveal.is_none());
    renderer.focus.reveal = None; // Model the layout consuming the one-shot reveal.
    let changes = tree.apply(batch(vec![
        create(65542, Kind::View(Props::default())),
        append(0, 65542),
    ]))?;
    renderer.apply(&tree, &changes);
    assert!(renderer.focus.reveal.is_none());
    Ok(())
}

#[test]
fn zero_extent_neighbor_is_skipped() -> TestResult {
    let (mut tree, mut renderer) = setup(configuration(ListAxis::Vertical)?, member())?;
    assert!(
        renderer
            .list_indices
            .get_mut(&id(LIST))
            .ok_or("missing index")?
            .set_extent(id(MIDDLE), 0.0)
    );
    renderer.change_focus(&tree, Some(id(FIRST)), true);
    option_key(&mut renderer, &mut tree, "down", false);
    assert_eq!(moves(&mut renderer).first().ok_or("missing reorder")?.to, 2);
    Ok(())
}

#[test]
fn windowed_mounted_source_moves_into_a_placeholder() -> TestResult {
    let mut tree = Tree::default();
    tree.add_root(id(0))?;
    let mut config = configuration(ListAxis::Vertical)?;
    config.windowed = true;
    let mut renderer = Renderer::new(&tree, id(0));
    let changes = tree.apply(batch(vec![
        create(
            LIST,
            Kind::View(Props {
                list: Some(Box::new(config)),
                ..Props::default()
            }),
        ),
        append(0, LIST),
        create(FIRST, Kind::View(member())),
        append(LIST, FIRST),
        Op::ListRows(Box::new(tansy_core::ListRowsRequest::new(
            id(LIST),
            1,
            100,
            vec![tansy_core::ListRun {
                start: 50,
                count: 1,
            }]
            .into(),
            vec![tansy_core::ListSplice {
                at: 0,
                remove: 0,
                insert: 100,
            }]
            .into(),
        )?)),
    ]))?;
    renderer.apply(&tree, &changes);
    renderer.change_focus(&tree, Some(id(FIRST)), true);
    for (key, to) in [("up", 49), ("down", 51)] {
        option_key(&mut renderer, &mut tree, key, false);
        let posted = moves(&mut renderer);
        assert_eq!(posted.len(), 1);
        assert_eq!(
            (
                posted.first().ok_or("missing reorder")?.from,
                posted.first().ok_or("missing reorder")?.to
            ),
            (50, to)
        );
    }
    Ok(())
}

#[test]
fn rejected_move_expires_on_next_list_commit() -> TestResult {
    let (mut tree, mut renderer) = setup(configuration(ListAxis::Vertical)?, member())?;
    option_key(&mut renderer, &mut tree, "down", false);
    let changes = tree.apply(batch(vec![Op::Patch {
        id: id(LIST),
        props: tansy_core::PropsPatch {
            hidden: tansy_core::Patch::Set(true),
            ..Default::default()
        },
    }]))?;
    renderer.apply(&tree, &changes);
    assert!(renderer.focus.reorder_reveal.is_none());
    assert!(renderer.focus.reveal.is_none());
    Ok(())
}

#[test]
fn menu_navigation_wins_inside_a_reorderable_row() -> TestResult {
    let (mut tree, mut renderer) = setup(configuration(ListAxis::Vertical)?, member())?;
    let menu = tansy_core::PopoverLayer {
        anchor: tansy_core::PopoverAnchor::Point([tansy_core::Finite::new(0.0)?; 2]),
        side: tansy_core::PopoverSide::Bottom,
        align: tansy_core::PopoverAlign::Start,
        offset: tansy_core::NonNegative::ZERO,
        match_width: false,
        navigation: tansy_core::PopoverNavigation::Menu,
        initial_focus: tansy_core::PopoverInitialFocus::First,
    };
    let changes = tree.apply(batch(vec![
        create(
            65540,
            Kind::View(Props {
                view: tansy_core::Layer::Popover(menu).into(),
                ..Props::default()
            }),
        ),
        append(0, 65540),
        Op::Remove {
            parent: id(0),
            child: id(LIST),
        },
        append(65540, LIST),
    ]))?;
    renderer.apply(&tree, &changes);
    renderer.change_focus(&tree, Some(id(MIDDLE)), true);
    assert!(option_key(&mut renderer, &mut tree, "down", false));
    assert_eq!(renderer.focus.target, Some(id(LAST)));
    assert!(moves(&mut renderer).is_empty());
    Ok(())
}

#[test]
fn review_focus_navigation_cancels_pending_reorder_reveal() -> TestResult {
    let (mut tree, mut renderer) = setup(configuration(ListAxis::Vertical)?, member())?;
    option_key(&mut renderer, &mut tree, "down", false);
    assert_eq!(moves(&mut renderer).len(), 1);
    renderer.key(&mut tree, "tab", Modifiers::default(), true, false);
    assert_eq!(renderer.focus.target, Some(id(LAST)));
    renderer.key(
        &mut tree,
        "tab",
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
        true,
        false,
    );
    assert_eq!(renderer.focus.target, Some(id(MIDDLE)));
    renderer.focus.reveal = None;
    let changes = tree.apply(batch(vec![
        Op::Remove {
            parent: id(LIST),
            child: id(MIDDLE),
        },
        append(LIST, MIDDLE),
    ]))?;
    renderer.apply(&tree, &changes);
    assert_eq!(
        renderer.focus.reveal, None,
        "focus navigation must supersede the old reorder request"
    );
    Ok(())
}

#[test]
fn review_other_focus_navigation_cancels_pending_reorder_reveal() -> TestResult {
    for navigation in ["click", "programmatic", "loss", "deactivation"] {
        let (mut tree, mut renderer) = setup(configuration(ListAxis::Vertical)?, member())?;
        option_key(&mut renderer, &mut tree, "down", false);
        assert!(renderer.focus.reorder_reveal.is_some());
        match navigation {
            "click" => renderer.pointer_focus(&tree, Some(id(LAST))),
            "programmatic" => renderer.change_focus(&tree, Some(id(LAST)), false),
            "loss" => renderer.change_focus(&tree, None, false),
            "deactivation" => renderer.window_active(&tree, false),
            _ => unreachable!("navigation is one of the cases above"),
        }
        assert!(renderer.focus.reorder_reveal.is_none(), "{navigation}");
    }
    Ok(())
}

//! Tooltip ownership follows native blocking layers and list presentation.
#![cfg(feature = "test-support")]
use tansy_core::{
    Accessibility, AccessibilityText, Batch, Finite, ItemExtent, Kind, Layer, LayerAnimation,
    Length, ListAxis, ListConfig, ListExtent, ListMetadata, ListRowKind, ListRowMetadata,
    ModalLayer, NodeId, NonNegative, Op, PROTOCOL_VERSION, Patch, PopoverAlign, PopoverAnchor,
    PopoverInitialFocus, PopoverLayer, PopoverNavigation, PopoverSide, Props, PropsPatch, Style,
};
use tansy_gpui::{headless::Headless, shapes};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn id(value: u64) -> NodeId {
    NodeId::new(value).unwrap_or_else(|error| unreachable!("test fixture: {error}"))
}

fn sized(width: f64, height: f64) -> Style {
    Style {
        width: Some(Length::Points(
            NonNegative::new(width).unwrap_or_else(|error| unreachable!("test fixture: {error}")),
        )),
        height: Some(Length::Points(
            NonNegative::new(height).unwrap_or_else(|error| unreachable!("test fixture: {error}")),
        )),
        ..Style::default()
    }
}

fn tooltip(text: &str) -> Accessibility {
    Accessibility {
        tooltip: AccessibilityText::new(text.to_owned())
            .unwrap_or_else(|error| unreachable!("test fixture: {error}")),
        ..Accessibility::default()
    }
}

fn owner(text: &str) -> Props {
    Props {
        style: sized(200.0, 100.0).into(),
        accessibility: Some(Box::new(tooltip(text))),
        ..Props::default()
    }
}

fn create(node: u64, props: Props) -> Op {
    Op::Create {
        id: id(node),
        kind: Kind::View(props),
    }
}

fn append(parent: NodeId, child: u64) -> Op {
    Op::Append {
        parent,
        child: id(child),
    }
}

fn commit(native: &mut Headless, ops: Vec<Op>) -> TestResult {
    native.handle().submit(Batch {
        version: PROTOCOL_VERSION,
        ops,
    })?;
    native.apply_next()?;
    Ok(())
}

fn shown(native: &mut Headless) -> Option<NodeId> {
    native.tooltip().map(|(owner, _)| owner)
}

fn menu() -> Layer {
    Layer::Popover(PopoverLayer {
        anchor: PopoverAnchor::Point([
            Finite::new(250.0).unwrap_or_else(|error| unreachable!("test fixture: {error}")),
            Finite::new(100.0).unwrap_or_else(|error| unreachable!("test fixture: {error}")),
        ]),
        side: PopoverSide::Bottom,
        align: PopoverAlign::Start,
        offset: NonNegative::ZERO,
        match_width: false,
        navigation: PopoverNavigation::Menu,
        initial_focus: PopoverInitialFocus::First,
    })
}

fn mount_layer(native: &mut Headless, layer: Layer) -> TestResult {
    commit(
        native,
        vec![
            create(
                65537,
                Props {
                    view: layer.into(),
                    style: sized(200.0, 100.0).into(),
                    ..Props::default()
                },
            ),
            create(
                65538,
                Props {
                    style: sized(100.0, 40.0).into(),
                    ..owner("inside")
                },
            ),
            append(id(65537), 65538),
            append(native.root(), 65537),
        ],
    )
}

#[test]
fn modal_and_topmost_menu_suppress_background_but_allow_their_items() -> TestResult {
    for layer in [Layer::Modal(ModalLayer::default()), menu()] {
        let mut native = Headless::new()?;
        commit(
            &mut native,
            vec![create(65536, owner("background")), append(id(0), 65536)],
        )?;
        native.move_pointer((10.0, 10.0));
        native.advance_clock(500);
        assert_eq!(shown(&mut native), Some(id(65536)));
        mount_layer(&mut native, layer)?;
        native.render_pass();
        assert_eq!(shown(&mut native), None, "opening hides on the next frame");
        for point in [(150.0, 80.0), (151.0, 80.0)] {
            native.move_pointer(point);
            native.advance_clock(600);
            assert_eq!(shown(&mut native), None, "background is blocked");
        }
        let bounds = native.painted_bounds(id(65538)).ok_or("item not painted")?;
        native.timed_move_pointer((bounds.x + 5.0, bounds.y + 5.0));
        native.advance_clock(499);
        assert_eq!(shown(&mut native), None);
        native.advance_clock(1);
        assert_eq!(shown(&mut native), Some(id(65538)));
    }
    Ok(())
}

#[test]
fn closing_modal_blocks_until_the_exact_exit_deadline() -> TestResult {
    let mut native = Headless::new()?;
    commit(
        &mut native,
        vec![create(65536, owner("background")), append(id(0), 65536)],
    )?;
    mount_layer(
        &mut native,
        Layer::Modal(ModalLayer {
            open: true,
            animation: LayerAnimation::Fade,
        }),
    )?;
    native.advance_clock(200);
    commit(
        &mut native,
        vec![Op::Patch {
            id: id(65537),
            props: PropsPatch {
                view: Patch::Set(Layer::Modal(ModalLayer {
                    open: false,
                    animation: LayerAnimation::Fade,
                }))
                .into(),
                ..PropsPatch::default()
            },
        }],
    )?;
    native.move_pointer((10.0, 10.0));
    native.advance_clock(199);
    native.move_pointer((11.0, 10.0));
    assert_eq!(shown(&mut native), None);
    assert!(
        !native.hovered().contains(&id(65536)),
        "background still blocked at 199 ms"
    );
    native.advance_clock(1);
    native.render_pass();
    assert!(
        native.hovered().contains(&id(65536)),
        "background becomes hit-testable at 200 ms"
    );
    native.advance_clock(600);
    assert_eq!(shown(&mut native), None, "rehover after exit never arms");
    native.move_pointer((12.0, 10.0));
    native.advance_clock(499);
    assert_eq!(shown(&mut native), None);
    native.advance_clock(1);
    assert_eq!(shown(&mut native), Some(id(65536)));
    Ok(())
}

fn mounted_list(native: &mut Headless, sticky: bool) -> TestResult {
    let metadata = if sticky {
        ListMetadata::new(&[ListRowMetadata::new(0, ListRowKind::Header, true)?])?
    } else {
        ListMetadata::default()
    };
    let mut ops = vec![
        create(
            65536,
            Props {
                list: Some(Box::new(ListConfig {
                    outline: false,
                    axis: ListAxis::Vertical,
                    extent: ListExtent::Fixed(ItemExtent::new(20.0)?),
                    overscan: None,
                    reorder: false,
                    selection: None,
                    windowed: false,
                    row_metadata: metadata,
                })),
                style: sized(200.0, 60.0).into(),
                ..Props::default()
            },
        ),
        append(native.root(), 65536),
    ];
    for row in 0..100 {
        ops.extend([
            create(65537 + row, owner("row tooltip")),
            append(id(65536), 65537 + row),
        ]);
    }
    commit(native, ops)
}

#[test]
fn wheel_under_a_resting_pointer_hides_without_rehover_showing() -> TestResult {
    let mut native = Headless::new()?;
    mounted_list(&mut native, false)?;
    native.move_pointer((10.0, 30.0));
    native.advance_clock(500);
    assert!(shown(&mut native).is_some());
    native.scroll_at((10.0, 30.0), 0.0, -25.0);
    assert_eq!(shown(&mut native), None);
    for _ in 0..10 {
        native.render_pass();
        native.advance_clock(600);
        assert_eq!(shown(&mut native), None);
    }
    native.move_pointer((11.0, 30.0));
    native.advance_clock(500);
    assert!(shown(&mut native).is_some());
    Ok(())
}

#[test]
fn pinned_header_owns_tooltip_above_the_row_it_occludes() -> TestResult {
    let mut native = Headless::new()?;
    mounted_list(&mut native, true)?;
    native.scroll_at((10.0, 10.0), 0.0, -30.0);
    native.move_pointer((11.0, 5.0));
    native.advance_clock(500);
    assert_eq!(
        shown(&mut native),
        Some(id(65537)),
        "pinned header, not row 1"
    );
    native.move_pointer((11.0, 25.0));
    native.advance_clock(500);
    assert_eq!(shown(&mut native), Some(id(65539)), "uncovered row works");
    Ok(())
}

#[test]
fn windowed_source_row_shows_and_eviction_hides() -> TestResult {
    let mut native = Headless::new()?;
    let mut list = shapes::windowed_lists(
        10_000,
        1,
        native.root(),
        0,
        shapes::WindowedExtent::Fixed(25.0),
    )?
    .pop()
    .ok_or("list missing")?;
    native.handle().submit(list.batch)?;
    native.apply_next()?;
    list.responder.observe(&native.take_events());
    let answer = list.responder.answer()?.ok_or("initial request missing")?;
    native.handle().submit(answer)?;
    native.apply_next()?;
    let row = list.responder.mounted().next().ok_or("no mounted rows")?;
    commit(
        &mut native,
        vec![Op::Patch {
            id: row,
            props: PropsPatch {
                accessibility: Some(Box::new(Patch::Set(tooltip("windowed row")))),
                ..PropsPatch::default()
            },
        }],
    )?;
    let bounds = native.painted_bounds(row).ok_or("row not painted")?;
    native.timed_move_pointer((bounds.x + 5.0, bounds.y + 5.0));
    native.advance_clock(500);
    assert_eq!(shown(&mut native), Some(row));
    // Replace the source's reservoir without pointer input: eviction itself must hide.
    list.responder.observe(&[tansy_core::Event {
        node: list.list,
        kind: tansy_core::EventKind::ListRange(tansy_core::ListRange::new(1, 500, 550, None)?),
    }]);
    native
        .handle()
        .submit(list.responder.answer()?.ok_or("eviction missing")?)?;
    native.apply_next()?;
    assert!(native.inspect(|tree| tree.get(row).is_none()));
    assert_eq!(shown(&mut native), None);
    native.advance_clock(600);
    assert_eq!(shown(&mut native), None);
    Ok(())
}

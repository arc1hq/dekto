//! Activity-indicator declarations preserve transactional and compact-tree guarantees.
#![cfg(feature = "serde")]
// Test failures intentionally panic at the failing construction/application.
#![allow(clippy::unwrap_used)]
use tansy_core::*;

fn id(value: u64) -> NodeId {
    NodeId::new(value).unwrap()
}

fn batch(ops: Vec<Op>) -> Batch {
    Batch {
        version: PROTOCOL_VERSION,
        ops,
    }
}

fn update(animating: Patch<bool>) -> Op {
    Op::Patch {
        id: id(65536),
        props: PropsPatch {
            animating,
            ..PropsPatch::default()
        },
    }
}

#[test]
fn defaults_and_explicit_color_do_not_inherit_text_color() {
    let mut indicator = ActivityIndicatorProps::default();
    assert!(indicator.animating);
    assert!(!indicator.props.focusable);
    assert_eq!(indicator.props.style.color, None);
    assert_eq!(indicator.color(), Color::from([153, 153, 153, 255]));
    indicator.props.style.color = Some(Color::from([1, 2, 3, 4]));
    assert_eq!(indicator.color(), Color::from([1, 2, 3, 4]));
}

#[test]
fn change_flag_compares_final_declaration_and_rollback_restores_it() {
    let mut tree = Tree::new();
    tree.apply(batch(vec![Op::Create {
        id: id(65536),
        kind: Kind::ActivityIndicator(Box::default()),
    }]))
    .unwrap();
    for animating in [Patch::Keep, Patch::Reset, Patch::Set(true)] {
        assert!(
            tree.apply(batch(vec![update(animating)]))
                .unwrap()
                .live
                .is_empty()
        );
    }
    let changed = tree.apply(batch(vec![update(Patch::Set(false))])).unwrap();
    assert_eq!(changed.live.len(), 1);
    assert!(changed.live.first().unwrap().indicator);
    assert!(!changed.live.first().unwrap().style);
    assert!(
        tree.apply(batch(vec![update(Patch::Reset), update(Patch::Set(false))]))
            .unwrap()
            .live
            .is_empty()
    );
    let reset = tree.apply(batch(vec![update(Patch::Reset)])).unwrap();
    assert!(reset.live.first().unwrap().indicator);
    let before = tree.clone();
    assert!(
        tree.apply(batch(vec![
            update(Patch::Set(false)),
            Op::Append {
                parent: id(65536),
                child: id(65536)
            }
        ]))
        .is_err()
    );
    assert_eq!(tree, before);
}

#[test]
fn rust_declarations_reject_container_props() {
    for props in [
        Props {
            scroll: Scroll::Vertical,
            ..Props::default()
        },
        Props {
            list: Some(Box::new(ListConfig {
                outline: false,
                row_metadata: tansy_core::ListMetadata::default(),
                reorder: false,
                selection: None,
                windowed: false,
                axis: ListAxis::Vertical,
                extent: ListExtent::Fixed(ItemExtent::new(20.0).unwrap()),
                overscan: None,
            })),
            ..Props::default()
        },
    ] {
        let mut tree = Tree::new();
        let before = tree.clone();
        let error = tree
            .apply(batch(vec![Op::Create {
                id: id(65536),
                kind: Kind::ActivityIndicator(Box::new(ActivityIndicatorProps {
                    props,
                    ..Default::default()
                })),
            }]))
            .unwrap_err();
        assert_eq!(
            error,
            ApplyError::Op {
                op: 0,
                reason: Reason::Kind { id: id(65536) }
            }
        );
        assert_eq!(tree, before);
    }
}

#[test]
fn protocol_record_sizes_stay_compact() {
    // Protocol v20's out-of-line layer adds one pointer to each record.
    assert_eq!(size_of::<Op>(), 128);
    assert_eq!(size_of::<Props>(), 64);
    println!("Op={} Props={}", size_of::<Op>(), size_of::<Props>());
}

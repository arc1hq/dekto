//! Image protocol budgets, transactions and native event classification.
#![cfg(feature = "serde")]
// Tests intentionally panic when construction or application unexpectedly fails.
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

fn create(value: ImageSource, node: u64) -> Op {
    Op::Create {
        id: id(node),
        kind: Kind::Image(Box::new(ImageProps {
            props: Props::default(),
            source: ImageRequest {
                request: tansy_core::ImageRequestId::new(1).unwrap(),
                value,
            }
            .into(),
            resize_mode: ResizeMode::Contain,
            load_start: false,
            load: false,
            error: false,
        })),
    }
}

fn replace(request: u64, value: ImageSource) -> Op {
    Op::Patch {
        id: id(65536),
        props: PropsPatch {
            image: Some(Box::new(ImagePatch {
                source: Patch::Set(ImageRequest {
                    request: ImageRequestId::new(request).unwrap(),
                    value,
                }),
                ..ImagePatch::default()
            })),
            ..PropsPatch::default()
        },
    }
}

#[test]
fn source_byte_edges_and_batch_edges_are_independent_of_text() {
    for constructor in [ImageSource::Bundle, ImageSource::File, ImageSource::Data] {
        let limit = constructor(String::new()).byte_limit();
        let mut tree = Tree::new();
        tree.apply(batch(vec![create(constructor("a".repeat(limit)), 65536)]))
            .unwrap();
        assert_eq!(tree.image_bytes(), limit);
        assert_eq!(tree.text_bytes(), 0);
        let before = tree.clone();
        assert!(matches!(
            tree.apply(batch(vec![replace(2, constructor("a".repeat(limit + 1)))])),
            Err(ApplyError::Batch {
                reason: Reason::Limit {
                    resource: Resource::ImageBytes,
                    ..
                }
            })
        ));
        assert_eq!(tree, before);
    }
    for excess in [0, 1] {
        let mut tree = Tree::new();
        let last = MAX_BATCH_IMAGE_BYTES - 2 * MAX_IMAGE_DATA_BYTES + excess;
        let result = tree.apply(batch(vec![
            create(ImageSource::Data("a".repeat(MAX_IMAGE_DATA_BYTES)), 65536),
            create(ImageSource::Data("b".repeat(MAX_IMAGE_DATA_BYTES)), 65537),
            create(ImageSource::Data("c".repeat(last)), 65538),
        ]));
        assert_eq!(result.is_ok(), excess == 0);
        assert_eq!(
            tree.image_bytes(),
            if excess == 0 {
                MAX_BATCH_IMAGE_BYTES
            } else {
                0
            }
        );
    }
}

#[test]
fn retained_limit_destroy_and_failed_late_op_restore_accounting() {
    let mut tree = Tree::new();
    for offset in 0..8 {
        tree.apply(batch(vec![create(
            ImageSource::Data("a".repeat(MAX_TOTAL_IMAGE_BYTES / 8)),
            65536 + offset,
        )]))
        .unwrap();
    }
    assert_eq!(tree.image_bytes(), MAX_TOTAL_IMAGE_BYTES);
    assert!(matches!(
        tree.apply(batch(vec![create(ImageSource::Bundle("a".into()), 65544)])),
        Err(ApplyError::Op {
            reason: Reason::Limit {
                resource: Resource::TotalImageBytes,
                ..
            },
            ..
        })
    ));
    let before = tree.clone();
    assert!(
        tree.apply(batch(vec![
            replace(2, ImageSource::Bundle("smaller".into())),
            Op::Destroy { id: id(99999) }
        ]))
        .is_err()
    );
    assert_eq!(tree, before);
    assert_eq!(tree.image_bytes(), MAX_TOTAL_IMAGE_BYTES);
    assert!(
        tree.apply(batch(vec![
            Op::Destroy { id: id(65536) },
            Op::Destroy { id: id(99999) }
        ]))
        .is_err()
    );
    assert_eq!(tree, before);
    tree.apply(batch(vec![Op::Destroy { id: id(65536) }]))
        .unwrap();
    assert_eq!(tree.image_bytes(), MAX_TOTAL_IMAGE_BYTES * 7 / 8);
    tree.apply(batch(vec![create(ImageSource::Bundle("ok".into()), 65544)]))
        .unwrap();
}

#[test]
fn request_reuse_and_image_change_flags() {
    let mut tree = Tree::new();
    tree.apply(batch(vec![create(ImageSource::Bundle("a".into()), 65536)]))
        .unwrap();
    let report = tree
        .apply(batch(vec![replace(1, ImageSource::Bundle("a".into()))]))
        .unwrap();
    assert!(report.live.is_empty());
    let report = tree
        .apply(batch(vec![replace(2, ImageSource::Bundle("b".into()))]))
        .unwrap();
    assert!(
        report
            .live
            .iter()
            .any(|change| change.image && !change.style)
    );
    for (request, source) in [(1, "a"), (1, "b"), (2, "a")] {
        assert!(matches!(
            tree.apply(batch(vec![replace(
                request,
                ImageSource::Bundle(source.into())
            )])),
            Err(ApplyError::Op {
                reason: Reason::ImageRequest { .. },
                ..
            })
        ));
    }
    let before = tree.clone();
    assert!(
        tree.apply(batch(vec![
            replace(3, ImageSource::Bundle("a".into())),
            Op::Destroy { id: id(99999) }
        ]))
        .is_err()
    );
    assert_eq!(tree, before);
}

#[test]
fn image_event_classes_and_limits() {
    for kind in [
        EventKind::ImageLoadStart {
            request: tansy_core::ImageRequestId::new(1).unwrap(),
        },
        EventKind::ImageLoad {
            request: tansy_core::ImageRequestId::new(1).unwrap(),
            width: ImageDimension::try_from(4096).unwrap(),
            height: ImageDimension::try_from(1).unwrap(),
        },
        EventKind::ImageError {
            request: tansy_core::ImageRequestId::new(1).unwrap(),
            code: ImageErrorCode::Decode,
        },
    ] {
        assert_eq!(kind.priority(), Priority::Default);
        assert_eq!(
            kind.delivery(),
            Delivery::Latest(tansy_core::Channel::Image)
        );
        assert_eq!(kind.payload_bytes(), 0);
    }
    assert!(ImageDimension::try_from(0).is_err());
    assert!(ImageDimension::try_from(4097).is_err());
}

#[test]
fn image_accepts_native_common_props_but_only_view_parents_and_no_io() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    tree.apply(batch(vec![
        Op::Create {
            id: id(65536),
            kind: Kind::View(Props::default()),
        },
        create(
            ImageSource::File("missing-and-not-granted.png".into()),
            65537,
        ),
        Op::Append {
            parent: id(0),
            child: id(65536),
        },
        Op::Append {
            parent: id(65536),
            child: id(65537),
        },
        Op::Patch {
            id: id(65537),
            props: PropsPatch {
                press: Patch::Set(true),
                focusable: Patch::Set(true),
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        },
    ]))
    .unwrap();
    assert_eq!(tree.image_bytes(), "missing-and-not-granted.png".len());
    let before = tree.clone();
    assert!(matches!(
        tree.apply(batch(vec![Op::Patch {
            id: id(65536),
            props: PropsPatch {
                image: Some(Box::new(ImagePatch {
                    load: Patch::Set(true),
                    ..ImagePatch::default()
                })),
                ..PropsPatch::default()
            }
        }])),
        Err(ApplyError::Op {
            reason: Reason::Kind { .. },
            ..
        })
    ));
    assert_eq!(tree, before);
    assert!(ImageRequestId::new(MAX_ID).is_ok());
    assert!(ImageRequestId::new(MAX_ID + 1).is_err());
}

#[test]
fn destroyed_image_retires_its_latest_channel() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    tree.apply(batch(vec![create(
        ImageSource::Bundle("a.png".into()),
        65536,
    )]))
    .unwrap();
    let changes = tree
        .apply(batch(vec![Op::Destroy { id: id(65536) }]))
        .unwrap();
    assert_eq!(changes.retired_channels, vec![id(65536)]);
    let changes = tree
        .apply(batch(vec![
            create(ImageSource::Bundle("a.png".into()), 65537),
            Op::Destroy { id: id(65537) },
        ]))
        .unwrap();
    assert!(changes.retired_channels.is_empty());
}

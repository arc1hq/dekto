use super::*;

#[test]
fn all_modes_aspects_and_backing_scales() {
    for backing_scale in [1.0, 2.0] {
        for (width, height) in [(200.0_f32, 100.0_f32), (100.0, 200.0), (100.0, 100.0)] {
            let content = Bounds {
                origin: point(px(7.0), px(11.0)),
                size: size(px(100.0), px(100.0)),
            };
            let pixels = size(px(width), px(height));
            for mode in [
                ResizeMode::Contain,
                ResizeMode::Cover,
                ResizeMode::Stretch,
                ResizeMode::Center,
            ] {
                let scale = match mode {
                    ResizeMode::Contain | ResizeMode::Center => (100.0 / width).min(100.0 / height),
                    ResizeMode::Cover => (100.0 / width).max(100.0 / height),
                    ResizeMode::Stretch => 0.0,
                };
                let expected = if mode == ResizeMode::Stretch {
                    content.size
                } else {
                    size(px(width * scale), px(height * scale))
                };
                let fitted = geometry(content, pixels, mode).expect("positive test geometry");
                assert_eq!(fitted.size, expected);
                assert_eq!(
                    fitted.origin,
                    content.origin
                        + point(
                            (px(100.0) - expected.width) / 2.0,
                            (px(100.0) - expected.height) / 2.0
                        )
                );
                assert_eq!(
                    fitted.scale(backing_scale).size,
                    expected.scale(backing_scale)
                );
            }
        }
    }
}

#[test]
fn center_does_not_upscale_and_empty_inputs_have_no_geometry() {
    let content = Bounds {
        origin: point(px(10.0), px(20.0)),
        size: size(px(100.0), px(100.0)),
    };
    let pixels = size(px(20.0), px(10.0));
    assert_eq!(
        geometry(content, pixels, ResizeMode::Center).expect("positive test geometry"),
        Bounds {
            origin: point(px(50.0), px(65.0)),
            size: pixels
        }
    );
    assert_eq!(
        geometry(content, pixels, ResizeMode::Contain)
            .expect("positive test geometry")
            .size,
        size(px(100.0), px(50.0))
    );
    for mode in [
        ResizeMode::Contain,
        ResizeMode::Cover,
        ResizeMode::Stretch,
        ResizeMode::Center,
    ] {
        for empty in [
            size(px(0.0), px(10.0)),
            size(px(10.0), px(0.0)),
            size(px(0.0), px(0.0)),
        ] {
            assert!(
                geometry(
                    Bounds {
                        size: empty,
                        ..content
                    },
                    pixels,
                    mode
                )
                .is_none()
            );
            assert!(geometry(content, empty, mode).is_none());
        }
    }
}

#[test]
fn bitmap_limits_mirror_loader_without_dependency() {
    let loader = include_str!("../../../../tansy-assets/src/lib.rs");
    assert!(loader.contains(&format!("pub const MAX_DIMENSION: u32 = {MAX_DIMENSION};")));
    assert!(loader.contains("pub const MAX_PIXELS: u64 = 4 * 1024 * 1024;"));
    assert_eq!(MAX_PIXELS, 4 * 1024 * 1024);
}

#[test]
fn first_paint_failure_is_latched_until_bitmap_or_source_replacement() {
    use tansy_core::{ImageProps, ImageRequest, ImageRequestId, ImageSource};
    let mut props = ImageProps {
        props: tansy_core::Props::default(),
        source: Arc::new(ImageRequest {
            request: ImageRequestId::new(1).expect("valid test image"),
            value: ImageSource::Bundle("test.png".into()),
        }),
        resize_mode: ResizeMode::Contain,
        load_start: false,
        load: false,
        error: false,
    };
    let node = tansy_core::NodeId::new(0).expect("valid test image");
    let mut tree = tansy_core::Tree::new();
    tree.add_root(node).expect("valid test image");
    let mut renderer = super::super::Renderer::new(&tree, node);
    // Use the same per-kind state and installation seam as the production renderer.
    let slot = renderer.nodes.slot(node).expect("test image state exists");
    renderer.nodes.get_mut(slot).content =
        super::super::Content::Image(Box::new(ImageState::new(&props)));
    assert!(renderer.set_ready_image(
        node,
        ReadyImage::from_bgra(1, 1, vec![0; 4]).expect("valid test image")
    ));
    let mut attempts = 0;
    for _ in 0..3 {
        renderer
            .nodes
            .get_mut(slot)
            .image_mut()
            .expect("test image state exists")
            .paint_once(|_| {
                attempts += 1;
                Err(ImageError::Paint)
            });
    }
    assert_eq!(attempts, 1);
    assert_eq!(renderer.image_error(node), Some(&ImageError::Paint));
    props.resize_mode = ResizeMode::Cover;
    renderer
        .nodes
        .get_mut(slot)
        .image_mut()
        .expect("test image state exists")
        .refresh(&props);
    assert_eq!(renderer.image_error(node), Some(&ImageError::Paint));
    assert!(renderer.set_ready_image(
        node,
        ReadyImage::from_bgra(1, 1, vec![1; 4]).expect("valid test image")
    ));
    assert_eq!(renderer.image_error(node), None);
    renderer
        .nodes
        .get_mut(slot)
        .image_mut()
        .expect("test image state exists")
        .paint_once(|_| {
            attempts += 1;
            Err(ImageError::Paint)
        });
    assert_eq!(attempts, 2);
    props.source = Arc::new(ImageRequest {
        request: ImageRequestId::new(2).expect("valid test image"),
        value: ImageSource::Bundle("replacement.png".into()),
    });
    renderer
        .nodes
        .get_mut(slot)
        .image_mut()
        .expect("test image state exists")
        .refresh(&props);
    assert_eq!(renderer.image_error(node), None);
    assert!(
        renderer
            .nodes
            .get(slot)
            .image_ref()
            .expect("test image state exists")
            .ready
            .is_none()
    );
}

#[test]
fn bitmap_seam_rejects_invalid_frames_and_preserves_bgra() {
    for (width, height, bytes) in [
        (0, 1, vec![]),
        (1, 0, vec![]),
        (4097, 1, vec![]),
        (4096, 4096, vec![]),
        (2, 1, vec![0; 4]),
    ] {
        assert!(matches!(
            ReadyImage::from_bgra(width, height, bytes),
            Err(ImageError::InvalidBitmap)
        ));
    }
    let ready = ReadyImage::from_bgra(1, 1, vec![12, 34, 56, 78]).expect("test bitmap");
    assert_eq!(ready.bitmap.frame_count(), 1);
    assert_eq!(ready.bitmap.as_bytes(0), Some([12, 34, 56, 78].as_slice()));
}

//! Ready static bitmaps only. Source resolution and decoding belong off the UI thread.
use gpui::{
    App, Bounds, Corners, Interactivity, Pixels, RenderImage, Size, Window, point, px, size,
};
use std::sync::Arc;
use tansy_core::ResizeMode;

/// Mirrors `tansy_assets::MAX_DIMENSION` without coupling paint to the loader.
const MAX_DIMENSION: u32 = 4096;
/// Mirrors `tansy_assets::MAX_PIXELS`; independently bounds native bitmap admission.
const MAX_PIXELS: u64 = 4 * 1024 * 1024;
/// Decoded pixels per logical point. Sources cannot declare a density yet, so one
/// pixel is one point; the window's backing scale never enters it.
const DENSITY: f32 = 1.0;

/// Validation errors at the native bitmap seam, before GPUI can access a frame.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(crate) enum ImageError {
    #[error("invalid image dimensions or BGRA byte length")]
    InvalidBitmap,
    #[error("image atlas painting failed")]
    Paint,
}

#[derive(Clone)]
pub(crate) struct ReadyImage {
    pub(crate) bitmap: Arc<RenderImage>,
    pub(super) pixels: Size<Pixels>,
}

impl ReadyImage {
    /// Accepts bounded straight-alpha BGRA, constructing exactly one valid frame.
    pub(crate) fn from_bgra(width: u32, height: u32, bgra: Vec<u8>) -> Result<Self, ImageError> {
        let area = u64::from(width) * u64::from(height);
        if width == 0
            || height == 0
            || width > MAX_DIMENSION
            || height > MAX_DIMENSION
            || area > MAX_PIXELS
            || area * 4 != bgra.len() as u64
        {
            return Err(ImageError::InvalidBitmap);
        }
        // GPUI stores BGRA in image::Frame despite its RgbaImage container:
        // pinned Zed 58e29b6, gpui/src/assets.rs:42 and platform.rs:3383-3385.
        let buffer =
            image::RgbaImage::from_raw(width, height, bgra).ok_or(ImageError::InvalidBitmap)?;
        Ok(Self {
            bitmap: Arc::new(RenderImage::new([image::Frame::new(buffer)])),
            // Dimensions are bounded to 4096 and exactly representable as f32.
            #[allow(clippy::cast_precision_loss)]
            pixels: size(px(width as f32), px(height as f32)),
        })
    }
}

/// Centers the fitted image in logical points, independent of backing scale.
pub(super) fn geometry(
    content: Bounds<Pixels>,
    pixels: Size<Pixels>,
    mode: ResizeMode,
) -> Option<Bounds<Pixels>> {
    let width = f32::from(content.size.width);
    let height = f32::from(content.size.height);
    let image_width = f32::from(pixels.width);
    let image_height = f32::from(pixels.height);
    if [width, height, image_width, image_height]
        .iter()
        .any(|value| !value.is_finite() || *value <= 0.0)
    {
        return None;
    }
    let fitted = if mode == ResizeMode::Stretch {
        content.size
    } else {
        let horizontal = width / image_width;
        let vertical = height / image_height;
        let scale = match mode {
            ResizeMode::Cover => horizontal.max(vertical),
            ResizeMode::Contain => horizontal.min(vertical),
            ResizeMode::Center => horizontal.min(vertical).min(1.0),
            ResizeMode::Stretch => unreachable!("stretch handled above"),
        };
        size(px(image_width * scale), px(image_height * scale))
    };
    Some(Bounds {
        origin: content.origin
            + point(
                (content.size.width - fitted.width) / 2.0,
                (content.size.height - fitted.height) / 2.0,
            ),
        size: fitted,
    })
}

/// Recorded geometry and opacity; no bitmap conversion occurs during paint.
pub(super) struct Paint {
    pub(super) content: Bounds<Pixels>,
    pub(super) fitted: Bounds<Pixels>,
    pub(super) radius: Pixels,
    pub(super) opacity: f32,
}

/// Uses a retained public opacity scope without adding a child element or hitbox.
pub(super) fn paint(
    ready: &ReadyImage,
    adapter: &mut Interactivity,
    frame: &Paint,
    window: &mut Window,
    cx: &mut App,
) -> Result<(), ImageError> {
    adapter.base_style.opacity = Some(frame.opacity);
    let mut result = Ok(());
    adapter.paint(
        None,
        None,
        frame.content,
        None,
        window,
        cx,
        |_, window, _| {
            result = window
                .paint_image(
                    frame.content,
                    frame.fitted,
                    Corners::all(frame.radius),
                    ready.bitmap.clone(),
                    0,
                    false,
                )
                .map_err(|_| ImageError::Paint);
        },
    );
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::OpenActive;
    use gpui::{Styled, TestAppContext, canvas};

    #[test]
    fn public_opacity_adapter_reaches_sprite() -> Result<(), ImageError> {
        struct Probe(ReadyImage);
        impl gpui::Render for Probe {
            fn render(
                &mut self,
                _: &mut Window,
                _: &mut gpui::Context<Self>,
            ) -> impl gpui::IntoElement {
                let ready = self.0.clone();
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| {
                        assert!(
                            paint(
                                &ready,
                                &mut Interactivity::default(),
                                &Paint {
                                    content: bounds,
                                    fitted: bounds,
                                    radius: px(0.0),
                                    opacity: 0.375
                                },
                                window,
                                cx
                            )
                            .is_ok()
                        );
                    },
                )
                .size_full()
            }
        }
        let ready = ReadyImage::from_bgra(2, 1, vec![255; 8])?;
        let mut app = TestAppContext::single();
        let (_, cx) = app.add_active_window_view(move |_, _| Probe(ready));
        cx.update(|window, _| {
            let scene = window.rendered_scene();
            assert_eq!(scene.polychrome_sprites.len(), 1);
            assert!(
                (scene
                    .polychrome_sprites
                    .first()
                    .unwrap_or_else(|| unreachable!("one sprite asserted"))
                    .opacity
                    - 0.375)
                    .abs()
                    < f32::EPSILON
            );
        });
        Ok(())
    }
}

/// Retained request identity prevents a source patch from displaying stale pixels.
pub(super) struct ImageState {
    source: Arc<tansy_core::ImageRequest>,
    pub(super) mode: ResizeMode,
    pub(super) ready: Option<ReadyImage>,
    pub(super) error: Option<ImageError>,
}

impl ImageState {
    pub(super) fn new(props: &tansy_core::ImageProps) -> Self {
        Self {
            source: props.source.clone(),
            mode: props.resize_mode,
            ready: None,
            error: None,
        }
    }

    /// Latches the first failure until the bitmap or source is replaced.
    pub(super) fn paint_once(&mut self, paint: impl FnOnce(&ReadyImage) -> Result<(), ImageError>) {
        if self.error.is_none() {
            let ready = self
                .ready
                .as_ref()
                .unwrap_or_else(|| unreachable!("recorded image has a bitmap"));
            self.error = paint(ready).err();
        }
    }

    /// Decoded pixel size of the ready bitmap, if any.
    pub(super) fn natural(&self) -> Option<Size<Pixels>> {
        self.ready.as_ref().map(|ready| ready.pixels)
    }

    /// Natural layout size in device pixels at backing scale `scale`: decoded pixels
    /// divided by `DENSITY` give logical points, independent of the window's scale.
    /// `None` while no bitmap is ready.
    pub(super) fn intrinsic(&self, scale: f32) -> Option<super::layout::Intrinsic> {
        let pixels = self.natural()?;
        let intrinsic = super::layout::Intrinsic::new(
            f32::from(pixels.width) / DENSITY * scale,
            f32::from(pixels.height) / DENSITY * scale,
        );
        // Ready bitmaps are 1..=4096 pixels per side and frame scales are positive.
        debug_assert!(intrinsic.is_some(), "ready bitmaps have a usable size");
        intrinsic
    }

    pub(super) fn refresh(&mut self, props: &tansy_core::ImageProps) {
        if self.source != props.source {
            self.source = props.source.clone();
            self.ready = None;
            self.error = None;
        }
        self.mode = props.resize_mode;
    }
}

impl super::Renderer {
    #[cfg(test)]
    pub(crate) fn ready_images_for_test(&self, id: tansy_core::NodeId) -> Arc<RenderImage> {
        self.ready_images
            .get(&id)
            .unwrap_or_else(|| unreachable!("test bitmap installed"))
            .bitmap
            .clone()
    }

    /// Forgets the bitmap of `id`. A live Image that had one loses its natural size,
    /// so its layout leaf is restyled at the next frame, which the caller schedules.
    pub(crate) fn reset_image(&mut self, id: tansy_core::NodeId) {
        let had_bitmap = self.ready_images.remove(&id).is_some();
        if let Some(slot) = self.nodes.slot(id)
            && let Some(image) = self.nodes.get_mut(slot).image_mut()
        {
            let resized = image.ready.is_some();
            image.ready = None;
            image.error = None;
            if resized {
                self.queue_restyle(slot);
                self.queue_image_extent(id);
            }
        } else if had_bitmap {
            // A culled Image's row may still hold a measurement that included it.
            self.queue_image_extent(id);
        }
    }

    /// Records that `id`'s natural size changed, so the next layout makes the estimated
    /// row that owns it stale: O(1) here and O(depth) there, never a scan of images or
    /// rows. Fixed lists and ordinary layout need nothing beyond the leaf restyle.
    fn queue_image_extent(&mut self, id: tansy_core::NodeId) {
        if !self.estimated_lists.is_empty() {
            self.resized_images.insert(id);
        }
    }

    #[cfg(test)]
    pub(crate) fn fail_image_paint(&mut self, id: tansy_core::NodeId) {
        let slot = self
            .nodes
            .slot(id)
            .unwrap_or_else(|| unreachable!("test image state exists"));
        self.nodes
            .get_mut(slot)
            .image_mut()
            .unwrap_or_else(|| unreachable!("test image state exists"))
            .paint_once(|_| Err(ImageError::Paint));
    }

    /// First paint failure for this bitmap, retained until source or bitmap replacement.
    #[cfg(any(test, feature = "test-support"))]
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "test-support diagnostic inspection seam")
    )]
    pub(crate) fn image_error(&self, id: tansy_core::NodeId) -> Option<&ImageError> {
        self.nodes
            .get(self.nodes.slot(id)?)
            .image_ref()?
            .error
            .as_ref()
    }

    /// Installs an already validated bitmap on a live Image; caller schedules repaint.
    /// A changed natural size restyles the Image's layout leaf at the next frame.
    pub(crate) fn set_ready_image(&mut self, id: tansy_core::NodeId, ready: ReadyImage) -> bool {
        let previous = self.ready_images.insert(id, ready.clone());
        let Some(slot) = self.nodes.slot(id) else {
            // A culled Image's row may still hold a measurement taken at the old size.
            if previous.is_none_or(|previous| previous.pixels != ready.pixels) {
                self.queue_image_extent(id);
            }
            return true;
        };
        let Some(image) = self.nodes.get_mut(slot).image_mut() else {
            return false;
        };
        if image
            .ready
            .as_ref()
            .is_none_or(|current| !Arc::ptr_eq(&current.bitmap, &ready.bitmap))
        {
            image.error = None;
        }
        let resized = image.natural() != Some(ready.pixels);
        image.ready = Some(ready);
        // Only this leaf's measure changes: Taffy relayouts its ancestors, and its
        // siblings keep their cached measurements.
        if resized {
            self.queue_restyle(slot);
            self.queue_image_extent(id);
        }
        true
    }
}

#[cfg(test)]
mod geometry_tests {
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
                        ResizeMode::Contain | ResizeMode::Center => {
                            (100.0 / width).min(100.0 / height)
                        }
                        ResizeMode::Cover => (100.0 / width).max(100.0 / height),
                        ResizeMode::Stretch => 0.0,
                    };
                    let expected = if mode == ResizeMode::Stretch {
                        content.size
                    } else {
                        size(px(width * scale), px(height * scale))
                    };
                    let fitted = geometry(content, pixels, mode)
                        .unwrap_or_else(|| unreachable!("positive test geometry"));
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
            geometry(content, pixels, ResizeMode::Center)
                .unwrap_or_else(|| unreachable!("positive test geometry")),
            Bounds {
                origin: point(px(50.0), px(65.0)),
                size: pixels
            }
        );
        assert_eq!(
            geometry(content, pixels, ResizeMode::Contain)
                .unwrap_or_else(|| unreachable!("positive test geometry"))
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
        let loader = include_str!("../../../tansy-assets/src/lib.rs");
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
                request: ImageRequestId::new(1)
                    .unwrap_or_else(|error| unreachable!("valid test image: {error}")),
                value: ImageSource::Bundle("test.png".into()),
            }),
            resize_mode: ResizeMode::Contain,
            load_start: false,
            load: false,
            error: false,
        };
        let node = tansy_core::NodeId::new(0)
            .unwrap_or_else(|error| unreachable!("valid test image: {error}"));
        let mut tree = tansy_core::Tree::new();
        tree.add_root(node)
            .unwrap_or_else(|error| unreachable!("valid test image: {error}"));
        let mut renderer = super::super::Renderer::new(&tree, node);
        // Use the same per-kind state and installation seam as the production renderer.
        let slot = renderer
            .nodes
            .slot(node)
            .unwrap_or_else(|| unreachable!("test image state exists"));
        renderer.nodes.get_mut(slot).content =
            super::super::Content::Image(Box::new(ImageState::new(&props)));
        assert!(
            renderer.set_ready_image(
                node,
                ReadyImage::from_bgra(1, 1, vec![0; 4])
                    .unwrap_or_else(|error| unreachable!("valid test image: {error}"))
            )
        );
        let mut attempts = 0;
        for _ in 0..3 {
            renderer
                .nodes
                .get_mut(slot)
                .image_mut()
                .unwrap_or_else(|| unreachable!("test image state exists"))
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
            .unwrap_or_else(|| unreachable!("test image state exists"))
            .refresh(&props);
        assert_eq!(renderer.image_error(node), Some(&ImageError::Paint));
        assert!(
            renderer.set_ready_image(
                node,
                ReadyImage::from_bgra(1, 1, vec![1; 4])
                    .unwrap_or_else(|error| unreachable!("valid test image: {error}"))
            )
        );
        assert_eq!(renderer.image_error(node), None);
        renderer
            .nodes
            .get_mut(slot)
            .image_mut()
            .unwrap_or_else(|| unreachable!("test image state exists"))
            .paint_once(|_| {
                attempts += 1;
                Err(ImageError::Paint)
            });
        assert_eq!(attempts, 2);
        props.source = Arc::new(ImageRequest {
            request: ImageRequestId::new(2)
                .unwrap_or_else(|error| unreachable!("valid test image: {error}")),
            value: ImageSource::Bundle("replacement.png".into()),
        });
        renderer
            .nodes
            .get_mut(slot)
            .image_mut()
            .unwrap_or_else(|| unreachable!("test image state exists"))
            .refresh(&props);
        assert_eq!(renderer.image_error(node), None);
        assert!(
            renderer
                .nodes
                .get(slot)
                .image_ref()
                .unwrap_or_else(|| unreachable!("test image state exists"))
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
        let ready = ReadyImage::from_bgra(1, 1, vec![12, 34, 56, 78])
            .unwrap_or_else(|error| unreachable!("test bitmap: {error}"));
        assert_eq!(ready.bitmap.frame_count(), 1);
        assert_eq!(ready.bitmap.as_bytes(0), Some([12, 34, 56, 78].as_slice()));
    }
}

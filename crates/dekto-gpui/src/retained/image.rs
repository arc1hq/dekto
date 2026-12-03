//! Ready static bitmaps only. Source resolution and decoding belong off the UI thread.
use dekto_core::ResizeMode;
use gpui::{
    App, Bounds, Corners, Interactivity, Pixels, RenderImage, Size, Window, point, px, size,
};
use std::sync::Arc;

/// Mirrors `dekto_assets::MAX_DIMENSION` without coupling paint to the loader.
const MAX_DIMENSION: u32 = 4096;
/// Mirrors `dekto_assets::MAX_PIXELS`; independently bounds native bitmap admission.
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
            #[expect(
                clippy::cast_precision_loss,
                reason = "dimensions are bounded to 4096 and exactly representable as f32"
            )]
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
    pub(super) radii: Corners<Pixels>,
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
                    frame.radii,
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
                                    radii: Corners::default(),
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
                    .expect("one sprite asserted")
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
    source: Arc<dekto_core::ImageRequest>,
    pub(super) mode: ResizeMode,
    pub(super) ready: Option<ReadyImage>,
    pub(super) error: Option<ImageError>,
}

impl ImageState {
    pub(super) fn new(props: &dekto_core::ImageProps) -> Self {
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

    pub(super) fn refresh(&mut self, props: &dekto_core::ImageProps) {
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
    pub(crate) fn ready_images_for_test(&self, id: dekto_core::NodeId) -> Arc<RenderImage> {
        self.ready_images
            .get(&id)
            .expect("test bitmap installed")
            .bitmap
            .clone()
    }

    /// Forgets the bitmap of `id`. A live Image that had one loses its natural size,
    /// so its layout leaf is restyled at the next frame, which the caller schedules.
    pub(crate) fn reset_image(&mut self, id: dekto_core::NodeId) {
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
    /// row that owns it, and every toolbar bar around it, stale: O(1) here and O(depth)
    /// there, never a scan of images or rows. Fixed lists and ordinary layout need
    /// nothing beyond the leaf restyle.
    fn queue_image_extent(&mut self, id: dekto_core::NodeId) {
        if !self.lists.estimated.is_empty() {
            self.lists.measurement.resized_images.insert(id);
        }
        self.toolbars.image_resized(id);
    }

    #[cfg(test)]
    pub(crate) fn fail_image_paint(&mut self, id: dekto_core::NodeId) {
        let slot = self.nodes.slot(id).expect("test image state exists");
        self.nodes
            .get_mut(slot)
            .image_mut()
            .expect("test image state exists")
            .paint_once(|_| Err(ImageError::Paint));
    }

    /// First paint failure for this bitmap, retained until source or bitmap replacement.
    ///
    /// Test-only: production never reads the retained failure back, and neither
    /// `headless` nor the examples call this.
    #[cfg(test)]
    pub(crate) fn image_error(&self, id: dekto_core::NodeId) -> Option<&ImageError> {
        self.nodes
            .get(self.nodes.slot(id)?)
            .image_ref()?
            .error
            .as_ref()
    }

    /// Installs an already validated bitmap on a live Image; caller schedules repaint.
    /// A changed natural size restyles the Image's layout leaf at the next frame.
    pub(crate) fn set_ready_image(&mut self, id: dekto_core::NodeId, ready: ReadyImage) -> bool {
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
mod geometry_tests;

//! Sheet layers: the in-window panel's cap, centred placement and backdrop.
//!
//! The layer View is the panel. Layout sizes it from its content and declared size,
//! capped to the window minus `SHEET_MARGIN` on every side (`layout::sheet_style`).
//! Paint centres the laid-out box in the window content area on both axes every frame
//! (`place`), so a resize re-places it in the frame that lays out at the new size, with
//! no JS and no continuation frame. The constants follow the SH-0 measurement of the
//! native alert sheet on macOS 26: centred, no exterior shadow, and a grey wash over
//! the parent.
use super::Renderer;
use dekto_core::{NodeId, NodeRef, NodeSet};
use gpui::{Bounds, Hsla, Pixels, Point, Size, point, size};

/// Logical points kept clear between a panel and each window edge: the size cap, and
/// the clamp and clip of a panel whose declared minimum exceeds that cap. An in-window
/// policy (SH-0 did not reach a window edge), not a measured native value.
pub(super) const SHEET_MARGIN: f32 = 20.0;

/// The sheet layers among the root's children, and the window size their caps use.
#[derive(Default)]
pub(super) struct Sheets {
    /// Every rooted sheet declaration of the latest relevant commit, open or closing.
    ids: NodeSet,
    /// Device-pixel content size of the window the caps were converted for, and the
    /// size paint centres in; updated by every layout before styles are converted.
    window: Size<f32>,
}

/// The last open sheet in root child order that is not declared hidden. `AppKit` gives a
/// presented sheet the key window, so the controls of the window behind it draw as in a
/// window that is not key, from the commit that opens the sheet to the one that closes it
/// (hue-11c). Only looks read this: what a key or the pointer does behind a sheet is
/// `topmost_blocking`'s to decide.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct FrontSheet {
    /// The sheet's layer View, a root child.
    pub(super) sheet: NodeId,
    /// The root layers after it, which are painted over it: its own popovers, say.
    pub(super) above: NodeSet,
}

impl FrontSheet {
    /// `sheet` as the front sheet, with no layer above it yet.
    pub(super) fn new(sheet: NodeId) -> Self {
        Self {
            sheet,
            above: NodeSet::default(),
        }
    }

    /// Whether `node` is drawn behind the sheet: neither in it nor in a layer above it.
    /// O(depth).
    pub(super) fn covers(&self, mut node: NodeRef<'_>) -> bool {
        loop {
            if node.id() == self.sheet || self.above.contains(&node.id()) {
                return false;
            }
            let Some(parent) = node.parent() else {
                return true;
            };
            node = parent;
        }
    }
}

impl Sheets {
    /// Whether no root child declares a sheet; frames then take no sheet path at all.
    pub(super) fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Whether `id` is a rooted sheet layer.
    pub(super) fn contains(&self, id: NodeId) -> bool {
        self.ids.contains(&id)
    }

    /// Forgets every registration; the root-child scan then inserts the current ones.
    pub(super) fn clear(&mut self) {
        self.ids.clear();
    }

    /// Registers rooted sheet layer `id`.
    pub(super) fn insert(&mut self, id: NodeId) {
        self.ids.insert(id);
    }

    /// Device-pixel window size of the latest layout.
    pub(super) fn window(&self) -> Size<f32> {
        self.window
    }
}

impl Renderer {
    /// Records the window size the frame lays out at and restyles every sheet when it
    /// changed, so the cap follows a resize inside the same compute. O(sheets) only
    /// when the size changed.
    pub(super) fn prepare_sheet_layout(&mut self, bounds: Bounds<Pixels>, scale: f32) {
        let window = size(
            f32::from(bounds.size.width) * scale,
            f32::from(bounds.size.height) * scale,
        );
        if self.layers.sheets.window == window {
            return;
        }
        self.layers.sheets.window = window;
        let slots: Vec<_> = self
            .layers
            .sheets
            .ids
            .iter()
            // A hidden or unrealized layer has no slot yet; it is styled when realized.
            .filter_map(|id| self.nodes.slot(*id))
            .collect();
        for slot in slots {
            self.queue_restyle(slot);
        }
    }
}

/// Where a sheet panel's border box goes, relative to the window content origin, all in
/// device pixels: centred on both axes, never closer than the margin to the top or left
/// edge, and rounded to whole device pixels. A panel larger than the window minus the
/// margins therefore starts at the margin and is clipped (see `clip`).
pub(super) fn place(extent: Size<f32>, window: Size<f32>, scale: f32) -> Point<f32> {
    let margin = super::layout::device(SHEET_MARGIN, scale);
    let axis = |window: f32, extent: f32| ((window - extent) / 2.0).max(margin).round();
    point(
        axis(window.width, extent.width),
        axis(window.height, extent.height),
    )
}

/// The rectangle a sheet's panel and subtree paint and take hits inside, in logical
/// points: the content `area` minus the margin on every side, empty in a window
/// narrower or shorter than two margins.
pub(super) fn clip(area: Bounds<Pixels>) -> Bounds<Pixels> {
    let margin = gpui::px(SHEET_MARGIN);
    Bounds {
        origin: point(area.origin.x + margin, area.origin.y + margin),
        size: size(
            (area.size.width - margin * 2.0).max(Pixels::ZERO),
            (area.size.height - margin * 2.0).max(Pixels::ZERO),
        ),
    }
}

/// The backdrop colour at sample multiplier `strength`; `None` when it would paint
/// nothing, so a sheet at the very start of its entry records no quad.
pub(super) fn backdrop(color: Hsla, strength: f32) -> Option<Hsla> {
    (strength > 0.0).then(|| color.opacity(strength))
}

/// The one wash that does what `under`, if any, and `over` painted on it do: a sheet over a
/// sheet washes the page twice, in one colour, and lets through what both let through.
pub(super) fn stack(under: Option<Hsla>, over: Hsla) -> Hsla {
    let under = under.map_or(0.0, |wash| wash.a);
    Hsla {
        a: under + over.a - under * over.a,
        ..over
    }
}

impl Renderer {
    /// What the sheets lay over the page as the session stands, each as far in as it was
    /// drawn last, with `over` laid on it, as one wash. It is what [`Self::sheet_wash`] was
    /// in the latest frame, unless a sheet has come or gone at one stroke since.
    /// O(root layers).
    pub(crate) fn standing_wash(
        &self,
        tree: &dekto_core::Tree,
        over: Option<Hsla>,
    ) -> Option<Hsla> {
        let color = self.selection_look.colors.sheet_backdrop;
        self.layers
            .open
            .keys()
            .filter(|&&id| self.sheet_stands(tree, id))
            .filter_map(|&id| backdrop(color, self.animation.sheet_shown(id)))
            .chain(over)
            .fold(None, |under, wash| Some(stack(under, wash)))
    }

    /// Whether the frame that just ended drew a sheet on its way in or out, whose next
    /// frame the surface asks for.
    pub(crate) fn sheet_fades(&self, cx: &gpui::App) -> bool {
        self.animation.sheet_fades(cx)
    }

    /// [`Self::sheet_wash`] with `over` laid on it, as one wash.
    pub(crate) fn sheet_wash_under(&self, over: Hsla) -> Hsla {
        stack(self.sheet_wash(), over)
    }
}

#[cfg(test)]
impl Renderer {
    /// Layout generation, which every compute after a write or at a new size bumps.
    pub(crate) fn layout_generation(&self) -> u64 {
        self.layout.generation()
    }

    /// The latest frame's context-menu target at `position`, with every node interested.
    pub(crate) fn context_target_at(&mut self, position: Point<Pixels>) -> Option<NodeId> {
        self.hits.context_target(position, |_| true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const BACKDROP: Hsla = crate::selection_colors::SelectionColors::FALLBACK.sheet_backdrop;

    /// What a sheet over a sheet does to the page, painted one wash after the other.
    #[test]
    fn one_wash_does_what_all_of_them_do() {
        let half = BACKDROP.opacity(0.5);
        let painted = |page: f32, washes: &[Hsla]| {
            washes
                .iter()
                .fold(page, |below, wash| below + (wash.l - below) * wash.a)
        };
        for washes in [&[BACKDROP][..], &[BACKDROP, half], &[half, BACKDROP, half]] {
            let one = washes
                .iter()
                .fold(None, |under, wash| Some(stack(under, *wash)))
                .unwrap();
            assert_eq!((one.h, one.s, one.l), (BACKDROP.h, BACKDROP.s, BACKDROP.l));
            for page in [0.0, 0.118, 1.0] {
                assert!((painted(page, &[one]) - painted(page, washes)).abs() < 1e-6);
            }
        }
        assert_eq!(stack(None, half), half);
    }

    fn at(x: f32, y: f32) -> Point<f32> {
        point(x, y)
    }

    #[test]
    fn place_centres_on_both_axes() {
        assert_eq!(
            place(size(200.0, 100.0), size(640.0, 480.0), 1.0),
            at(220.0, 190.0)
        );
        assert_eq!(
            place(size(400.0, 200.0), size(1280.0, 960.0), 2.0),
            at(440.0, 380.0)
        );
    }

    #[test]
    fn place_rounds_to_whole_device_pixels() {
        // (641 - 200) / 2 = 220.5 and (480 - 100.6) / 2 = 189.7.
        assert_eq!(
            place(size(200.0, 100.6), size(641.0, 480.0), 1.0),
            at(221.0, 190.0)
        );
        let placed = place(size(201.0, 99.0), size(1280.0, 960.0), 2.0);
        assert_eq!(placed.x.fract().to_bits(), 0.0_f32.to_bits());
        assert_eq!(placed.y.fract().to_bits(), 0.0_f32.to_bits());
    }

    #[test]
    fn oversize_panel_clamps_to_the_margins() {
        assert_eq!(
            place(size(700.0, 100.0), size(640.0, 480.0), 1.0),
            at(20.0, 190.0)
        );
        assert_eq!(
            place(size(200.0, 470.0), size(640.0, 480.0), 2.0),
            at(220.0, 40.0)
        );
        // Exactly the window minus both margins is centred, which is the margin.
        assert_eq!(
            place(size(600.0, 440.0), size(640.0, 480.0), 1.0),
            at(20.0, 20.0)
        );
    }

    #[test]
    fn clip_is_the_viewport_minus_the_margins_and_never_negative() {
        let viewport = Bounds {
            origin: point(gpui::px(0.0), gpui::px(0.0)),
            size: size(gpui::px(640.0), gpui::px(480.0)),
        };
        let clipped = clip(viewport);
        assert_eq!(clipped.origin, point(gpui::px(20.0), gpui::px(20.0)));
        assert_eq!(clipped.size, size(gpui::px(600.0), gpui::px(440.0)));
        let tiny = Bounds {
            size: size(gpui::px(30.0), gpui::px(10.0)),
            ..viewport
        };
        assert_eq!(clip(tiny).size, size(Pixels::ZERO, Pixels::ZERO));
    }

    #[test]
    fn backdrop_alpha_follows_the_sample() {
        assert!(backdrop(BACKDROP, 0.0).is_none());
        let half = backdrop(BACKDROP, 0.5).map(|color| color.a);
        assert!(half.is_some_and(|alpha| (alpha - 0.3).abs() < 1e-6));
        let full = backdrop(BACKDROP, 1.0);
        assert_eq!(full, Some(BACKDROP));
        let rgba = gpui::Rgba::from(BACKDROP);
        for channel in [rgba.r, rgba.g, rgba.b] {
            assert!((channel * 255.0 - 170.0).abs() < 0.01);
        }
    }
}

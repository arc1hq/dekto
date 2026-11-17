//! Layer batches re-read the Reduce Motion preference without window activation: once
//! per batch that opens, closes, attaches or re-declares a layer with entry or exit
//! motion, and never for a batch without one.
use crate::tests::{fixtures::*, *};
use std::{
    cell::{Cell, RefCell},
    time::Duration,
};
use tansy_core::{
    Color, Finite, Layer, LayerAnimation, ModalLayer, Patch, PopoverAlign, PopoverAnchor,
    PopoverInitialFocus, PopoverLayer, PopoverNavigation, PopoverSide, PropsPatch, SheetLayer,
};

const LAYER: u64 = 65536;

const SECOND_LAYER: u64 = 65537;

/// Every layer kind that declares entry or exit motion.
#[derive(Clone, Copy, Debug)]
enum Animated {
    Fade,
    Slide,
    Sheet,
}

const ANIMATED: [Animated; 3] = [Animated::Fade, Animated::Slide, Animated::Sheet];

impl Animated {
    fn declaration(self, open: bool) -> Layer {
        match self {
            Self::Fade => Layer::Modal(ModalLayer {
                animation: LayerAnimation::Fade,
                open,
            }),
            Self::Slide => Layer::Modal(ModalLayer {
                animation: LayerAnimation::Slide,
                open,
            }),
            Self::Sheet => Layer::Sheet(SheetLayer { open }),
        }
    }

    /// Whether the layer's own fill fades; a slide moves at full opacity.
    fn fades(self) -> bool {
        !matches!(self, Self::Slide)
    }
}

fn layer(declaration: Layer) -> Props {
    Props {
        view: declaration.into(),
        style: Style {
            background: Some(Color::from([255, 0, 0, 255])),
            ..sized(100.0, 100.0)
        }
        .into(),
        ..Props::default()
    }
}

fn redeclare(node: u64, declaration: Layer) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            view: Patch::Set(declaration).into(),
            ..PropsPatch::default()
        },
    }
}

fn remove(node: u64) -> Op {
    Op::Remove {
        parent: id(0),
        child: id(node),
    }
}

fn popover() -> Layer {
    let coordinate =
        Finite::new(10.0).unwrap_or_else(|error| unreachable!("fixture coordinate: {error}"));
    Layer::Popover(PopoverLayer {
        anchor: PopoverAnchor::Point([coordinate, coordinate]),
        side: PopoverSide::Bottom,
        align: PopoverAlign::Start,
        offset: tansy_core::NonNegative::ZERO,
        match_width: false,
        navigation: PopoverNavigation::Tab,
        initial_focus: PopoverInitialFocus::First,
    })
}

fn advance(cx: &mut gpui::VisualTestContext, milliseconds: u64) {
    cx.background_executor
        .advance_clock(Duration::from_millis(milliseconds));
    while cx.background_executor.tick() {}
}

fn frame(cx: &mut gpui::VisualTestContext) {
    cx.update(|window, _| window.refresh());
}

fn alpha(cx: &mut gpui::VisualTestContext) -> f32 {
    cx.update(|window, _| {
        window
            .painted_quads()
            .into_iter()
            .filter_map(|quad| quad.background.as_solid())
            .filter(|color| color.s > 0.9)
            .map(|color| color.a)
            .next_back()
            .unwrap_or(0.0)
    })
}

fn requested_frames(cx: &mut gpui::VisualTestContext) -> usize {
    cx.update(gpui::Window::simulate_next_frame)
}

fn exit_pending(cx: &mut gpui::VisualTestContext, view: &gpui::Entity<Surface>) -> bool {
    cx.cx
        .read(|cx| view.read(cx).renderer.modal_deadline())
        .is_some()
}

/// A surface whose motion preference is a settable flag that counts its reads.
struct Harness<'app> {
    view: gpui::Entity<Surface>,
    cx: &'app mut gpui::VisualTestContext,
    events: Rc<RefCell<Vec<EventKind>>>,
    setting: Rc<Cell<bool>>,
    reads: Rc<Cell<usize>>,
}

impl<'app> Harness<'app> {
    fn new(app: &'app mut TestAppContext) -> Self {
        let events = Rc::new(RefCell::new(Vec::new()));
        let captured = events.clone();
        let (view, cx) = app.add_active_window_view(|window, cx| {
            surface(
                Rc::new(move |event| captured.borrow_mut().push(event.kind)),
                window,
                cx,
            )
        });
        let setting = Rc::new(Cell::new(false));
        let reads = Rc::new(Cell::new(0));
        let read_setting = setting.clone();
        let read_count = reads.clone();
        cx.update(|_, cx| {
            view.update(cx, |surface, cx| {
                surface.follow_motion(
                    crate::motion::Preference::new(move || {
                        read_count.set(read_count.get() + 1);
                        Some(read_setting.get())
                    }),
                    cx,
                );
            });
        });
        Self {
            view,
            cx,
            events,
            setting,
            reads,
        }
    }

    /// Applies one batch and returns how many preference reads it made.
    fn commit(&mut self, ops: Vec<Op>) -> Result<usize, tansy_core::ApplyError> {
        let before = self.reads.get();
        commit(self.cx, &self.view, ops)?;
        Ok(self.reads.get() - before)
    }

    fn take_events(&self) -> Vec<EventKind> {
        std::mem::take(&mut *self.events.borrow_mut())
    }

    /// The open drew fully shown in its first frame, showed at once and wants no frames.
    fn assert_snapped_open(&mut self, kind: Animated) {
        if kind.fades() {
            assert_eq!(alpha(self.cx).to_bits(), 1.0_f32.to_bits(), "{kind:?}");
        }
        assert_eq!(self.take_events(), vec![EventKind::Show], "{kind:?}");
        assert_eq!(requested_frames(self.cx), 0, "{kind:?}");
    }

    /// The open drew its first frame mid-entry and asked for the next one.
    fn assert_animated_open(&mut self, kind: Animated) {
        if kind.fades() {
            assert_eq!(alpha(self.cx).to_bits(), 0.0_f32.to_bits(), "{kind:?}");
        }
        assert!(self.take_events().is_empty(), "{kind:?}");
        assert!(requested_frames(self.cx) > 0, "{kind:?}");
        advance(self.cx, 1000);
        frame(self.cx);
        assert_eq!(self.take_events(), vec![EventKind::Show], "{kind:?}");
    }

    fn assert_snapped_close(&mut self, kind: Animated) {
        assert_eq!(self.take_events(), vec![EventKind::Dismiss], "{kind:?}");
        assert!(!exit_pending(self.cx, &self.view), "{kind:?}");
        assert_eq!(requested_frames(self.cx), 0, "{kind:?}");
    }

    fn assert_animated_close(&mut self, kind: Animated) {
        assert!(self.take_events().is_empty(), "{kind:?}");
        assert!(exit_pending(self.cx, &self.view), "{kind:?}");
        advance(self.cx, 1000);
        assert_eq!(self.take_events(), vec![EventKind::Dismiss], "{kind:?}");
    }
}

#[test]
fn every_animated_layer_follows_the_preference_without_activation() -> TestResult {
    for kind in ANIMATED {
        let mut app = TestAppContext::single();
        let mut harness = Harness::new(&mut app);
        assert_eq!(harness.reads.get(), 1);
        // GPUI's cached flag still says full motion: only a fresh read can snap.
        harness.setting.set(true);
        let reads = harness.commit(vec![
            view(LAYER, layer(kind.declaration(true))),
            append(0, LAYER),
        ])?;
        assert_eq!(reads, 1, "{kind:?}");
        harness.assert_snapped_open(kind);
        assert_eq!(
            harness.commit(vec![redeclare(LAYER, kind.declaration(false))])?,
            1
        );
        harness.assert_snapped_close(kind);
        // Now the cached flag says reduce: only a fresh read can restore motion.
        harness.setting.set(false);
        assert_eq!(
            harness.commit(vec![redeclare(LAYER, kind.declaration(true))])?,
            1
        );
        harness.assert_animated_open(kind);
        assert_eq!(
            harness.commit(vec![redeclare(LAYER, kind.declaration(false))])?,
            1
        );
        harness.assert_animated_close(kind);
    }
    Ok(())
}

#[test]
fn reattaching_an_open_layer_refreshes_before_its_entry() -> TestResult {
    for kind in ANIMATED {
        let mut app = TestAppContext::single();
        let mut harness = Harness::new(&mut app);
        harness.commit(vec![
            view(LAYER, layer(kind.declaration(true))),
            append(0, LAYER),
        ])?;
        advance(harness.cx, 1000);
        frame(harness.cx);
        assert_eq!(harness.take_events(), vec![EventKind::Show], "{kind:?}");
        assert_eq!(harness.commit(vec![remove(LAYER)])?, 1, "{kind:?}");
        harness.take_events();
        // Drop frame callbacks the completed entry left queued.
        requested_frames(harness.cx);
        harness.setting.set(true);
        // The declaration is unchanged; only the attachment starts a new entry.
        assert_eq!(harness.commit(vec![append(0, LAYER)])?, 1, "{kind:?}");
        harness.assert_snapped_open(kind);
    }
    Ok(())
}

#[test]
fn one_read_per_batch_however_many_layers_change() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app);
    harness.setting.set(true);
    let reads = harness.commit(vec![
        view(LAYER, layer(Animated::Sheet.declaration(true))),
        append(0, LAYER),
        view(SECOND_LAYER, layer(Animated::Fade.declaration(true))),
        append(0, SECOND_LAYER),
    ])?;
    assert_eq!(reads, 1);
    assert_eq!(
        harness.take_events(),
        vec![EventKind::Show, EventKind::Show]
    );
    assert_eq!(requested_frames(harness.cx), 0);
    let reads = harness.commit(vec![
        redeclare(LAYER, Animated::Sheet.declaration(false)),
        redeclare(SECOND_LAYER, Animated::Fade.declaration(false)),
    ])?;
    assert_eq!(reads, 1);
    assert_eq!(
        harness.take_events(),
        vec![EventKind::Dismiss, EventKind::Dismiss]
    );
    Ok(())
}

#[test]
fn batches_without_layer_motion_read_nothing() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app);
    // Identities are created in increasing order.
    let (content, instant_modal, popover_layer, fading_modal) = (65536, 65537, 65538, 65539);
    assert_eq!(
        harness.commit(vec![
            view(content, styled(sized(20.0, 20.0))),
            append(0, content),
        ])?,
        0
    );
    let instant = Layer::Modal(ModalLayer {
        animation: LayerAnimation::None,
        open: true,
    });
    assert_eq!(
        harness.commit(vec![
            view(instant_modal, layer(instant)),
            append(0, instant_modal)
        ])?,
        0
    );
    assert_eq!(
        harness.commit(vec![redeclare(
            instant_modal,
            Layer::Modal(ModalLayer {
                animation: LayerAnimation::None,
                open: false,
            })
        )])?,
        0
    );
    assert_eq!(
        harness.commit(vec![
            view(popover_layer, layer(popover())),
            append(0, popover_layer),
        ])?,
        0
    );
    harness.commit(vec![
        view(fading_modal, layer(Animated::Fade.declaration(true))),
        append(0, fading_modal),
    ])?;
    // An open animated layer that the batch does not re-declare or move.
    let restyle = Op::Patch {
        id: id(fading_modal),
        props: PropsPatch {
            style: Patch::Set(
                Style {
                    background: Some(Color::from([0, 0, 255, 255])),
                    ..sized(100.0, 100.0)
                }
                .into(),
            ),
            ..PropsPatch::default()
        },
    };
    assert_eq!(harness.commit(vec![restyle])?, 0);
    let resize = Op::Patch {
        id: id(content),
        props: PropsPatch {
            style: Patch::Set(sized(30.0, 30.0).into()),
            ..PropsPatch::default()
        },
    };
    assert_eq!(harness.commit(vec![resize])?, 0);
    frame(harness.cx);
    assert_eq!(harness.reads.get(), 2);
    Ok(())
}

use super::{
    Bounds, Node, NodeId, Publication, Rc, Role, SharedSnapshot, Tree, accesskit, actions,
};
use crate::application::Surface;
use gpui::{TestAppContext, VisualTestContext};
use std::{
    hash::{Hash, Hasher},
    time::{Duration, Instant},
};

/// Work performed for one explicit publication after a drawn headless frame.
#[derive(Debug, Default)]
pub struct Sample {
    /// Time constructing semantic nodes from the retained tree and geometry.
    pub build: Duration,
    /// Time hashing identities, resolving edges, attaching the host and handing
    /// targets to the modeled paint sink, including retiring the previous frame.
    pub emit: Duration,
    /// Semantic nodes published, excluding the synthetic host.
    pub nodes: usize,
    /// Action registrations implied by the published targets (including Blur).
    pub listeners: usize,
    /// Snapshot builds; exactly zero when inactive.
    pub builds: usize,
    /// AccessKit node clones performed by publication; zero on changed frames.
    pub node_clones: usize,
}

/// Owns a production surface and a one-frame publication sink. Available only
/// with test-support; never overrides the real platform's activation state.
pub struct Harness {
    context: VisualTestContext,
    view: gpui::Entity<Surface>,
    shared: SharedSnapshot,
    publication: Option<Publication>,
    targets: Vec<actions::Target>,
}

impl Harness {
    /// Opens a 640×480 test window with a registered root at identity zero, active
    /// as a frontmost app's window is.
    ///
    /// # Errors
    /// Returns invalid-root or tree registration errors.
    pub fn new() -> Result<Self, crate::RunError> {
        let root = NodeId::new(0)?;
        let mut tree = Tree::default();
        tree.add_root(root)?;
        let mut context = TestAppContext::single();
        let window = context.open_window(
            gpui::size(gpui::px(640.0), gpui::px(480.0)),
            |window, cx| {
                Surface::new(
                    tree,
                    root,
                    crate::Options::default().background,
                    Rc::new(|_| {}),
                    window,
                    cx,
                )
            },
        );
        let view = window
            .root(&mut context)
            .unwrap_or_else(|_| unreachable!("new measurement window has a root"));
        let mut context = VisualTestContext::from_window(window.into(), &context);
        crate::headless::activate(&mut context);
        Ok(Self {
            context,
            view,
            shared: SharedSnapshot::default(),
            publication: None,
            targets: Vec::new(),
        })
    }

    /// Applies one batch and draws through the production surface.
    ///
    /// # Errors
    /// Returns atomic protocol validation failures.
    pub fn apply(&mut self, batch: dekto_core::Batch) -> Result<(), dekto_core::ApplyError> {
        self.context
            .update(|_, cx| self.view.update(cx, |surface, cx| surface.apply(batch, cx)))
    }

    /// Draws an unchanged frame through GPUI's test harness.
    pub fn redraw(&mut self) {
        self.context.update(|window, _| window.refresh());
        self.context.update(|window, cx| window.draw(cx).clear(cx));
    }

    /// Scrolls at the window center and draws the resulting frame. Returns
    /// whether the retained offset changed, so a benchmark cannot time a no-op.
    pub fn scroll(&mut self, delta: f32) -> bool {
        self.context.update(|_, cx| {
            self.view.update(cx, |surface, cx| {
                let moved = surface.renderer.scroll(
                    gpui::point(gpui::px(100.0), gpui::px(100.0)),
                    gpui::point(gpui::px(0.0), gpui::px(delta)),
                );
                if moved {
                    cx.notify();
                }
                moved
            })
        })
    }

    /// Builds and consumes a snapshot as an active frame would, or performs no
    /// snapshot work when inactive. Timing excludes the preceding drawn frame.
    /// The sink retains at most one frame's nodes and targets.
    pub fn publish(&mut self, active: bool) -> Sample {
        if !active {
            self.publication = None;
            self.targets.clear();
            return Sample::default();
        }
        let mut builds = 0;
        let start = Instant::now();
        self.context.update(|window, cx| {
            self.view.update(cx, |surface, cx| {
                let before = surface.renderer.counters.a11y_builds;
                self.shared.build(
                    &surface.core.read(cx).tree,
                    &mut surface.renderer,
                    Bounds::new(
                        gpui::point(gpui::px(0.0), gpui::px(0.0)),
                        window.viewport_size(),
                    ),
                    window.scale_factor(),
                );
                builds = usize::from(surface.renderer.counters.a11y_builds != before);
            });
        });
        let build = start.elapsed();
        let start = Instant::now();
        let snapshot = self
            .shared
            .0
            .borrow_mut()
            .snapshot
            .take()
            .unwrap_or_else(|| unreachable!("build installs a snapshot"));
        // Match the pinned builder's hash of host identity followed by key.
        let mut publication = snapshot.publish(|id| {
            let mut hasher = std::hash::DefaultHasher::default();
            1_u64.hash(&mut hasher);
            id.hash(&mut hasher);
            accesskit::NodeId(hasher.finish())
        });
        let mut host = Node::new(Role::Group);
        publication.attach(&mut host, &[]);
        let nodes = publication.nodes.len();
        self.shared.0.borrow_mut().targets = std::mem::take(&mut publication.targets);
        self.targets = self.shared.take_targets(true);
        let listeners = self
            .targets
            .iter()
            .map(|target| target.listeners().count())
            .sum();
        let node_clones = publication.node_clones;
        self.publication = Some(publication);
        Sample {
            build,
            emit: start.elapsed(),
            nodes,
            listeners,
            builds,
            node_clones,
        }
    }

    /// Reads the GPUI window, for observing GPUI-owned state the harness does not
    /// model (for example its frame profiler). Like every harness call it runs in one GPUI
    /// update, which draws only a window that is already dirty.
    pub fn read_window<R>(&mut self, read: impl FnOnce(&gpui::Window) -> R) -> R {
        self.context.update(|window, _| read(window))
    }

    /// Live entries retained by the modeled publication and paint handoff.
    /// Counts entries rather than allocator capacity; the memory test also checks
    /// actual live heap bytes with the existing counting allocator.
    #[must_use]
    pub fn retained_entries(&self) -> usize {
        let shared = self.shared.0.borrow();
        let cached = self.context.read(|cx| {
            self.view
                .read(cx)
                .renderer
                .a11y_cache
                .snapshot
                .as_ref()
                .map_or(0, |snapshot| snapshot.entries.len())
        });
        cached
            + shared.targets.len()
            + self.targets.len()
            + self.publication.as_ref().map_or(0, |publication| {
                publication.nodes.len() + publication.targets.len()
            })
    }
}

#[cfg(test)]
#[path = "a11y_measurement_cache_tests.rs"]
mod cache_tests;

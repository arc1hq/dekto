//! What one session's native half shares with every window that draws it: the tree,
//! the host services (clipboard, linking, images, dropped files, alerts, the menu bar)
//! and the session's flags and callbacks. It is one GPUI entity. A window's
//! [`Surface`] holds its own state (renderer, wakes, focus, input method, environment)
//! and reaches this through the entity, so a window's lease and the session's are on
//! different entities and either can be taken inside the other's update, never inside
//! its own.

use crate::application::{DiagnosticCallback, EventCallback, Surface};
use crate::retained::{Renderer, ToldEnds, ToldFrames};
use dekto_core::{ChangeSet, Event, EventKind, Kind, NodeId, NodeKind, Tree};
use gpui::{AnyWindowHandle, App, Context, EntityId, WeakEntity};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};

/// The state of one session that outlives any one frame of any one window.
pub(crate) struct SessionCore {
    pub(crate) tree: Tree,
    /// The session's native root: the menu bar's declarer and its host requests' root.
    pub(crate) root: NodeId,
    pub(crate) failed: bool,
    /// Its app stopped because of an error: a window says so over its frame and layers.
    pub(crate) stopped: bool,
    pub(crate) event: EventCallback,
    pub(crate) retired: crate::transport::Retired,
    pub(crate) diagnostic: DiagnosticCallback,
    pub(crate) clipboard: crate::clipboard::Controller,
    #[cfg(test)]
    pub(crate) linking_adapter: Option<crate::linking::TestAdapter>,
    #[cfg(test)]
    pub(crate) controlled_images: Option<Vec<crate::image_loading::Job>>,
    #[cfg(test)]
    pub(crate) image_kind_reads: usize,
    pub(crate) images: crate::image_loading::Scheduler,
    pub(crate) dropped_files: crate::dropped_files::Shared,
    pub(crate) image_roots: Option<Arc<dekto_assets::Roots>>,
    /// Set while the session's native sheet is up: an alert, About or a file panel.
    pub(crate) sheet_open: Rc<Cell<bool>>,
    pub(crate) alerts: RefCell<Option<crate::prompt::Controller>>,
    pub(crate) menu_budget: crate::app_menu::RebuildBudget,
    pub(crate) menu_timer: Option<gpui::Task<()>>,
    /// The armed status item sync, which reads the declaration when it runs (TRAY-1).
    /// Ending the session drops it.
    pub(crate) status_timer: Option<gpui::Task<()>>,
    /// When the session last synced its status items.
    status_synced: Option<std::time::Instant>,
    /// Whether a commit of this session armed a sync of its own declaration. Until one
    /// does, the items it shows are those of the session it replaced, and a stop gives
    /// those the stopped menu.
    status_declared: bool,
    /// The session's status item icon loads, cache and reports (TRAY-1).
    status_icons: crate::status_item::icons::Icons,
    /// What JS was last told about the ends of its Views (`at_end_change`).
    pub(crate) told_ends: ToldEnds,
    /// The frames JS was last told of its elements (`layout_change`).
    pub(crate) told_frames: ToldFrames,
    /// Splits each commit's changes by window (mw-5).
    pub(crate) router: crate::window_router::WindowRouter,
    /// The windows the session opened beside its main window and what the commit being
    /// applied asks of them (mw-6a); a root a commit routes to with no live surface here
    /// has its renderer work dropped.
    pub(crate) windows: crate::windows::SessionWindows,
    /// The session's declared font families and the verified face each draws; every
    /// window adopts them before it lays out text. Filled when the session is installed,
    /// before its `ready` ([`crate::Fonts`]); empty for a session that brings none.
    pub(crate) fonts: crate::fonts::SessionFonts,
}

impl SessionCore {
    /// A session drawing `tree` from its registered native root `root`, posting input to
    /// `event`, with default services until the session's launch sets them.
    pub(crate) fn new(tree: Tree, root: NodeId, event: EventCallback, cx: &Context<Self>) -> Self {
        Self {
            tree,
            root,
            failed: false,
            stopped: false,
            event,
            retired: Box::new(|_| {}),
            diagnostic: Rc::new(|_| {}),
            clipboard: crate::clipboard::Controller::default(),
            #[cfg(test)]
            linking_adapter: None,
            #[cfg(test)]
            controlled_images: None,
            #[cfg(test)]
            image_kind_reads: 0,
            images: crate::image_loading::Scheduler::default(),
            dropped_files: Arc::default(),
            image_roots: None,
            sheet_open: Rc::default(),
            alerts: RefCell::default(),
            menu_budget: crate::app_menu::RebuildBudget {
                last: Some(cx.background_executor().now()),
                ..Default::default()
            },
            menu_timer: None,
            status_timer: None,
            status_synced: None,
            status_declared: false,
            status_icons: crate::status_item::icons::Icons::default(),
            told_ends: ToldEnds::default(),
            told_frames: ToldFrames::default(),
            router: crate::window_router::WindowRouter::new(root),
            windows: crate::windows::SessionWindows::default(),
            fonts: crate::fonts::SessionFonts::default(),
        }
    }

    /// Runs a clipboard host call for the session; a failed session answers `Stopped`.
    pub(crate) fn execute_clipboard(
        &mut self,
        command: dekto_core::ClipboardCommand,
        stopped: &std::sync::atomic::AtomicBool,
        cx: &App,
    ) -> Result<dekto_core::ClipboardResult, dekto_core::HostApiError> {
        if self.failed {
            return Err(dekto_core::HostApiError::Stopped);
        }
        self.clipboard.execute(command, self.root, stopped, |text| {
            crate::clipboard::write(text, cx)
        })
    }

    /// Runs a linking host call for the session; a failed session answers `Stopped`.
    pub(crate) fn execute_linking(
        &self,
        pending: &crate::linking::Pending,
    ) -> Result<dekto_core::LinkResult, dekto_core::HostApiError> {
        if self.failed {
            return Err(dekto_core::HostApiError::Stopped);
        }
        pending.execute(self.root, &self.clipboard.policy, |checked, operation| {
            #[cfg(test)]
            if let Some(adapter) = self.linking_adapter {
                return adapter(checked, operation);
            }
            crate::linking::native(checked, operation)
        })
    }

    /// Posts `events` to the session after the current entity lease ends, so the
    /// callback may re-enter a window or the session.
    pub(crate) fn post_events(&self, events: Vec<Event>, cx: &mut App) {
        if !events.is_empty() {
            let callback = self.event.clone();
            cx.defer(move |_| {
                for event in events {
                    callback(event);
                }
            });
        }
    }

    /// Reports `diagnostic` after the current entity lease ends.
    fn defer_diagnostic(&self, diagnostic: crate::RenderDiagnostic, cx: &mut App) {
        let callback = self.diagnostic.clone();
        cx.defer(move |_| callback(diagnostic));
    }

    /// Installs the tree's declared menu bar within the rebuild budget, or arms one timer
    /// that retries once the budget's next rebuild is due.
    pub(crate) fn update_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu_budget.exhausted {
            return;
        }
        let now = cx.background_executor().now();
        if let Some(deadline) = self.menu_budget.deadline()
            && now < deadline
        {
            if self.menu_timer.is_none() {
                let timer = cx.background_executor().timer(deadline - now);
                self.menu_timer = Some(cx.spawn(async move |core, cx| {
                    timer.await;
                    let _ = core.update(cx, |core, cx| {
                        core.menu_timer = None;
                        core.update_menu(cx);
                    });
                }));
            }
            return;
        }
        self.menu_timer = None;
        let app_name = cx
            .try_global::<crate::app_menu::WindowMenu>()
            .map_or("Dekto", |menu| menu.app_name.as_str());
        let result = crate::app_menu::declared_menus(self.tree.menu_bar(self.root), app_name, cx);
        debug_assert!(result.is_ok(), "validated menu shortcuts must load");
        let Ok((mut menus, mut bindings)) = result else {
            self.menu_budget.exhausted = true;
            self.defer_diagnostic(crate::RenderDiagnostic::MenuShortcut, cx);
            return;
        };
        let mut declared = self.tree.menu_bar(self.root).is_some();
        if crate::app_menu::action_count(&menus) > self.menu_budget.remaining() {
            self.menu_budget.exhausted = true;
            // One fixed-cost final rebuild removes commands whose JS tokens are stale.
            let defaults = crate::app_menu::declared_menus(None, app_name, cx);
            self.defer_diagnostic(crate::RenderDiagnostic::MenuBudget, cx);
            if !self.menu_budget.declared {
                return;
            }
            debug_assert!(defaults.is_ok(), "default shortcuts must load");
            let Ok(defaults) = defaults else {
                self.defer_diagnostic(crate::RenderDiagnostic::MenuShortcut, cx);
                return;
            };
            (menus, bindings) = defaults;
            declared = false;
        }
        self.menu_budget.install(menus, bindings, declared, cx);
    }

    /// Arms a sync after a commit of the session whose main surface is `session` applied:
    /// when the commit `changed` the declaration, and when it is the session's first since
    /// it took over items another session declared, which it then shows in their place
    /// (TRAY-1). A held session shown without a commit takes nothing over until then.
    pub(crate) fn status_items_committed(
        &mut self,
        changed: bool,
        session: EntityId,
        cx: &mut Context<Self>,
    ) {
        if changed || (!self.status_declared && crate::status_item::inherited(session, cx)) {
            self.status_declared = true;
            self.update_status_items(session, cx);
        }
    }

    /// Arms one sync of the retained status items for the session whose main surface is
    /// `session`, unless one is armed: it runs from a task, outside this lease, at once
    /// when the last sync was [`STATUS_SYNC_INTERVAL`] ago or more and otherwise when it
    /// is, and shows the declaration retained then, so changes in between are coalesced.
    /// It first starts the loads the declaration's bundle icons need and waits for them,
    /// at most [`STATUS_ICON_WAIT`], so an item shows its icon at once. A failed
    /// session's armed sync shows nothing, unless it stopped; an ended session's was
    /// dropped.
    ///
    /// [`STATUS_SYNC_INTERVAL`]: crate::status_item::STATUS_SYNC_INTERVAL
    /// [`STATUS_ICON_WAIT`]: crate::status_item::icons::STATUS_ICON_WAIT
    pub(crate) fn update_status_items(&mut self, session: EntityId, cx: &mut Context<Self>) {
        use gpui::FutureExt as _;
        if self.status_timer.is_some() {
            return;
        }
        let executor = cx.background_executor().clone();
        let now = executor.now();
        let due = self
            .status_synced
            .map_or(now, |last| last + crate::status_item::STATUS_SYNC_INTERVAL);
        let timer = (due > now).then(|| executor.timer(due - now));
        self.status_timer = Some(cx.spawn(async move |core, cx| {
            if let Some(timer) = timer {
                timer.await;
            }
            if let Ok(Some(settled)) =
                core.update(cx, |core, cx| core.load_status_icons(session, cx))
            {
                // Closed once no load runs; a slow file only delays the items this long.
                let _ = settled
                    .recv()
                    .with_timeout(crate::status_item::icons::STATUS_ICON_WAIT, &executor)
                    .await;
            }
            if let Ok(Some(model)) = core.update(cx, |core, cx| core.status_model(cx)) {
                let unknown = cx.update(|cx| crate::status_item::sync(model, session, cx));
                let _ = core.update(cx, |core, cx| core.report_unknown_symbols(unknown, cx));
            }
        }));
    }

    /// Starts the loads the retained declaration's bundle icons need, each on the
    /// background executor, and returns what closes once none runs; `None` when none
    /// does, or when the session failed or has not declared items of its own.
    fn load_status_icons(
        &mut self,
        session: EntityId,
        cx: &mut Context<Self>,
    ) -> Option<async_channel::Receiver<()>> {
        if self.failed || !self.status_declared {
            return None;
        }
        let none = dekto_core::StatusItems::default();
        let items = self.tree.status_items(self.root).unwrap_or(&none);
        for load in self.status_icons.request(items) {
            let roots = self.image_roots.clone();
            let path = load.path.clone();
            let worker = cx.background_executor().spawn(async move {
                match roots {
                    Some(roots) => dekto_assets::load_icon(&path, &roots),
                    None => Err(dekto_assets::LoadError::BundleDenied),
                }
            });
            cx.spawn(async move |core, cx| {
                let outcome = worker.await;
                let _ = core.update(cx, |core, cx| {
                    core.status_icon_landed(load, outcome, session, cx);
                });
            })
            .detach();
        }
        self.status_icons.settled()
    }

    /// Takes a finished icon load: reports a failure the item still declares, and arms
    /// a sync so the item shows the outcome, or its next load starts.
    fn status_icon_landed(
        &mut self,
        load: crate::status_item::icons::Load,
        outcome: Result<dekto_assets::DecodedImage, dekto_assets::LoadError>,
        session: EntityId,
        cx: &mut Context<Self>,
    ) {
        use crate::status_item::icons::{IconSource, Landed};
        let (slot, path) = (load.slot, load.path.clone());
        if let Landed::Failed(code) = self.status_icons.land(load, outcome) {
            self.report_status_icon(
                slot,
                IconSource::Bundle(path),
                crate::StatusIconProblem::Asset(code),
                cx,
            );
        }
        self.update_status_items(session, cx);
    }

    /// Reports each newly shown SF Symbol the platform does not have.
    fn report_unknown_symbols(
        &mut self,
        unknown: Vec<crate::status_item::UnknownSymbol>,
        cx: &mut App,
    ) {
        for symbol in unknown {
            self.report_status_icon(
                symbol.slot,
                crate::status_item::icons::IconSource::Symbol(symbol.symbol),
                crate::StatusIconProblem::UnknownSymbol,
                cx,
            );
        }
    }

    /// Reports that item `slot`'s icon, `source`, cannot show, the first time `source`
    /// fails in this session.
    fn report_status_icon(
        &mut self,
        slot: usize,
        source: crate::status_item::icons::IconSource,
        problem: crate::StatusIconProblem,
        cx: &mut App,
    ) {
        if self.status_icons.first_report(source) {
            self.defer_diagnostic(
                crate::RenderDiagnostic::StatusIcon {
                    item: slot,
                    problem,
                },
                cx,
            );
        }
    }

    /// The model of the status items to show now, ending the armed sync. Once the
    /// session stopped, every item has the stopped menu: the items it declared, or those
    /// it took over unchanged if it never declared its own. `None` once the session
    /// failed without stopping, whose declaration is no longer shown.
    fn status_model(&mut self, cx: &App) -> Option<crate::status_item::model::StatusModel> {
        use crate::status_item::model::{SessionState, StatusModel};
        self.status_timer = None;
        let state = if self.stopped {
            SessionState::Stopped
        } else if self.failed {
            return None;
        } else {
            SessionState::Running
        };
        self.status_synced = Some(cx.background_executor().now());
        let app_name = cx
            .try_global::<crate::app_menu::WindowMenu>()
            .map_or("Dekto", |menu| menu.app_name.as_str());
        if !self.status_declared {
            debug_assert_eq!(state, SessionState::Stopped, "only a stop syncs undeclared");
            return crate::status_item::stopped(app_name, cx);
        }
        let none = dekto_core::StatusItems::default();
        let mut model = StatusModel::new(
            self.tree.status_items(self.root).unwrap_or(&none),
            app_name,
            state,
        );
        self.status_icons.show(&mut model);
        Some(model)
    }

    /// Installs the default menu bar if a session's declaration is installed.
    pub(crate) fn restore_default_menu(&mut self, cx: &mut App) {
        if !self.menu_budget.declared {
            return;
        }
        let app_name = cx
            .try_global::<crate::app_menu::WindowMenu>()
            .map_or("Dekto", |menu| menu.app_name.as_str());
        let defaults = crate::app_menu::declared_menus(None, app_name, cx);
        debug_assert!(defaults.is_ok(), "default shortcuts must load");
        if let Ok((menus, bindings)) = defaults {
            self.menu_budget.install(menus, bindings, false, cx);
        }
    }

    /// Admits the image work a commit's `changes` ask for: retires destroyed nodes'
    /// requests, resets and re-requests changed Image sources, delivers cache hits now
    /// and frees what the cache evicted. Returns the decodes to start, the events to post
    /// once the commit's wakes are armed, and whether `renderer` needs a frame.
    pub(crate) fn admit_images(
        &mut self,
        renderer: &mut Renderer,
        window: AnyWindowHandle,
        changes: &ChangeSet,
        cx: &mut App,
    ) -> (Vec<crate::image_loading::Job>, Vec<Event>, bool) {
        for id in &changes.destroyed {
            self.images.retire(*id);
        }
        let mut jobs = Vec::new();
        let mut events = Vec::new();
        let mut repaint = false;
        for change in changes
            .live
            .iter()
            .filter(|change| (change.created && changes.created_images) || change.image)
        {
            test_count!(self.image_kind_reads);
            if let NodeKind::Element(Kind::Image(props)) = self
                .tree
                .get(change.id)
                .unwrap_or_else(|| unreachable!("live change identity must exist"))
                .kind()
                && let Some(job) = self.images.changed(change.id, props)
            {
                renderer.reset_image(change.id);
                match self.images.admit_with_dropped(job, &self.dropped_files) {
                    Ok(crate::image_loading::Admission::Work(job)) => jobs.push(job),
                    Ok(crate::image_loading::Admission::Waiting) => {}
                    Ok(crate::image_loading::Admission::Started(job)) => {
                        if let Some(event) = job.event(
                            &self.tree,
                            EventKind::ImageLoadStart {
                                request: job.source.request,
                            },
                        ) {
                            events.push(event);
                        }
                    }
                    Ok(crate::image_loading::Admission::Hit(job, result)) => {
                        self.post_events(
                            job.event(
                                &self.tree,
                                EventKind::ImageLoadStart {
                                    request: job.source.request,
                                },
                            )
                            .into_iter()
                            .collect(),
                            cx,
                        );
                        repaint |= self.deliver_image(renderer, &job, result, cx);
                    }
                    Err(job) => {
                        if let Some(event) = job.event(
                            &self.tree,
                            EventKind::ImageError {
                                request: job.source.request,
                                code: dekto_core::ImageErrorCode::ResourceLimit,
                            },
                        ) {
                            events.push(event);
                        }
                    }
                }
            }
        }
        self.clear_evicted_images(renderer, window, cx);
        (jobs, events, repaint)
    }

    /// Posts `job`'s start and decodes it on a worker; the result goes to `surface`,
    /// whose renderer holds the Image node.
    pub(crate) fn start_image(
        &mut self,
        job: crate::image_loading::Job,
        surface: WeakEntity<Surface>,
        cx: &mut App,
    ) {
        let events = self
            .images
            .started(&job)
            .into_iter()
            .filter_map(|request| {
                request.event(
                    &self.tree,
                    EventKind::ImageLoadStart {
                        request: request.source.request,
                    },
                )
            })
            .collect();
        self.post_events(events, cx);
        #[cfg(test)]
        if let Some(jobs) = &mut self.controlled_images {
            jobs.push(job);
            return;
        }
        let roots = self.image_roots.clone();
        let worker_job = job.clone();
        let dropped = self.dropped_files.clone();
        let worker = cx.background_executor().spawn(async move {
            crate::image_loading::load_with_dropped(&worker_job, roots.as_deref(), &dropped)
        });
        cx.spawn(async move |cx| {
            let result = worker.await;
            let _ = surface.update(cx, |surface, cx| surface.finish_image(&job, result, cx));
        })
        .detach();
    }

    /// Hands a worker's result for `job` to every request waiting on it. Returns whether
    /// `renderer` needs a frame and the next decode to start.
    pub(crate) fn finish_image(
        &mut self,
        renderer: &mut Renderer,
        window: AnyWindowHandle,
        job: &crate::image_loading::Job,
        result: Result<dekto_assets::DecodedImage, dekto_assets::LoadError>,
        cx: &mut App,
    ) -> (bool, Option<crate::image_loading::Job>) {
        if !self.images.awaits_workers() {
            // The session ended while the worker ran, and its scheduler with it.
            return (false, None);
        }
        let result = result
            .map_err(|error| crate::image_loading::error_code(&error))
            .and_then(|decoded| {
                let width = dekto_core::ImageDimension::try_from(decoded.width)
                    .map_err(|_| dekto_core::ImageErrorCode::Decode)?;
                let height = dekto_core::ImageDimension::try_from(decoded.height)
                    .map_err(|_| dekto_core::ImageErrorCode::Decode)?;
                crate::retained::image::ReadyImage::from_bgra(
                    decoded.width,
                    decoded.height,
                    decoded.bgra,
                )
                .map(|ready| crate::image_loading::CachedImage {
                    ready,
                    width,
                    height,
                })
                .map_err(|_| dekto_core::ImageErrorCode::Decode)
            });
        let deliveries = self.images.finish(job, result);
        self.clear_evicted_images(renderer, window, cx);
        let mut repaint = false;
        for (request, result) in deliveries {
            repaint |= self.deliver_image(renderer, &request, result, cx);
        }
        (repaint, self.images.complete())
    }

    /// Resets the nodes whose images the cache cleared and frees the evicted bitmaps
    /// from `window`'s atlas once the current update, and any frame it assembles, ends.
    pub(crate) fn clear_evicted_images(
        &mut self,
        renderer: &mut Renderer,
        window: AnyWindowHandle,
        cx: &mut App,
    ) {
        for node in self.images.cleared.drain(..) {
            renderer.reset_image(node);
        }
        let retired = std::mem::take(&mut self.images.retired);
        if !retired.is_empty() {
            #[cfg(test)]
            let drops = self.images.drops.clone();
            // Deferred effects run after the outer GPUI update, including any paint
            // it assembles. No sprite in the frame being assembled can be evicted.
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, cx| {
                    for ready in retired {
                        cx.drop_image(ready.bitmap, Some(window));
                        test_count!(drops);
                    }
                });
            });
        }
    }

    /// Shows `result` on `job`'s node and posts its outcome, unless the session failed
    /// or the request is stale. Returns whether `renderer` needs a frame.
    fn deliver_image(
        &self,
        renderer: &mut Renderer,
        job: &crate::image_loading::Job,
        result: crate::image_loading::Outcome,
        cx: &mut App,
    ) -> bool {
        if self.failed || job.current(&self.tree).is_none() {
            return false;
        }
        let request = job.source.request;
        let (kind, repaint) = match result {
            Ok(image) => {
                renderer.set_ready_image(job.node, image.ready);
                (
                    EventKind::ImageLoad {
                        request,
                        width: image.width,
                        height: image.height,
                    },
                    true,
                )
            }
            Err(code) => (EventKind::ImageError { request, code }, false),
        };
        self.post_events(job.event(&self.tree, kind).into_iter().collect(), cx);
        repaint
    }
}

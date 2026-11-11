use crate::{Callbacks, Handle, Options, RunError, retained::Renderer};
use gpui::{
    App, AppContext, Bounds, Context, InteractiveElement, IntoElement, Keystroke, ParentElement,
    Pixels, Point, Render, StatefulInteractiveElement, Styled, TitlebarOptions, WeakEntity, Window,
    WindowBounds, WindowOptions, div, px, size,
};
use std::rc::Rc;
use tansy_core::{ApplyError, Batch, Event, EventKind, Kind, NodeId, NodeKind, Tree};

pub(crate) type EventCallback = Rc<dyn Fn(Event)>;

pub(crate) struct Surface {
    pub(crate) focus_handle: gpui::FocusHandle,
    _activation_subscription: gpui::Subscription,
    pub(crate) tree: Tree,
    pub(crate) renderer: Renderer,
    pub(crate) root: NodeId,
    pub(crate) background: tansy_core::Color,
    pub(crate) failed: bool,
    pub(crate) event: EventCallback,
    pub(crate) retired: crate::transport::Retired,
}

impl Surface {
    /// A surface drawing `tree` from its registered native root `root`.
    pub(crate) fn new(
        tree: Tree,
        root: NodeId,
        background: tansy_core::Color,
        event: EventCallback,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let renderer = Renderer::new(&tree, root);
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        let activation_subscription =
            cx.observe_window_activation(window, |surface, window, cx| {
                surface
                    .renderer
                    .window_active(&surface.tree, window.is_window_active());
                cx.notify();
            });
        Self {
            focus_handle,
            _activation_subscription: activation_subscription,
            tree,
            renderer,
            root,
            background,
            failed: false,
            event,
            retired: Box::new(|_| {}),
        }
    }

    pub(crate) fn apply_observed(
        &mut self,
        batch: Batch,
        cx: &mut Context<Self>,
    ) -> Result<Option<u64>, ApplyError> {
        let active = !self.failed;
        self.apply(batch, cx)
            .map(|()| active.then(|| self.tree.revision()))
    }

    pub(crate) fn apply(&mut self, batch: Batch, cx: &mut Context<Self>) -> Result<(), ApplyError> {
        if !self.failed {
            match self.tree.apply(batch) {
                Ok(changes) => {
                    self.renderer.apply(&self.tree, &changes);
                    if !changes.retired_channels.is_empty() {
                        (self.retired)(&changes.retired_channels);
                    }
                }
                Err(error) => {
                    // The tree rolled back and the renderer never saw the batch, so
                    // frames keep drawing the last accepted tree.
                    self.failed = true;
                    return Err(error);
                }
            }
            let events = self.renderer.focus_events();
            if !events.is_empty() {
                let callback = self.event.clone();
                cx.defer(move |_| {
                    for event in events {
                        callback(event);
                    }
                });
            }
            cx.notify();
        }
        Ok(())
    }

    /// Completes a pointer release. Returns the press to deliver and its callback, so
    /// the caller can invoke user code after its entity lease ends, and whether ending
    /// the press needs a frame to remove pressed overlays.
    pub(crate) fn release(
        &mut self,
        position: Point<Pixels>,
        primary: bool,
    ) -> (Option<(Event, EventCallback)>, bool) {
        let release = self.renderer.release(&self.tree, position, primary);
        let press = release
            .target
            .filter(|&node| self.deliverable(node))
            .map(|node| {
                (
                    Event {
                        node,
                        kind: EventKind::Press,
                    },
                    self.event.clone(),
                )
            });
        (press, release.repaint)
    }

    /// A press reaches only a live, interested node that is attached to this surface's
    /// root with no hidden ancestor. Geometry can be a frame older than the tree.
    fn deliverable(&self, node: NodeId) -> bool {
        let Some(target) = self.tree.get(node) else {
            return false;
        };
        let interested = matches!(
            target.kind(),
            NodeKind::Element(Kind::View(props) | Kind::Text(props)) if props.press
        );
        let mut ancestor = Some(target);
        while let Some(node) = ancestor {
            if matches!(
                node.kind(),
                NodeKind::Element(Kind::View(props) | Kind::Text(props)) if props.hidden
            ) {
                return false;
            }
            if node.id() == self.root {
                return interested;
            }
            ancestor = node.parent();
        }
        false
    }
}

impl Render for Surface {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let key_down_surface = cx.entity().downgrade();
        let key_up_surface = key_down_surface.clone();
        let snapshot = window
            .is_a11y_active()
            .then(crate::retained::a11y::SharedSnapshot::default);
        let host = div()
            .id("tansy-surface")
            .size_full()
            .track_focus(&self.focus_handle)
            .role(gpui::Role::Group)
            // No tab_index: Tansy traverses its own tree behind this one handle.
            .on_key_down(move |event, _, cx| {
                dispatch_key(&key_down_surface, &event.keystroke, true, event.is_held, cx);
            })
            .on_key_up(move |event, _, cx| {
                dispatch_key(&key_up_surface, &event.keystroke, false, false, cx);
            })
            .child(crate::retained::SurfaceElement::new(
                cx.entity(),
                snapshot.clone(),
            ));
        if let Some(snapshot) = snapshot {
            host.a11y_synthetic_children(move |builder| snapshot.emit(builder))
        } else {
            host
        }
    }
}

/// Delivers after the entity lease ends so callbacks may re-enter the surface.
fn dispatch_key(
    surface: &WeakEntity<Surface>,
    keystroke: &Keystroke,
    down: bool,
    repeat: bool,
    cx: &mut App,
) {
    let delivery = surface.update(cx, |surface, cx| {
        let modifiers = keystroke.modifiers;
        surface.renderer.key(
            &surface.tree,
            &keystroke.key,
            tansy_core::Modifiers {
                control: modifiers.control,
                alt: modifiers.alt,
                shift: modifiers.shift,
                platform: modifiers.platform,
                function: modifiers.function,
            },
            down,
            repeat,
        );
        cx.notify();
        (surface.renderer.focus_events(), surface.event.clone())
    });
    if let Ok((events, callback)) = delivery {
        for event in events {
            callback(event);
        }
    }
}

/// Runs the native application on the calling main thread until quit/window close.
/// The ready callback runs after root registration and receives everything the runner needs.
///
/// # Errors
/// Returns geometry, root registration, startup, window creation, or the first fatal
/// render/apply failure. Fatal sessions discard subsequent queued batches until exit.
pub fn run(
    options: Options,
    callbacks: Callbacks,
    ready: impl FnOnce(NodeId, Handle) + 'static,
    hooks: crate::RunHooks,
) -> Result<(), RunError> {
    if !options.width.is_finite()
        || !options.height.is_finite()
        || options.width <= 0.0
        || options.height <= 0.0
    {
        return Err(RunError::Size);
    }
    let root = NodeId::new(0)?;
    let mut tree = Tree::default();
    tree.add_root(root)?;
    let (batches, receiver) = async_channel::bounded(64);
    let (quit, quit_receiver) = async_channel::bounded(1);
    let result = Rc::new(std::cell::RefCell::new(Err(RunError::Startup)));
    let result_out = result.clone();
    gpui_platform::application().run(move |cx| {
        if let Some(shutdown) = hooks.shutdown {
            install_shutdown(cx, receiver.clone(), result.clone(), shutdown);
        }
        let event: Rc<dyn Fn(Event)> = Rc::from(callbacks.event);
        let bounds = Bounds::centered(None, size(px(options.width), px(options.height)), cx);
        let window = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(options.title.into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            |window, cx| {
                cx.new(|cx| {
                    let mut surface =
                        Surface::new(tree, root, options.background, event, window, cx);
                    surface.retired = callbacks.retired;
                    surface
                })
            },
        );
        let window = match window {
            Ok(window) => window,
            Err(error) => {
                *result.borrow_mut() = Err(RunError::Window(error.into()));
                cx.quit();
                return;
            }
        };
        *result.borrow_mut() = Ok(());
        close_on_window_exit(cx, receiver.clone());
        let failure_result = result.clone();
        receive_batches_observed(
            cx,
            window,
            receiver.clone(),
            Box::new(move |failure| {
                if failure_result.borrow().is_ok() {
                    *failure_result.borrow_mut() = Err(RunError::Apply(failure.clone()));
                }
                (callbacks.error)(failure);
            }),
            hooks.applied,
        );
        receive_quit(cx, quit_receiver, receiver.clone());
        ready(root, Handle { batches, quit });
        cx.activate(true);
        if let Some(mark) = hooks.startup {
            cx.spawn(async move |_| mark("foreground task entered"))
                .detach();
        }
    });
    result_out.replace(Ok(()))
}

pub(crate) fn receive_batches_observed(
    cx: &gpui::App,
    window: gpui::WindowHandle<Surface>,
    receiver: async_channel::Receiver<Batch>,
    error: Box<dyn Fn(ApplyError)>,
    applied: Option<Box<dyn Fn(u64)>>,
) {
    cx.spawn(async move |cx| {
        while let Ok(batch) = receiver.recv().await {
            let result = window.update(cx, |surface, _, cx| surface.apply_observed(batch, cx));
            if let Ok(result) = result {
                observe_result(result, &*error, applied.as_deref());
            } else {
                // The window was removed; wake any backpressured JS sender.
                receiver.close();
                break;
            }
        }
    })
    .detach();
}

pub(crate) fn observe_result(
    result: Result<Option<u64>, ApplyError>,
    error: &dyn Fn(ApplyError),
    applied: Option<&dyn Fn(u64)>,
) {
    match result {
        Err(failure) => error(failure),
        Ok(Some(revision)) => {
            if let Some(callback) = applied {
                callback(revision);
            }
        }
        Ok(None) => {}
    }
}

pub(crate) fn close_on_window_exit(cx: &mut gpui::App, receiver: async_channel::Receiver<Batch>) {
    cx.on_window_closed(move |cx, _| {
        receiver.close();
        cx.quit();
    })
    .detach();
}

pub(crate) fn receive_quit(
    cx: &gpui::App,
    quit: async_channel::Receiver<()>,
    batches: async_channel::Receiver<Batch>,
) {
    cx.spawn(async move |cx| {
        if quit.recv().await.is_ok() {
            batches.close();
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}

pub(crate) fn install_shutdown(
    cx: &gpui::App,
    receiver: async_channel::Receiver<Batch>,
    result: Rc<std::cell::RefCell<Result<(), RunError>>>,
    shutdown: crate::Shutdown,
) {
    let mut shutdown = Some(shutdown);
    cx.on_app_quit(move |_| {
        receiver.close();
        let callback = shutdown.take();
        let outcome = result.replace(Ok(()));
        // Synchronous teardown precedes GPUI's bounded wait for quit futures.
        // GPUI removes quit observers before invocation, so this is one-shot.
        if let Some(callback) = callback {
            callback(outcome);
        }
        async {}
    })
    .detach();
}

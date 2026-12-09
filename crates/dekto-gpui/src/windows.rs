//! The platform windows a session opens beside its main window (MW-1, mw-6a).
//!
//! A commit that opens or closes a window records what it asks for on the session
//! ([`SessionWindows`]) from inside its one session lease, and [`settle`] acts on it
//! right after the commit's update returns, in the same main-thread turn, with no entity
//! lease or window update held: opening a window draws it at once, and that draw reads
//! the session. Closes run first, then opens. A window opened by the commit is built
//! with the commit's share for it applied, so its first frame shows its content.
//!
//! Each window has its own [`Surface`] on the session's one `SessionCore`. It never
//! becomes the app's command target, which stays the main window's, and closing it never
//! quits ([`crate::application::close_on_window_exit`]).

use crate::application::{Surface, correct_traffic_lights, titled_options};
use crate::retained::Renderer;
use crate::session_core::SessionCore;
use crate::window_router::Slice;
use dekto_core::{NodeId, Tree, WindowChange, WindowExtent, WindowSpec, WindowTitlebar};
use gpui::{
    AnyWindowHandle, App, AppContext, Bounds, Context, Entity, Pixels, Point, Size, WeakEntity,
    Window, WindowOptions, point, px, size,
};

/// How far a new window's origin moves from the key window's, in points on each axis:
/// `AppKit`'s cascade step.
pub(crate) const CASCADE: f32 = 22.0;

/// The windows one session opened beside its main window, at most
/// `dekto_core::MAX_WINDOWS - 1`, and the window work of the commit being applied.
#[derive(Default)]
pub(crate) struct SessionWindows {
    open: Vec<SecondaryWindow>,
    /// Empty outside a commit's turn: [`settle`] takes what the commit recorded.
    pending: Pending,
    /// What each new window follows for reduced motion and the scroller style, as the
    /// session's launch set them for its main window; `None` follows neither.
    pub(crate) readers: Option<Readers>,
}

/// A window the session opened: its root, the surface that draws it and its platform
/// window. The surface takes its root's slice of each commit.
pub(crate) struct SecondaryWindow {
    pub(crate) root: NodeId,
    pub(crate) surface: WeakEntity<Surface>,
    pub(crate) window: AnyWindowHandle,
}

/// The platform readers a window's surface follows.
#[derive(Clone, Copy)]
pub(crate) struct Readers {
    pub(crate) motion: fn() -> crate::motion::Preference,
    pub(crate) scroller: fn() -> crate::scroller::Preference,
}

/// What one accepted commit asks of the platform's windows, in op order.
#[derive(Default)]
struct Pending {
    closes: Vec<NodeId>,
    opens: Vec<Opening>,
}

/// A window the commit opened, with the commit's share for it, if it had one.
struct Opening {
    root: NodeId,
    spec: WindowSpec,
    slice: Option<Slice>,
}

impl SessionWindows {
    /// The open windows, in open order.
    pub(crate) fn iter(&self) -> std::slice::Iter<'_, SecondaryWindow> {
        self.open.iter()
    }

    /// Whether the session has no window besides its main one.
    pub(crate) fn is_empty(&self) -> bool {
        self.open.is_empty()
    }

    /// The live surface of the window that draws `root`.
    pub(crate) fn surface(&self, root: NodeId) -> Option<Entity<Surface>> {
        self.open
            .iter()
            .find(|window| window.root == root)
            .and_then(|window| window.surface.upgrade())
    }

    /// Whether no commit's window work waits for [`settle`].
    pub(crate) fn settled(&self) -> bool {
        self.pending.closes.is_empty() && self.pending.opens.is_empty()
    }

    /// Records a commit's window `changes` for [`settle`], with `opened`, the slices
    /// the router made for windows the same commit opened. Called once per commit that
    /// changed a window, inside its session lease.
    pub(crate) fn record(&mut self, changes: &[WindowChange], mut opened: Vec<Slice>) {
        debug_assert!(self.settled(), "the previous commit's windows were settled");
        for change in changes {
            match *change {
                WindowChange::Opened { root, spec } => {
                    // At most `MAX_WINDOWS` opens per commit, each taking its own slice.
                    let slice = opened
                        .iter()
                        .position(|slice| slice.root == root)
                        .map(|index| opened.swap_remove(index));
                    self.pending.opens.push(Opening { root, spec, slice });
                }
                WindowChange::Closed { root } => self.pending.closes.push(root),
            }
        }
        debug_assert!(opened.is_empty(), "only opened windows' slices are held");
    }

    fn register(&mut self, window: SecondaryWindow) {
        debug_assert!(self.open.iter().all(|open| open.root != window.root));
        self.open.push(window);
    }

    /// Forgets the window that draws `root` and returns its platform window. O(open
    /// windows).
    fn unregister(&mut self, root: NodeId) -> Option<AnyWindowHandle> {
        let index = self.open.iter().position(|window| window.root == root)?;
        Some(self.open.remove(index).window)
    }
}

/// Closes, then opens, the platform windows the commit just applied through the main
/// window's surface `main` asked for. Call it after the commit's update returns, with no
/// entity lease and no window update held. Returns whether it opened a window, after
/// which the command loop yields (a fairness bound, not a correctness one). A commit that
/// changed no window costs one read.
pub(crate) fn settle(main: &Entity<Surface>, cx: &mut App) -> bool {
    let core = main.read(cx).core.clone();
    if core.read(cx).windows.settled() {
        return false;
    }
    let pending = core.update(cx, |core, _| std::mem::take(&mut core.windows.pending));
    for root in pending.closes {
        // Forgotten before the platform hears of it, so nothing the close runs can route
        // to the closing surface.
        let window = core.update(cx, |core, _| core.windows.unregister(root));
        if let Some(window) = window {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
    }
    let opened = !pending.opens.is_empty();
    for opening in pending.opens {
        open(main, &core, opening, cx);
    }
    opened
}

/// Opens the platform window for `opening`, cascaded from the session's key window, and
/// builds its surface with the commit's slice applied before the window's first draw.
///
/// When the platform cannot open it, the root keeps no surface: the router keeps routing
/// its changes to a window with nothing to draw them, and the slice's replies and events
/// still reach JS through the main window. Reporting the failure and asking the app to
/// close the window is mw-6b's.
fn open(main: &Entity<Surface>, core: &Entity<SessionCore>, opening: Opening, cx: &mut App) {
    let Opening { root, spec, slice } = opening;
    let (background, close_button_effect, main_window) = {
        let main = main.read(cx);
        (
            main.background,
            main.close_button_effect.clone(),
            main.window,
        )
    };
    let content = size(points(spec.width), points(spec.height));
    let bounds = cascade(key_origin(core, main_window, cx), content)
        .unwrap_or_else(|| Bounds::centered(None, content, cx));
    let name = app_name(cx);
    let (title, _) = declaration(&core.read(cx).tree, root, &name);
    let options = window_options(&spec, title, bounds);
    // Taken by the build; back here when the platform never calls it.
    let slice = std::cell::Cell::new(slice);
    let session = core.clone();
    let built = cx.open_window(options, |window, cx| {
        correct_traffic_lights(window, titlebar(spec.titlebar));
        cx.new(|cx| {
            let mut surface = Surface::secondary(&session, root, background, window, cx);
            surface.close_button_effect = close_button_effect;
            surface.launch_title = name;
            if let Some(slice) = slice.take() {
                surface.apply_first(slice, cx);
            }
            surface.update_window_declaration(cx);
            surface
        })
    });
    if built.is_err()
        && let Some(slice) = slice.take()
    {
        main.update(cx, |main, cx| {
            main.lease(cx, |renderer, core, _| {
                crate::commit::unrendered(renderer, core, &slice.changes);
            });
        });
    }
}

impl Surface {
    /// The surface of a window the session `core` opened to draw its window root `root`,
    /// built inside the platform's open with no lease held. Its renderer starts with the
    /// root alone ([`Renderer::opening`]); [`Surface::apply_first`] derives the content.
    /// It is registered with the session at once, and forgotten when it is dropped, so
    /// a window the platform closes by itself takes no later commit.
    fn secondary(
        core: &Entity<SessionCore>,
        root: NodeId,
        background: Option<dekto_core::Color>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (renderer, readers) = {
            let session = core.read(cx);
            (
                Renderer::opening(&session.tree, root),
                session.windows.readers,
            )
        };
        let mut surface = Self::on_session(core.clone(), renderer, root, background, window, cx);
        if let Some(readers) = readers {
            surface.follow_motion((readers.motion)(), cx);
            surface.follow_scroller_style((readers.scroller)(), cx);
        }
        let session = core.downgrade();
        cx.on_release(move |_, cx| {
            // A window closes from inside other updates, the session's among them.
            cx.defer(move |cx| {
                let _ = session.update(cx, |core, _| core.windows.unregister(root));
            });
        })
        .detach();
        let registered = SecondaryWindow {
            root,
            surface: cx.weak_entity(),
            window: window.window_handle(),
        };
        core.update(cx, |core, _| core.windows.register(registered));
        surface
    }

    /// Applies `slice`, the opening commit's share for this new window, as every later
    /// commit's share is applied ([`Surface::apply_slice`]), then posts the focus events
    /// it derived.
    fn apply_first(&mut self, slice: Slice, cx: &mut Context<Self>) {
        let surface = cx.weak_entity();
        let surface_id = cx.entity_id();
        let core = self.core.clone();
        let composing = core.update(cx, |core, cx| {
            self.apply_slice(core, slice, false, &surface, surface_id, cx)
        });
        debug_assert!(composing.is_none(), "a new window has no composition");
        self.deliver_deferred(cx);
    }
}

/// The options a window opened with `spec` gets: its initial content size in `bounds`,
/// its minimum size, whether it resizes, its titlebar and `title`.
pub(crate) fn window_options(
    spec: &WindowSpec,
    title: String,
    bounds: Bounds<Pixels>,
) -> WindowOptions {
    WindowOptions {
        is_resizable: spec.resizable,
        ..titled_options(title, titlebar(spec.titlebar), minimum(spec), bounds)
    }
}

/// `spec`'s minimum content size as GPUI takes it: `None` when it declares none, else
/// both axes, an undeclared one as 0 (no minimum on it), as the launch window's.
fn minimum(spec: &WindowSpec) -> Option<Size<Pixels>> {
    if spec.min_width.is_none() && spec.min_height.is_none() {
        return None;
    }
    let axis = |extent: Option<WindowExtent>| extent.map_or(px(0.0), points);
    Some(size(axis(spec.min_width), axis(spec.min_height)))
}

fn titlebar(titlebar: WindowTitlebar) -> crate::Titlebar {
    match titlebar {
        WindowTitlebar::Standard => crate::Titlebar::Standard,
        WindowTitlebar::Transparent { height } => crate::Titlebar::Transparent {
            height: narrow(height.get()),
        },
    }
}

fn points(extent: WindowExtent) -> Pixels {
    px(narrow(extent.get()))
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "window extents are at most MAX_MAGNITUDE (2^24) points, which f32 holds"
)]
fn narrow(value: f64) -> f32 {
    value as f32
}

/// Where a window of `content` size opens: [`CASCADE`] points right of and below `key`,
/// the origin of the session's key window; `None` without one, to be centred.
pub(crate) fn cascade(key: Option<Point<Pixels>>, content: Size<Pixels>) -> Option<Bounds<Pixels>> {
    key.map(|origin| Bounds {
        origin: origin + point(px(CASCADE), px(CASCADE)),
        size: content,
    })
}

/// The origin of the app's key window when it is one of the session's: its main window
/// `main` or a window it opened.
fn key_origin(
    core: &Entity<SessionCore>,
    main: AnyWindowHandle,
    cx: &mut App,
) -> Option<Point<Pixels>> {
    let key = cx.active_window()?;
    let ours = key == main || core.read(cx).windows.iter().any(|open| open.window == key);
    if !ours {
        return None;
    }
    key.update(cx, |_, window, _| window.bounds().origin).ok()
}

/// The app's name, which a window that declares no title shows.
pub(crate) fn app_name(cx: &App) -> String {
    cx.try_global::<crate::app_menu::WindowMenu>()
        .map_or("Dekto", |menu| menu.app_name.as_str())
        .to_owned()
}

/// The title and edited state `root`'s window declaration asks for, or `fallback` and a
/// clean state when it declares none.
pub(crate) fn declaration(tree: &Tree, root: NodeId, fallback: &str) -> (String, bool) {
    let declaration = tree.window_declaration(root);
    let title = declaration.map_or_else(|| fallback.to_owned(), |value| value.title.clone());
    (title, declaration.is_some_and(|value| value.edited))
}

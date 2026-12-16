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
//! quits ([`crate::application::close_on_window_exit`]). It samples its own environment
//! under its root from the moment it opens, through the main window's delivery (mw-7),
//! and the session posts `window_key` when key status moves between its windows.
//!
//! The person closing a window (its close button, Close Window) does not close it while
//! its session runs JS: the app is asked to (`request_close` on its root) and closes it
//! by a commit, or, when the window is not `closable`, nothing happens (mw-6b). Once the
//! session failed or stopped, no JS will answer, so the window closes natively. A window
//! the platform cannot open is reported and the app is asked to close it, as if the
//! person had; the session goes on.
//!
//! A window opened while the person has the app hidden (Cmd-H, Hide Others) opens off
//! screen and comes up when the app does ([`crate::main_window::hold`]).

use crate::application::{Surface, correct_traffic_lights, titled_options};
use crate::retained::Renderer;
use crate::session_core::SessionCore;
use crate::window_router::Slice;
use dekto_core::{
    Event, EventKind, NodeId, Tree, WindowChange, WindowExtent, WindowSpec, WindowTitlebar,
};
use gpui::{
    AnyWindowHandle, App, AppContext, Bounds, Context, Entity, Pixels, Point, Size, WeakEntity,
    Window, WindowHandle, WindowOptions, point, px, size,
};

/// How far a new window's origin moves from the key window's, in points on each axis:
/// `AppKit`'s cascade step.
pub(crate) const CASCADE: f32 = 22.0;

/// The windows one session opened beside its main window, at most
/// `dekto_core::MAX_WINDOWS - 1`, and the window work of the commit being applied.
pub(crate) struct SessionWindows {
    open: Vec<SecondaryWindow>,
    /// Empty outside a commit's turn: [`settle`] takes what the commit recorded.
    pending: Pending,
    /// What each new window follows for reduced motion and the scroller style, as the
    /// session's launch set them for its main window; `None` follows neither.
    pub(crate) readers: Option<Readers>,
    /// Opens each platform window: the platform's own ([`platform_open`]), or a stand-in
    /// that refuses, because no test platform can fail to open one.
    pub(crate) opener: Opener,
    /// The key window ([`Surface::key_changed`]).
    key: Key,
}

impl Default for SessionWindows {
    fn default() -> Self {
        Self {
            open: Vec::new(),
            pending: Pending::default(),
            readers: None,
            opener: platform_open,
            key: Key::default(),
        }
    }
}

/// Builds a new window's surface inside the platform's open, before its first draw.
pub(crate) type Build<'a> = Box<dyn FnOnce(&mut Window, &mut App) -> Entity<Surface> + 'a>;

/// Opens a platform window with these options and the surface the build makes, and
/// returns whether the platform opened it. The build runs only when it did.
pub(crate) type Opener = fn(WindowOptions, Build<'_>, &mut App) -> bool;

/// The platform's opener.
fn platform_open(options: WindowOptions, build: Build<'_>, cx: &mut App) -> bool {
    cx.open_window(options, build).is_ok()
}

/// Which of the session's windows last became key, and the main window's watch, which
/// starts when the session opens its first window beside it (mw-7).
#[derive(Default)]
struct Key {
    /// The root of the window that last became key or opened, as JS records it; `None`
    /// for the main window, key before any window opens beside it. A window that closes
    /// stays named here, so the next window to become key is announced.
    root: Option<NodeId>,
    main_watch: Option<gpui::Subscription>,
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

    /// The platform window that draws `root`, while its surface lives: where a file panel
    /// for `root` is a sheet. `None` for a root no open window draws.
    pub(crate) fn window(&self, root: NodeId) -> Option<WindowHandle<Surface>> {
        let open = self.open.iter().find(|window| window.root == root)?;
        open.surface.upgrade()?;
        let Some(window) = open.window.downcast() else {
            unreachable!("every window a session opens is opened with a `Surface` root (`Build`)")
        };
        Some(window)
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

    /// Forgets every open window and returns their platform windows, for a replacement
    /// to [`remove`] once its own window update returns: the replaced session's windows
    /// close with it, and nothing the closes run reaches it.
    pub(crate) fn take_all(&mut self) -> Vec<AnyWindowHandle> {
        self.open.drain(..).map(|window| window.window).collect()
    }
}

/// Removes `windows` from the platform, without asking anyone. Call it with no entity
/// lease and no window update held; a window already gone is skipped.
pub(crate) fn remove(windows: impl IntoIterator<Item = AnyWindowHandle>, cx: &mut App) {
    for window in windows {
        let _ = window.update(cx, |_, window, _| window.remove_window());
    }
}

/// What closing a window by hand does now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Closing {
    /// It closes natively: the main window (which quits), a window whose root a commit
    /// already closed, or any window once its session runs no JS.
    Native,
    /// It stays, and the app is asked to close it.
    Ask,
    /// Nothing happens: it opened with `closable: false`.
    Refused,
}

/// What closing the window that draws `root` by hand does now, read from the session
/// when it is asked, never cached.
fn closing(core: &SessionCore, root: NodeId) -> Closing {
    match core.tree.window_spec(root) {
        // The main window has no spec; a closed window's spec is gone.
        None => Closing::Native,
        // No JS will answer once the session failed, stopped or was replaced.
        Some(_) if core.failed || core.stopped => Closing::Native,
        Some(spec) if spec.closable => Closing::Ask,
        Some(_) => Closing::Refused,
    }
}

/// Whether the window that draws `root` can be closed by hand now: its close button is
/// enabled exactly then (an in-window sheet aside).
pub(crate) fn closable(core: &SessionCore, root: NodeId) -> bool {
    closing(core, root) != Closing::Refused
}

/// Asks to close the window that draws `root` as its close button or Close Window does.
/// Returns whether it closes natively now; otherwise it stays open, and the app is
/// asked to close it (`request_close` on `root`) unless it is not closable.
pub(crate) fn close_requested(core: &Entity<SessionCore>, root: NodeId, cx: &mut App) -> bool {
    match closing(core.read(cx), root) {
        Closing::Native => true,
        Closing::Ask => {
            request_close(core, root, cx);
            false
        }
        Closing::Refused => false,
    }
}

/// Posts `request_close` on `root` after the current lease ends.
fn request_close(core: &Entity<SessionCore>, root: NodeId, cx: &mut App) {
    let event = Event {
        node: root,
        kind: EventKind::RequestClose,
    };
    core.update(cx, |core, cx| core.post_events(vec![event], cx));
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
    if !pending.opens.is_empty() {
        watch_main_key(main, &core, cx);
    }
    for root in pending.closes {
        // Forgotten before the platform hears of it, so nothing the close runs can route
        // to the closing surface.
        let window = core.update(cx, |core, _| core.windows.unregister(root));
        remove(window, cx);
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
/// still reach JS through the main window. The failure is reported
/// ([`crate::RenderDiagnostic::WindowOpen`]) and the app is asked to close the window,
/// whether or not it is closable; the session goes on.
fn open(main: &Entity<Surface>, core: &Entity<SessionCore>, opening: Opening, cx: &mut App) {
    let Opening { root, spec, slice } = opening;
    let (background, close_button_effect, titlebar_wash, main_window) = {
        let main = main.read(cx);
        (
            main.background,
            main.close_button_effect.clone(),
            main.titlebar_wash.beside(titlebar(spec.titlebar)),
            main.window,
        )
    };
    let content = size(points(spec.width), points(spec.height));
    let bounds = cascade(key_origin(core, main_window, cx), content)
        .unwrap_or_else(|| Bounds::centered(None, content, cx));
    let name = app_name(cx);
    let (title, _) = declaration(&core.read(cx).tree, root, &name);
    let options = window_options(&spec, title, bounds);
    let lent = crate::application::environment::lend(main, cx);
    // The front a menu-bar-only app gave back is undone for it. An app the person hid is
    // not: `AppKit` would unhide it for a window put on screen, so this one waits.
    crate::main_window::return_from_back(cx);
    let held = crate::main_window::hidden_by_person(cx);
    let options = WindowOptions {
        show: !held,
        ..options
    };
    // Taken by the build; back here when the platform never calls it.
    let slice = std::cell::Cell::new(slice);
    let session = core.clone();
    let opener = core.read(cx).windows.opener;
    let built = opener(
        options,
        Box::new(|window, cx| {
            correct_traffic_lights(window, titlebar(spec.titlebar));
            cx.new(|cx| {
                let mut surface = Surface::secondary(&session, root, background, window, cx);
                surface.close_button_effect = close_button_effect;
                surface.titlebar_wash = titlebar_wash;
                surface.launch_title = name;
                if let Some(slice) = slice.take() {
                    surface.apply_first(slice, cx);
                }
                surface.update_window_declaration(cx);
                if let Some(lent) = lent {
                    surface.install_beside(window, cx, lent, titlebar(spec.titlebar));
                }
                surface
            })
        }),
        cx,
    );
    if built {
        // JS takes a window it opens as key (mw-8b), so native does too: the window that
        // becomes key next, the main window included, is announced even when this one
        // never became key (an app in the background), and this one becoming key is not.
        core.update(cx, |core, _| core.windows.key.root = Some(root));
        // Forgotten already if the platform closed it while opening it.
        if held && let Some(window) = core.read(cx).windows.window(root) {
            crate::main_window::hold(window.into(), cx);
        }
    } else {
        if let Some(slice) = slice.take() {
            main.update(cx, |main, cx| {
                main.lease(cx, |renderer, core, _| {
                    crate::commit::unrendered(renderer, core, &slice.changes);
                });
            });
        }
        refused(core, root, cx);
    }
}

/// Reports that the platform refused to open `root`'s window and asks the app to close
/// it, both after the current lease ends, in that order.
fn refused(core: &Entity<SessionCore>, root: NodeId, cx: &mut App) {
    let diagnostic = core.read(cx).diagnostic.clone();
    cx.defer(move |_| diagnostic(crate::RenderDiagnostic::WindowOpen { root }));
    request_close(core, root, cx);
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
        surface.ask_before_closing(window, cx);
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
        let key = cx.observe_window_activation(window, Self::key_changed);
        surface.subscriptions = gpui::Subscription::join(
            std::mem::replace(&mut surface.subscriptions, gpui::Subscription::new(|| {})),
            key,
        );
        let registered = SecondaryWindow {
            root,
            surface: cx.weak_entity(),
            window: window.window_handle(),
        };
        core.update(cx, |core, _| core.windows.register(registered));
        surface
    }

    /// Has the platform ask before it closes this window (its close button, `AppKit`'s
    /// close), with [`close_requested`]'s answer: a window whose session runs JS stays,
    /// and the app is asked to close it.
    fn ask_before_closing(&self, window: &Window, cx: &App) {
        let session = self.core.downgrade();
        let root = self.root;
        window.on_window_should_close(cx, move |_, cx| {
            session
                .upgrade()
                .is_none_or(|core| close_requested(&core, root, cx))
        });
    }

    /// Posts `window_key` on this window's root when the window becomes key and the
    /// session's key window was another of its windows (mw-7): not when the app comes
    /// back from another app with this window key, not when a window resigns key, never
    /// in a session with no window beside its main one, and never once it failed.
    fn key_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !window.is_window_active() {
            return;
        }
        let root = self.root;
        self.core.update(cx, |core, cx| {
            if core.failed {
                return;
            }
            let previous = core.windows.key.root.replace(root).unwrap_or(core.root);
            if previous != root {
                core.post_events(
                    vec![Event {
                        node: root,
                        kind: EventKind::WindowKey,
                    }],
                    cx,
                );
            }
        });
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

/// Watches the main window `main` of the session `core` become key, from the first time
/// the session opens a window beside it: until then key status cannot move between the
/// session's windows.
fn watch_main_key(main: &Entity<Surface>, core: &Entity<SessionCore>, cx: &mut App) {
    if core.read(cx).windows.key.main_watch.is_some() {
        return;
    }
    let window = main.read(cx).window;
    let watch = window.update(cx, |_, window, cx| {
        main.update(cx, |_, cx| {
            cx.observe_window_activation(window, Surface::key_changed)
        })
    });
    // A main window already gone has no key status left to watch.
    if let Ok(watch) = watch {
        core.update(cx, |core, _| core.windows.key.main_watch = Some(watch));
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

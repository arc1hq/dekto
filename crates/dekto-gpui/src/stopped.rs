//! The notice a window shows over the last frame of an app that stopped: because of an
//! uncaught error, or because its JavaScript stopped or never started
//! ([`crate::Handle::show_stopped`], [`crate::Handle::try_show_stopped`]). Without it the
//! frame only freezes and the person using the app is told nothing.
//!
//! It is one GPUI `div` the surface adds after its retained element, so it is drawn over
//! the frame and every root layer, and it is built only once the app stopped: the
//! retained renderer's frame path is untouched, and a running app's render pays one
//! `Option` test. Its inks are the window palette's (`window_background` and the label
//! ink, under a sheet's backdrop wash), read at every render, so it follows a later
//! appearance change in Light and Dark without a commit. The text is fixed: an
//! exception's message is the app's own text, of any length, and the terminal already
//! shows it. There is no button: nothing restarts an app's JavaScript in its window.
//!
//! Assistive technology gets it from Dekto's own accessibility publication, not from
//! the `div`: [`announcement`] is published after the retained tree's nodes under the
//! surface's host (`retained::a11y::SharedSnapshot::emit`). A GPUI role on the `div`
//! made its node a child of the host, whose children Dekto's publication replaces, so
//! the node had no parent and AccessKit's consumer panicked on the update.
use crate::{application::Surface, selection_colors::SelectionColors};
use gpui::{
    App, Context, InteractiveElement, IntoElement, ParentElement, Styled,
    accesskit::{self, Live, Role},
    div, px, relative,
};

/// What the notice says.
pub(crate) const STOPPED_TEXT: &str = "This app stopped because of an error.";

/// The notice's element id and debug selector; tests find its drawn bounds by it.
pub(crate) const NOTICE: &str = "dekto-stopped";

/// The system font's body size and line height in points, as `AppKit` sets label text.
const TEXT_SIZE: f32 = 13.0;
const LINE_HEIGHT: f32 = 16.0;

/// The panel's padding and corner radius in points.
const PADDING_X: f32 = 20.0;
const PADDING_Y: f32 = 12.0;
const RADIUS: f32 = 10.0;

/// The inks the notice is drawn in, from a window palette.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct NoticeInks {
    /// The wash over the frozen frame: a sheet's backdrop.
    pub(crate) wash: gpui::Hsla,
    /// The panel's fill: the window background.
    pub(crate) panel: gpui::Hsla,
    /// The text: the label ink.
    pub(crate) text: gpui::Hsla,
}

impl NoticeInks {
    /// The inks for a window whose palette is `colors`.
    pub(crate) fn of(colors: &SelectionColors) -> Self {
        Self {
            wash: colors.sheet_backdrop,
            panel: colors.window_background,
            text: colors.ink.label,
        }
    }
}

/// The notice: a window-filling wash with the text centred on a panel. It takes no
/// input, so the frozen frame below behaves as it did before the app stopped.
fn notice(inks: NoticeInks) -> impl IntoElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(inks.wash)
        .child(
            div()
                .id(NOTICE)
                .debug_selector(|| NOTICE.to_owned())
                .max_w(relative(0.8))
                .px(px(PADDING_X))
                .py(px(PADDING_Y))
                .rounded(px(RADIUS))
                .bg(inks.panel)
                .text_color(inks.text)
                .text_size(px(TEXT_SIZE))
                .line_height(px(LINE_HEIGHT))
                .child(STOPPED_TEXT),
        )
}

/// The notice's accessibility node: an alert named by the fixed text. Its value is the
/// same text and it is assertive, so the macOS adapter announces it when it appears
/// (`accesskit_macos` 0.26.3 event.rs:236), and a later read of the window finds it.
pub(crate) fn announcement() -> accesskit::Node {
    let mut node = accesskit::Node::new(Role::Alert);
    node.set_label(STOPPED_TEXT);
    node.set_value(STOPPED_TEXT);
    node.set_live(Live::Assertive);
    node
}

impl Surface {
    /// Shows the notice from the next frame on, for as long as this surface is the
    /// window's, and on every window its session opened beside it (mw-6b), which close
    /// natively from then on, and gives the status items the stopped menu (TRAY-1). Its
    /// session's earlier commits and alerts were applied first.
    pub(crate) fn show_stopped(&mut self, cx: &mut Context<Self>) {
        // The stop is what the window says from here on.
        self.dev_notice = None;
        let (shown, beside) = self.core.update(cx, |core, _| {
            let beside: Vec<_> = core
                .windows
                .iter()
                .map(|window| window.surface.clone())
                .collect();
            (std::mem::replace(&mut core.stopped, true), beside)
        });
        if !shown {
            self.end_secure_input(cx);
            self.draw_with_bar(cx);
            cx.notify();
            for surface in beside {
                // A window that is gone shows no notice.
                let _ = surface.update(cx, |surface, cx| {
                    surface.draw_with_bar(cx);
                    cx.notify();
                });
            }
            let session = cx.entity_id();
            self.core
                .update(cx, |core, cx| core.update_status_items(session, cx));
        }
    }

    /// The notice once the app stopped, in the palette the renderer paints with now.
    pub(crate) fn stop_notice(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        self.core
            .read(cx)
            .stopped
            .then(|| notice(NoticeInks::of(self.renderer.selection_colors())))
    }

    /// What this frame lays over the whole page: its sheets' wash and, once the app stopped,
    /// the notice's on it.
    pub(crate) fn page_wash(&self, cx: &App) -> Option<gpui::Hsla> {
        if !self.core.read(cx).stopped {
            return self.renderer.sheet_wash();
        }
        let inks = NoticeInks::of(self.renderer.selection_colors());
        Some(self.renderer.sheet_wash_under(inks.wash))
    }

    /// What the next frame lays over the whole page, as the session stands: the wash of the
    /// latest frame, unless a sheet or the notice has come or gone at one stroke since.
    pub(crate) fn standing_wash(&self, cx: &App) -> Option<gpui::Hsla> {
        let core = self.core.read(cx);
        let notice = core
            .stopped
            .then(|| NoticeInks::of(self.renderer.selection_colors()).wash);
        self.renderer.standing_wash(&core.tree, notice)
    }

    /// The notice's accessibility node once the app stopped.
    pub(crate) fn stop_announcement(&self, cx: &App) -> Option<accesskit::Node> {
        self.core.read(cx).stopped.then(announcement)
    }
}

//! The strip `dekto dev` shows over an app that runs on while its build fails
//! ([`crate::Handle::show_dev_notice`], HOT-1). Nothing else in the window says that what it
//! shows is older than the sources.
//!
//! It is one GPUI `div` the surface adds after its retained element, as the stop notice is
//! ([`crate::stopped`]): absolutely placed, so no layout moves, and drawn over every root
//! layer. A surface without one pays one `Option` test per render. Only a session's main
//! window has it: its state is on the [`Surface`], and nothing sets it on another one.
//!
//! It takes a press on its own box, which would otherwise reach the app's content below it,
//! and nothing else: no focus, no key, no scroll, and no release or move, because a press or
//! a drag that began in the app must end there wherever the pointer is.
//!
//! Its text comes from a line of another process, so only a [`DevNotice`] can be drawn.
use crate::{application::Surface, system_colors::SystemColors};
use dekto_core::SystemColor;
use gpui::{
    AsyncApp, Context, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, WindowHandle,
    accesskit::{self, Live, Role},
    div, px, relative,
};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Characters of a notice that are kept; the strip is one line, which a window cuts sooner.
pub(crate) const MAX_NOTICE_CHARACTERS: usize = 512;

/// The strip's element id and debug selector; tests find its drawn bounds by it.
pub(crate) const STRIP: &str = "dekto-dev-notice";

/// The system font's small label size and its line height in points.
const TEXT_SIZE: f32 = 12.0;
const LINE_HEIGHT: f32 = 16.0;

/// The strip's distance from the window's bottom and side edges, in points.
const MARGIN: f32 = 12.0;

/// The strip's padding, corner radius and the gap between the mark and the text, in points.
const PADDING_X: f32 = 10.0;
const PADDING_Y: f32 = 6.0;
const RADIUS: f32 = 8.0;
const GAP: f32 = 8.0;

/// The diameter of the mark that says it is an error, in points.
const MARK: f32 = 8.0;

/// One line of text for the strip over a running app: not empty, at most 512 characters and
/// the "…" that stands for the rest, with U+FFFD for each control character, line separator
/// and character that would reorder the text around it. Cloning shares the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DevNotice(SharedString);

impl DevNotice {
    /// `text` made fit to draw, or `None` if it is blank.
    #[must_use]
    pub fn new(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let mut characters = text.chars();
        let mut line: String = characters
            .by_ref()
            .take(MAX_NOTICE_CHARACTERS)
            .map(|character| {
                if is_drawable(character) {
                    character
                } else {
                    char::REPLACEMENT_CHARACTER
                }
            })
            .collect();
        if characters.next().is_some() {
            line.push('…');
        }
        Some(Self(line.into()))
    }

    /// The text as drawn.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.0
    }
}

/// Whether `character` can be part of one line without breaking it or turning what follows
/// it around. Marks of any script are: the strip clips what they draw outside it.
fn is_drawable(character: char) -> bool {
    !character.is_control()
        && !matches!(
            character,
            '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
        )
}

/// The inks the strip is drawn in, from a window's system colours (HUE-1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct StripInks {
    pub(crate) panel: gpui::Hsla,
    pub(crate) border: gpui::Hsla,
    pub(crate) text: gpui::Hsla,
    pub(crate) mark: gpui::Hsla,
}

impl StripInks {
    /// The inks for a window whose system colours are `colors`.
    pub(crate) fn of(colors: &SystemColors) -> Self {
        Self {
            panel: colors.get(SystemColor::WindowBackground),
            border: colors.get(SystemColor::Separator),
            text: colors.get(SystemColor::Label),
            mark: colors.get(SystemColor::Destructive),
        }
    }
}

/// The strip: its text on one line beside a mark, centred above the window's bottom edge,
/// where no titlebar or window button is. The element around it only places it.
fn strip(notice: &DevNotice, inks: StripInks) -> impl IntoElement + use<> {
    let text = notice.0.clone();
    let spoken = text.clone();
    div()
        .absolute()
        .bottom(px(MARGIN))
        .left(px(MARGIN))
        .right(px(MARGIN))
        .flex()
        .justify_center()
        .child(
            div()
                .id(STRIP)
                .debug_selector(|| STRIP.to_owned())
                .role(Role::Status)
                .a11y_synthetic_children(move |builder| announce(builder.parent_node(), &spoken))
                .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
                .flex()
                .items_center()
                .gap(px(GAP))
                .max_w(relative(1.0))
                .overflow_hidden()
                .px(px(PADDING_X))
                .py(px(PADDING_Y))
                .rounded(px(RADIUS))
                .border_1()
                .border_color(inks.border)
                .bg(inks.panel)
                .text_color(inks.text)
                .text_size(px(TEXT_SIZE))
                .line_height(px(LINE_HEIGHT))
                .child(
                    div()
                        .flex_none()
                        .size(px(MARK))
                        .rounded(px(MARK / 2.0))
                        .bg(inks.mark),
                )
                .child(div().min_w_0().truncate().child(text)),
        )
}

/// Makes `node`, which GPUI gave the strip's role and bounds, a polite live region that says
/// `text`. The macOS adapter announces one when it appears and when its value changes
/// (`accesskit_macos` 0.26.3 event.rs), so each text is heard once. GPUI's elements have no
/// property for a live region; its hook for an element's synthetic children reaches the node.
pub(crate) fn announce(node: &mut accesskit::Node, text: &str) {
    node.set_label(text);
    node.set_value(text);
    node.set_live(Live::Polite);
}

impl Surface {
    /// Shows `notice` from the next frame on in place of the one before, or none. An app
    /// that failed or stopped gets none: what its window says then is that.
    pub(crate) fn show_dev_notice(&mut self, notice: Option<DevNotice>, cx: &mut Context<Self>) {
        let core = self.core.read(cx);
        let notice = notice.filter(|_| !core.failed && !core.stopped);
        if self.dev_notice != notice {
            self.dev_notice = notice;
            cx.notify();
        }
    }

    /// The strip while there is a notice, in the system colours the renderer paints with now.
    pub(crate) fn dev_strip(&self) -> Option<impl IntoElement + use<>> {
        let notice = self.dev_notice.as_ref()?;
        Some(strip(notice, StripInks::of(self.renderer.system_colors())))
    }
}

/// The newest notice a session was given, shared by both ends of its lane.
#[derive(Clone, Default)]
pub(crate) struct Newest(Arc<Mutex<Option<DevNotice>>>);

impl Newest {
    pub(crate) fn get(&self) -> Option<DevNotice> {
        self.slot().clone()
    }

    fn slot(&self) -> MutexGuard<'_, Option<DevNotice>> {
        // Held only to move or clone a whole value, so a poisoned one is still whole.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The sending end of one session's lane, which its handles share: the newest notice and a
/// one-slot wake.
#[derive(Clone)]
pub(crate) struct Posts {
    newest: Newest,
    wake: async_channel::Sender<()>,
}

/// The main thread's end of one session's lane.
pub(crate) struct Receiver {
    pub(crate) newest: Newest,
    wake: async_channel::Receiver<()>,
}

/// A connected lane without a notice.
pub(crate) fn lane() -> (Posts, Receiver) {
    let newest = Newest::default();
    let (wake, woken) = async_channel::bounded(1);
    (
        Posts {
            newest: newest.clone(),
            wake,
        },
        Receiver {
            newest,
            wake: woken,
        },
    )
}

impl Posts {
    /// Makes `notice` the newest and wakes the main thread, without waiting for it: a wake
    /// already pending will read it, and a closed lane (its session replaced, its window
    /// gone) drops it.
    pub(crate) fn post(&self, notice: Option<DevNotice>) {
        *self.newest.slot() = notice;
        let _ = self.wake.try_send(());
    }
}

impl Receiver {
    /// Gives each newest notice to `window`'s surface as it arrives, until the lane closes or
    /// the task is dropped with its session. While the window shows a replaced session's last
    /// frame it has no surface, and the session's own takes the newest notice when it is shown.
    pub(crate) async fn run(self, window: WindowHandle<Surface>, cx: &mut AsyncApp) {
        while self.wake.recv().await.is_ok() {
            let _ = window.update(cx, |surface, _, cx| {
                surface.show_dev_notice(self.newest.get(), cx);
            });
        }
    }
}

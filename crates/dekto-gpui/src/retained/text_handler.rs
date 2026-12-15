//! The platform text handler a focused input registers with GPUI.
use super::input::PlatformText;
use crate::application::Surface;
use gpui::{App, Bounds, ClipboardItem, ElementInputHandler, Entity, InputHandler, Pixels};
use gpui::{Point, TextInputConfiguration, UTF16Selection, Window};
use std::ops::Range;

/// `inner`, with its own answer to whether a held letter may open the system's accent
/// popup. GPUI's `ElementInputHandler` always says yes and the popup shows the letter, so
/// a `secure` input says no and the held letter repeats instead (PWD-1).
pub(super) struct TextHandler<H> {
    pub(super) inner: H,
    pub(super) press_and_hold: bool,
}

impl TextHandler<ElementInputHandler<Surface>> {
    /// The handler for `text`, which answers from `surface`.
    pub(super) fn of_surface(text: PlatformText, surface: Entity<Surface>) -> Self {
        Self {
            inner: ElementInputHandler::new(text.content, surface),
            press_and_hold: text.press_and_hold,
        }
    }
}

/// Hands each method to `inner`. The list is every other method of `InputHandler` at the
/// pinned GPUI: most have a default body, so one left out would compile and answer wrongly.
macro_rules! forward {
    ($(fn $name:ident($($argument:ident: $type:ty),*) $(-> $result:ty)?;)*) => {$(
        fn $name(&mut self, $($argument: $type,)* window: &mut Window, cx: &mut App) $(-> $result)? {
            self.inner.$name($($argument,)* window, cx)
        }
    )*};
}

impl<H: InputHandler> InputHandler for TextHandler<H> {
    fn apple_press_and_hold_enabled(&mut self) -> bool {
        self.press_and_hold
    }

    forward! {
        fn selected_text_range(ignore_disabled: bool) -> Option<UTF16Selection>;
        fn marked_text_range() -> Option<Range<usize>>;
        fn text_for_range(range: Range<usize>, adjusted: &mut Option<Range<usize>>) -> Option<String>;
        fn replace_text_in_range(range: Option<Range<usize>>, text: &str);
        fn replace_and_mark_text_in_range(range: Option<Range<usize>>, text: &str, selected: Option<Range<usize>>);
        fn unmark_text();
        fn paste(item: ClipboardItem);
        fn bounds_for_range(range: Range<usize>) -> Option<Bounds<Pixels>>;
        fn selection_bounds_for_range(range: Range<usize>) -> Vec<Bounds<Pixels>>;
        fn character_index_for_point(point: Point<Pixels>) -> Option<usize>;
        fn set_selected_text_range(range: Range<usize>);
        fn element_bounds() -> Option<Bounds<Pixels>>;
        fn text_length_utf16() -> Option<usize>;
        fn accepts_text_input() -> bool;
        fn text_input_editable_range() -> Option<Range<usize>>;
        fn prefers_ime_for_printable_keys() -> bool;
        fn text_input_configuration() -> TextInputConfiguration;
    }
}

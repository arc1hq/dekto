//! How a node takes the native focus (HUE-1).

#[cfg(feature = "serde")]
mod wire;

/// Which input gives a node the native focus. [`Focusable::takes_focus`] is the question
/// almost every reader has; only a primary press tells the last two apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Focusable {
    /// Nothing focuses it; wire `false`.
    #[default]
    No,
    /// Tab, arrow keys in a focus group, assistive technology and a focus request focus it.
    /// A primary press on it, or on content inside it that takes no focus itself, leaves
    /// the focus where it is and looks no further up for a node to focus; wire `"keyboard"`.
    Keyboard,
    /// A primary press focuses it as well; wire `true`.
    Yes,
}

impl Focusable {
    /// Whether the node can hold the focus at all, however it got there.
    #[must_use]
    pub const fn takes_focus(self) -> bool {
        !matches!(self, Self::No)
    }
}

impl From<bool> for Focusable {
    fn from(focusable: bool) -> Self {
        if focusable { Self::Yes } else { Self::No }
    }
}

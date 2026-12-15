//! What keys and the native Edit menu ask of a focused `TextInput`: the key map, the
//! caret motions it names, clipboard text and Edit-menu availability.
use crate::retained::Renderer;
use dekto_core::{Tree, editing::EditCommand};

impl Renderer {
    /// What the native Edit menu can act on now: the single rule its items' listeners
    /// are registered by. A focused input wins; without one (nothing focused, a
    /// non-input focus target, an input hidden in a closed modal) the window's text
    /// selection is the target, and with neither every item is unavailable.
    pub(crate) fn edit_availability(&self, tree: &Tree) -> EditAvailability {
        let Some(id) = self.focused_input(tree) else {
            return self.text_edit_availability();
        };
        let Some(dekto_core::NodeKind::Element(dekto_core::Kind::TextInput(input))) =
            tree.get(id).map(dekto_core::NodeRef::kind)
        else {
            unreachable!("the focused input is a live TextInput");
        };
        // The same test the Copy key makes before it writes the clipboard.
        let selected = tree
            .edit_state(id)
            .is_some_and(|edit| !edit.selected_text().is_empty());
        EditAvailability::Input {
            editable: input.editable,
            selected,
            secure: input.secure,
        }
    }
}

/// Whether node `id` is a `secure` `TextInput`, whose text neither the clipboard nor the
/// platform may read (PWD-1).
pub(crate) fn is_secure(tree: &Tree, id: dekto_core::NodeId) -> bool {
    matches!(
        tree.get(id).map(dekto_core::NodeRef::kind),
        Some(dekto_core::NodeKind::Element(dekto_core::Kind::TextInput(input))) if input.secure
    )
}

/// What a key-down does to a focused `TextInput` before any platform text input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum KeyAction {
    /// A native editing command.
    Edit(EditCommand<'static>),
    /// Copy the nonempty selection, optionally deleting it through the edit path.
    Copy { cut: bool },
    /// Paste bounded plain text through the edit path.
    Paste,
    /// Enter: submit, never a newline.
    Submit,
    /// Tab: focus traversal already ran; the key must not reach text input as `\t`.
    Traverse,
    /// A multiline caret move whose target depends on the wrapped rows.
    Caret {
        motion: Motion,
        /// Keep the anchor (Shift).
        extend: bool,
    },
    /// Cmd+Backspace in a multiline input: delete the selection, else back to the
    /// head's visual line start.
    DeleteToLineStart,
}

/// The Edit menu's target, from [`Renderer::edit_availability`]. Each item is available
/// exactly when its accessor says so; availability only drives the native menu's
/// enabled look, because each item re-resolves its target when it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EditAvailability {
    /// Nothing the Edit menu can act on: every item is unavailable.
    None,
    /// The focused `TextInput`.
    Input {
        /// Its `editable` prop.
        editable: bool,
        /// Whether its selection is non-empty.
        selected: bool,
        /// Its `secure` prop, which refuses Copy and Cut.
        secure: bool,
    },
    /// The window's selectable-Text selection, with no input focused. It is read-only:
    /// only Copy and Select All apply.
    TextSelection {
        /// Whether its range is not collapsed.
        selected: bool,
    },
}

impl EditAvailability {
    /// Undo applies to an editable input; an empty history is the key's no-op.
    pub(crate) fn undo(self) -> bool {
        matches!(self, Self::Input { editable: true, .. })
    }

    /// Redo applies to an editable input; an empty history is the key's no-op.
    pub(crate) fn redo(self) -> bool {
        self.undo()
    }

    /// Cut needs an editable input with a non-empty selection, and not a secure one.
    pub(crate) fn cut(self) -> bool {
        matches!(
            self,
            Self::Input {
                editable: true,
                selected: true,
                secure: false,
            }
        )
    }

    /// Copy needs a non-empty selection, editable or not, outside a secure input.
    pub(crate) fn copy(self) -> bool {
        matches!(
            self,
            Self::Input {
                selected: true,
                secure: false,
                ..
            } | Self::TextSelection { selected: true }
        )
    }

    /// Paste applies to an editable input.
    pub(crate) fn paste(self) -> bool {
        matches!(self, Self::Input { editable: true, .. })
    }

    /// Select All applies to any focused input and to any text selection owner.
    pub(crate) fn select_all(self) -> bool {
        matches!(self, Self::Input { .. } | Self::TextSelection { .. })
    }
}

/// A multiline caret move resolved against the wrap index (`Renderer::caret_plan`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Motion {
    /// One visual row up, keeping the goal x; from the first row, to the text start.
    RowUp,
    /// One visual row down, keeping the goal x; from the last row, to the text end.
    RowDown,
    /// The viewport less one row up, keeping the goal x, scrolling as far.
    PageUp,
    /// The viewport less one row down, keeping the goal x, scrolling as far.
    PageDown,
    /// The head's visual row start.
    LineStart,
    /// The head's visual row end, drawn at the end of that row (upstream).
    LineEnd,
}

/// The input meaning of key `name` with `modifiers`, or `None` for keys that belong
/// to platform text input (printable keys, Space, dead keys and IME keys) or that this
/// stage does not handle. A handled key stops GPUI
/// propagation so the platform input context cannot apply it a second time.
pub(crate) fn key_action(name: &str, modifiers: gpui::Modifiers) -> Option<KeyAction> {
    let gpui::Modifiers {
        control,
        alt,
        shift: extend,
        platform,
        function,
    } = modifiers;
    if control || function {
        return None;
    }
    if alt {
        if platform {
            return None;
        }
        return Some(KeyAction::Edit(match name {
            "left" => EditCommand::MoveWordLeft { extend },
            "right" => EditCommand::MoveWordRight { extend },
            "backspace" if !extend => EditCommand::BackspaceWord,
            "delete" if !extend => EditCommand::DeleteWord,
            _ => return None,
        }));
    }
    let edit = match (name, platform) {
        ("tab", _) => return Some(KeyAction::Traverse),
        ("enter", false) => return Some(KeyAction::Submit),
        ("backspace", false) => EditCommand::Backspace,
        ("delete", false) => EditCommand::Delete,
        ("left", false) => EditCommand::MoveLeft { extend },
        ("right", false) => EditCommand::MoveRight { extend },
        ("home", false) | ("left", true) => EditCommand::Home { extend },
        ("end", false) | ("right", true) => EditCommand::End { extend },
        ("z", true) => {
            if extend {
                EditCommand::Redo
            } else {
                EditCommand::Undo
            }
        }
        ("a", true) if !extend => EditCommand::SelectAll,
        ("backspace", true) if !extend => EditCommand::BackspaceToStart,
        ("c", true) if !extend => return Some(KeyAction::Copy { cut: false }),
        ("x", true) if !extend => return Some(KeyAction::Copy { cut: true }),
        ("v", true) if !extend => return Some(KeyAction::Paste),
        _ => return None,
    };
    Some(KeyAction::Edit(edit))
}

/// `key_action` for a multiline input whose Enter key does `enter`. Enter inserts
/// LF or submits: Cmd+Enter always submits; in submit mode Shift+Enter and
/// Option+Enter insert LF. Up/Down, Page Up/Down, Home/End and Cmd+Left/Right move
/// by wrapped rows; Cmd+Up/Down go to the text ends and Option+Up/Down to paragraph
/// ends; Cmd+Backspace deletes to the visual line start. Every other key means what
/// it means on a single line.
pub(crate) fn multiline_key_action(
    name: &str,
    modifiers: gpui::Modifiers,
    enter: dekto_core::InputEnter,
) -> Option<KeyAction> {
    let gpui::Modifiers {
        control,
        alt,
        shift: extend,
        platform,
        function,
    } = modifiers;
    if control || function || (alt && platform) {
        return key_action(name, modifiers);
    }
    let caret = |motion| Some(KeyAction::Caret { motion, extend });
    match (name, alt, platform) {
        ("enter", _, true) => Some(KeyAction::Submit),
        ("enter", alt, false) => {
            if enter == dekto_core::InputEnter::Submit && !alt && !extend {
                Some(KeyAction::Submit)
            } else {
                Some(KeyAction::Edit(EditCommand::Replace {
                    range: None,
                    text: "\n",
                }))
            }
        }
        ("up", true, false) => Some(KeyAction::Edit(EditCommand::ParagraphStart { extend })),
        ("down", true, false) => Some(KeyAction::Edit(EditCommand::ParagraphEnd { extend })),
        ("up", false, true) => Some(KeyAction::Edit(EditCommand::Home { extend })),
        ("down", false, true) => Some(KeyAction::Edit(EditCommand::End { extend })),
        ("up", false, false) => caret(Motion::RowUp),
        ("down", false, false) => caret(Motion::RowDown),
        ("pageup", false, false) => caret(Motion::PageUp),
        ("pagedown", false, false) => caret(Motion::PageDown),
        ("home", false, false) | ("left", false, true) => caret(Motion::LineStart),
        ("end", false, false) | ("right", false, true) => caret(Motion::LineEnd),
        ("backspace", false, true) if !extend => Some(KeyAction::DeleteToLineStart),
        _ => key_action(name, modifiers),
    }
}

impl KeyAction {
    /// Concatenates only string entries after checking the complete raw byte budget.
    /// Platform acquisition precedes this; the bound covers subsequent Dekto copies.
    pub(crate) fn clipboard_text(item: &gpui::ClipboardItem) -> Option<String> {
        let mut length = 0_usize;
        for entry in &item.entries {
            if let gpui::ClipboardEntry::String(text) = entry {
                length = length.checked_add(text.text().len())?;
                if length > dekto_core::MAX_TEXT_BYTES {
                    return None;
                }
            }
        }
        if length == 0 {
            return None;
        }
        let mut result = String::with_capacity(length);
        for entry in &item.entries {
            if let gpui::ClipboardEntry::String(text) = entry {
                result.push_str(text.text());
            }
        }
        Some(result)
    }
}

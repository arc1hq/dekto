//! `Debug` for the editing types that carry an input's text: byte lengths in place of
//! every string (PWD-1). Each struct impl names every field, so a new one does not compile
//! until it is classified here. The history's own types are in [`super::history`].
use std::fmt;

use super::{EditCommand, EditState, ReplacedState};

/// A command whose only field is `extend`.
fn extending(formatter: &mut fmt::Formatter<'_>, name: &str, extend: bool) -> fmt::Result {
    formatter
        .debug_struct(name)
        .field("extend", &extend)
        .finish()
}

impl fmt::Debug for EditCommand<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Replace { range, text } => formatter
                .debug_struct("Replace")
                .field("range", range)
                .field("text_bytes", &text.len())
                .finish(),
            Self::Paste { text } => formatter
                .debug_struct("Paste")
                .field("text_bytes", &text.len())
                .finish(),
            Self::ReplaceAndMark {
                range,
                text,
                selected,
            } => formatter
                .debug_struct("ReplaceAndMark")
                .field("range", range)
                .field("text_bytes", &text.len())
                .field("selected", selected)
                .finish(),
            Self::Select { anchor, head } => formatter
                .debug_struct("Select")
                .field("anchor", anchor)
                .field("head", head)
                .finish(),
            Self::MoveTo { offset, extend } => formatter
                .debug_struct("MoveTo")
                .field("offset", offset)
                .field("extend", extend)
                .finish(),
            Self::MoveLeft { extend } => extending(formatter, "MoveLeft", *extend),
            Self::MoveRight { extend } => extending(formatter, "MoveRight", *extend),
            Self::Home { extend } => extending(formatter, "Home", *extend),
            Self::End { extend } => extending(formatter, "End", *extend),
            Self::ParagraphStart { extend } => extending(formatter, "ParagraphStart", *extend),
            Self::ParagraphEnd { extend } => extending(formatter, "ParagraphEnd", *extend),
            Self::MoveWordLeft { extend } => extending(formatter, "MoveWordLeft", *extend),
            Self::MoveWordRight { extend } => extending(formatter, "MoveWordRight", *extend),
            Self::Cut => formatter.write_str("Cut"),
            Self::Undo => formatter.write_str("Undo"),
            Self::Redo => formatter.write_str("Redo"),
            Self::CloseHistory => formatter.write_str("CloseHistory"),
            Self::CancelComposition => formatter.write_str("CancelComposition"),
            Self::Unmark => formatter.write_str("Unmark"),
            Self::BackspaceWord => formatter.write_str("BackspaceWord"),
            Self::DeleteWord => formatter.write_str("DeleteWord"),
            Self::BackspaceToStart => formatter.write_str("BackspaceToStart"),
            Self::SelectAll => formatter.write_str("SelectAll"),
            Self::Backspace => formatter.write_str("Backspace"),
            Self::Delete => formatter.write_str("Delete"),
        }
    }
}

impl fmt::Debug for EditState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            multiline,
            history,
            origin,
            text,
            utf16_len,
            selection,
            marked,
            revision,
            max_length_utf16,
            damage,
        } = self;
        formatter
            .debug_struct("EditState")
            .field("multiline", multiline)
            .field("history", history)
            .field("origin", origin)
            .field("text_bytes", &text.len())
            .field("utf16_len", utf16_len)
            .field("selection", selection)
            .field("marked", marked)
            .field("revision", revision)
            .field("max_length_utf16", max_length_utf16)
            .field("damage", damage)
            .finish()
    }
}

impl fmt::Debug for ReplacedState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            history,
            text,
            utf16_len,
            selection,
            revision,
        } = self;
        formatter
            .debug_struct("ReplacedState")
            .field("history", history)
            .field("text_bytes", &text.as_ref().map(String::len))
            .field("utf16_len", utf16_len)
            .field("selection", selection)
            .field("revision", revision)
            .finish()
    }
}

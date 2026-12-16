//! `Debug` for the protocol types that carry an input's text: byte lengths in place of
//! every string (PWD-1). Each impl names every field, so a new one does not compile until
//! it is classified here.
use std::fmt;

use super::{InputStateRequest, Patch, TextChange, TextInputPatch, TextInputProps};

/// A patch of a text as `Debug` shows it: the same case, with the text's byte length.
fn patched_bytes(text: &Patch<String>) -> Patch<usize> {
    match text {
        Patch::Keep => Patch::Keep,
        Patch::Reset => Patch::Reset,
        Patch::Set(text) => Patch::Set(text.len()),
    }
}

impl fmt::Debug for TextChange {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            text,
            revision,
            selection,
            composing,
            sync,
        } = self;
        formatter
            .debug_struct("TextChange")
            .field("text_bytes", &text.len())
            .field("revision", revision)
            .field("selection", selection)
            .field("composing", composing)
            .field("sync", sync)
            .finish()
    }
}

impl fmt::Debug for InputStateRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            id,
            expected_revision,
            text,
            selection,
        } = self;
        formatter
            .debug_struct("InputStateRequest")
            .field("id", id)
            .field("expected_revision", expected_revision)
            .field("text_bytes", &text.as_ref().map(String::len))
            .field("selection", selection)
            .finish()
    }
}

impl fmt::Debug for TextInputProps {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            props,
            default_value,
            placeholder,
            editable,
            secure,
            frame,
            max_length_utf16,
            value,
            change_text,
            submit,
            multiline,
            combobox,
        } = self;
        formatter
            .debug_struct("TextInputProps")
            .field("props", props)
            .field("default_value_bytes", &default_value.len())
            .field("placeholder_bytes", &placeholder.len())
            .field("editable", editable)
            .field("secure", secure)
            .field("frame", frame)
            .field("max_length_utf16", max_length_utf16)
            .field("value_bytes", &value.as_ref().map(String::len))
            .field("change_text", change_text)
            .field("submit", submit)
            .field("multiline", multiline)
            .field("combobox", combobox)
            .finish()
    }
}

impl fmt::Debug for TextInputPatch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            default_value,
            placeholder,
            editable,
            secure,
            frame,
            max_length_utf16,
            value,
            change_text,
            submit,
            multiline,
            combobox,
        } = self;
        formatter
            .debug_struct("TextInputPatch")
            .field("default_value_bytes", &patched_bytes(default_value))
            .field("placeholder_bytes", &patched_bytes(placeholder))
            .field("editable", editable)
            .field("secure", secure)
            .field("frame", frame)
            .field("max_length_utf16", max_length_utf16)
            .field("value_bytes", &patched_bytes(value))
            .field("change_text", change_text)
            .field("submit", submit)
            .field("multiline", multiline)
            .field("combobox", combobox)
            .finish()
    }
}

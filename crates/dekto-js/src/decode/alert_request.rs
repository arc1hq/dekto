//! An alert request: its root, title, message, buttons and level, every string
//! bounded before any is copied out of the engine.
use super::{
    At, Atom, Budget, DecodeError, Decoder, Field, Keys, Persistent, Presence, Reason, Scanned,
    engine, fail, id, integer, text, variant,
};
use rquickjs::Value;

// Retain engine strings during preflight: every length is bounded before any
// display payload is copied into Rust-owned strings.
fn alert_string<'js>(
    value: Value<'js>,
    limit: usize,
    total: &mut usize,
) -> Result<rquickjs::String<'js>, DecodeError> {
    let string = value
        .into_string()
        .ok_or_else(|| fail(Reason::Type("string")))?;
    let length = string.clone().to_cstring().map_err(engine)?.len();
    if length > limit || length > dekto_core::MAX_ALERT_PAYLOAD_BYTES - *total {
        return Err(fail(Reason::Budget(Budget::StringBytes)));
    }
    *total += length;
    Ok(string)
}

fn alert_copy(string: &rquickjs::String<'_>, label: bool) -> Result<String, DecodeError> {
    // Checked UTF-8 conversion rejects QuickJS's encoded lone surrogates.
    let text = string.to_string().map_err(engine)?;
    if text.contains('\0') {
        return Err(fail(Reason::Alert(dekto_core::AlertValidationError::Nul)));
    }
    if label && (text.is_empty() || text.contains(['\r', '\n'])) {
        return Err(fail(Reason::Alert(dekto_core::AlertValidationError::Label)));
    }
    Ok(text)
}

fn alert_button_style(
    value: Value<'_>,
    cancel: &mut bool,
) -> Result<dekto_core::AlertButtonStyle, DecodeError> {
    use dekto_core::AlertValidationError::CancelCount;
    match text(value, 32)?.as_str() {
        "default" => Ok(dekto_core::AlertButtonStyle::Default),
        "cancel" if *cancel => Err(fail(Reason::Alert(CancelCount))),
        "cancel" => {
            *cancel = true;
            Ok(dekto_core::AlertButtonStyle::Cancel)
        }
        "destructive" => Ok(dekto_core::AlertButtonStyle::Destructive),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

struct AlertButtonInput<'js> {
    text: rquickjs::String<'js>,
    style: dekto_core::AlertButtonStyle,
}

/// Makes the button at the index `value` the one Return answers; it must be a default-style
/// button.
fn prefer(value: Value<'_>, buttons: &mut [AlertButtonInput<'_>]) -> Result<(), DecodeError> {
    use dekto_core::{
        AlertButtonStyle::{Cancel, Default, Destructive, Preferred},
        AlertValidationError::{PreferredIndex, PreferredStyle},
    };
    // An index past `usize` is past every button too.
    let button = usize::try_from(integer(value)?)
        .ok()
        .and_then(|index| buttons.get_mut(index))
        .ok_or_else(|| fail(Reason::Alert(PreferredIndex)))?;
    match button.style {
        Default | Preferred => button.style = Preferred,
        Cancel | Destructive => return Err(fail(Reason::Alert(PreferredStyle))),
    }
    Ok(())
}

/// Decodes only bounded owned data; never emits a request or mutates the tree.
pub(crate) fn alert(
    value: Value<'_>,
    keys: &Keys,
    request_id: dekto_core::AlertRequestId,
) -> Result<dekto_core::AlertRequest, DecodeError> {
    scan_list! { alert { root, title, buttons, level, message, preferred } }

    let decoder = Decoder {
        keys,
        families: &dekto_core::FontFamilies::default(),
        text_left: 0,
        image_left: 0,
        metadata_left: std::cell::Cell::new(0),
    };
    let object = decoder.alert_object(value, &alert::keys(keys))?;
    for field in [
        alert::field::root,
        alert::field::title,
        alert::field::buttons,
        alert::field::level,
    ] {
        object.require(field)?;
    }
    let root = object.required(alert::field::root, id)?;
    let level = object.required(alert::field::level, variant::<dekto_core::AlertLevel, 32>)?;
    let mut total = 0;
    let title = object.required(alert::field::title, |value| {
        alert_string(value, dekto_core::MAX_ALERT_TITLE_BYTES, &mut total)
    })?;
    let message = object.optional(alert::field::message, |value| {
        alert_string(value, dekto_core::MAX_ALERT_MESSAGE_BYTES, &mut total)
    })?;
    let mut inputs = object.required(alert::field::buttons, |value| {
        decoder.alert_buttons(value, &mut total)
    })?;
    object.optional(alert::field::preferred, |value| prefer(value, &mut inputs))?;
    // All input reads and aggregate bounds precede native display-string copying.
    let title = alert_copy(&title, false).field(alert::field::title.name)?;
    let message = message
        .as_ref()
        .map(|message| alert_copy(message, false))
        .transpose()
        .field(alert::field::message.name)?
        .filter(|message| !message.is_empty());
    if title.is_empty() && message.is_none() {
        return Err(fail(Reason::Alert(
            dekto_core::AlertValidationError::EmptyContent,
        )));
    }
    let buttons = inputs
        .iter()
        .enumerate()
        .map(|(index, input)| {
            Ok(dekto_core::AlertButton {
                text: alert_copy(&input.text, true).field("text").index(index)?,
                style: input.style,
            })
        })
        .collect::<Result<_, DecodeError>>()
        .field(alert::field::buttons.name)?;
    Ok(dekto_core::AlertRequest {
        id: request_id,
        root,
        title,
        message,
        buttons,
        level,
    })
}

impl<'keys> Decoder<'keys> {
    fn alert_buttons<'js>(
        &self,
        buttons_value: Value<'js>,
        total: &mut usize,
    ) -> Result<Vec<AlertButtonInput<'js>>, DecodeError> {
        let is_array: bool = self
            .keys
            .array_is_array
            .clone()
            .restore(buttons_value.ctx())
            .map_err(engine)?
            .call((buttons_value.clone(),))
            .map_err(engine)?;
        if !is_array {
            return Err(fail(Reason::Type("array")));
        }
        let buttons = buttons_value
            .into_object()
            .ok_or_else(|| fail(Reason::Type("array")))?;
        let length = self.array_length(&buttons)?;
        if length == 0 || length > dekto_core::MAX_ALERT_BUTTONS {
            return Err(fail(Reason::Alert(
                dekto_core::AlertValidationError::ButtonCount,
            )));
        }
        let mut inputs = Vec::with_capacity(length);
        let mut cancel = false;
        for index in 0..length {
            let value = self.element(&buttons, index)?;
            inputs.push(self.alert_button(value, &mut cancel, total).index(index)?);
        }

        Ok(inputs)
    }

    /// Decodes a button; `cancel` is whether an earlier one took the only cancel style.
    fn alert_button<'js>(
        &self,
        value: Value<'js>,
        cancel: &mut bool,
        total: &mut usize,
    ) -> Result<AlertButtonInput<'js>, DecodeError> {
        scan_list! { alert_button { text, style } }

        let button = self.alert_object(value, &alert_button::keys(self.keys))?;
        button.require(alert_button::field::text)?;
        let style = button
            .optional(alert_button::field::style, |value| {
                alert_button_style(value, cancel)
            })?
            .unwrap_or(dekto_core::AlertButtonStyle::Default);
        Ok(AlertButtonInput {
            text: button.required(alert_button::field::text, |value| {
                alert_string(value, dekto_core::MAX_ALERT_LABEL_BYTES, total)
            })?,
            style,
        })
    }

    fn alert_object<'js>(
        &self,
        value: Value<'js>,
        allowed: &[&Persistent<Atom<'static>>],
    ) -> Result<Scanned<'keys, 'js>, DecodeError> {
        let is_array: bool = self
            .keys
            .array_is_array
            .clone()
            .restore(value.ctx())
            .map_err(engine)?
            .call((value.clone(),))
            .map_err(engine)?;
        if is_array {
            return Err(fail(Reason::Type("object")));
        }
        self.scanned(value, allowed)
    }
}

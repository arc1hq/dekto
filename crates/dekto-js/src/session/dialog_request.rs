//! Decoding `__dekto.dialog(request)` into a [`DialogRequest`] that passed
//! [`DialogRequest::validate`].
//!
//! The request is `{root, op: "open", files, folders, multiple, types, writable}` with
//! optional `message` and `buttonLabel`, or `{root, op: "save", types}` with optional
//! `defaultName`, `message` and `buttonLabel`. Its own keys, symbols and non-enumerable
//! keys included, must be exactly those: an optional key is absent or a string, never
//! `undefined`. A proxy, an array, a function or a primitive is refused before any trap
//! or getter runs, and the key set before any member is read. Members are read once with
//! `[[Get]]`, in the order above, so a getter runs once, while the session is decoding.
//! `types` is a genuine array with the captured `Array.prototype`, never a proxy; past
//! [`MAX_DIALOG_TYPES`] it is `too_large` before any element is read. Every string's
//! UTF-16 length is checked against its cap before it is converted. The caps and
//! character rules are `dekto_core::files`', which [`DialogRequest::validate`] applies to
//! the whole request at the end.

use dekto_core::HostApiError;
use dekto_core::files::{
    Choose, DialogKind, DialogRequest, MAX_DIALOG_LABEL_BYTES, MAX_DIALOG_MESSAGE_BYTES,
    MAX_DIALOG_NAME_BYTES, MAX_DIALOG_TYPE_BYTES, MAX_DIALOG_TYPES, OpenDialog, SaveDialog,
};
use rquickjs::{Atom, Ctx, Filter, Object, Persistent, Value};

use super::{ServiceKeys, service_string};

/// The longest op name, `"open"` and `"save"`, in UTF-8 bytes. A longer string names no
/// op.
const LONGEST_OP: usize = 4;

/// A dialog request's option names, captured before the bundle runs.
pub(super) struct Keys {
    files: Persistent<Atom<'static>>,
    folders: Persistent<Atom<'static>>,
    multiple: Persistent<Atom<'static>>,
    types: Persistent<Atom<'static>>,
    message: Persistent<Atom<'static>>,
    button_label: Persistent<Atom<'static>>,
    writable: Persistent<Atom<'static>>,
    default_name: Persistent<Atom<'static>>,
}

impl Keys {
    pub(super) fn new(ctx: &Ctx<'_>) -> rquickjs::Result<Self> {
        let atom = |name: &str| -> rquickjs::Result<Persistent<Atom<'static>>> {
            Ok(Persistent::save(ctx, Atom::from_str(ctx.clone(), name)?))
        };
        Ok(Self {
            files: atom("files")?,
            folders: atom("folders")?,
            multiple: atom("multiple")?,
            types: atom("types")?,
            message: atom("message")?,
            button_label: atom("buttonLabel")?,
            writable: atom("writable")?,
            default_name: atom("defaultName")?,
        })
    }
}

/// The own keys a request has, one bit each.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Present(u16);

impl Present {
    const ROOT: u16 = 1;
    const OP: u16 = 1 << 1;
    const FILES: u16 = 1 << 2;
    const FOLDERS: u16 = 1 << 3;
    const MULTIPLE: u16 = 1 << 4;
    const TYPES: u16 = 1 << 5;
    const MESSAGE: u16 = 1 << 6;
    const BUTTON_LABEL: u16 = 1 << 7;
    const WRITABLE: u16 = 1 << 8;
    const DEFAULT_NAME: u16 = 1 << 9;

    /// Whether every key of `required` is present, and nothing outside `required` and
    /// `optional`.
    const fn exactly(self, required: u16, optional: u16) -> bool {
        self.0 & required == required && self.0 & !(required | optional) == 0
    }

    const fn has(self, key: u16) -> bool {
        self.0 & key != 0
    }
}

const fn invalid() -> HostApiError {
    HostApiError::InvalidArgument
}

/// Decodes and validates one request. On an error a getter's own exception, or the
/// engine's (memory exhaustion, an interrupt), may be pending; the caller decides which
/// keeps unwinding.
///
/// # Errors
/// `invalid_argument` for a malformed request, `too_large` for a string or `types` over
/// its cap, and `invalid_root` for a root that is not an integer below
/// `dekto_core::FIRST_NODE_ID`.
pub(super) fn decode(value: Value<'_>, keys: &ServiceKeys) -> Result<DialogRequest, HostApiError> {
    // Checked before any other object operation, so no trap of a proxy runs.
    if value.is_proxy() || value.is_array() || value.is_function() {
        return Err(invalid());
    }
    let object = value.into_object().ok_or_else(invalid)?;
    let present = present(&object, keys)?;
    if !present.has(Present::ROOT) || !present.has(Present::OP) {
        return Err(invalid());
    }
    let root = root(&read(&object, &keys.root)?)?;
    let op = service_string(read(&object, &keys.op)?, LONGEST_OP, keys).map_err(|_| invalid())?;
    let names = &keys.dialog;
    let optional = |value: Option<Value<'_>>, cap| {
        value
            .map(|value| service_string(value, cap, keys))
            .transpose()
    };
    let kind = match op.as_str() {
        "open" => {
            let required = Present::ROOT
                | Present::OP
                | Present::FILES
                | Present::FOLDERS
                | Present::MULTIPLE
                | Present::TYPES
                | Present::WRITABLE;
            if !present.exactly(required, Present::MESSAGE | Present::BUTTON_LABEL) {
                return Err(invalid());
            }
            let files = boolean(&read(&object, &names.files)?)?;
            let folders = boolean(&read(&object, &names.folders)?)?;
            let multiple = boolean(&read(&object, &names.multiple)?)?;
            let types = types(read(&object, &names.types)?, keys)?;
            let message = optional(
                read_if(&object, &names.message, present.has(Present::MESSAGE))?,
                MAX_DIALOG_MESSAGE_BYTES,
            )?;
            let button_label = optional(
                read_if(
                    &object,
                    &names.button_label,
                    present.has(Present::BUTTON_LABEL),
                )?,
                MAX_DIALOG_LABEL_BYTES,
            )?;
            let writable = boolean(&read(&object, &names.writable)?)?;
            DialogKind::Open(OpenDialog {
                choose: Choose::new(files, folders).ok_or_else(invalid)?,
                multiple,
                types,
                message,
                button_label,
                writable,
            })
        }
        "save" => {
            let required = Present::ROOT | Present::OP | Present::TYPES;
            let optional_keys = Present::DEFAULT_NAME | Present::MESSAGE | Present::BUTTON_LABEL;
            if !present.exactly(required, optional_keys) {
                return Err(invalid());
            }
            let default_name = optional(
                read_if(
                    &object,
                    &names.default_name,
                    present.has(Present::DEFAULT_NAME),
                )?,
                MAX_DIALOG_NAME_BYTES,
            )?;
            let types = types(read(&object, &names.types)?, keys)?;
            let message = optional(
                read_if(&object, &names.message, present.has(Present::MESSAGE))?,
                MAX_DIALOG_MESSAGE_BYTES,
            )?;
            let button_label = optional(
                read_if(
                    &object,
                    &names.button_label,
                    present.has(Present::BUTTON_LABEL),
                )?,
                MAX_DIALOG_LABEL_BYTES,
            )?;
            DialogKind::Save(SaveDialog {
                default_name,
                types,
                message,
                button_label,
            })
        }
        _ => return Err(invalid()),
    };
    let request = DialogRequest { root, kind };
    request.validate()?;
    Ok(request)
}

/// The request's own keys, refusing any key no op takes. Reads no member.
fn present(object: &Object<'_>, keys: &ServiceKeys) -> Result<Present, HostApiError> {
    let names = &keys.dialog;
    let mut present = 0_u16;
    for key in object.own_keys::<Atom>(Filter::new().string().symbol()) {
        let key = Persistent::save(object.ctx(), key.map_err(|_| invalid())?);
        present |= if key == keys.root {
            Present::ROOT
        } else if key == keys.op {
            Present::OP
        } else if key == names.files {
            Present::FILES
        } else if key == names.folders {
            Present::FOLDERS
        } else if key == names.multiple {
            Present::MULTIPLE
        } else if key == names.types {
            Present::TYPES
        } else if key == names.message {
            Present::MESSAGE
        } else if key == names.button_label {
            Present::BUTTON_LABEL
        } else if key == names.writable {
            Present::WRITABLE
        } else if key == names.default_name {
            Present::DEFAULT_NAME
        } else {
            return Err(invalid());
        };
    }
    Ok(Present(present))
}

fn read<'js>(
    object: &Object<'js>,
    key: &Persistent<Atom<'static>>,
) -> Result<Value<'js>, HostApiError> {
    key.clone()
        .restore(object.ctx())
        .and_then(|atom| object.get(atom))
        .map_err(|_| invalid())
}

/// Reads `key` only when the request has it, so an absent optional runs no getter.
fn read_if<'js>(
    object: &Object<'js>,
    key: &Persistent<Atom<'static>>,
    present: bool,
) -> Result<Option<Value<'js>>, HostApiError> {
    present.then(|| read(object, key)).transpose()
}

/// A root is any integer below `FIRST_NODE_ID`: the startup root or a window root.
/// Whether that window is open is native's question.
fn root(value: &Value<'_>) -> Result<dekto_core::NodeId, HostApiError> {
    let number = value.as_number().ok_or(HostApiError::InvalidRoot)?;
    if !number.is_finite()
        || number.fract() != 0.0
        || !(0.0..=f64::from(u32::MAX)).contains(&number)
    {
        return Err(HostApiError::InvalidRoot);
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "an integral number in the u32 range converts exactly"
    )]
    let number = number as u32;
    // `DialogRequest::validate` refuses a root at or above `FIRST_NODE_ID`.
    dekto_core::NodeId::new(u64::from(number)).map_err(|_| HostApiError::InvalidRoot)
}

/// A JS boolean; no other value converts.
fn boolean(value: &Value<'_>) -> Result<bool, HostApiError> {
    value.as_bool().ok_or_else(invalid)
}

/// `types`: a genuine array of at most [`MAX_DIALOG_TYPES`] strings, each of at most
/// [`MAX_DIALOG_TYPE_BYTES`]. Its length is read once; a hole, or an element a getter
/// removed, reads as `undefined` and is refused.
fn types(value: Value<'_>, keys: &ServiceKeys) -> Result<Vec<String>, HostApiError> {
    if value.is_proxy() || !value.is_array() {
        return Err(invalid());
    }
    let array = value.into_object().ok_or_else(invalid)?;
    let prototype = keys
        .array_prototype
        .clone()
        .restore(array.ctx())
        .map_err(|_| invalid())?;
    if array.get_prototype().as_ref() != Some(&prototype) {
        return Err(invalid());
    }
    // A genuine array's `length` is an own data property no getter can replace.
    let length: Value = array.get("length").map_err(|_| invalid())?;
    let length = length.as_number().ok_or_else(invalid)?;
    if !(0.0..=f64::from(u32::MAX)).contains(&length) || length.fract() != 0.0 {
        return Err(invalid());
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "an integral number in the u32 range converts exactly"
    )]
    let length = length as u32;
    if usize::try_from(length).map_or(true, |length| length > MAX_DIALOG_TYPES) {
        return Err(HostApiError::TooLarge);
    }
    let mut types = Vec::new();
    for index in 0..length {
        let element: Value = array.get(index).map_err(|_| invalid())?;
        types.push(service_string(element, MAX_DIALOG_TYPE_BYTES, keys)?);
    }
    Ok(types)
}

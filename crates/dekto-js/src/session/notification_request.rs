//! Decoding `__dekto.notifications(request)` into a [`NotificationCommand`] that passed
//! [`NotificationCommand::validate`].
//!
//! The request is `{op: "listen"}`, `{op: "get_permission"}`, `{op: "request_permission"}`,
//! or `{op: "post", title}` with optional `subtitle`, `body`, `id`, `data` and `sound`.
//! Its own keys, symbols and non-enumerable keys included, must be exactly those: an
//! optional key is absent or of its type (a string, or a boolean for `sound`), never
//! `undefined`. A proxy, an array, a function or a primitive is refused before any trap or
//! getter runs, and the key set before any member is read. Members are read once with
//! `[[Get]]`, `op` first and then in the order above, so a getter runs once, while the
//! session is decoding. Every string's UTF-16 length is checked against its field's cap
//! before it is converted. The caps and character rules are
//! [`NotificationField`]'s, which [`NotificationCommand::validate`] applies to the whole
//! post at the end.

use dekto_core::{
    HostApiError, NotificationCommand, NotificationField, NotificationOp, NotificationRequest,
    WireEnum,
};
use rquickjs::{Atom, Ctx, Filter, Object, Persistent, Value};

use super::{ServiceKeys, read, read_if, service_string};

/// The longest op name, `"request_permission"`, in UTF-8 bytes. A longer string names no
/// op.
const LONGEST_OP: usize = "request_permission".len();

/// A post's member names, captured before the bundle runs.
pub(super) struct Keys {
    title: Persistent<Atom<'static>>,
    subtitle: Persistent<Atom<'static>>,
    body: Persistent<Atom<'static>>,
    id: Persistent<Atom<'static>>,
    data: Persistent<Atom<'static>>,
    sound: Persistent<Atom<'static>>,
}

impl Keys {
    pub(super) fn new(ctx: &Ctx<'_>) -> rquickjs::Result<Self> {
        let atom = |name: &str| -> rquickjs::Result<Persistent<Atom<'static>>> {
            Ok(Persistent::save(ctx, Atom::from_str(ctx.clone(), name)?))
        };
        Ok(Self {
            title: atom("title")?,
            subtitle: atom("subtitle")?,
            body: atom("body")?,
            id: atom("id")?,
            data: atom("data")?,
            sound: atom("sound")?,
        })
    }
}

/// The own keys a request has, one bit each.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Present(u8);

impl Present {
    const OP: u8 = 1;
    const TITLE: u8 = 1 << 1;
    const SUBTITLE: u8 = 1 << 2;
    const BODY: u8 = 1 << 3;
    const ID: u8 = 1 << 4;
    const DATA: u8 = 1 << 5;
    const SOUND: u8 = 1 << 6;

    const fn has(self, key: u8) -> bool {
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
/// `invalid_argument` for a malformed request and `too_large` for a string over its
/// field's cap.
pub(super) fn decode(
    value: Value<'_>,
    keys: &ServiceKeys,
) -> Result<NotificationCommand, HostApiError> {
    // Checked before any other object operation, so no trap of a proxy runs.
    if value.is_proxy() || value.is_array() || value.is_function() {
        return Err(invalid());
    }
    let object = value.into_object().ok_or_else(invalid)?;
    let present = present(&object, keys)?;
    if !present.has(Present::OP) {
        return Err(invalid());
    }
    let op = service_string(read(&object, &keys.op)?, LONGEST_OP, keys).map_err(|_| invalid())?;
    let op = NotificationOp::from_wire(&op).ok_or_else(invalid)?;
    let command = match op {
        NotificationOp::Listen
        | NotificationOp::GetPermission
        | NotificationOp::RequestPermission
            if present != Present(Present::OP) =>
        {
            return Err(invalid());
        }
        NotificationOp::Listen => NotificationCommand::Listen,
        NotificationOp::GetPermission => NotificationCommand::GetPermission,
        NotificationOp::RequestPermission => NotificationCommand::RequestPermission,
        NotificationOp::Post => NotificationCommand::Post(post(&object, present, keys)?),
    };
    command.validate()?;
    Ok(command)
}

/// A post's members, `title` first. Reads only the members the request has.
fn post(
    object: &Object<'_>,
    present: Present,
    keys: &ServiceKeys,
) -> Result<NotificationRequest, HostApiError> {
    if !present.has(Present::TITLE) {
        return Err(invalid());
    }
    let names = &keys.notification;
    let text = |field: NotificationField, key, bit| {
        read_if(object, key, present.has(bit))?
            .map(|value| service_string(value, field.max_bytes(), keys))
            .transpose()
    };
    let title = service_string(
        read(object, &names.title)?,
        NotificationField::Title.max_bytes(),
        keys,
    )?;
    let subtitle = text(
        NotificationField::Subtitle,
        &names.subtitle,
        Present::SUBTITLE,
    )?;
    let body = text(NotificationField::Body, &names.body, Present::BODY)?;
    let id = text(NotificationField::Id, &names.id, Present::ID)?;
    let data = text(NotificationField::Data, &names.data, Present::DATA)?;
    let sound = read_if(object, &names.sound, present.has(Present::SOUND))?
        .map(|value| value.as_bool().ok_or_else(invalid))
        .transpose()?
        .unwrap_or(false);
    Ok(NotificationRequest {
        title,
        subtitle,
        body,
        id,
        data,
        sound,
    })
}

/// The request's own keys, refusing any key no op takes. Reads no member.
fn present(object: &Object<'_>, keys: &ServiceKeys) -> Result<Present, HostApiError> {
    let names = &keys.notification;
    let mut present = 0_u8;
    for key in object.own_keys::<Atom>(Filter::new().string().symbol()) {
        let key = Persistent::save(object.ctx(), key.map_err(|_| invalid())?);
        present |= if key == keys.op {
            Present::OP
        } else if key == names.title {
            Present::TITLE
        } else if key == names.subtitle {
            Present::SUBTITLE
        } else if key == names.body {
            Present::BODY
        } else if key == names.id {
            Present::ID
        } else if key == names.data {
            Present::DATA
        } else if key == names.sound {
            Present::SOUND
        } else {
            return Err(invalid());
        };
    }
    Ok(Present(present))
}

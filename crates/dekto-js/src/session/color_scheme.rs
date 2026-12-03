//! `__dekto.setColorScheme(scheme)` (host interface 6): the app forces its own appearance,
//! light or dark, or follows the system again. The request leaves the JS thread as an
//! owned [`Output::ColorScheme`] and nothing comes back: the effective appearance reaches
//! JS later through the environment snapshot, as a system switch does.

use std::{cell::Cell, rc::Weak};

use dekto_core::ColorScheme;
use rquickjs::{Ctx, Exception, Function, Value};

use super::{ServiceKeys, Session, service_string};
use crate::Output;

/// The longest name `setColorScheme` takes, `"unspecified"`, in UTF-8 bytes. A string
/// with more UTF-16 code units is refused before it is converted.
const LONGEST_NAME: usize = "unspecified".len();

/// The `TypeError`'s message. It names no value: what the app passed is untrusted.
const NOT_A_SCHEME: &str = r#"setColorScheme requires "light", "dark" or "unspecified""#;

/// The scheme a name asks for: `Some` forces light or dark and `None` follows the system.
/// `Err` for anything but one of the three names.
fn requested(value: Value<'_>, keys: &ServiceKeys) -> Result<Option<ColorScheme>, NotAScheme> {
    let name = service_string(value, LONGEST_NAME, keys).map_err(|_| NotAScheme)?;
    match name.as_str() {
        "light" => Ok(Some(ColorScheme::Light)),
        "dark" => Ok(Some(ColorScheme::Dark)),
        "unspecified" => Ok(None),
        _ => Err(NotAScheme),
    }
}

/// The argument is not one of the three names.
struct NotAScheme;

/// Builds `setColorScheme`. It throws a `TypeError` for an argument that is not one of
/// the three names, before anything is sent. Otherwise it returns `undefined` at once and
/// never throws: it sends nothing once the session has stopped, nor when the scheme is
/// the one this session asked for last (a session starts following the system), so
/// repeating a request costs nothing. It may be called before `acknowledge`.
pub(crate) fn function<'js>(
    ctx: &Ctx<'js>,
    state: std::rc::Rc<Session>,
    sink: std::rc::Rc<dyn Fn(Output)>,
    keys: Weak<ServiceKeys>,
) -> rquickjs::Result<Function<'js>> {
    let last = Cell::new(None);
    Function::new(ctx.clone(), move |ctx: Ctx<'js>, value: Value<'js>| {
        let keys = keys.upgrade().ok_or(rquickjs::Error::Unknown)?;
        let scheme = requested(value, &keys)
            .map_err(|NotAScheme| Exception::throw_type(&ctx, NOT_A_SCHEME))?;
        if state.stopped() || last.get() == scheme {
            return Ok(());
        }
        last.set(scheme);
        sink(Output::ColorScheme(scheme));
        Ok::<(), rquickjs::Error>(())
    })
}

//! `__dekto.dialog(request)`: one open or save panel per session at a time (DLG-1).
//!
//! Admission follows the other services: acknowledged, not reentrant, not stopped, no
//! dialog in flight (`busy`) and a request identity left, all before a member of the
//! request is read. The request is then decoded ([`super::dialog_request`]), a reply is
//! reserved, and an owned [`Output::DialogRequest`] goes to the sink. The Promise
//! settles in a later native turn: an open pick resolves an array of
//! `{handle, name, kind, path}`, a save target `{handle, name, path}`, a cancel `null`,
//! and a refusal rejects with the service error's own `code`.

use std::rc::{Rc, Weak};

use dekto_core::HostApiError;
use dekto_core::files::{DialogResult, EntryKind, FileHandle, PickedFile, SaveTarget};
use rquickjs::{Ctx, Function, Object, Persistent, Value};

use super::{
    Ordering, Output, Phase, PromiseResolvers, ServiceKeys, Session, dialog_request, out_of_memory,
    throw_service,
};
use crate::properties::define_own;

/// Builds `__dekto.dialog`. Every result field is own data, so no inherited setter runs.
pub(crate) fn function<'js>(
    ctx: &Ctx<'js>,
    state: Rc<Session>,
    sink: Rc<dyn Fn(Output)>,
    keys: Weak<ServiceKeys>,
) -> rquickjs::Result<Function<'js>> {
    Function::new(
        ctx.clone(),
        move |ctx: Ctx<'js>, request: rquickjs::function::Opt<Value<'js>>| {
            let keys = keys.upgrade().ok_or(rquickjs::Error::Unknown)?;
            // A missing request is refused like any other non-object, with a code.
            let request = request
                .0
                .unwrap_or_else(|| Value::new_undefined(ctx.clone()));
            state.dialog(&ctx, request, sink.as_ref(), &keys)
        },
    )
}

impl Session {
    /// Admits, decodes and submits one dialog request.
    ///
    /// # Errors
    /// Throws synchronously, with the documented `code`, for every refusal, having
    /// reserved nothing; engine exceptions (memory exhaustion, interrupts) keep
    /// unwinding, and memory exhaustion stops the session.
    pub(super) fn dialog<'js>(
        &self,
        ctx: &Ctx<'js>,
        value: Value<'js>,
        sink: &dyn Fn(Output),
        keys: &ServiceKeys,
    ) -> rquickjs::Result<rquickjs::Promise<'js>> {
        if let Some(error) = self.admission(self.dialog_resolvers.pending()) {
            return Err(throw_service(ctx, error));
        }
        let Some(id) = self.next_dialog.get() else {
            return Err(throw_service(ctx, HostApiError::TokenExhausted));
        };
        *self.phase.borrow_mut() = Phase::Decoding;
        let decoded = dialog_request::decode(value, keys);
        if !self.stopped() {
            *self.phase.borrow_mut() = Phase::Running;
        }
        let request = match decoded {
            Ok(request) => request,
            Err(error) => {
                // A getter's own exception is discarded for the refusal; the engine's
                // keeps unwinding, and memory exhaustion stops the session.
                let pending = ctx.catch();
                if pending.is_uncatchable_error()
                    || (out_of_memory(ctx, &pending) && self.exhaust())
                {
                    return Err(ctx.throw(pending));
                }
                return Err(throw_service(ctx, error));
            }
        };
        if self.stopped() || self.interrupt.load(Ordering::Acquire) {
            return Err(throw_service(ctx, HostApiError::Stopped));
        }
        let (promise, resolve, reject) = rquickjs::Promise::new(ctx)?;
        self.dialog_slot
            .reserve(id, request.kind.clone())
            .map_err(|_| throw_service(ctx, HostApiError::Submission))?;
        self.next_dialog.set(id.next());
        self.dialog_resolvers.insert(PromiseResolvers {
            resolve: Persistent::save(ctx, resolve),
            reject: Persistent::save(ctx, reject),
        });
        sink(Output::DialogRequest {
            command: crate::DialogCommand { id, request },
            reply: crate::DialogReply {
                slot: self.dialog_slot.clone(),
                id,
            },
        });
        Ok(promise)
    }

    /// Settles the pending dialog's Promise. The resolvers are released first, so a
    /// reaction can open the next dialog.
    pub(crate) fn complete_dialog(
        &self,
        ctx: &Ctx<'_>,
        result: Result<DialogResult, HostApiError>,
    ) -> rquickjs::Result<()> {
        self.complete_service(
            ctx,
            &self.dialog_resolvers,
            result.map(|result| dialog_value(ctx, result)),
        )
    }
}

/// An open pick is an array in the panel's order, a save target an object, a cancel
/// `null`.
fn dialog_value<'js>(ctx: &Ctx<'js>, result: DialogResult) -> rquickjs::Result<Value<'js>> {
    Ok(match result {
        DialogResult::Opened(picks) => {
            let array = rquickjs::Array::new(ctx.clone())?;
            // At most `MAX_PICKED_FILES` picks, which the reply checked, so every index
            // fits.
            for (index, pick) in (0_u32..).zip(picks) {
                define_own(array.as_object(), index, picked(ctx, &pick)?)?;
            }
            array.into_value()
        }
        DialogResult::Saved(SaveTarget { handle, name, path }) => {
            let object = Object::new(ctx.clone())?;
            define_entry(ctx, &object, handle, &name, None, path.as_deref())?;
            object.into_value()
        }
        DialogResult::Cancelled => Value::new_null(ctx.clone()),
    })
}

/// One open pick or listing entry as JS sees it: `{handle, name, kind, path}`.
pub(super) fn picked<'js>(ctx: &Ctx<'js>, pick: &PickedFile) -> rquickjs::Result<Object<'js>> {
    let object = Object::new(ctx.clone())?;
    define_entry(
        ctx,
        &object,
        pick.handle,
        &pick.name,
        Some(pick.kind),
        pick.path.as_deref(),
    )?;
    Ok(object)
}

/// Defines `handle`, `name`, `kind` (picks only) and `path` (`null` unless native
/// revealed it), in that order.
fn define_entry<'js>(
    ctx: &Ctx<'js>,
    object: &Object<'js>,
    handle: FileHandle,
    name: &str,
    kind: Option<EntryKind>,
    path: Option<&str>,
) -> rquickjs::Result<()> {
    define_own(object, "handle", handle.get())?;
    define_own(object, "name", name)?;
    if let Some(kind) = kind {
        define_own(
            object,
            "kind",
            match kind {
                EntryKind::File => "file",
                EntryKind::Directory => "directory",
            },
        )?;
    }
    match path {
        Some(path) => define_own(object, "path", path),
        None => define_own(object, "path", Value::new_null(ctx.clone())),
    }
}

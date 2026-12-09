//! `__dekto.notifications(request)`: system notification calls (NTF-1), up to
//! [`MAX_PENDING_NOTIFICATION_REQUESTS`] in flight per session, and the clicks native
//! posts for `listenNotifications`.
//!
//! Admission follows the other services: acknowledged, not reentrant, not stopped, fewer
//! than [`MAX_PENDING_NOTIFICATION_REQUESTS`] calls in flight (`busy`) and a token left,
//! all before a member of the request is read. The request is then decoded
//! ([`super::notification_request`]), its resolvers are stored under the call's token, and
//! an owned [`Output::NotificationRequest`] goes to the sink. The Promise settles in a
//! later native turn: `listen` resolves `undefined`, a permission read its permission's
//! name, and a post the notification's id; a refusal rejects with the service error's own
//! `code`.

use std::rc::{Rc, Weak};

use dekto_core::{
    HostApiError, MAX_PENDING_NOTIFICATION_REQUESTS, NotificationResponse, NotificationResult,
    WireEnum,
};
use rquickjs::{Ctx, Function, Object, Persistent, Promise, Value};

use super::{
    Ordering, Output, Phase, PromiseResolvers, ServiceKeys, Session, notification_request,
    out_of_memory, service_error, throw_service,
};
use crate::notification::{Completion, NotificationReply};
use crate::properties::define_own;

/// Builds `__dekto.notifications`.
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
            state.notifications(&ctx, request, sink.as_ref(), &keys)
        },
    )
}

impl Session {
    /// Admits, decodes and submits one notification call.
    ///
    /// # Errors
    /// Throws synchronously, with the documented `code`, for every refusal, having
    /// reserved nothing; engine exceptions (memory exhaustion, interrupts) keep
    /// unwinding, and memory exhaustion stops the session.
    pub(super) fn notifications<'js>(
        &self,
        ctx: &Ctx<'js>,
        value: Value<'js>,
        sink: &dyn Fn(Output),
        keys: &ServiceKeys,
    ) -> rquickjs::Result<Promise<'js>> {
        let busy = self.notification_resolvers.len() >= MAX_PENDING_NOTIFICATION_REQUESTS;
        if let Some(error) = self.admission(busy) {
            return Err(throw_service(ctx, error));
        }
        let Some(id) = self.next_notification.get() else {
            return Err(throw_service(ctx, HostApiError::TokenExhausted));
        };
        *self.phase.borrow_mut() = Phase::Decoding;
        let decoded = notification_request::decode(value, keys);
        if !self.stopped() {
            *self.phase.borrow_mut() = Phase::Running;
        }
        let command = match decoded {
            Ok(command) => command,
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
        let (promise, resolve, reject) = Promise::new(ctx)?;
        self.notification_resolvers.insert(
            id,
            PromiseResolvers {
                resolve: Persistent::save(ctx, resolve),
                reject: Persistent::save(ctx, reject),
            },
        );
        self.next_notification.set(id.next());
        let reply = NotificationReply::new(self.notification_replies.clone(), id, command.op());
        sink(Output::NotificationRequest { command, reply });
        Ok(promise)
    }

    /// Settles the call a completion answers. Its resolvers are released first, so a
    /// reaction can make the next call.
    pub(crate) fn complete_notification(
        &self,
        ctx: &Ctx<'_>,
        completion: Completion,
    ) -> rquickjs::Result<()> {
        // Every token on the lane was admitted with resolvers, completes once, and the
        // lane closes whenever the resolvers are cleared.
        let Some(resolvers) = self.notification_resolvers.remove(completion.id) else {
            unreachable!("each notification completion owns its call's resolvers")
        };
        let (success, built) = match completion.outcome {
            Ok(result) => (true, result_value(ctx, result)),
            Err(error) => (false, service_error(ctx, error)),
        };
        self.settle(ctx, resolvers, success, built)
    }
}

/// `listen` resolves `undefined`, a permission its name, a post the posted id.
fn result_value<'js>(ctx: &Ctx<'js>, result: NotificationResult) -> rquickjs::Result<Value<'js>> {
    match result {
        NotificationResult::Listening => Ok(Value::new_undefined(ctx.clone())),
        NotificationResult::Permission(permission) => {
            rquickjs::String::from_str(ctx.clone(), permission.as_wire())
                .map(rquickjs::String::into_value)
        }
        NotificationResult::Posted(id) => {
            rquickjs::String::from_str(ctx.clone(), &id).map(rquickjs::String::into_value)
        }
    }
}

/// A click as the listener receives it: `{ id, data }` as own data, `data` `null` when
/// the notification carried none.
pub(crate) fn response_value<'js>(
    ctx: &Ctx<'js>,
    response: NotificationResponse,
) -> rquickjs::Result<Value<'js>> {
    let (id, data) = response.into_parts();
    let object = Object::new(ctx.clone())?;
    define_own(&object, "id", id)?;
    match data {
        Some(data) => define_own(&object, "data", data)?,
        None => define_own(&object, "data", Value::new_null(ctx.clone()))?,
    }
    Ok(object.into_value())
}

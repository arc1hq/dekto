//! `__dekto.module(request)`: admission on the JS thread, submission to the session's
//! [`ModuleHost`](crate::ModuleHost), and settling the Promise when the reply arrives.

use std::collections::HashMap;

use dekto_core::HostApiError;
use dekto_module::{MAX_PENDING_CALLS, ModuleError};
use rquickjs::{Ctx, Exception, Promise, Value};

use super::{
    Ordering, Phase, PromiseResolvers, ServiceKeys, Session, module_values, out_of_memory,
};
use crate::module::{Busy, CallId, ModuleCall, ModuleReply, NativeModules, Outcome};
use crate::properties::define_own;

/// Why a module call is refused or rejected, with its stable JS `code`.
#[derive(Debug)]
pub(super) enum CallError {
    /// A code every host service shares, such as `invalid_argument` or `busy`.
    Host(HostApiError),
    /// `no_module`: the runner has no such module, or the module no such function.
    NoModule,
    /// `module_failed`: the module's own error, whose code becomes `reason`.
    Failed(ModuleError),
    /// `module_crashed`: the module panicked, now or in an earlier call.
    Crashed,
}

impl From<HostApiError> for CallError {
    fn from(error: HostApiError) -> Self {
        Self::Host(error)
    }
}

impl CallError {
    fn code(&self) -> &'static str {
        match self {
            Self::Host(error) => error.code(),
            Self::NoModule => "no_module",
            Self::Failed(_) => "module_failed",
            Self::Crashed => "module_crashed",
        }
    }

    fn message(&self) -> String {
        match self {
            Self::Host(error) => error.to_string(),
            Self::NoModule => "native module: no_module".to_owned(),
            Self::Failed(error) => error.message().to_owned(),
            Self::Crashed => "native module: module_crashed".to_owned(),
        }
    }

    /// The rejection: an `Error` whose `message`, `code` and, for `module_failed`, `reason`
    /// are own enumerable data properties, built as every host service builds its errors.
    fn error<'js>(&self, ctx: &Ctx<'js>) -> rquickjs::Result<Value<'js>> {
        let message = self.message();
        let exception = Exception::from_message(ctx.clone(), &message)?;
        define_own(exception.as_object(), "message", message)?;
        define_own(exception.as_object(), "code", self.code())?;
        if let Self::Failed(error) = self {
            define_own(exception.as_object(), "reason", error.code())?;
        }
        Ok(exception.into_value())
    }

    fn throw(&self, ctx: &Ctx<'_>) -> rquickjs::Error {
        match self.error(ctx) {
            Ok(value) => ctx.throw(value),
            Err(error) => error,
        }
    }
}

/// The Promise resolvers of the calls in flight, keyed by token `K`; they never leave the
/// JS thread. A call is in flight from admission until JS takes its reply, so the count
/// here is what [`MAX_PENDING_CALLS`] bounds for module calls,
/// [`MAX_PENDING_NOTIFICATION_REQUESTS`](dekto_core::MAX_PENDING_NOTIFICATION_REQUESTS)
/// for notification calls, and [`MAX_FILE_CALLS`](dekto_core::files::MAX_FILE_CALLS) for
/// file calls.
pub(super) struct CallResolvers<K>(std::cell::RefCell<HashMap<K, PromiseResolvers>>);

impl<K> Default for CallResolvers<K> {
    fn default() -> Self {
        Self(std::cell::RefCell::default())
    }
}

impl<K: Copy + Eq + std::hash::Hash> CallResolvers<K> {
    pub(super) fn len(&self) -> usize {
        self.0.borrow().len()
    }

    pub(super) fn insert(&self, id: K, resolvers: PromiseResolvers) {
        let previous = self.0.borrow_mut().insert(id, resolvers);
        debug_assert!(previous.is_none(), "tokens are never reused");
    }

    pub(super) fn remove(&self, id: K) -> Option<PromiseResolvers> {
        self.0.borrow_mut().remove(&id)
    }

    pub(super) fn clear(&self) {
        // Persistent handles drop outside the borrow.
        let held = std::mem::take(&mut *self.0.borrow_mut());
        drop(held);
    }
}

impl Session {
    /// `__dekto.module({ module, function, arguments })`: admits the call, decodes it on
    /// the JS thread and submits it to the module's host without waiting.
    ///
    /// # Errors
    ///
    /// Throws synchronously, with the documented `code`, for every refusal before
    /// submission; engine exceptions (memory exhaustion, interrupts) keep unwinding.
    pub(crate) fn module<'js>(
        &self,
        ctx: &Ctx<'js>,
        value: Value<'js>,
        modules: &NativeModules,
        keys: &ServiceKeys,
    ) -> rquickjs::Result<Promise<'js>> {
        let refused = self.admission(self.module_resolvers.len() >= MAX_PENDING_CALLS);
        if let Some(error) = refused {
            return Err(CallError::Host(error).throw(ctx));
        }
        let Some(id) = self.next_call.get() else {
            return Err(CallError::Host(HostApiError::TokenExhausted).throw(ctx));
        };
        *self.phase.borrow_mut() = Phase::Decoding;
        let decoded = module_values::request(value, modules, keys);
        let request = match decoded {
            Ok(request) => request,
            Err(error) => {
                let pending = ctx.catch();
                if pending.is_uncatchable_error()
                    || (out_of_memory(ctx, &pending) && self.exhaust())
                {
                    return Err(ctx.throw(pending));
                }
                if !self.stopped() {
                    *self.phase.borrow_mut() = Phase::Running;
                }
                return Err(error.throw(ctx));
            }
        };
        if self.stopped() || self.interrupt.load(Ordering::Acquire) {
            return Err(CallError::Host(HostApiError::Stopped).throw(ctx));
        }
        *self.phase.borrow_mut() = Phase::Running;
        let (promise, resolve, reject) = Promise::new(ctx)?;
        self.module_resolvers.insert(
            id,
            PromiseResolvers {
                resolve: rquickjs::Persistent::save(ctx, resolve),
                reject: rquickjs::Persistent::save(ctx, reject),
            },
        );
        self.next_call.set(id.next());
        let call = ModuleCall::new(
            request.module,
            request.function,
            request.arguments,
            ModuleReply::new(self.module_lane.clone(), id),
        );
        // The host runs no JS, and no borrow is held while it decides.
        if let Err(Busy(call)) = request.host.submit(call) {
            call.into_reply().disarm();
            drop(self.module_resolvers.remove(id));
            return Err(CallError::Host(HostApiError::Busy).throw(ctx));
        }
        Ok(promise)
    }

    /// Settles the call `id` with `outcome`, in a native turn. A reply for a call JS no
    /// longer waits for (its host handed back another call as busy, or the session was
    /// cleared) is dropped.
    pub(crate) fn complete_module(
        &self,
        ctx: &Ctx<'_>,
        id: CallId,
        outcome: Outcome,
    ) -> rquickjs::Result<()> {
        // Released before settling, so a reaction can make the next call.
        let Some(resolvers) = self.module_resolvers.remove(id) else {
            return Ok(());
        };
        let (success, built) = match outcome {
            Outcome::Value(value) => (true, module_values::encode(ctx, &value)),
            Outcome::Failed(error) => (false, CallError::Failed(error).error(ctx)),
            Outcome::Crashed => (false, CallError::Crashed.error(ctx)),
            Outcome::TooLarge => (false, CallError::Host(HostApiError::TooLarge).error(ctx)),
        };
        self.settle(ctx, resolvers, success, built)
    }
}

#[cfg(test)]
mod tests;

//! Who a request's response goes to: a [`Receive`] in pieces, or a [`Complete`] whole, which
//! is a receiver that collects ([`Collect`]).

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, MutexGuard, PoisonError};

use dekto_core::http::{BodyPart, HttpError, HttpHead, HttpResponse, ResponseBody};

use super::Lease;

/// Receives one opened response: its head once, then parts of its body, and at most one
/// failure, after which nothing comes. The part marked `end` is the last call too.
///
/// - Under [`HeadBody::None`](dekto_core::http::HeadBody::None) an empty last part still
///   follows the head.
/// - A body that ends, or fails, before anything was asked of it comes unasked: whole in one
///   part, or as the failure. Every other part or failure answers one [`Ticket::read`].
/// - A failure can come without a head.
/// - Once the request is cancelled, its owner closed or the client stopped, the receiver is
///   dropped without another call; a call already under way on another thread can still end
///   after that.
///
/// The calls come from the client's threads and from inside [`Ticket::read`], outside every
/// lock of the client, so they may submit, read and cancel. They hold up whoever makes them,
/// so they should only hand on what they get: a receiver that asks for the next part from
/// inside [`Receive::part`] can be given it inside that call, and so on without a bound. Two
/// calls can overlap only when a part was answered with the next `read` before its own call
/// returned. A panic in one is caught and changes nothing for the client.
///
/// [`Ticket::read`]: super::Ticket::read
pub trait Receive: Send + Sync + 'static {
    /// Takes the final response's head, after redirects. From here the body can be read.
    fn head(&self, head: HttpHead);

    /// Takes the body's next bytes, with a lease that holds them against the owner's gate
    /// until dropped.
    fn part(&self, part: BodyPart, lease: Lease);

    /// The request failed, or its body did.
    fn fail(&self, error: HttpError);
}

/// Receives one request's whole result, at most once.
///
/// It is called with the result and a [`Lease`] that holds the response's bytes against
/// its owner's gate until dropped. When the request was cancelled, its owner closed or the
/// client stopped before the result was known, it is dropped uncalled instead. A cancel that
/// comes after it was called changes nothing, and one that comes just before, with the result
/// on its way, may still have it dropped. It runs on one of the client's threads outside every
/// lock of the client, so it may submit or cancel, but it holds up that thread, so it should
/// only hand the result on.
pub trait Complete: Send + 'static {
    /// Takes the result.
    fn complete(self, result: Result<HttpResponse, HttpError>, lease: Lease);
}

impl<F> Complete for F
where
    F: FnOnce(Result<HttpResponse, HttpError>, Lease) + Send + 'static,
{
    fn complete(self, result: Result<HttpResponse, HttpError>, lease: Lease) {
        self(result, lease);
    }
}

/// A receiver that hands a [`Complete`] the response as one value. It is for a body asked for
/// whole at its head, which comes as one part.
pub(super) struct Collect<C>(Mutex<Collecting<C>>);

struct Collecting<C> {
    head: Option<HttpHead>,
    /// `None` once it was called.
    completion: Option<C>,
}

impl<C: Complete> Collect<C> {
    pub(super) fn new(completion: C) -> Self {
        Self(Mutex::new(Collecting {
            head: None,
            completion: Some(completion),
        }))
    }

    fn complete(&self, result: Result<HttpResponse, HttpError>, lease: Lease) {
        let completion = self.lock().completion.take();
        if let Some(completion) = completion {
            completion.complete(result, lease);
        }
    }

    /// Every critical section moves one value in or out.
    fn lock(&self) -> MutexGuard<'_, Collecting<C>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<C: Complete> Receive for Collect<C> {
    fn head(&self, head: HttpHead) {
        self.lock().head = Some(head);
    }

    fn part(&self, part: BodyPart, lease: Lease) {
        let head = self.lock().head.take();
        let (Some(head), true) = (head, part.end) else {
            unreachable!("a body asked for whole comes once, after its head, in one part")
        };
        let result = ResponseBody::new(part.bytes).map(|body| HttpResponse {
            status: head.status,
            headers: head.headers,
            url: head.url,
            redirected: head.redirected,
            body,
        });
        self.complete(result, lease);
    }

    fn fail(&self, error: HttpError) {
        self.complete(Err(error), Lease::empty());
    }
}

/// What `work` returns, or `None` when it panicked: the code of a receiver, or of a request,
/// must not end the thread it runs on.
pub(super) fn caught<Out>(work: impl FnOnce() -> Out) -> Option<Out> {
    match catch_unwind(AssertUnwindSafe(work)) {
        Ok(out) => Some(out),
        Err(payload) => {
            // A payload whose own drop panicked would end the thread; one box per crash at
            // most.
            std::mem::forget(payload);
            None
        }
    }
}

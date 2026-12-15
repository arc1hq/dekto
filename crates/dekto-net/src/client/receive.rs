//! Who a request's response goes to.

use std::panic::{AssertUnwindSafe, catch_unwind};

use dekto_core::http::{BodyPart, HttpError, HttpHead};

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

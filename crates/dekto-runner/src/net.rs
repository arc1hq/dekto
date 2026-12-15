//! App `fetch` for the whole process: the one HTTP client every session submits to, a
//! fresh owner of it for each session, which the main thread closes in the turn that ends
//! or replaces the session, and the client's stop at quit.
//!
//! A session's JS thread holds its host until the thread ends, and a JS thread may never
//! end, so nothing here waits for a drop to cancel a session's requests: the session closes
//! its owner itself (unit net-d, §4.3). Nothing here runs per frame or touches the window.
use dekto_core::http::{BodyDemand, BodyPart, HttpError, HttpHead, HttpRequest};
use dekto_js::{HttpBody, HttpBusy, HttpHost, HttpReply, HttpTicket, NativeHttp};
use std::{
    cell::Cell,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// The process's HTTP client: its queue and its worker threads, which start only with the
/// first request any session sends. Main thread only.
pub(crate) struct AppNet {
    client: dekto_net::Client,
    stopped: Cell<bool>,
}

impl AppNet {
    /// A client with `config`'s timeouts. No thread starts here.
    pub(crate) fn new(config: dekto_net::Config) -> Self {
        Self {
            client: dekto_net::Client::new(config),
            stopped: Cell::new(false),
        }
    }

    /// The requests of a new session, which shares the client's workers and queue with
    /// every other session and has its own byte gate.
    pub(crate) fn session(&self) -> SessionHttp {
        SessionHttp(Arc::new(Host {
            owner: self.client.owner(),
        }))
    }

    /// Stops the client, the first time, once the last session's JS thread has ended:
    /// every queued request is dropped, every running one has its connection closed, and
    /// later requests are refused. Waits for the workers at most [`dekto_net::STOP_WAIT`];
    /// one inside a name lookup or a TCP connect is left to end with the process. `None`
    /// when it was already stopped.
    pub(crate) fn stop(&self) -> Option<dekto_net::Stopped> {
        if self.stopped.replace(true) {
            return None;
        }
        Some(self.client.stop(dekto_net::STOP_WAIT))
    }
}

/// One session's requests: the host its JS submits through, and the main thread's way to
/// end them.
pub(crate) struct SessionHttp(Arc<Host>);

impl SessionHttp {
    /// What the session's JS thread is started with.
    pub(crate) fn native(&self) -> NativeHttp {
        NativeHttp::new(self.0.clone())
    }

    /// Ends the session's requests: queued ones never start, running ones have their
    /// connections closed, and later requests are refused `busy`. The replies of the
    /// requests it ends are dropped, which reaches JS as `crashed` unless the session's
    /// lane is already closed, as it is after the engine's shutdown. Idempotent, and never
    /// blocks.
    pub(crate) fn close(&self) {
        self.0.owner.close();
    }
}

/// [`HttpHost`] over one owner of the process's client.
struct Host {
    owner: dekto_net::Owner,
}

impl HttpHost for Host {
    /// Queues the request without waiting. Every refusal (the session's untaken response
    /// bytes at their cap, the owner closed, the client stopped) hands the reply back as
    /// [`HttpBusy`]: after a close or a stop JS no longer sends anyway.
    fn submit(
        &self,
        request: HttpRequest,
        reply: HttpReply,
    ) -> Result<Box<dyn HttpTicket>, HttpBusy> {
        self.owner
            .open(request, Receiver::new(reply))
            .map(|ticket| Box::new(Ticket(ticket)) as Box<dyn HttpTicket>)
            .map_err(|refused| HttpBusy(refused.receiver.into_reply()))
    }
}

/// A request's endpoint in the engine, as the client delivers to it. Dropped before the
/// response ended, it fails the request `crashed`.
///
/// Its lock is held while a piece is handed on, which only queues it. It has to be held for
/// the head: JS can take that and ask for the body, and another thread bring the answer,
/// before `HttpReply::head` has returned where the answer goes.
struct Receiver(Mutex<Endpoint>);

enum Endpoint {
    /// Waits for the head.
    Reply(HttpReply),
    /// Waits for the body.
    Body(HttpBody),
    /// The request failed.
    Over,
}

impl Receiver {
    fn new(reply: HttpReply) -> Self {
        Self(Mutex::new(Endpoint::Reply(reply)))
    }

    /// The reply of a receiver the client refused, which it never called.
    fn into_reply(self) -> HttpReply {
        match self.0.into_inner().unwrap_or_else(PoisonError::into_inner) {
            Endpoint::Reply(reply) => reply,
            Endpoint::Body(_) | Endpoint::Over => {
                unreachable!("a refused receiver is handed back unused")
            }
        }
    }

    /// A panic while it was held leaves an endpoint that was used up, so the request is over
    /// or fails `crashed`.
    fn lock(&self) -> MutexGuard<'_, Endpoint> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl dekto_net::Receive for Receiver {
    fn head(&self, head: HttpHead) {
        let mut endpoint = self.lock();
        let Endpoint::Reply(reply) = std::mem::replace(&mut *endpoint, Endpoint::Over) else {
            unreachable!("a response has one head, and nothing comes after a failure")
        };
        *endpoint = Endpoint::Body(reply.head(head));
    }

    /// The lease goes with the part, so the session's byte gate holds its bytes until JS has
    /// copied them.
    fn part(&self, part: BodyPart, lease: dekto_net::Lease) {
        let mut endpoint = self.lock();
        let Endpoint::Body(body) = &mut *endpoint else {
            unreachable!("parts come after the head and before a failure")
        };
        body.part(part, Box::new(lease));
    }

    fn fail(&self, error: HttpError) {
        match std::mem::replace(&mut *self.lock(), Endpoint::Over) {
            Endpoint::Reply(reply) => reply.fail(error),
            Endpoint::Body(body) => body.fail(error),
            Endpoint::Over => unreachable!("a request fails once"),
        }
    }
}

struct Ticket(dekto_net::Ticket);

impl HttpTicket for Ticket {
    fn cancel(&self) {
        self.0.cancel();
    }

    fn read(&self, demand: BodyDemand) {
        if let Err(refusal) = self.0.read(demand) {
            // It would never be answered, and JS would wait for it forever.
            unreachable!("the engine asks only when the body can answer: {refusal:?}")
        }
    }
}

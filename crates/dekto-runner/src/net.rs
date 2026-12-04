//! App `fetch` for the whole process: the one HTTP client every session submits to, a
//! fresh owner of it for each session, which the main thread closes in the turn that ends
//! or replaces the session, and the client's stop at quit.
//!
//! A session's JS thread holds its host until the thread ends, and a JS thread may never
//! end, so nothing here waits for a drop to cancel a session's requests: the session closes
//! its owner itself (unit net-d, §4.3). Nothing here runs per frame or touches the window.
use dekto_core::http::{HttpError, HttpRequest, HttpResponse};
use dekto_js::{HttpBusy, HttpHost, HttpReply, HttpTicket, NativeHttp};
use std::{cell::Cell, sync::Arc};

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
            .submit(request, Reply(reply))
            .map(|ticket| Box::new(Ticket(ticket)) as Box<dyn HttpTicket>)
            .map_err(|refused| HttpBusy(refused.completion.0))
    }
}

/// A reply as the client completes it; a refused submit hands it back unchanged.
struct Reply(HttpReply);

impl dekto_net::Complete for Reply {
    /// The lease goes with the result, so the session's byte gate holds the body until JS
    /// has copied it.
    fn complete(self, result: Result<HttpResponse, HttpError>, lease: dekto_net::Lease) {
        self.0.complete(result, Box::new(lease));
    }
}

struct Ticket(dekto_net::Ticket);

impl HttpTicket for Ticket {
    fn cancel(&self) {
        self.0.cancel();
    }
}

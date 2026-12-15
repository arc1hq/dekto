//! The sockets of a client: which there are, and how many one owner has. Their threads are the
//! client's, and everything else about them is in [`crate::socket`].

use std::collections::BTreeMap;
use std::sync::{Arc, mpsc};

use dekto_core::socket::{MAX_SOCKETS, SocketRequest};

use super::{Owner, OwnerId, Refusal, Refused, Shared};
use crate::socket::{self, Link, Socket, SocketReceive, Task};

/// A socket's number, unique per client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct SocketId(u64);

/// Every socket whose slot is taken, by owner.
#[derive(Default)]
pub(super) struct Sockets {
    links: BTreeMap<(OwnerId, SocketId), Arc<Link>>,
    next: u64,
}

impl Sockets {
    /// Takes a slot for a socket of `owner`, or `None` when it has the most there can be.
    fn add(&mut self, owner: OwnerId, link: &Arc<Link>) -> Option<SocketId> {
        if self.of(owner).count() >= MAX_SOCKETS {
            return None;
        }
        let id = SocketId(self.next);
        self.next += 1;
        self.links.insert((owner, id), Arc::clone(link));
        Some(id)
    }

    /// The sockets of `owner`.
    pub(super) fn of(&self, owner: OwnerId) -> impl Iterator<Item = &Arc<Link>> {
        let all = (owner, SocketId(0))..=(owner, SocketId(u64::MAX));
        self.links.range(all).map(|(_, link)| link)
    }

    /// The sockets of every owner.
    pub(super) fn all(&self) -> impl Iterator<Item = &Arc<Link>> {
        self.links.values()
    }
}

/// One socket's place among its owner's, held until neither its thread nor its dial helper
/// runs.
struct Slot {
    shared: Arc<Shared>,
    owner: OwnerId,
    id: SocketId,
}

impl Drop for Slot {
    fn drop(&mut self) {
        let link = self
            .shared
            .lock()
            .sockets
            .links
            .remove(&(self.owner, self.id));
        // Outside the lock, since it closes a file.
        drop(link);
    }
}

impl Owner {
    /// Opens a WebSocket on a thread of its own. `receiver` gets everything that happens to it
    /// from here on, a URL the policy refuses included. The URL policy and the certificate
    /// check are those of [`Owner::open`]; `wss` counts as `https` and `ws` as `http`, and no
    /// redirect is followed. Never blocks.
    ///
    /// The socket counts against [`MAX_SOCKETS`] until its connection is gone and its threads
    /// have ended, which can be a little after [`SocketReceive::closed`]. One whose name lookup
    /// hangs counts until the system gives the lookup up, closed or not.
    ///
    /// # Errors
    /// [`Refused`], with `receiver` unused: [`Refusal::Busy`] while this owner has
    /// [`MAX_SOCKETS`], or when the process can have no more threads or files;
    /// [`Refusal::Closed`] once it is closed, [`Refusal::Stopped`] once the client is stopped.
    pub fn connect<R: SocketReceive>(
        &self,
        request: SocketRequest,
        receiver: R,
    ) -> Result<Socket, Refused<R>> {
        let refused = |reason, receiver| Err(Refused { reason, receiver });
        let setup = &self.shared.sockets;
        let Ok((link, wakes)) = Link::new() else {
            return refused(Refusal::Busy, receiver);
        };
        let (slot, reservation) = {
            let mut state = self.shared.lock();
            let state = &mut *state;
            let Some(threads) = &state.threads else {
                return refused(Refusal::Stopped, receiver);
            };
            if !state.queue.is_open(self.id) {
                return refused(Refusal::Closed, receiver);
            }
            let Some(id) = state.sockets.add(self.id, &link) else {
                return refused(Refusal::Busy, receiver);
            };
            let slot = Slot {
                shared: Arc::clone(&self.shared),
                owner: self.id,
                id,
            };
            (Arc::new(slot), threads.reserve())
        };
        // The thread gets its work once it runs, so one that cannot start leaves the receiver
        // here. The group waits for it at the stop but does not adopt it, as for a lent one:
        // sockets come and go for as long as the app runs.
        let (start, started) = mpsc::channel();
        let spawned = reservation.spawn(
            std::thread::Builder::new().name("dekto-net-socket".to_owned()),
            move || {
                if let Ok(task) = started.recv() {
                    socket::run(task);
                }
            },
        );
        if spawned.is_err() {
            return refused(Refusal::Busy, receiver);
        }
        let task = Task {
            link: Arc::clone(&link),
            wakes,
            setup: Arc::clone(setup),
            config: self.shared.config,
            agent: self.shared.agent,
            request,
            receiver: Box::new(receiver),
            slot,
        };
        if start.send(task).is_err() {
            unreachable!("the thread waits for its work before it can end")
        }
        Ok(Socket::new(link))
    }
}

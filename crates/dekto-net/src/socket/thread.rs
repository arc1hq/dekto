//! A socket's own thread: connects, then hands over to [`Talk`] for as long as the connection
//! is open. Every wait in it is [`Line::wait`], a `poll` that the app, the owner, the client
//! and the dial helper all wake.

use std::io::Read;
use std::net::TcpStream;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dekto_core::http::HttpError;
use dekto_core::socket::{SocketEnd, SocketMessage, SocketRequest};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;

use super::codec::{Control, MaskingKey};
use super::connection::{Connection, Received};
use super::dial::{self, Dial};
use super::handshake::{Answer, HandshakeKey, Reading, request_head};
use super::link::Order;
use super::talk::Talk;
use super::target::Target;
use super::{Link, Setup, SocketReceive, tls};
use crate::client::caught;
use crate::{Agent, Config};

/// Most bytes taken from a connection at once.
pub(super) const READ_BYTES: usize = 16 * 1024;

/// The longest one `poll` lasts, so that a timeout always fits what it takes; the thread then
/// looks again.
const LONGEST_WAIT: Duration = Duration::from_hours(1);

/// What a socket's thread is started with.
pub(crate) struct Task<Slot> {
    pub(crate) link: Arc<Link>,
    /// The link's other end.
    pub(crate) wakes: UnixStream,
    pub(crate) setup: Arc<Setup>,
    pub(crate) config: Config,
    /// Makes `fetch`'s agent, whose roots are the socket's too.
    pub(crate) agent: fn(&Config) -> Agent,
    pub(crate) request: SocketRequest,
    pub(crate) receiver: Box<dyn SocketReceive>,
    /// Dropped once neither this thread nor its dial helper runs.
    pub(crate) slot: Arc<Slot>,
}

/// Runs one socket from its lookup to its end.
pub(crate) fn run<Slot: Send + Sync + 'static>(task: Task<Slot>) {
    let Task {
        link,
        wakes,
        setup,
        config,
        agent,
        request,
        receiver,
        slot,
    } = task;
    let mut line = Line {
        link,
        wakes,
        setup,
        connect_limit: config.connect_timeout(),
        receiver: Some(receiver),
    };
    let lived = caught(|| {
        let roots = || agent(&config);
        match line.connect(&request, roots, &slot) {
            Ok(opened) => line.talk(opened),
            Err(over) => line.end(over.end),
        }
    });
    if lived.is_none() {
        line.end(Some(SocketEnd::Failed(HttpError::Crashed)));
    }
    drop(line);
    drop(slot);
}

/// Why a thread is done with its connection.
pub(super) struct Over {
    /// What the app is told: nothing, once its owner is closed or the client stopped.
    pub(super) end: Option<SocketEnd>,
    /// What the server is still told.
    pub(super) parting: Option<Control>,
}

impl From<HttpError> for Over {
    /// A failure the server need not be told.
    fn from(error: HttpError) -> Self {
        Self {
            end: Some(SocketEnd::Failed(error)),
            parting: None,
        }
    }
}

/// A connection the server agreed to.
struct Opened {
    connection: Connection,
    protocol: Option<String>,
    /// What came right after the server's head: the first frames already.
    early: Vec<u8>,
}

/// What a thread tells a test each time it is about to wait.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Parked {
    /// Whether it waits for a connection too, and not for the link alone.
    pub(crate) connected: bool,
    /// Whether the connection did not take everything.
    pub(crate) writing: bool,
    /// When it looks again by itself.
    pub(crate) until: Option<Instant>,
}

/// The app's side, as the thread has it.
pub(super) struct Line {
    pub(super) link: Arc<Link>,
    wakes: UnixStream,
    pub(super) setup: Arc<Setup>,
    /// The bound on each step of connecting.
    connect_limit: Duration,
    /// `None` once the last call was made.
    receiver: Option<Box<dyn SocketReceive>>,
}

impl Line {
    /// Connects and gets the server's agreement: the policy, the lookup and the TCP connect,
    /// TLS and the opening handshake, each of the last four within the connect limit.
    fn connect<Slot: Send + Sync + 'static>(
        &mut self,
        request: &SocketRequest,
        agent: impl FnOnce() -> Agent,
        slot: &Arc<Slot>,
    ) -> Result<Opened, Over> {
        let target = Target::new(request.url())?;
        let tls = if target.secure {
            let agent = agent();
            Some(tls::connection(agent.roots(), &target.host)?)
        } else {
            None
        };
        dial::start(
            &self.link,
            &self.setup,
            &target,
            self.connect_limit,
            Arc::clone(slot),
        )?;
        let mut connection = Connection::new(self.dialled()?, tls)?;
        self.secure(&mut connection)?;
        let (protocol, early) = self.upgrade(&mut connection, request, &target)?;
        Ok(Opened {
            connection,
            protocol,
            early,
        })
    }

    /// Waits for the helper: for its lookup, and then for its connect.
    fn dialled(&mut self) -> Result<TcpStream, Over> {
        let mut until = self.limit();
        let mut connecting = false;
        loop {
            self.check()?;
            match self.link.dial() {
                Dial::Done(result) => return Ok(result?),
                Dial::Connecting if !connecting => {
                    connecting = true;
                    until = self.limit();
                }
                Dial::Connecting | Dial::LookingUp => {}
            }
            self.in_time(until)?;
            self.wait(None, until)?;
        }
    }

    /// Completes the TLS handshake, if there is one.
    fn secure(&mut self, connection: &mut Connection) -> Result<(), Over> {
        let until = self.limit();
        while connection.is_handshaking() {
            self.check()?;
            self.in_time(until)?;
            connection.flush();
            match connection.read_records() {
                Received::Nothing => self.wait(Some(connection), until)?,
                Received::Other => {}
                Received::Bytes(_) => unreachable!("records alone give no bytes"),
                Received::End => return Err(HttpError::Connect.into()),
                Received::Failed(error) => return Err(error.into()),
            }
        }
        Ok(())
    }

    /// Asks for the upgrade and reads the answer: the subprotocol agreed on, and the bytes that
    /// came after the server's head.
    fn upgrade(
        &mut self,
        connection: &mut Connection,
        request: &SocketRequest,
        target: &Target,
    ) -> Result<(Option<String>, Vec<u8>), Over> {
        let until = self.limit();
        let key = HandshakeKey::new(self.random()?);
        connection
            .output()
            .extend_from_slice(&request_head(&target.url, request, &key)?);
        let mut answer = Answer::new(&key, request.protocols().clone());
        let mut buffer = vec![0; READ_BYTES];
        loop {
            self.check()?;
            self.in_time(until)?;
            connection.flush();
            match connection.read(&mut buffer) {
                Received::Bytes(count) => {
                    let (mut input, _) = buffer.split_at(count);
                    match answer.read(&mut input)? {
                        Reading::More(more) => answer = more,
                        Reading::Accepted(protocol) => return Ok((protocol, input.to_vec())),
                    }
                }
                Received::Nothing => self.wait(Some(connection), until)?,
                Received::Other => {}
                Received::End => return Err(HttpError::Connect.into()),
                Received::Failed(error) => return Err(error.into()),
            }
        }
    }

    /// Tells the app that the socket is open, and keeps it going until its end.
    fn talk(&mut self, opened: Opened) {
        let Opened {
            connection,
            protocol,
            early,
        } = opened;
        if let Some(receiver) = &mut self.receiver
            && !self.link.has_left()
        {
            caught(|| receiver.open(protocol));
        }
        Talk::new(self, connection, early).run();
    }

    /// Stops a socket that is still connecting if the app or its owner wants it no more.
    fn check(&self) -> Result<(), Over> {
        match self.link.order() {
            Order::GoOn => Ok(()),
            Order::Close => Err(HttpError::Stopped.into()),
            Order::Leave => Err(Over {
                end: None,
                parting: None,
            }),
        }
    }

    pub(super) fn now(&self) -> Instant {
        (self.setup.now)()
    }

    /// When a step of connecting that starts now is over; `None` is further off than time goes.
    fn limit(&self) -> Option<Instant> {
        self.now().checked_add(self.connect_limit)
    }

    fn in_time(&self, until: Option<Instant>) -> Result<(), HttpError> {
        match until {
            Some(until) if self.now() >= until => Err(HttpError::Timeout),
            _ => Ok(()),
        }
    }

    /// Waits until the link wakes the thread, `until` has come, or `on` can be read or takes
    /// what it has to send. Nothing is locked while it waits. It can return early, so the
    /// caller looks at everything again.
    ///
    /// # Errors
    /// `Crashed` when the system cannot wait.
    pub(super) fn wait(
        &mut self,
        on: Option<&Connection>,
        until: Option<Instant>,
    ) -> Result<(), HttpError> {
        let writing = on.is_some_and(Connection::wants_write);
        let timeout = until.map(|until| {
            let left = until.saturating_duration_since(self.now());
            match Timespec::try_from(left.min(LONGEST_WAIT)) {
                Ok(timeout) => timeout,
                Err(_) => unreachable!("an hour fits a timespec"),
            }
        });
        #[cfg(test)]
        if let Some(parks) = &self.setup.parks {
            // The test may have stopped listening.
            let _ = parks.send(Parked {
                connected: on.is_some(),
                writing,
                until,
            });
        }
        let wakes = PollFd::new(&self.wakes, PollFlags::IN);
        let polled = match on {
            Some(connection) => {
                let mut events = PollFlags::IN;
                events.set(PollFlags::OUT, writing);
                let connection = PollFd::new(connection.tcp(), events);
                poll(&mut [wakes, connection], timeout.as_ref())
            }
            None => poll(&mut [wakes], timeout.as_ref()),
        };
        match polled {
            Ok(_) | Err(Errno::INTR) => {}
            Err(_) => return Err(HttpError::Crashed),
        }
        // Before the caller looks at the link: what is posted from here on wakes it again.
        let mut wakes = [0; 64];
        while matches!((&self.wakes).read(&mut wakes), Ok(count) if count == wakes.len()) {}
        Ok(())
    }

    /// Bytes nobody can predict.
    fn random<const COUNT: usize>(&self) -> Result<[u8; COUNT], HttpError> {
        let mut bytes = [0; COUNT];
        (self.setup.random)(&mut bytes)?;
        Ok(bytes)
    }

    /// A key for one more frame.
    ///
    /// # Errors
    /// `Crashed` when the system gives no random bytes. Nothing can be sent then, not even a
    /// close frame.
    pub(super) fn masking_key(&self) -> Result<MaskingKey, HttpError> {
        Ok(MaskingKey::new(self.random()?))
    }

    /// Hands a message to the app, unless its owner is closed or the client stopped.
    pub(super) fn deliver(&mut self, message: SocketMessage) {
        if let Some(receiver) = &mut self.receiver
            && !self.link.has_left()
        {
            caught(|| receiver.message(message));
        }
    }

    /// Tells the app how the socket ended, unless there is nothing to tell or it may not be
    /// told, and lets its receiver go.
    pub(super) fn end(&mut self, end: Option<SocketEnd>) {
        let told = self.link.finish();
        let Some(receiver) = self.receiver.take() else {
            return;
        };
        match end {
            Some(end) if told => {
                caught(move || receiver.closed(end));
            }
            _ => {
                caught(move || drop(receiver));
            }
        }
    }
}

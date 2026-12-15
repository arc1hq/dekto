//! The name lookup and the TCP connect. Neither can be interrupted, so they run on a helper
//! thread that posts what it comes to on the socket's [`Link`]. The helper holds the socket's
//! slot: one that hangs in a lookup goes on counting as a socket after the app has closed it,
//! so opening and closing in a loop cannot pile up threads.

use std::io;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::{Duration, Instant};

use dekto_core::http::HttpError;
use url::Host;

use super::target::Target;
use super::{Link, Setup};
use crate::classify::classify_io;
use crate::client::caught;
use crate::transport::{Deadline, Phase};

/// Most addresses of one name that are tried, as ureq has it for `fetch`.
const MAX_ADDRESSES: usize = 16;

/// The least time one address is given. A connect refuses to wait for none at all.
const LEAST_WAIT: Duration = Duration::from_millis(10);

/// How far a socket's helper thread has come.
#[derive(Debug, Default)]
pub(super) enum Dial {
    /// It looks the name up, or has been asked for its result already.
    #[default]
    LookingUp,
    /// It tries the addresses.
    Connecting,
    Done(Result<TcpStream, HttpError>),
}

/// Looks `name` up as the system does, waiting for as long as that takes.
pub(super) fn look_up(name: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    Ok((name, port).to_socket_addrs()?.collect())
}

/// Starts a thread that connects to `target` and posts the result on `link`. The connect, over
/// all addresses, is held to `limit`; the lookup is not. `slot` is dropped when both are over.
///
/// # Errors
/// `Crashed` when the thread cannot start.
pub(super) fn start(
    link: &Arc<Link>,
    setup: &Arc<Setup>,
    target: &Target,
    limit: Duration,
    slot: impl Send + 'static,
) -> Result<(), HttpError> {
    let (link, setup) = (Arc::clone(link), Arc::clone(setup));
    let (host, port) = (target.host.clone(), target.port);
    std::thread::Builder::new()
        .name("dekto-net-dial".to_owned())
        .spawn(move || {
            let dialled = caught(|| dial(&link, &setup, &host, port, limit));
            // Before the socket's thread hears of the result, so that once that thread has
            // ended, at a client's stop, the slot is free as well.
            drop(slot);
            link.dialled(dialled.unwrap_or(Err(HttpError::Crashed)));
        })
        .map(drop)
        .map_err(|_| HttpError::Crashed)
}

fn dial(
    link: &Link,
    setup: &Setup,
    host: &Host<String>,
    port: u16,
    limit: Duration,
) -> Result<TcpStream, HttpError> {
    let mut addresses = match host {
        Host::Domain(name) => (setup.lookup)(name, port).map_err(|_| HttpError::Connect)?,
        Host::Ipv4(address) => vec![SocketAddr::from((*address, port))],
        Host::Ipv6(address) => vec![SocketAddr::from((*address, port))],
    };
    addresses.truncate(MAX_ADDRESSES);
    link.looked_up();
    connect(&addresses, limit, || link.is_wanted())
}

/// Connects to the first of `addresses` that answers. Each but the last gets half of the time
/// that is left, so one that does not answer leaves some for the others. Stops between two
/// once the socket is not `wanted`.
///
/// # Errors
/// The last address's failure, `Connect` when there is no address, and `Stopped`.
fn connect(
    addresses: &[SocketAddr],
    limit: Duration,
    wanted: impl Fn() -> bool,
) -> Result<TcpStream, HttpError> {
    let deadline = Deadline::new(Instant::now(), limit);
    let mut failure = HttpError::Connect;
    for (index, address) in addresses.iter().enumerate() {
        if !wanted() {
            return Err(HttpError::Stopped);
        }
        let Some(left) = deadline.remaining(Instant::now()) else {
            return Err(HttpError::Timeout);
        };
        let last = index + 1 == addresses.len();
        let share = if last { left } else { left / 2 };
        match TcpStream::connect_timeout(address, share.max(LEAST_WAIT)) {
            Ok(stream) => return Ok(stream),
            Err(error) => failure = classify_io(&error, Phase::Exchange),
        }
    }
    Err(failure)
}

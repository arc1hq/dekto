//! What happens before a socket is open: the policy, the lookup, TCP, TLS and the handshake.

use std::net::{IpAddr, Ipv4Addr};

use dekto_core::http::CONNECT_TIMEOUT;
use dekto_core::socket::MAX_SOCKETS;
use ureq::tls::RootCerts;
use url::Host;

use super::*;
use crate::client::Refusal;

/// A lookup that answers with `addresses` and tells `asked` what it was asked for.
fn answering(asked: Sender<(String, u16)>, addresses: Vec<SocketAddr>) -> Box<Lookup> {
    let asked = Mutex::new(asked);
    Box::new(move |name, port| {
        asked.lock().unwrap().send((name.to_owned(), port)).unwrap();
        Ok(addresses.clone())
    })
}

/// Where a dial helper hangs until the test lets it go.
struct Gate {
    started: Mutex<Sender<()>>,
    released: Mutex<Receiver<()>>,
    exits: Mutex<Sender<()>>,
}

/// The test's side of a [`Gate`].
struct Gatekeeper {
    /// Told by each helper that hangs.
    started: Receiver<()>,
    /// Dropped, it lets all of them go.
    release: Sender<()>,
    /// Told by each of them when it ends.
    exits: Receiver<()>,
}

impl Gate {
    fn new() -> (Self, Gatekeeper) {
        let (starting, started) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let (exiting, exits) = mpsc::channel();
        let gate = Self {
            started: Mutex::new(starting),
            released: Mutex::new(released),
            exits: Mutex::new(exiting),
        };
        let keeper = Gatekeeper {
            started,
            release,
            exits,
        };
        (gate, keeper)
    }

    fn hang(&self) {
        tell_exit(&self.exits);
        self.started.lock().unwrap().send(()).unwrap();
        // One helper after the other finds the sender gone.
        let _ = self.released.lock().unwrap().recv();
    }
}

/// A lookup that hangs at `gate`, and then answers with `address`.
fn hanging(gate: Gate, address: SocketAddr) -> Box<Lookup> {
    Box::new(move |_, _| {
        gate.hang();
        Ok(vec![address])
    })
}

/// An address nothing listens on: the port of the discard service, which macOS leaves closed.
const CLOSED: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9);

#[test]
fn a_url_is_judged_as_fetchs_before_anything_else_happens() {
    let (asked, lookups) = mpsc::channel();
    let bench = Bench::with(trusting, |setup| setup.lookup = answering(asked, vec![]));
    for (url, error) in [
        // Clear text stays on this machine, and only by a name that says so.
        ("ws://example.com/", HttpError::Denied),
        ("http://example.com/", HttpError::Denied),
        ("ws://localhost./", HttpError::Denied),
        ("wss://user:password@example.com/", HttpError::Denied),
        ("ftp://example.com/", HttpError::Denied),
        ("ws://localhost/#part", HttpError::InvalidArgument),
        ("no url", HttpError::InvalidArgument),
    ] {
        let (_socket, events) = bench.connect(url);
        events.assert_failed(error);
    }
    assert!(lookups.try_recv().is_err());

    for (url, name, port) in [
        ("wss://example.com/", "example.com", 443),
        ("https://example.com:8443/", "example.com", 8443),
        ("ws://localhost/", "localhost", 80),
    ] {
        let (_socket, events) = bench.connect(url);
        // The name has no address.
        events.assert_failed(HttpError::Connect);
        assert_eq!(lookups.recv().unwrap(), (name.to_owned(), port));
    }
}

#[test]
fn nothing_a_socket_shows_holds_its_url() {
    let bench = Bench::new();
    let (socket, events) = bench.connect("ws://secret.example/token");
    let shown = format!("{socket:?} {:?}", events.next());
    assert!(
        !shown.contains("secret") && !shown.contains("token"),
        "{shown}"
    );
}

#[test]
fn the_addresses_of_a_name_are_tried_in_turn() {
    let server = SocketServer::start().unwrap();
    let (asked, _lookups) = mpsc::channel();
    let bench = Bench::with(trusting, |setup| {
        setup.lookup = answering(asked, vec![CLOSED, server.address()]);
    });
    let (_socket, events) = bench.connect("ws://localhost/");
    server.accept(HANG).unwrap().agree(&[], b"").unwrap();
    assert_eq!(events.next(), Event::Open(None));

    let (_socket, events) = bench.connect(&format!("ws://{CLOSED}/"));
    events.assert_failed(HttpError::Connect);
}

#[test]
fn an_answer_that_is_no_agreement_fails_and_nothing_is_followed() {
    for server in servers() {
        for answer in [
            "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n".to_owned(),
            format!(
                "HTTP/1.1 302 Found\r\nLocation: {}\r\n\r\n",
                server.url("/other")
            ),
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
             Sec-WebSocket-Accept: AAAAAAAAAAAAAAAAAAAAAAAAAAA=\r\n\r\n"
                .to_owned(),
        ] {
            let before = server.connections();
            let bench = Bench::new();
            let (_socket, events) = bench.connect(&server.url("/"));
            let mut peer = server.accept(HANG).unwrap();
            peer.request().unwrap();
            peer.send(answer.as_bytes()).unwrap();
            events.assert_failed(HttpError::Protocol);
            bench.assert_gone();
            assert_eq!(server.connections(), before + 1);
        }
    }
}

#[test]
fn a_certificate_is_checked_as_fetch_checks_it() {
    let server = SocketServer::start_tls().unwrap();
    // The system's roots do not have the test's.
    let bench = Bench::with(Agent::new, |_| {});
    let (_socket, events) = bench.connect(&server.url("/"));
    // The server's handshake fails with the client's.
    assert!(server.accept(HANG).unwrap().request().is_err());
    events.assert_failed(HttpError::Certificate);

    // The right root, and a name the certificate does not have.
    let (asked, _lookups) = mpsc::channel();
    let bench = Bench::with(trusting, |setup| {
        setup.lookup = answering(asked, vec![server.address()]);
    });
    let (_socket, events) = bench.connect("wss://example.com/");
    assert!(server.accept(HANG).unwrap().request().is_err());
    events.assert_failed(HttpError::Certificate);
}

#[test]
fn roots_of_another_kind_are_not_replaced() {
    let host = Host::Domain("example.com".to_owned());
    let refused = tls::connection(&RootCerts::WebPki, &host).err();
    assert_eq!(refused, Some(HttpError::Tls));
}

#[test]
fn rustls_takes_no_more_than_two_frames_ahead_of_the_connection() {
    use std::io::Write;

    let host = Host::Domain("example.com".to_owned());
    let mut connection = tls::connection(&RootCerts::PlatformVerifier, &host).unwrap();
    let taken = connection.writer().write(&vec![0; 1_000_000]).unwrap();
    assert_eq!(taken, 65_536);
}

/// Where a server, or the system, leaves a socket waiting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stuck {
    Lookup,
    Tcp,
    Tls,
    Upgrade,
}

const STUCK: [Stuck; 4] = [Stuck::Lookup, Stuck::Tcp, Stuck::Tls, Stuck::Upgrade];

impl Stuck {
    /// Whether it is the dial helper that hangs.
    fn in_helper(self) -> bool {
        matches!(self, Self::Lookup | Self::Tcp)
    }
}

/// A socket whose thread waits at one of those places.
struct Waiting {
    stuck: Stuck,
    bench: Bench,
    socket: Socket,
    events: Events,
    /// Where the helper would have led, or where the connection did.
    server: SocketServer,
    peer: Option<SocketPeer>,
    helper: Gatekeeper,
}

impl Waiting {
    fn at(stuck: Stuck) -> Self {
        let server = match stuck {
            Stuck::Tls => SocketServer::start_tls().unwrap(),
            Stuck::Lookup | Stuck::Tcp | Stuck::Upgrade => SocketServer::start().unwrap(),
        };
        let (gate, helper) = Gate::new();
        let bench = Bench::with(trusting, |setup| match stuck {
            Stuck::Lookup => setup.lookup = hanging(gate, server.address()),
            Stuck::Tcp => {
                setup.connect = Box::new(move |address, within| {
                    gate.hang();
                    TcpStream::connect_timeout(address, within)
                });
            }
            Stuck::Tls | Stuck::Upgrade => {}
        });
        let (socket, events, peer) = if stuck.in_helper() {
            let (socket, events) = match stuck {
                Stuck::Lookup => bench.connect("ws://localhost/"),
                _ => bench.connect(&server.url("/")),
            };
            helper.started.recv_timeout(HANG).unwrap();
            bench.wait_for_park(|parked| !parked.reading);
            if stuck == Stuck::Tcp {
                // The helper's word that it has the addresses woke the thread, or will at once.
                // Only then has the thread begun to count the time of the connect.
                bench.wait_for_park(|parked| !parked.reading);
            }
            (socket, events, None)
        } else {
            let (socket, events) = bench.connect(&server.url("/"));
            let mut peer = server.accept(HANG).unwrap();
            if stuck == Stuck::Upgrade {
                peer.request().unwrap();
            }
            bench.wait_for_park(|parked| parked.reading);
            (socket, events, Some(peer))
        };
        Self {
            stuck,
            bench,
            socket,
            events,
            server,
            peer,
            helper,
        }
    }

    /// Asserts that the socket's thread has ended, and that a helper that still hangs, and
    /// nothing else, keeps the slot. Let go, a lookup leads to no connection, and a connection
    /// is closed at once.
    fn assert_over(self) {
        self.bench.wait_for_exit();
        if let Some(peer) = self.peer {
            assert_eq!(self.bench.client.sockets(), 0);
            drop(peer);
            return;
        }
        assert_eq!(self.bench.client.sockets(), 1);
        drop(self.helper.release);
        self.helper.exits.recv_timeout(HANG).unwrap();
        assert_eq!(self.bench.client.sockets(), 0);
        if self.stuck == Stuck::Tcp {
            self.server.accept(HANG).unwrap().end().unwrap();
        } else {
            assert_eq!(self.server.connections(), 0);
        }
    }
}

#[test]
fn each_step_of_connecting_is_held_to_the_connect_limit() {
    for stuck in STUCK {
        let waiting = Waiting::at(stuck);
        waiting.bench.pass(CONNECT_TIMEOUT, &waiting.socket);
        waiting.events.assert_failed(HttpError::Timeout);
        waiting.assert_over();
    }
}

#[test]
fn a_close_while_connecting_fails_the_socket_at_once() {
    for stuck in STUCK {
        let waiting = Waiting::at(stuck);
        waiting.socket.close(Some(close(1000, "")));
        waiting.events.assert_failed(HttpError::Stopped);
        waiting.assert_over();
    }
}

#[test]
fn an_app_that_sends_too_much_while_connecting_fails_the_socket_at_once() {
    for stuck in STUCK {
        let waiting = Waiting::at(stuck);
        waiting.socket.send(longest());
        waiting.socket.send(longest());
        waiting.events.assert_failed(HttpError::TooLarge);
        waiting.assert_over();
    }
}

#[test]
fn a_closed_owner_and_a_stopped_client_end_a_socket_that_connects() {
    for stuck in STUCK {
        for stops in [false, true] {
            let waiting = Waiting::at(stuck);
            if stops {
                // It does not wait for the helper.
                waiting.bench.stop();
                let left = usize::from(stuck.in_helper());
                assert_eq!(waiting.bench.client.sockets(), left, "{stuck:?}");
            } else {
                waiting.bench.owner.close();
                waiting.bench.wait_for_exit();
            }
            waiting.events.assert_dropped();
        }
    }
}

#[test]
fn sockets_closed_in_a_hung_lookup_count_until_it_ends() {
    let server = SocketServer::start().unwrap();
    let (gate, helpers) = Gate::new();
    let bench = Bench::with(trusting, |setup| {
        setup.lookup = hanging(gate, server.address());
    });
    for _ in 0..MAX_SOCKETS {
        let (socket, events) = bench.connect("ws://localhost/");
        socket.close(None);
        events.assert_failed(HttpError::Stopped);
        bench.wait_for_exit();
    }
    let Err(refused) = connect(&bench.owner, request("ws://localhost/")) else {
        panic!("a seventeenth socket");
    };
    assert_eq!(refused.reason, Refusal::Busy);
    // The limit is each owner's own.
    let other = bench.client.owner();
    let (socket, events) = connect(&other, request("ws://localhost/")).unwrap();
    socket.close(None);
    events.assert_failed(HttpError::Stopped);
    bench.wait_for_exit();

    drop(helpers.release);
    for _ in 0..=MAX_SOCKETS {
        helpers.exits.recv_timeout(HANG).unwrap();
    }
    assert_eq!(bench.client.sockets(), 0);
    assert_eq!(server.connections(), 0);
    bench.opened(&server);
}

#[test]
fn a_closed_owner_and_a_stopped_client_refuse_a_socket() {
    let bench = Bench::new();
    let refusal = |owner: &Owner| {
        let refused = connect(owner, request("ws://localhost/")).err().unwrap();
        refused.reason
    };
    bench.owner.close();
    assert_eq!(refusal(&bench.owner), Refusal::Closed);
    let other = bench.client.owner();
    bench.stop();
    assert_eq!(refusal(&other), Refusal::Stopped);
    assert_eq!(bench.client.sockets(), 0);
}

#[test]
fn a_handshake_without_randomness_is_not_sent() {
    let server = SocketServer::start().unwrap();
    let bench = Bench::with(trusting, |setup| {
        setup.random = Box::new(|_| Err(HttpError::Crashed));
    });
    let (_socket, events) = bench.connect(&server.url("/"));
    let mut peer = server.accept(HANG).unwrap();
    events.assert_failed(HttpError::Crashed);
    peer.end().unwrap();
    bench.assert_gone();
}

#[test]
fn a_panic_on_either_thread_fails_the_socket_crashed() {
    let server = SocketServer::start().unwrap();
    let in_lookup = Bench::with(trusting, |setup| {
        setup.lookup = Box::new(|_, _| panic!("a lookup that panics"));
    });
    let (_socket, events) = in_lookup.connect("ws://localhost/");
    events.assert_failed(HttpError::Crashed);
    in_lookup.assert_gone();

    let on_the_thread = Bench::with(trusting, |setup| {
        setup.random = Box::new(|_| panic!("randomness that panics"));
    });
    let (_socket, events) = on_the_thread.connect(&server.url("/"));
    events.assert_failed(HttpError::Crashed);
    on_the_thread.assert_gone();
}

/// What the system says when the process has as many threads as it may have. A stack no address
/// space holds makes it refuse just one of them.
#[test]
fn a_socket_the_system_has_no_thread_for_is_refused_or_fails() {
    let without = |refused: &'static str| {
        Bench::with(trusting, |setup| {
            setup.thread = Box::new(move |name| {
                let builder = std::thread::Builder::new();
                if name == refused {
                    builder.stack_size(1 << 52)
                } else {
                    builder
                }
            });
        })
    };
    let bench = without("dekto-net-socket");
    let Err(refused) = connect(&bench.owner, request("ws://localhost/")) else {
        panic!("a socket without a thread");
    };
    assert_eq!(refused.reason, Refusal::Busy);
    // The receiver came back, and the slot is free again.
    let _: Recorder = refused.receiver;
    bench.assert_stops();

    let bench = without("dekto-net-dial");
    let (_socket, events) = bench.connect("ws://localhost/");
    events.assert_failed(HttpError::Crashed);
    bench.assert_stops();
}

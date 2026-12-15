//! Both directions' limits: an app that takes nothing stops the server, and a server that takes
//! nothing stops the app. Every ending starts from a thread that waits in `poll` for nothing
//! from the connection, the way such an app leaves it.

use dekto_core::socket::{MAX_UNTAKEN_MESSAGE_BYTES, MAX_UNTAKEN_MESSAGES};

use super::*;

/// Far longer than any limit on time.
const HOURS: Duration = Duration::from_hours(10);

/// How many messages [`Behind`]'s server sends, all in one read and one TLS record.
const SENT: usize = MAX_UNTAKEN_MESSAGES + 44;

/// `count` text messages of one byte.
fn small(count: usize) -> Vec<u8> {
    [0x81, 1, b'x'].repeat(count)
}

/// Waits until a thread waits for its app alone. `poll` then has no connection in it, so nothing
/// the server does, a hang-up included, can make the thread run.
fn wait_until_paused(bench: &Bench) {
    bench.wait_for_park(|parked| !parked.connected && parked.until.is_none());
}

/// An open socket whose app has been given all it may have and took none of it.
struct Behind {
    bench: Bench,
    open: Opened,
    leases: Receiver<SocketLease>,
}

impl Behind {
    fn at(server: &SocketServer) -> Self {
        let (mut open, bench, leases) = holding(server);
        open.peer.send(&small(SENT)).unwrap();
        wait_until_paused(&bench);
        let behind = Self {
            bench,
            open,
            leases,
        };
        assert_eq!(behind.messages(), MAX_UNTAKEN_MESSAGES);
        behind
    }

    /// How many messages the app was given since the last call.
    fn messages(&self) -> usize {
        let is_message = |event| assert_eq!(event, Event::Message(text("x")));
        self.open.events.0.try_iter().map(is_message).count()
    }
}

/// An open socket whose app sends its leases to the test.
fn holding(server: &SocketServer) -> (Opened, Bench, Receiver<SocketLease>) {
    let bench = Bench::new();
    let (mut recorder, events) = Recorder::new();
    let (sender, leases) = mpsc::channel();
    recorder.leases = Some(sender);
    (bench.opened_to(server, recorder, events), bench, leases)
}

#[test]
fn an_app_that_is_behind_gets_one_message_for_each_it_takes() {
    for server in servers() {
        let mut behind = Behind::at(&server);
        for _ in 0..2 {
            drop(behind.leases.recv().unwrap());
            assert_eq!(behind.open.events.next(), Event::Message(text("x")));
            wait_until_paused(&behind.bench);
            assert_eq!(behind.messages(), 0);
        }
        // It catches up, and the socket goes on like any other.
        for _ in 0..SENT - 2 {
            drop(behind.leases.recv_timeout(HANG).unwrap());
        }
        behind.bench.wait_until_idle();
        assert_eq!(behind.messages(), SENT - MAX_UNTAKEN_MESSAGES - 2);
        behind.open.peer.send(&close_frame(1000, "")).unwrap();
        behind
            .open
            .events
            .assert_ended(SocketEnd::Closed(Some(close(1000, ""))));
    }
}

/// More bytes than the system's buffers hold, so that a server whose bytes are not read cannot
/// send them all.
#[test]
fn an_app_that_takes_nothing_stops_the_server() {
    const MESSAGE: usize = 64 * 1024;
    const COUNT: usize = 32 * 1024 * 1024 / MESSAGE;
    for server in servers() {
        let (open, bench, leases) = holding(&server);
        let Opened {
            events, mut peer, ..
        } = open;
        let (sending, sent) = mpsc::channel();
        std::thread::spawn(move || {
            let length = u64::try_from(MESSAGE).unwrap().to_be_bytes();
            let message = [&[0x82, 127], &length[..], &vec![7; MESSAGE]].concat();
            for _ in 0..COUNT {
                peer.send(&message).unwrap();
            }
            sending.send(peer).unwrap();
        });
        wait_until_paused(&bench);
        let given = events.0.try_iter().count();
        assert_eq!(given * MESSAGE, MAX_UNTAKEN_MESSAGE_BYTES);
        assert!(sent.try_recv().is_err(), "the server is not stopped");

        for _ in 0..COUNT {
            drop(leases.recv_timeout(HANG).unwrap());
        }
        let _peer = sent.recv_timeout(HANG).unwrap();
        bench.wait_until_idle();
        assert_eq!(given + events.0.try_iter().count(), COUNT);
    }
}

#[test]
fn a_server_that_takes_nothing_stops_the_app_at_the_limit() {
    for server in servers() {
        let bench = Bench::new();
        let Opened {
            socket,
            events,
            peer: _peer,
        } = bench.opened(&server);
        socket.send(longest());
        bench.wait_for_park(|parked| parked.writing);
        socket.send(longest());
        events.assert_failed(HttpError::TooLarge);
        bench.assert_gone();
        assert!(socket.buffered() > MAX_MESSAGE_BYTES);
    }
}

#[test]
fn a_socket_whose_app_is_behind_ends_for_its_owner_and_its_client() {
    for server in servers() {
        for stops in [false, true] {
            let mut behind = Behind::at(&server);
            if stops {
                behind.bench.assert_stops();
            } else {
                behind.bench.owner.close();
            }
            behind.open.events.assert_dropped();
            assert_closes(&mut behind.open.peer, 1001, "");
            behind.bench.assert_gone();
        }
    }
}

/// The server's close frame is behind the messages the app does not get any more.
#[test]
fn an_app_that_is_behind_closes_its_socket() {
    for server in servers() {
        let mut behind = Behind::at(&server);
        behind.open.peer.send(&close_frame(1000, "bye")).unwrap();
        behind.open.socket.close(Some(close(3000, "")));
        let end = SocketEnd::Closed(Some(close(1000, "bye")));
        behind.open.events.assert_ended(end);
        drop(behind.open.peer);
        behind.bench.assert_gone();
    }
}

#[test]
fn an_app_that_is_behind_and_sends_too_much_fails_its_socket() {
    for server in servers() {
        let behind = Behind::at(&server);
        behind.open.socket.send(longest());
        behind
            .bench
            .wait_for_park(|parked| !parked.reading && parked.writing);
        behind.open.socket.send(longest());
        behind.open.events.assert_failed(HttpError::TooLarge);
        behind.bench.assert_gone();
    }
}

#[test]
fn a_hang_up_is_noticed_once_the_app_has_caught_up() {
    for server in servers() {
        for writing in [false, true] {
            let behind = Behind::at(&server);
            let Opened {
                socket,
                events,
                peer,
            } = behind.open;
            if writing {
                socket.send(longest());
                behind
                    .bench
                    .wait_for_park(|parked| !parked.reading && parked.writing);
            }
            drop(peer);
            // The write fails, and from then on nothing is waited for but the app.
            if !writing {
                behind.bench.pass(HOURS, &socket);
            }
            wait_until_paused(&behind.bench);
            for _ in 0..SENT {
                drop(behind.leases.recv_timeout(HANG).unwrap());
            }
            for _ in MAX_UNTAKEN_MESSAGES..SENT {
                assert_eq!(events.next(), Event::Message(text("x")));
            }
            events.assert_failed(HttpError::Connect);
            behind.bench.assert_gone();
        }
    }
}

/// The pong is there, behind the messages the app has not made room for.
#[test]
fn a_server_is_not_blamed_for_a_pong_that_was_not_read() {
    for server in servers() {
        let (open, bench, leases) = holding(&server);
        let Opened {
            socket,
            events,
            mut peer,
        } = open;
        bench.pass(PING_AFTER, &socket);
        assert_eq!(peer.frame().unwrap().first_byte, 0x89);
        peer.send(&[small(SENT), vec![0x8a, 0]].concat()).unwrap();
        wait_until_paused(&bench);
        bench.pass(HOURS, &socket);
        wait_until_paused(&bench);
        for _ in 0..SENT {
            drop(leases.recv_timeout(HANG).unwrap());
        }
        bench.wait_until_idle();
        assert_eq!(events.0.try_iter().count(), SENT);
        bench.assert_stops();
        events.assert_dropped();
    }
}

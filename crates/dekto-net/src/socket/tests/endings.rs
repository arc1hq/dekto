//! Every way an open socket can end. Each starts from a thread that waits in `poll`, with the
//! clock standing still, so only the ending itself can move it.

use super::*;

#[test]
fn the_app_closes_after_what_it_sent() {
    for server in servers() {
        let bench = Bench::new();
        let Opened {
            socket,
            events,
            mut peer,
        } = bench.opened(&server);
        socket.send(message(text("last")));
        socket.close(Some(close(3000, "done")));
        // Neither of these counts any more.
        socket.close(Some(close(3001, "again")));
        socket.send(message(text("late")));
        assert_eq!(peer.frame().unwrap().payload, b"last");
        assert_closes(&mut peer, 3000, "done");
        // What the server sent before it saw the close is not delivered.
        peer.send(&[0x81, 1, b'x']).unwrap();
        peer.send(&close_frame(3000, "bye")).unwrap();
        events.assert_ended(SocketEnd::Closed(Some(close(3000, "bye"))));
        peer.end().unwrap();
        drop(peer);
        bench.assert_gone();
        // "late" was never sent, and the standard has it counted for ever.
        assert_eq!(socket.buffered(), 4);
    }
}

#[test]
fn the_server_closes_and_gets_its_close_frame_back() {
    for server in servers() {
        for (frame, end, echo) in [
            (
                close_frame(1000, "bye"),
                Some(close(1000, "bye")),
                &b"\x03\xe8bye"[..],
            ),
            (vec![0x88, 0], None, b""),
        ] {
            let bench = Bench::new();
            let Opened {
                events, mut peer, ..
            } = bench.opened(&server);
            peer.send(&frame).unwrap();
            events.assert_ended(SocketEnd::Closed(end));
            let answer = peer.frame().unwrap();
            assert_eq!((answer.first_byte, &answer.payload[..]), (0x88, echo));
            peer.end().unwrap();
            drop(peer);
            bench.assert_gone();
        }
    }
}

#[test]
fn a_closed_owner_and_a_stopped_client_leave_without_a_word_to_the_app() {
    for server in servers() {
        for stops in [false, true] {
            let bench = Bench::new();
            let Opened {
                socket,
                events,
                mut peer,
            } = bench.opened(&server);
            if stops {
                bench.assert_stops();
            } else {
                bench.owner.close();
            }
            events.assert_dropped();
            assert_closes(&mut peer, 1001, "");
            peer.end().unwrap();
            // It did not wait for the server, whose end is still open.
            bench.assert_gone();
            socket.send(message(text("late")));
            socket.close(None);
        }
    }
}

/// A server that reads nothing cannot hold a thread past its owner's end.
#[test]
fn a_thread_with_bytes_the_server_does_not_take_ends_at_once() {
    for server in servers() {
        let bench = Bench::new();
        let Opened {
            socket,
            events,
            peer: _peer,
        } = bench.opened(&server);
        socket.send(longest());
        bench.wait_for_park(|parked| parked.writing);
        bench.assert_stops();
        events.assert_dropped();
        bench.assert_gone();
    }
}

#[test]
fn a_server_that_breaks_the_protocol_is_told_why() {
    let over_the_limit = [&[0x82, 127][..], &16_777_217_u64.to_be_bytes()].concat();
    let cases: [(&[u8], HttpError, u16); 4] = [
        // A reserved bit, and a masked frame.
        (&[0xc1], HttpError::Protocol, 1002),
        (&[0x81, 0x81], HttpError::Protocol, 1002),
        // Text that is not UTF-8.
        (&[0x81, 1, 0xff], HttpError::Protocol, 1007),
        (&over_the_limit, HttpError::TooLarge, 1009),
    ];
    for server in servers() {
        for (bytes, error, code) in cases {
            let bench = Bench::new();
            let Opened {
                events, mut peer, ..
            } = bench.opened(&server);
            peer.send(bytes).unwrap();
            events.assert_failed(error);
            assert_closes(&mut peer, code, "");
            peer.end().unwrap();
            drop(peer);
            bench.assert_gone();
        }
    }
}

#[test]
fn a_connection_that_ends_without_a_close_frame_has_failed() {
    for server in servers() {
        for in_good_order in [false, true] {
            let bench = Bench::new();
            let Opened {
                events, mut peer, ..
            } = bench.opened(&server);
            if in_good_order {
                peer.finish().unwrap();
            } else {
                drop(peer);
            }
            events.assert_failed(HttpError::Connect);
            bench.assert_gone();
        }
    }
}

#[test]
fn bytes_that_are_no_tls_record_fail_the_socket() {
    let bench = Bench::new();
    let server = SocketServer::start_tls().unwrap();
    let Opened {
        events, mut peer, ..
    } = bench.opened(&server);
    peer.send_below_tls(b"these are not the bytes of a record")
        .unwrap();
    events.assert_failed(HttpError::Tls);
    bench.assert_gone();
}

#[test]
fn a_close_the_server_does_not_answer_times_out() {
    for server in servers() {
        let bench = Bench::new();
        let Opened {
            socket,
            events,
            mut peer,
        } = bench.opened(&server);
        socket.close(None);
        let frame = peer.frame().unwrap();
        assert_eq!((frame.first_byte, &frame.payload[..]), (0x88, &b""[..]));
        let until = bench.now() + CLOSE_WAIT;
        bench.wait_for_park(|parked| parked.until == Some(until) && !parked.writing);

        // A moment before the limit it still waits.
        let moment = Duration::from_millis(1);
        bench.pass(CLOSE_WAIT.checked_sub(moment).unwrap(), &socket);
        bench.wait_for_park(|parked| parked.until == Some(until));
        bench.pass(moment, &socket);
        events.assert_failed(HttpError::Timeout);
        peer.end().unwrap();
        bench.assert_gone();
    }
}

/// The app has been told by then; only the thread is left.
#[test]
fn a_server_that_keeps_the_connection_after_its_close_frame_is_left() {
    for server in servers() {
        let bench = Bench::new();
        let Opened {
            socket,
            events,
            mut peer,
        } = bench.opened(&server);
        peer.send(&close_frame(1000, "")).unwrap();
        events.assert_ended(SocketEnd::Closed(Some(close(1000, ""))));
        assert_closes(&mut peer, 1000, "");
        peer.end().unwrap();
        let until = bench.now() + CLOSE_WAIT;
        bench.wait_for_park(|parked| parked.until == Some(until));
        assert_eq!(bench.client.sockets(), 1);
        bench.pass(CLOSE_WAIT, &socket);
        bench.assert_gone();
    }
}

#[test]
fn a_frame_without_randomness_is_not_sent() {
    let server = SocketServer::start().unwrap();
    let bench = Bench::with(trusting, |setup| {
        // Enough for the handshake only.
        setup.random = Box::new(|bytes| {
            if bytes.len() == 16 {
                Ok(())
            } else {
                Err(HttpError::Crashed)
            }
        });
    });
    let Opened {
        socket,
        events,
        mut peer,
    } = bench.opened(&server);
    socket.send(message(text("secret")));
    events.assert_failed(HttpError::Crashed);
    peer.end().unwrap();
    bench.assert_gone();
}

/// Tells the test of each message and then waits for its word.
struct Held(Recorder, Receiver<()>);

impl SocketReceive for Held {
    fn open(&mut self, protocol: Option<String>) {
        self.0.open(protocol);
    }

    fn message(&mut self, message: SocketMessage, lease: SocketLease) {
        self.0.message(message, lease);
        // Once let go, it waits for nothing.
        let _ = self.1.recv_timeout(HANG);
    }

    fn closed(self: Box<Self>, end: SocketEnd) {
        Box::new(self.0).closed(end);
    }
}

/// However many messages one read gave the thread.
#[test]
fn no_message_follows_the_one_under_way_when_the_app_closes() {
    let bench = Bench::new();
    let server = SocketServer::start().unwrap();
    let (recorder, events) = Recorder::new();
    let (release, released) = mpsc::channel();
    let socket = bench
        .owner
        .connect(request(&server.url("/")), Held(recorder, released))
        .unwrap();
    let mut peer = server.accept(HANG).unwrap();
    let ten = [0x81, 1, b'x'].repeat(10);
    peer.agree(&[], &[ten, close_frame(1000, "")].concat())
        .unwrap();
    assert_eq!(events.next(), Event::Open(None));
    assert_eq!(events.next(), Event::Message(text("x")));
    socket.close(None);
    drop(release);
    events.assert_ended(SocketEnd::Closed(Some(close(1000, ""))));
}

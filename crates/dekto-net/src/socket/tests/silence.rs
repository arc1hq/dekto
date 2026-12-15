//! The ping a silent server gets, and the end when nothing comes back.

use dekto_core::socket::PONG_WAIT;

use super::*;

/// A little less than any limit.
const MOMENT: Duration = Duration::from_millis(1);

/// The ping this client sends carries nothing.
fn assert_pinged(peer: &mut SocketPeer) {
    let ClientFrame {
        first_byte,
        payload,
        ..
    } = peer.frame().unwrap();
    assert_eq!((first_byte, &payload[..]), (0x89, &b""[..]));
}

/// Waits until a thread gives its server until `until`.
fn wait_until_asked(bench: &Bench, until: Instant) {
    bench.wait_for_park(|parked| parked.until == Some(until));
}

/// Lets the server be silent until a moment before its time is up.
fn almost_give_up(bench: &Bench, socket: &Socket, peer: &mut SocketPeer) {
    bench.pass(PING_AFTER, socket);
    assert_pinged(peer);
    // A turn that began before the clock moves on would still count from the time before.
    wait_until_asked(bench, bench.now() + PONG_WAIT);
    bench.pass(PONG_WAIT.checked_sub(MOMENT).unwrap(), socket);
}

#[test]
fn a_silent_server_is_sent_a_ping_and_then_given_up() {
    for server in servers() {
        let bench = Bench::new();
        let Opened {
            socket,
            events,
            mut peer,
        } = bench.opened(&server);
        let ping_at = bench.now() + PING_AFTER;
        bench.pass(PING_AFTER.checked_sub(MOMENT).unwrap(), &socket);
        wait_until_asked(&bench, ping_at);
        bench.pass(MOMENT, &socket);
        assert_pinged(&mut peer);

        let until = ping_at + PONG_WAIT;
        wait_until_asked(&bench, until);
        bench.pass(PONG_WAIT.checked_sub(MOMENT).unwrap(), &socket);
        wait_until_asked(&bench, until);
        bench.pass(MOMENT, &socket);
        events.assert_failed(HttpError::Timeout);
        // It was sent one ping, and nothing else.
        peer.end().unwrap();
        bench.assert_gone();
    }
}

#[test]
fn whatever_a_server_sends_ends_its_silence() {
    for server in servers() {
        // A pong, a message, and the first byte of one.
        for bytes in [&[0x8a, 0][..], &[0x81, 1, b'x'], &[0x81]] {
            let bench = Bench::new();
            let Opened {
                socket,
                events,
                mut peer,
            } = bench.opened(&server);
            almost_give_up(&bench, &socket, &mut peer);
            peer.send(bytes).unwrap();
            bench.wait_until_idle();
            // The next silence is asked about like the first.
            bench.pass(PING_AFTER, &socket);
            assert_pinged(&mut peer);
            bench.assert_stops();
            assert!(!matches!(
                events.0.try_iter().last(),
                Some(Event::Closed(_))
            ));
        }
    }
}

#[test]
fn a_part_of_a_tls_record_ends_a_silence_too() {
    let bench = Bench::new();
    let server = SocketServer::start_tls().unwrap();
    let Opened {
        socket, mut peer, ..
    } = bench.opened(&server);
    almost_give_up(&bench, &socket, &mut peer);
    // The first byte of a record with application data.
    peer.send_below_tls(&[0x17]).unwrap();
    bench.wait_until_idle();
    bench.assert_stops();
}

#[test]
fn what_the_app_sends_does_not_hide_that_the_server_is_silent() {
    for server in servers() {
        let bench = Bench::new();
        let Opened {
            socket, mut peer, ..
        } = bench.opened(&server);
        let until = bench.now() + PING_AFTER;
        bench.pass(PING_AFTER.checked_sub(MOMENT).unwrap(), &socket);
        wait_until_asked(&bench, until);
        socket.send(message(text("x")));
        assert_eq!(peer.frame().unwrap().payload, b"x");
        wait_until_asked(&bench, until);
        bench.pass(MOMENT, &socket);
        assert_pinged(&mut peer);
        bench.assert_stops();
    }
}

/// Nothing can be sent, so the ping waits; the server has its time all the same.
#[test]
fn a_server_that_takes_nothing_and_says_nothing_is_given_up() {
    for server in servers() {
        let bench = Bench::new();
        let Opened {
            socket,
            events,
            peer: _peer,
        } = bench.opened(&server);
        socket.send(longest());
        bench.wait_for_park(|parked| parked.writing);
        // The system's buffers can still take some, which looks like the server's doing. They are
        // full in the end, and the silence after that is the last.
        let end = (0..10_000).find_map(|_| {
            bench.pass(PONG_WAIT, &socket);
            events.0.recv_timeout(MOMENT).ok()
        });
        assert_eq!(
            end,
            Some(Event::Closed(SocketEnd::Failed(HttpError::Timeout)))
        );
        events.assert_dropped();
        bench.assert_gone();
    }
}

/// A long message over a slow connection, to a server that has nothing to say meanwhile.
#[test]
fn a_server_that_takes_what_is_sent_is_not_silent() {
    for server in servers() {
        let bench = Bench::new();
        let Opened {
            socket, mut peer, ..
        } = bench.opened(&server);
        socket.send(longest());
        bench.wait_for_park(|parked| parked.writing);
        bench.pass(PING_AFTER.checked_sub(MOMENT).unwrap(), &socket);
        bench.wait_for_park(|parked| parked.writing);
        let mut left = MAX_MESSAGE_BYTES;
        while left > 0 {
            let frame = peer.frame().unwrap();
            assert_ne!(frame.first_byte, 0x89);
            left -= frame.payload.len();
        }
        bench.wait_until_idle();
        bench.assert_stops();
    }
}

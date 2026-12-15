use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dekto_core::socket::{MAX_UNTAKEN_MESSAGE_BYTES, MessageData, SocketMessage};
use rustix::event::{PollFd, PollFlags, poll};

use super::super::{Link, Setup, SocketLease, SocketReceive};
use super::*;

struct Deaf;

impl SocketReceive for Deaf {
    fn open(&mut self, _: Option<String>) {}
    fn message(&mut self, _: SocketMessage, _: SocketLease) {}
    fn closed(self: Box<Self>, _: SocketEnd) {}
}

/// A line and a connection whose turns the test takes itself, one by one, on a clock of its
/// own, and the server's end.
fn open() -> (Line, Connection, TcpStream, Arc<Mutex<Instant>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let tcp = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (server, _) = listener.accept().unwrap();
    let time = Arc::new(Mutex::new(Instant::now()));
    let clock = Arc::clone(&time);
    let setup = Setup {
        now: Box::new(move || *clock.lock().unwrap()),
        ..Setup::default()
    };
    let (shared, thread_end) = Link::new().unwrap();
    let line = Line::new(
        shared,
        thread_end,
        Arc::new(setup),
        CLOSE_WAIT,
        Box::new(Deaf),
    );
    (line, Connection::new(tcp, None).unwrap(), server, time)
}

fn text(text: &str) -> SocketMessage {
    SocketMessage::new(MessageData::Text(text.to_owned())).unwrap()
}

/// Sends `bytes` and waits until `talk` can read them.
fn arrive(talk: &Talk<'_>, server: &mut TcpStream, bytes: &[u8]) {
    server.write_all(bytes).unwrap();
    let connection = PollFd::new(talk.connection.tcp(), PollFlags::IN);
    poll(&mut [connection], None).unwrap();
}

/// With a ping decoded before every one of its turns, which is the most a server can do.
#[test]
fn messages_and_the_close_frame_get_their_turn_between_two_pongs() {
    let (mut line, connection, _server, time) = open();
    let now = *time.lock().unwrap();
    line.link.send(text("a"));
    line.link.send(text("b"));
    line.link.close(None);
    let mut talk = Talk::new(&mut line, connection, Vec::new());
    talk.closing = Closing::Asked;
    let frames: Vec<u8> = (0..6)
        .map(|_| {
            talk.pong = Some(PingPayload::default());
            assert!(talk.write(now).unwrap());
            talk.connection.output()[0]
        })
        .collect();
    assert_eq!(frames, [0x8a, 0x81, 0x8a, 0x81, 0x8a, 0x88]);
}

#[test]
fn a_pong_the_server_takes_does_not_prolong_a_close() {
    let (mut line, connection, _server, time) = open();
    let now = *time.lock().unwrap();
    let mut talk = Talk::new(&mut line, connection, Vec::new());
    talk.closing = Closing::Asked;
    talk.pong = Some(PingPayload::default());
    assert!(talk.write(now).unwrap());
    let later = now + Duration::from_secs(4);
    talk.write(later).unwrap();
    assert_eq!(talk.moved, now);
}

/// The thread can come back late from its `poll`, when the pong is there and its time is up.
#[test]
fn a_server_is_not_blamed_while_what_it_said_waits_to_be_read() {
    let (mut line, connection, mut server, time) = open();
    let start = *time.lock().unwrap();
    let mut talk = Talk::new(&mut line, connection, Vec::new());
    let asked = start + PING_AFTER;
    *time.lock().unwrap() = asked;
    talk.turn().unwrap();
    talk.turn().unwrap();
    let sent = Silence::Asked {
        at: asked,
        sent: true,
    };
    assert_eq!(talk.silence, sent);

    arrive(&talk, &mut server, &[0x8a, 0]);
    let late = asked + PONG_WAIT;
    *time.lock().unwrap() = late;
    talk.turn().unwrap();
    assert_eq!(talk.silence, Silence::Since(late));
}

#[test]
fn a_pong_follows_a_pong_when_there_is_nothing_else_to_send() {
    let (mut line, connection, _server, time) = open();
    let now = *time.lock().unwrap();
    let mut talk = Talk::new(&mut line, connection, Vec::new());
    for _ in 0..2 {
        talk.pong = Some(PingPayload::default());
        assert!(talk.write(now).unwrap());
        assert_eq!(talk.connection.output()[0], 0x8a);
    }
    assert!(!talk.write(now).unwrap());
}

/// Also when everything that was read has been handed out.
#[test]
fn the_connection_is_not_read_while_the_app_is_behind() {
    let (mut line, connection, mut server, time) = open();
    let now = *time.lock().unwrap();
    let shared = Arc::clone(&line.link);
    let mut talk = Talk::new(&mut line, connection, Vec::new());
    arrive(&talk, &mut server, &[0x81, 0]);
    let lease = shared.lease(MAX_UNTAKEN_MESSAGE_BYTES).unwrap();
    assert!(!talk.read(now).unwrap());
    assert!(talk.unread.is_empty());
    drop(lease);
    assert!(talk.read(now).unwrap());
    assert_eq!(talk.unread, 0..2);
}

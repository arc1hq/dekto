//! Messages and control frames on an open socket.

use dekto_core::http::{Header, HeaderName, HeaderValue};

use super::*;

/// RFC 6455's example nonce (§1.3) for the handshake and its example key (§5.7) for every
/// frame.
fn rfc_random(bytes: &mut [u8]) {
    if bytes.len() == 16 {
        bytes.copy_from_slice(b"the sample nonce");
    } else {
        bytes.copy_from_slice(&[0x37, 0xfa, 0x21, 0x3d]);
    }
}

/// The bytes on both sides are copied from the RFC.
#[test]
fn rfc_5_7_the_examples_go_over_a_socket() {
    let bench = Bench::with(trusting, |setup| {
        setup.random = Box::new(|bytes| {
            rfc_random(bytes);
            Ok(())
        });
    });
    let server = SocketServer::start().unwrap();
    let (socket, events) = bench.connect(&server.url("/chat"));
    let mut peer = server.accept(HANG).unwrap();
    let head = peer.request().unwrap();
    assert!(head.starts_with("GET /chat HTTP/1.1\r\n"), "{head}");
    assert!(head.contains("\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n"));
    // The first frame comes with the head, in the same write.
    let answer = b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n\
        Connection: Upgrade\r\nSec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n";
    let hello = [0x81, 0x05, 0x48, 0x65, 0x6c, 0x6c, 0x6f];
    peer.send(&[&answer[..], &hello].concat()).unwrap();
    assert_eq!(events.next(), Event::Open(None));
    assert_eq!(events.next(), Event::Message(text("Hello")));

    peer.send(&[0x01, 0x03, 0x48, 0x65, 0x6c]).unwrap();
    peer.send(&[0x80, 0x02, 0x6c, 0x6f]).unwrap();
    assert_eq!(events.next(), Event::Message(text("Hello")));

    let masked = [0x85, 0x37, 0xfa, 0x21, 0x3d, 0x7f, 0x9f, 0x4d, 0x51, 0x58];
    peer.send(&[0x89, 0x05, 0x48, 0x65, 0x6c, 0x6c, 0x6f])
        .unwrap();
    assert_eq!(peer.bytes(11).unwrap(), [&[0x8a], &masked[..]].concat());
    socket.send(message(text("Hello")));
    assert_eq!(peer.bytes(11).unwrap(), [&[0x81], &masked[..]].concat());
    bench.assert_stops();
}

#[test]
fn messages_of_any_size_go_both_ways_in_order() {
    for server in servers() {
        let bench = Bench::new();
        let mut headers = HeaderList::new();
        headers
            .push(Header {
                name: HeaderName::new("authorization").unwrap(),
                value: HeaderValue::new(b"Bearer token").unwrap(),
            })
            .unwrap();
        let request = SocketRequest::new(
            HttpUrl::new(server.url("/room?id=7")).unwrap(),
            Subprotocols::new(["chat", "superchat"]).unwrap(),
            headers,
        );
        let (socket, events) = connect(&bench.owner, request).unwrap();
        let large: Vec<u8> = (0..100_000_u32).map(|at| at.to_le_bytes()[0]).collect();
        // Sent before there is a connection, so they wait for it.
        socket.send(message(text("first")));
        socket.send(message(MessageData::Binary(large.clone())));
        socket.send(message(text("")));
        assert_eq!(socket.buffered(), 100_005);

        let mut peer = server.accept(HANG).unwrap();
        let head = peer
            .agree(&["Sec-WebSocket-Protocol: superchat"], b"")
            .unwrap();
        assert!(head.starts_with("GET /room?id=7 HTTP/1.1\r\n"), "{head}");
        assert!(
            head.to_lowercase()
                .contains("\r\nauthorization: bearer token\r\n")
        );
        assert_eq!(events.next(), Event::Open(Some("superchat".to_owned())));

        let frames: Vec<ClientFrame> = (0..6).map(|_| peer.frame().unwrap()).collect();
        let shapes: Vec<(u8, usize)> = frames
            .iter()
            .map(|frame| (frame.first_byte, frame.payload.len()))
            .collect();
        // FIN is on a message's last frame only, and its kind on its first.
        let expected = [
            (0x81, 5),
            (0x02, 32_768),
            (0x00, 32_768),
            (0x00, 32_768),
            (0x80, 1_696),
            (0x81, 0),
        ];
        assert_eq!(shapes, expected);
        let joined: Vec<u8> = frames[1..5]
            .iter()
            .flat_map(|frame| frame.payload.clone())
            .collect();
        assert_eq!(joined, large);
        let mut keys: Vec<[u8; 4]> = frames.iter().map(|frame| frame.key).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), 6, "each frame has a key of its own");

        // A pong goes out after the messages were counted as sent.
        peer.send(&[0x89, 0x00]).unwrap();
        assert_eq!(peer.frame().unwrap().first_byte, 0x8a);
        assert_eq!(socket.buffered(), 0);

        let length = 100_000_u64.to_be_bytes();
        peer.send(&[&[0x82, 127], &length[..], &large].concat())
            .unwrap();
        peer.send(&[0x81, 0x00]).unwrap();
        assert_eq!(events.next(), Event::Message(MessageData::Binary(large)));
        assert_eq!(events.next(), Event::Message(text("")));
        bench.assert_stops();
    }
}

/// With TLS, because one record is given to the decoder whole: so all pings are there before
/// the first pong can go.
#[test]
fn a_ping_flood_gets_one_pong_and_it_does_not_wait_for_a_long_message() {
    let bench = Bench::new();
    let server = SocketServer::start_tls().unwrap();
    let Opened {
        socket, mut peer, ..
    } = bench.opened(&server);
    // More than the system's buffers take, so that most of it is still to come.
    let length = dekto_core::socket::MAX_MESSAGE_BYTES;
    socket.send(message(MessageData::Binary(vec![7; length])));
    bench.wait_for_park(|parked| parked.writing);
    assert!(socket.buffered() > 0);
    let pings: Vec<u8> = (0..1000_u16)
        .flat_map(|number| [&[0x89, 2], &number.to_be_bytes()[..]].concat())
        .collect();
    peer.send(&pings).unwrap();

    let mut answers = Vec::new();
    let mut received = 0;
    loop {
        let frame = peer.frame().unwrap();
        if frame.first_byte == 0x8a {
            answers.push(frame.payload);
        } else {
            received += frame.payload.len();
            if frame.first_byte & 0x80 != 0 {
                break;
            }
        }
    }
    assert_eq!(received, length);
    assert_eq!(answers, [999_u16.to_be_bytes()]);
    bench.assert_stops();
}

/// Panics at each message it is given.
struct Panicking(Recorder);

impl SocketReceive for Panicking {
    fn open(&mut self, protocol: Option<String>) {
        self.0.open(protocol);
    }

    fn message(&mut self, message: SocketMessage) {
        self.0.message(message);
        panic!("a receiver that panics");
    }

    fn closed(self: Box<Self>, end: SocketEnd) {
        Box::new(self.0).closed(end);
    }
}

#[test]
fn a_receiver_that_panics_still_gets_the_rest() {
    let bench = Bench::new();
    let server = SocketServer::start().unwrap();
    let (sender, events) = mpsc::channel();
    let events = Events(events);
    let _socket = bench
        .owner
        .connect(request(&server.url("/")), Panicking(Recorder(sender)))
        .unwrap();
    let mut peer = server.accept(HANG).unwrap();
    peer.agree(&[], &[0x81, 1, b'a', 0x81, 1, b'b']).unwrap();
    assert_eq!(events.next(), Event::Open(None));
    assert_eq!(events.next(), Event::Message(text("a")));
    assert_eq!(events.next(), Event::Message(text("b")));
    peer.send(&close_frame(1000, "")).unwrap();
    events.assert_ended(SocketEnd::Closed(Some(close(1000, ""))));
}

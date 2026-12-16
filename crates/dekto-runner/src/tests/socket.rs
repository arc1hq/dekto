//! App `WebSocket`s through the production session wiring: real engines, the process's one
//! network client and dekto-net's loopback server, which the test plays. Nothing waits on
//! time: each test waits for a report, or for bytes the server reads.
use super::{
    apply::{ask, holding_the_first},
    fetch::net,
    stage::{HELLO, Held, Stage, WATCHDOG, Watch},
    uncaught::MOUNT,
    update_source::publish,
    updates::Launcher,
};
use crate::Outcome;
use dekto_core::socket::MAX_UNTAKEN_MESSAGES;
use dekto_net::{
    Stopped,
    testing::socket::{ClientFrame, SocketPeer, SocketServer},
};
use std::net::TcpListener;

/// First bytes of unfragmented frames (RFC 6455 §5.2).
const TEXT: u8 = 0x81;
const BINARY: u8 = 0x82;
const CLOSE: u8 = 0x88;
const PING: u8 = 0x89;
const PONG: u8 = 0x8A;

/// One frame of a server, of at most 125 bytes.
fn frame(first_byte: u8, payload: &[u8]) -> Vec<u8> {
    let length = u8::try_from(payload.len()).unwrap();
    assert!(length < 126);
    [&[first_byte, length], payload].concat()
}

fn close_frame(code: u16, reason: &str) -> Vec<u8> {
    frame(CLOSE, &[&code.to_be_bytes(), reason.as_bytes()].concat())
}

/// The next frame of the app: its first byte and its payload.
fn next(peer: &mut SocketPeer) -> (u8, Vec<u8>) {
    let ClientFrame {
        first_byte,
        payload,
        ..
    } = peer.frame().unwrap();
    (first_byte, payload)
}

/// The socket's next connection, agreed to.
fn agreed(server: &SocketServer) -> SocketPeer {
    let mut peer = server.accept(WATCHDOG).unwrap();
    peer.agree(&[], b"").unwrap();
    peer
}

/// What an app whose session ends says last.
fn going_away() -> (u8, Vec<u8>) {
    (CLOSE, 1001_u16.to_be_bytes().to_vec())
}

/// Asserts that the app's side says 1001 and is gone, without an answer of the server.
fn goes_away(peer: &mut SocketPeer) {
    assert_eq!(next(peer), going_away());
    peer.end().unwrap();
}

/// JS that opens `socket` to `path` of `server`, with `options` as the second argument, and
/// logs `<type> <state> …` for each of its events.
fn opens(server: &SocketServer, path: &str, options: &str) -> String {
    let url = server.url(path);
    format!("const socket = new WebSocket({url:?}, {options}); {LOGS_EVENTS}")
}

const LOGS_EVENTS: &str = "
    socket.binaryType = 'arraybuffer';
    const say = (event, ...rest) => console.log([event.type, socket.readyState, ...rest].join(' '));
    socket.onopen = event => say(event, '[' + socket.protocol + ']');
    socket.onmessage = event => say(event, typeof event.data === 'string' ? event.data
        : 'bytes ' + new Uint8Array(event.data).join());
    socket.onerror = event => say(event, event.code, event.message);
    socket.onclose = event => say(event, event.wasClean, event.code, '[' + event.reason + ']');
";

/// The lines `session` logged, in order.
fn logged(stage: &Stage, session: u64) -> Vec<String> {
    stage
        .of(session)
        .iter()
        .filter_map(|what| what.strip_prefix("log: ").map(str::to_owned))
        .collect()
}

#[test]
fn an_app_talks_to_a_server_and_closes() {
    let server = SocketServer::start().unwrap();
    let mut stage = Stage::open().unwrap();
    let session = stage.load(&format!(
        "{} socket.addEventListener('open', () => {{
             socket.send('h\u{e9}llo');
             socket.send(new Uint8Array([1, 2]).buffer);
         }});
         socket.addEventListener('message', event => {{
             if (event.data === 'enough') {{ socket.close(4000, 'bye'); console.log(socket.readyState); }}
         }});",
        opens(
            &server,
            "/chat?room=1",
            "{ protocols: ['v1', 'v2'], headers: { Authorization: 'Bearer key', \
             'SEC-WebSocket-Key': 'mine', hOst: 'other.test' } }"
        )
    ));
    let mut peer = server.accept(WATCHDOG).unwrap();
    let request = peer.agree(&["Sec-WebSocket-Protocol: v2"], b"").unwrap();
    let lines: Vec<String> = request.lines().map(str::to_lowercase).collect();
    assert_eq!(lines[0], "get /chat?room=1 http/1.1");
    for line in [
        format!("host: {}", server.address()),
        "authorization: bearer key".into(),
        "sec-websocket-protocol: v1, v2".into(),
    ] {
        assert!(lines.contains(&line), "{line} in {request}");
    }
    for name in ["host:", "sec-websocket-key:"] {
        let count = lines.iter().filter(|line| line.starts_with(name)).count();
        assert_eq!(count, 1, "{request}");
    }
    assert!(!request.contains("mine"), "{request}");
    assert_eq!(next(&mut peer), (TEXT, "h\u{e9}llo".as_bytes().to_vec()));
    assert_eq!(next(&mut peer), (BINARY, vec![1, 2]));
    peer.send(&[frame(BINARY, &[7, 8]), frame(TEXT, b"enough")].concat())
        .unwrap();
    assert_eq!(
        next(&mut peer),
        (CLOSE, [&4000_u16.to_be_bytes(), &b"bye"[..]].concat())
    );
    peer.send(&close_frame(4000, "bye")).unwrap();
    stage.wait(session, "log: close 3 true 4000 [bye]");
    assert_eq!(
        logged(&stage, session),
        [
            "open 1 [v2]",
            "message 1 bytes 7,8",
            "message 1 enough",
            "2",
            "close 3 true 4000 [bye]"
        ]
    );
    assert_eq!(stage.quit(), Outcome::Success);
}

#[test]
fn the_server_can_close_or_break_the_connection() {
    let server = SocketServer::start().unwrap();
    let mut stage = Stage::open().unwrap();
    let session = stage.load(&opens(&server, "/", "[]"));
    let mut peer = agreed(&server);
    peer.send(&close_frame(1001, "restart")).unwrap();
    assert_eq!(next(&mut peer).0, CLOSE);
    drop(peer);
    stage.wait(session, "log: close 3 true 1001 [restart]");
    assert_eq!(
        logged(&stage, session),
        ["open 1 []", "close 3 true 1001 [restart]"]
    );

    let session = stage.load(&opens(&server, "/", "[]"));
    let peer = agreed(&server);
    stage.wait(session, "log: open 1 []");
    drop(peer);
    stage.wait(session, "log: close 3 false 1006 []");
    assert_eq!(
        logged(&stage, session),
        [
            "open 1 []",
            "error 3 connect WebSocket failed: could not connect to the server, or the \
             connection broke",
            "close 3 false 1006 []"
        ]
    );
    assert_eq!(stage.quit(), Outcome::Success);
}

/// What the app reads fits a socket and names neither the address nor a header.
#[test]
fn a_connection_that_cannot_be_made_is_an_error_and_then_a_close() {
    let server = SocketServer::start().unwrap();
    // A port that was free a moment ago, which nothing listens on.
    let nobody = TcpListener::bind("127.0.0.1:0").unwrap().local_addr();
    let nobody = format!("ws://{}/?key=secret", nobody.unwrap());
    let refuses = server.url("/?key=secret");
    let local = server.address();
    let mut stage = Stage::open().unwrap();
    for (url, code, words) in [
        (
            refuses,
            "protocol",
            "the server did not agree to the WebSocket, or broke its protocol",
        ),
        (
            nobody,
            "connect",
            "could not connect to the server, or the connection broke",
        ),
        // An address reserved for documentation (RFC 5737), which never answers: the policy
        // refuses it before any connect.
        (
            "ws://192.0.2.1/?key=secret".into(),
            "denied",
            "the URL is not allowed",
        ),
        (
            format!("ws://user:secret@{local}/"),
            "denied",
            "the URL is not allowed",
        ),
    ] {
        let agrees_to_nothing = code == "protocol";
        let session = stage.load(&format!(
            "const socket = new WebSocket({url:?}, {{ headers: {{ 'X-Key': 'secret' }} }});
             {LOGS_EVENTS} console.log('constructed ' + socket.readyState);"
        ));
        if agrees_to_nothing {
            let mut peer = server.accept(WATCHDOG).unwrap();
            peer.request().unwrap();
            peer.send(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n")
                .unwrap();
            peer.end().unwrap();
        }
        stage.wait(session, "log: close 3 false 1006 []");
        assert_eq!(
            logged(&stage, session),
            [
                "constructed 0".to_owned(),
                format!("error 3 {code} WebSocket failed: {words}"),
                "close 3 false 1006 []".into(),
            ],
            "{url}"
        );
    }
    assert_eq!(stage.quit(), Outcome::Success);
}

/// Every message here had arrived before JS took the first, so the close is all that stops
/// those after it.
#[test]
fn no_message_comes_after_an_app_closes_in_a_handler() {
    // The handler that logs runs before the listener that closes, and after it.
    for listener_first in [false, true] {
        let server = SocketServer::start().unwrap();
        let closes = "socket.addEventListener('message', event => {
             if (event.data === 'two') { socket.close(); console.log('closed ' + socket.readyState); }
         });";
        let url = server.url("/");
        let source = if listener_first {
            format!("const socket = new WebSocket({url:?}); {closes} {LOGS_EVENTS}")
        } else {
            format!("const socket = new WebSocket({url:?}); {LOGS_EVENTS} {closes}")
        };
        let mut stage = Stage::open().unwrap();
        let held = stage.engines.hold_next();
        let session = stage.load(&format!(
            "{source} socket.addEventListener('open', () => console.log('hold'));"
        ));
        let mut peer = agreed(&server);
        held.wait();
        let messages = ["one", "two", "three", "four"].map(|text| frame(TEXT, text.as_bytes()));
        peer.send(&[messages.concat(), frame(PING, b"?")].concat())
            .unwrap();
        // Its answer says that the client has read what came before.
        assert_eq!(next(&mut peer), (PONG, b"?".to_vec()));
        held.release();
        assert_eq!(next(&mut peer), (CLOSE, Vec::new()));
        // A server may say more until it has seen the close.
        peer.send(&[frame(TEXT, b"five"), close_frame(1000, "")].concat())
            .unwrap();
        stage.wait(session, "log: close 3 true 1000 []");
        let second = if listener_first {
            ["closed 2", "message 2 two"]
        } else {
            ["message 1 two", "closed 2"]
        };
        let expected = [
            &["open 1 []", "message 1 one"][..],
            &second,
            &["close 3 true 1000 []"],
        ];
        assert_eq!(logged(&stage, session), expected.concat());
        assert_eq!(stage.quit(), Outcome::Success);
    }
}

/// Twice as many as may wait for JS: the client reads on only as JS takes them.
#[test]
fn a_burst_of_messages_comes_whole_and_in_order() {
    let count = 2 * MAX_UNTAKEN_MESSAGES + 1;
    let server = SocketServer::start().unwrap();
    let mut stage = Stage::open().unwrap();
    let session = stage.load(&format!(
        "const socket = new WebSocket({:?});
         let expected = 0;
         socket.onmessage = event => {{
             if (event.data !== String(expected++)) console.log('out of order ' + event.data);
             if (expected === {count}) console.log('all');
         }};",
        server.url("/")
    ));
    let mut peer = agreed(&server);
    let burst: Vec<u8> = (0..count)
        .flat_map(|number| frame(TEXT, number.to_string().as_bytes()))
        .collect();
    peer.send(&burst).unwrap();
    stage.wait(session, "log: all");
    assert_eq!(logged(&stage, session), ["all"]);
    assert_eq!(stage.quit(), Outcome::Success);
}

#[test]
fn the_buffered_amount_falls_to_nothing_as_the_server_reads() {
    const SIZE: usize = 8 * 1024 * 1024;
    let server = SocketServer::start().unwrap();
    let mut stage = Stage::open().unwrap();
    let session = stage.load(&format!(
        "const socket = new WebSocket({:?});
         socket.onopen = () => {{
             socket.send(new Uint8Array({SIZE}));
             console.log('queued ' + socket.bufferedAmount);
             setTimeout(() => {{
                 console.log('waiting ' + (socket.bufferedAmount > 0));
                 const timer = setInterval(() => {{
                     if (socket.bufferedAmount !== 0) return;
                     clearInterval(timer);
                     console.log('sent');
                 }});
             }});
         }};",
        server.url("/")
    ));
    let mut peer = agreed(&server);
    stage.wait(session, &format!("log: queued {SIZE}"));
    // More than the system holds for a server that reads nothing.
    stage.wait(session, "log: waiting true");
    // The head of a frame with a 64-bit length and a mask.
    peer.bytes(14 + SIZE).unwrap();
    stage.wait(session, "log: sent");
    assert_eq!(stage.quit(), Outcome::Success);
}

/// An uncaught exception fails the app, whatever threw it: its window says that it stopped. The
/// engine runs on until the session is replaced or the app quits, and so does the socket.
#[test]
fn a_handler_that_throws_fails_the_app_and_its_socket_goes_on_until_the_quit() {
    let server = SocketServer::start().unwrap();
    let mut stage = Stage::open().unwrap();
    let session = stage.load(&format!(
        "{} socket.addEventListener('message', event => {{
             if (event.data === 'one') throw new Error('handler failed');
         }});",
        opens(&server, "/", "[]")
    ));
    let mut peer = agreed(&server);
    peer.send(&frame(TEXT, b"one")).unwrap();
    stage.wait(session, "exception: handler failed (rejection false)");
    peer.send(&frame(TEXT, b"two")).unwrap();
    stage.wait(session, "log: message 1 two");
    // The process is `dekto dev`'s here, whose own outcome no app changes.
    assert_eq!(stage.quit(), Outcome::Success);
    goes_away(&mut peer);
    assert_eq!(
        logged(&stage, session),
        ["open 1 []", "message 1 one", "message 1 two"]
    );
}

/// How far a socket is when its session ends.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reached {
    /// The server has the request and has not answered.
    Connecting,
    /// A message waits for JS.
    Open,
}

const REACHED: [Reached; 2] = [Reached::Connecting, Reached::Open];

/// A session's socket while its JS thread is held, so that only the runner can close it.
struct Waiting {
    reached: Reached,
    server: SocketServer,
    peer: Option<SocketPeer>,
}

impl Waiting {
    fn new(reached: Reached) -> Self {
        Self {
            reached,
            server: SocketServer::start().unwrap(),
            peer: None,
        }
    }

    /// JS that opens the socket and logs its events.
    fn bundle(&self) -> String {
        opens(&self.server, "/", "[]")
    }

    /// Brings the socket there once the JS thread is `held`.
    fn reach(&mut self, held: &Held) {
        let mut peer = self.server.accept(WATCHDOG).unwrap();
        match self.reached {
            Reached::Connecting => {
                held.wait();
                peer.request().unwrap();
            }
            Reached::Open => {
                peer.agree(&[], &frame(PING, b"1")).unwrap();
                assert_eq!(next(&mut peer), (PONG, b"1".to_vec()));
                held.wait();
                peer.send(&[frame(TEXT, b"late"), frame(PING, b"2")].concat())
                    .unwrap();
                // The client has read the message.
                assert_eq!(next(&mut peer), (PONG, b"2".to_vec()));
            }
        }
        self.peer = Some(peer);
    }

    /// Asserts that the connection ends while the JS thread behind `held`, whose session
    /// would close it too, still cannot.
    fn closes(&mut self, held: &Held) {
        let peer = self.peer.as_mut().unwrap();
        match self.reached {
            Reached::Connecting => peer.end().unwrap(),
            Reached::Open => goes_away(peer),
        }
        assert!(!held.gave_up());
    }
}

/// Asserts that of a socket's events in `logged`, JS saw none after it was held.
fn saw_nothing(logged: &[String]) {
    for line in logged {
        let line = line.trim_start_matches("log: ");
        assert!(
            !["message ", "error ", "close "]
                .iter()
                .any(|event| line.starts_with(event)),
            "{logged:?}"
        );
    }
}

#[test]
fn a_reload_closes_the_old_sockets_and_the_old_code_sees_nothing() {
    for reached in REACHED {
        let mut waiting = Waiting::new(reached);
        let mut stage = Stage::open().unwrap();
        let held = stage.engines.hold_next();
        let first = stage.load(&format!("{} console.log('hold');", waiting.bundle()));
        waiting.reach(&held);
        let second = stage.load("console.log('second');");
        stage.wait(second, "log: second");
        waiting.closes(&held);
        // Now the old session ends, and closes the socket that is gone.
        held.release();
        stage.join_replaced();
        saw_nothing(&stage.of(first));
        assert_eq!(stage.quit(), Outcome::Success);
    }
}

#[test]
fn an_update_closes_the_old_sockets_and_the_old_code_sees_nothing() {
    for reached in REACHED {
        let mut waiting = Waiting::new(reached);
        let launcher = Launcher::new().checking();
        launcher.commit_source(
            4,
            &format!(
                "{HELLO}{} __dekto.listenEnvironment(now => {{
                     if (now.window.width !== 700) return;
                     __dekto.applyUpdate();
                     console.log('hold');
                 }});{MOUNT}",
                waiting.bundle()
            ),
        );
        publish(&launcher, 5, &format!("{HELLO}{MOUNT}"));
        let watch = Watch::new();
        let (held, mut single) = holding_the_first(&launcher, &watch);
        ask(&watch, &mut single);
        waiting.reach(&held);
        watch.wait_of(&mut single.native, 2, "applied");
        waiting.closes(&held);
        held.release();
        assert_eq!(single.close(), Outcome::Success);
        saw_nothing(&watch.texts());
    }
}

#[test]
fn a_quit_and_a_closed_window_close_the_sockets_before_they_wait_for_js() {
    let ends: [fn(&mut Stage); 2] = [
        |stage| stage.loader.quit(),
        |stage| stage.native.close_window(),
    ];
    for end in ends {
        for reached in REACHED {
            let mut waiting = Waiting::new(reached);
            let mut stage = Stage::open().unwrap();
            let net = net(&stage);
            let held = stage.engines.hold_next();
            let session = stage.load(&format!("{} console.log('hold');", waiting.bundle()));
            waiting.reach(&held);
            // The end joins the held JS thread, so the release comes from here.
            let releaser = std::thread::spawn(move || {
                waiting.closes(&held);
                held.release();
            });
            end(&mut stage);
            assert_eq!(stage.wait_exit(), Outcome::Success);
            releaser.join().unwrap();
            saw_nothing(&stage.of(session));
            // The client was stopped with the app.
            assert_eq!(net.stop(), None);
            assert_eq!(stage.engines.alive(), 0);
        }
    }
}

/// The session's own end closes every socket with 1001, and then so does the runner: the
/// server hears it once.
#[test]
fn a_session_that_ends_by_itself_and_its_runner_say_goodbye_once() {
    let server = SocketServer::start().unwrap();
    let mut stage = Stage::open().unwrap();
    let first = stage.load(&opens(&server, "/", "[]"));
    let mut peers = [agreed(&server)];
    stage.wait(first, "log: open 1 []");
    let second = stage.load(&opens(&server, "/", "[]"));
    goes_away(&mut peers[0]);
    stage.join_replaced();
    assert_eq!(logged(&stage, first), ["open 1 []"]);
    let mut peer = agreed(&server);
    stage.wait(second, "log: open 1 []");
    assert_eq!(stage.quit(), Outcome::Success);
    goes_away(&mut peer);
    assert_eq!(logged(&stage, second), ["open 1 []"]);
}

#[test]
fn a_socket_after_the_client_stopped_fails_busy() {
    let server = SocketServer::start().unwrap();
    let mut stage = Stage::open().unwrap();
    let net = net(&stage);
    let session = stage.load(&format!(
        "{} socket.addEventListener('close', () => {{
             const next = new WebSocket('ws://localhost:1/');
             next.onerror = event => console.log('next ' + event.code);
         }});",
        opens(&server, "/", "[]")
    ));
    let mut peer = agreed(&server);
    stage.wait(session, "log: open 1 []");
    assert_eq!(net.stop().unwrap().detached, 0);
    goes_away(&mut peer);
    // The stop drops the socket's events, which JS sees as a crash.
    stage.wait(session, "log: next busy");
    assert_eq!(
        logged(&stage, session),
        [
            "open 1 []",
            "error 3 crashed WebSocket failed: the WebSocket client failed",
            "close 3 false 1006 []",
            "next busy"
        ]
    );
    assert_eq!(stage.quit(), Outcome::Success);
}

#[test]
fn an_app_that_opens_no_socket_starts_no_thread_for_one() {
    let mut stage = Stage::open().unwrap();
    let net = net(&stage);
    let session = stage.load(
        "try { new WebSocket('wss://example.test/#x'); } catch (error) { console.log(error.name); }",
    );
    stage.wait(session, "log: SyntaxError");
    assert_eq!(net.stop(), Some(Stopped::default()));
    assert_eq!(stage.quit(), Outcome::Success);
}

//! App `fetch` through the production session wiring: real engines, the process's one
//! HTTP client and dekto-net's loopback server. Nothing waits on time: each test waits for
//! a report, or for a request the server read. The server serves one connection at a
//! time, so a later request it answers proves that an earlier stalled connection closed.
use super::{
    apply::{ask, holding_the_first},
    stage::{HELLO, Held, Stage, WATCHDOG, Watch},
    uncaught::MOUNT,
    update_source::publish,
    updates::Launcher,
};
use crate::{Outcome, net::AppNet};
use dekto_core::http::MAX_RESPONSE_BYTES;
use dekto_net::{
    Stopped,
    testing::{Reply, Script, Server},
};
use std::{
    io::Write,
    net::TcpStream,
    rc::Rc,
    sync::{Mutex, mpsc},
};

/// The head and the first bytes of a body that never comes.
const STALL: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\npartial";

/// A loopback server that stalls `/stall` and answers any other path with `{"path":
/// <path>}`, and says which path it read for each request, as it reads it.
struct Served {
    server: Server,
    read: mpsc::Receiver<String>,
}

impl Served {
    fn start() -> Self {
        Self::stalling(Reply::Stall(STALL.to_vec()))
    }

    /// Like [`Served::start`], with `stall` as the answer to `/stall`.
    fn stalling(stall: Reply) -> Self {
        let (reads, read) = mpsc::channel();
        let reads = Mutex::new(reads);
        let server = Server::start(move |request| {
            let _ = reads.lock().unwrap().send(request.target.clone());
            if request.target == "/stall" {
                stall.clone()
            } else {
                let body = format!(r#"{{"path":{:?}}}"#, request.target);
                Reply::new(
                    "200 OK",
                    &[("Content-Type", "application/json")],
                    body.as_bytes(),
                )
            }
        })
        .unwrap();
        Self { server, read }
    }

    /// `path` on this server as a JS string literal.
    fn url(&self, path: &str) -> String {
        format!("{:?}", self.server.url(path))
    }

    /// Waits until the server has read a request for `path`.
    fn arrived(&self, path: &str) {
        let read = self
            .read
            .recv_timeout(WATCHDOG)
            .expect("the request reaches the server");
        assert_eq!(read, path);
    }

    /// Sends a request for `/after` from outside the app and waits until the server reads
    /// it, which it does only once every earlier connection has closed.
    fn reads_another(&self) {
        let mut next = TcpStream::connect(self.server.address()).unwrap();
        next.write_all(b"GET /after HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .unwrap();
        self.arrived("/after");
    }
}

/// JS that fetches `url` and logs `<label> <the path the JSON names>`, or `<label> failed
/// <name> <code>`.
fn fetch_json(url: &str, label: &str) -> String {
    format!(
        "fetch({url}).then(response => response.json()).then(\
         json => console.log('{label} ' + json.path),\
         error => console.log('{label} failed ' + error.name + ' ' + error.code));"
    )
}

/// More than a connection's buffers hold, so a server can send it only once the client
/// reads the body, which it does after it has passed the head on. Less than a whole response
/// may have.
const MOST_OF_A_BODY: usize = 12 * 1024 * 1024;

/// How JS reads the body a [`MidBody`] is in the middle of.
#[derive(Clone, Copy)]
enum Reading {
    /// With `text()`: native has been asked for the rest, and most of it has arrived.
    Whole,
    /// Chunk by chunk: one was read, and native has been asked for the next.
    Chunks,
}

const READINGS: [Reading; 2] = [Reading::Whole, Reading::Chunks];

/// A request whose session a test ends in mid-body: JS waits for more of it, and the server
/// sends no more.
struct MidBody {
    reading: Reading,
    served: Served,
    script: Script,
    control: Server,
    answer: mpsc::Sender<()>,
}

impl MidBody {
    fn start(reading: Reading) -> Self {
        const { assert!(MOST_OF_A_BODY < MAX_RESPONSE_BYTES) };
        let piece = match reading {
            Reading::Whole => vec![b'x'; MOST_OF_A_BODY],
            Reading::Chunks => b"first".to_vec(),
        };
        let script =
            Script::new(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n", vec![piece]).then_stall();
        let (answer, answering) = mpsc::channel::<()>();
        let answering = Mutex::new(answering);
        let control = Server::start(move |_| {
            let _ = answering.lock().unwrap().recv_timeout(WATCHDOG);
            Reply::ok(b"")
        })
        .unwrap();
        Self {
            reading,
            served: Served::stalling(Reply::Script(script.clone())),
            script,
            control,
            answer,
        }
    }

    /// JS that sends the request and, once it is in mid-body, runs `then`. It logs `settled`
    /// if the promise of what it waits for ever settles.
    fn bundle(&self, then: &str) -> String {
        let url = self.served.url("/stall");
        let control = self.control.url("/control");
        let settled = "const settled = () => console.log('settled');";
        match self.reading {
            Reading::Whole => format!(
                "{settled} fetch({url}).then(response => response.text()).then(settled, settled);
                 fetch({control:?}).then(() => {{ {then} }});"
            ),
            Reading::Chunks => format!(
                "{settled} fetch({url}).then(async response => {{
                     const reader = response.body.getReader();
                     await reader.read();
                     reader.read().then(settled, settled);
                     reader.closed.then(settled, settled);
                     await fetch({control:?});
                     {then}
                 }});"
            ),
        }
    }

    /// Brings the request there, in a session that runs [`MidBody::bundle`].
    fn reach(&self) {
        self.served.arrived("/stall");
        assert!(self.script.cue().send_next());
        // JS takes responses in the order they arrived, so before this one it takes the
        // other's head.
        self.answer.send(()).unwrap();
    }

    /// Asserts that the connection closes while the JS thread behind `held`, which would
    /// close it as it ends, still cannot.
    fn closes(&self, held: &Held) {
        self.served.reads_another();
        assert!(!held.gave_up());
    }
}

/// The process's network client, which the test can stop itself.
pub(super) fn net(stage: &Stage) -> Rc<AppNet> {
    stage.sessions.borrow().settings.net.clone()
}

#[test]
fn a_bundle_fetches_json_from_loopback() {
    let served = Served::start();
    let mut stage = Stage::open().unwrap();
    let session = stage.load(&fetch_json(&served.url("/data"), "got"));
    stage.wait(session, "log: got /data");
    let requests = served.server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(stage.quit(), Outcome::Success);
}

#[test]
fn plain_http_to_a_host_that_is_not_loopback_is_denied() {
    let mut stage = Stage::open().unwrap();
    // An address reserved for documentation (RFC 5737), which never answers: the policy
    // refuses it before any connect.
    let session = stage.load(&fetch_json("'http://192.0.2.1/'", "remote"));
    stage.wait(session, "log: remote failed TypeError denied");
    assert_eq!(stage.quit(), Outcome::Success);
}

#[test]
fn an_abort_closes_the_running_request_s_connection() {
    let served = Served::start();
    // Answers once the test lets it: the bundle aborts when that answer arrives.
    let (open, gate) = mpsc::channel::<()>();
    let gate = Mutex::new(gate);
    let control = Server::start(move |_| {
        let _ = gate.lock().unwrap().recv_timeout(WATCHDOG);
        Reply::ok(b"go")
    })
    .unwrap();
    let go = format!("{:?}", control.url("/go"));
    let mut stage = Stage::open().unwrap();
    let session = stage.load(&format!(
        "const controller = new AbortController();\
         fetch({stall}, {{ signal: controller.signal }}).then(response => response.text()).then(\
           () => console.log('resolved'),\
           error => {{ console.log('aborted ' + error.name); {after} }});\
         fetch({go}).then(() => controller.abort());",
        stall = served.url("/stall"),
        after = fetch_json(&served.url("/after"), "after"),
    ));
    served.arrived("/stall");
    open.send(()).unwrap();
    stage.wait(session, "log: aborted AbortError");
    // Served only once the stalled connection has closed.
    stage.wait(session, "log: after /after");
    served.arrived("/after");
    assert_eq!(stage.quit(), Outcome::Success);
}

#[test]
fn a_reload_closes_the_replaced_session_s_requests_even_while_its_js_is_held() {
    let served = Served::start();
    let mut stage = Stage::open().unwrap();
    // The held JS thread cannot cancel its own requests: only the runner can.
    let held = stage.engines.hold_next();
    stage.load(&format!(
        "fetch({}); console.log('hold');",
        served.url("/stall")
    ));
    held.wait();
    served.arrived("/stall");
    let second = stage.load(&fetch_json(&served.url("/after"), "after"));
    stage.wait(second, "log: after /after");
    // Still held: a hold gives up after a while, and the JS thread then cancels its
    // requests itself as it ends.
    assert!(!held.gave_up());
    held.release();
    stage.join_replaced();
    assert_eq!(stage.quit(), Outcome::Success);
}

#[test]
fn a_quit_closes_the_session_s_requests_before_it_joins_a_held_js_thread() {
    let served = Served::start();
    let mut stage = Stage::open().unwrap();
    let held = stage.engines.hold_next();
    stage.load(&format!(
        "fetch({}); console.log('hold');",
        served.url("/stall")
    ));
    held.wait();
    served.arrived("/stall");
    // The quit joins the held JS thread, so the release comes from here, once the stalled
    // connection has closed.
    let releaser = std::thread::spawn(move || {
        served.reads_another();
        held.release();
        held
    });
    assert_eq!(stage.quit(), Outcome::Success);
    let held = releaser.join().unwrap();
    // Without the close, the join waits until the hold gives up.
    assert!(!held.gave_up());
}

#[test]
fn a_quit_with_a_stalled_request_ends_and_stops_the_client() {
    let served = Served::start();
    let mut stage = Stage::open().unwrap();
    let net = net(&stage);
    stage.load(&format!(
        "fetch({}).then(() => console.log('resolved'));",
        served.url("/stall")
    ));
    served.arrived("/stall");
    assert_eq!(stage.quit(), Outcome::Success);
    // The quit stopped it already.
    assert_eq!(net.stop(), None);
    // The stalled connection is closed.
    served.reads_another();
}

#[test]
fn a_stop_interrupts_a_stalled_request_while_js_is_held() {
    let served = Served::start();
    let mut stage = Stage::open().unwrap();
    let net = net(&stage);
    let held = stage.engines.hold_next();
    stage.load(&format!(
        "fetch({}); console.log('hold');",
        served.url("/stall")
    ));
    held.wait();
    served.arrived("/stall");
    // Its threads were joined or left to end with the process: the stop returned, and how
    // long they took is not the test's business. There is the worker, and the client's clock
    // if the worker has read the head by now.
    let stopped = net.stop().unwrap();
    assert!(matches!(stopped.joined + stopped.detached, 1 | 2));
    // The interrupted connection is closed.
    served.reads_another();
    held.release();
    assert_eq!(stage.quit(), Outcome::Success);
}

#[test]
fn a_request_after_the_client_stopped_is_refused_busy() {
    let served = Served::start();
    let mut stage = Stage::open().unwrap();
    let net = net(&stage);
    let session = stage.load(&format!(
        "fetch({stall}).then(response => response.text())\
           .catch(error => console.log('stall failed ' + error.code))\
           .then(() => {{ {next} }});",
        stall = served.url("/stall"),
        next = fetch_json(&served.url("/next"), "next"),
    ));
    served.arrived("/stall");
    assert!(net.stop().is_some());
    // The stop drops the stalled request's reply uncompleted, which JS sees as a crash.
    stage.wait(session, "log: stall failed crashed");
    stage.wait(session, "log: next failed TypeError busy");
    assert_eq!(served.server.requests().len(), 1);
    assert_eq!(stage.quit(), Outcome::Success);
}

#[test]
fn a_process_whose_bundle_never_fetches_starts_no_http_worker() {
    let mut stage = Stage::open().unwrap();
    let net = net(&stage);
    let session = stage.load("console.log('running');");
    stage.wait(session, "log: running");
    assert_eq!(net.stop(), Some(Stopped::default()));
    assert_eq!(stage.quit(), Outcome::Success);
}

#[test]
fn a_reload_in_mid_body_closes_the_connection_and_settles_nothing() {
    for reading in READINGS {
        let body = MidBody::start(reading);
        let mut stage = Stage::open().unwrap();
        let held = stage.engines.hold_next();
        let first = stage.load(&body.bundle("console.log('hold');"));
        body.reach();
        held.wait();
        let second = stage.load(&fetch_json(&body.served.url("/after"), "after"));
        stage.wait(second, "log: after /after");
        body.served.arrived("/after");
        body.closes(&held);
        held.release();
        stage.join_replaced();
        assert_eq!(stage.quit(), Outcome::Success);
        assert!(!stage.of(first).contains(&"log: settled".to_owned()));
    }
}

#[test]
fn an_update_in_mid_body_closes_the_connection_and_settles_nothing() {
    for reading in READINGS {
        let body = MidBody::start(reading);
        let launcher = Launcher::new().checking();
        let asks = body.bundle(
            "__dekto.listenEnvironment(now => {
             if (now.window.width !== 700) return;
             __dekto.applyUpdate();
             console.log('hold');
         });
         console.log('in mid-body');",
        );
        launcher.commit_source(4, &format!("{HELLO}{asks}{MOUNT}"));
        publish(&launcher, 5, &format!("{HELLO}{MOUNT}"));
        let watch = Watch::new();
        let (held, mut single) = holding_the_first(&launcher, &watch);
        body.reach();
        watch.wait(&mut single.native, "log: in mid-body");
        ask(&watch, &mut single);
        held.wait();
        watch.wait_of(&mut single.native, 2, "applied");
        body.closes(&held);
        held.release();
        assert_eq!(single.close(), Outcome::Success);
        assert!(!watch.texts().contains(&"log: settled".to_owned()));
    }
}

#[test]
fn a_quit_in_mid_body_closes_the_connection_and_settles_nothing() {
    for reading in READINGS {
        let body = MidBody::start(reading);
        let mut stage = Stage::open().unwrap();
        let net = net(&stage);
        let held = stage.engines.hold_next();
        let session = stage.load(&body.bundle("console.log('hold');"));
        body.reach();
        held.wait();
        // The quit joins the held JS thread, so the release comes from here.
        let releaser = std::thread::spawn(move || {
            body.closes(&held);
            held.release();
        });
        assert_eq!(stage.quit(), Outcome::Success);
        releaser.join().unwrap();
        assert_eq!(net.stop(), None);
        assert!(!stage.of(session).contains(&"log: settled".to_owned()));
    }
}

/// Three events, cut where a network may cut them: inside a line, inside the euro sign, and
/// with the end of one event and the start of the next in one piece.
const EVENTS: [&[u8]; 4] = [
    b"data: one\n\nda",
    b"ta: 2 \xe2\x82",
    b"\xac\n\ndata: ",
    b"three\n\n",
];

/// An app's own reading of Server-Sent Events: what it shows grows event by event, each
/// before the server has sent the next.
#[test]
fn an_app_shows_server_sent_events_as_they_come() {
    let by_hand = "const decoder = new TextDecoder();
        for await (const chunk of response.body) show(decoder.decode(chunk, { stream: true }));
        show(decoder.decode());";
    let piped =
        "for await (const text of response.body.pipeThrough(new TextDecoderStream())) show(text);";
    for reading in [by_hand, piped] {
        let script = Script::new(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
            EVENTS.map(<[u8]>::to_vec).to_vec(),
        );
        let cue = script.cue();
        let served = Served::stalling(Reply::Script(script));
        let mut stage = Stage::open().unwrap();
        let session = stage.load(&format!(
            "let pending = '', shown = '';
             const show = text => {{
                 const events = (pending + text).split('\\n\\n');
                 pending = events.pop();
                 for (const event of events) {{
                     shown += '[' + event.slice('data: '.length) + ']';
                     console.log('shown ' + shown);
                 }}
             }};
             (async () => {{
                 const response = await fetch({});
                 console.log('head ' + response.headers.get('content-type'));
                 {reading}
                 console.log('over ' + pending.length);
             }})().catch(error => console.log('failed ' + error));",
            served.url("/stall"),
        ));
        // Before any of the body was sent.
        stage.wait(session, "log: head text/event-stream");
        assert!(cue.send_next());
        stage.wait(session, "log: shown [one]");
        assert!(cue.send_next());
        assert!(cue.send_next());
        stage.wait(session, "log: shown [one][2 \u{20ac}]");
        assert!(cue.send_next());
        stage.wait(session, "log: shown [one][2 \u{20ac}][three]");
        stage.wait(session, "log: over 0");
        assert_eq!(stage.quit(), Outcome::Success);
    }
}

/// The body is longer than a response read whole may be, so only the break ends it.
#[test]
fn leaving_a_loop_over_a_body_that_never_ends_closes_the_connection() {
    let script = Script::new(
        b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n",
        vec![vec![b'x'; 4 * MAX_RESPONSE_BYTES]],
    )
    .then_stall();
    let cue = script.cue();
    let served = Served::stalling(Reply::Script(script));
    let mut stage = Stage::open().unwrap();
    let session = stage.load(&format!(
        "(async () => {{
             const response = await fetch({stall});
             globalThis.held = response;
             let size = 0;
             for await (const chunk of response.body) {{
                 size += chunk.length;
                 if (size > {MAX_RESPONSE_BYTES}) break;
             }}
             console.log('left');
             {after}
         }})().catch(error => console.log('failed ' + error));",
        stall = served.url("/stall"),
        after = fetch_json(&served.url("/after"), "after"),
    ));
    // It is written only as JS reads it, and never to its end.
    let sending = std::thread::spawn(move || cue.send_next());
    stage.wait(session, "log: left");
    // Served only once the endless connection has closed.
    stage.wait(session, "log: after /after");
    assert!(!sending.join().unwrap());
    assert_eq!(stage.quit(), Outcome::Success);
}

#[test]
fn an_abort_in_mid_stream_fails_the_read_and_closes_the_connection() {
    let script = Script::new(
        b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n",
        vec![b"first".to_vec()],
    )
    .then_stall();
    let cue = script.cue();
    let served = Served::stalling(Reply::Script(script));
    let mut stage = Stage::open().unwrap();
    let session = stage.load(&format!(
        "const controller = new AbortController();
         (async () => {{
             const {{ body }} = await fetch({stall}, {{ signal: controller.signal }});
             try {{
                 for await (const chunk of body) {{
                     console.log('read ' + chunk.length);
                     setTimeout(() => controller.abort());
                 }}
             }} catch (error) {{ console.log('ended ' + error.name); }}
             {after}
         }})();",
        stall = served.url("/stall"),
        after = fetch_json(&served.url("/after"), "after"),
    ));
    assert!(cue.send_next());
    stage.wait(session, "log: read 5");
    stage.wait(session, "log: ended AbortError");
    stage.wait(session, "log: after /after");
    assert_eq!(stage.quit(), Outcome::Success);
}

/// The status rules a body out, so JS gets none, and nothing keeps the connection of a
/// server that sends one all the same.
#[test]
fn a_body_that_the_status_rules_out_is_null_and_its_connection_is_let_go() {
    let served = Served::stalling(Reply::Stall(
        b"HTTP/1.1 205 Reset Content\r\nContent-Length: 100\r\n\r\npartial".to_vec(),
    ));
    let mut stage = Stage::open().unwrap();
    let session = stage.load(&format!(
        "fetch({stall}).then(async response => {{
             globalThis.held = response;
             console.log(response.status + ' ' + response.body + ' [' + await response.text() + ']');
             {after}
         }});",
        stall = served.url("/stall"),
        after = fetch_json(&served.url("/after"), "after"),
    ));
    stage.wait(session, "log: 205 null []");
    stage.wait(session, "log: after /after");
    assert_eq!(stage.quit(), Outcome::Success);
}

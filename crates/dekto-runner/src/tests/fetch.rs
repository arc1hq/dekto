//! App `fetch` through the production session wiring: real engines, the process's one
//! HTTP client and dekto-net's loopback server. Nothing waits on time: each test waits for
//! a report, or for a request the server read. The server serves one connection at a
//! time, so a later request it answers proves that an earlier stalled connection closed.
use super::stage::{Stage, WATCHDOG};
use crate::{Outcome, net::AppNet};
use dekto_net::{
    Stopped,
    testing::{Reply, Server},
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
        let (reads, read) = mpsc::channel();
        let reads = Mutex::new(reads);
        let server = Server::start(move |request| {
            let _ = reads.lock().unwrap().send(request.target.clone());
            if request.target == "/stall" {
                Reply::Stall(STALL.to_vec())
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

/// The process's HTTP client, which the test can stop itself.
fn net(stage: &Stage) -> Rc<AppNet> {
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
         fetch({stall}, {{ signal: controller.signal }}).then(\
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
    // Its one worker was joined or left to end with the process: the stop returned, and
    // how long the worker took is not the test's business.
    let stopped = net.stop().unwrap();
    assert_eq!(stopped.joined + stopped.detached, 1);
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
        "fetch({stall}).catch(error => console.log('stall failed ' + error.code))\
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

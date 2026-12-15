//! A response that comes as a head and then its body in parts, in a running session: what
//! the prelude can ask for, what `fetch` makes of every ending, what counts as in flight, and
//! what a body does to the turns of everything else. A test of who still holds a response is
//! in `session/http_calls/tests.rs`.
use std::sync::atomic::AtomicUsize;

use super::http::{exposed, fetching};
use super::*;
use crate::http::tests::{ByHand, Lease, head, last, more};
use crate::{HttpBody, HttpBusy, HttpHost, HttpReply, HttpTicket};
use dekto_core::http::{
    BodyDemand, HttpError, HttpRequest, MAX_IN_FLIGHT, MAX_REQUEST_BODY_BYTES,
    MAX_REQUEST_BYTES_IN_FLIGHT,
};

/// `show(promise)` logs a part's bytes and end, or a failure's code; `ask` does for `read`,
/// also when it throws.
const SHOW: &str = "
    const show = promise => promise.then(
        ({bytes, end}) => console.log(Array.from(new Uint8Array(bytes)).join(), end),
        error => console.log('rejected', error.code));
    const ask = (response, ...all) => {
        try { show(response.read(...all)); } catch (error) { console.log('threw', error.code); }
    };
";

/// A session whose bundle sent one request, with `then` run on its head as `response`, which
/// it keeps as `held`: a response JS lets go of is cancelled.
fn opened(then: &str) -> (Running, HttpBody, Arc<crate::http::tests::Told>) {
    let host = Arc::new(ByHand::default());
    let running = Running::start(exposed(
        &format!(
            "{SHOW} send(parts())[1].then(response => {{ globalThis.held = response; {then} }});"
        ),
        Some(host.clone()),
    ));
    let (reply, told) = host.only();
    (running, reply.head(head(200)), told)
}

#[test]
fn a_body_is_read_part_by_part_each_asked_for_once() {
    let (mut running, mut body, told) = opened(
        "console.log(Object.getPrototypeOf(response), Reflect.ownKeys(response).join());
         const loop = () => response.read(false).then(part => {
             console.log(Object.getPrototypeOf(part), Reflect.ownKeys(part).join(),
                 part.bytes instanceof ArrayBuffer, part.bytes.byteLength, part.end);
             if (!part.end) return loop();
             ask(response, false);
             ask(response, true);
         });
         loop();",
    );
    assert_eq!(
        running.settled(),
        ["null status,url,redirected,headers,read,whole"]
    );
    for piece in [more(b"one"), more(b"three"), last(b"")] {
        assert_eq!(told.asks(), [BodyDemand::Next]);
        let mut expected = vec![format!(
            "null bytes,end true {} {}",
            piece.bytes.len(),
            piece.end
        )];
        if piece.end {
            // Nothing is left to ask for.
            expected.extend([
                "threw invalid_argument".into(),
                "threw invalid_argument".into(),
            ]);
        }
        body.part(piece, Box::new(()));
        assert_eq!(running.settled(), expected);
    }
    assert_eq!(told.asks(), []);
    running.stop();
    assert_eq!(told.cancels(), 0);
}

#[test]
fn a_body_that_ends_unasked_settles_whole_and_one_asked_for_does_not() {
    let (mut running, mut body, told) = opened("show(response.whole);");
    assert_eq!(running.settled(), Vec::<String>::new());
    body.part(last(b"a"), Box::new(()));
    assert_eq!(running.settled(), ["97 true"]);
    assert_eq!(told.asks(), []);
    running.stop();

    let (mut running, mut body, told) = opened("show(response.whole); ask(response, true);");
    assert_eq!(running.settled(), Vec::<String>::new());
    assert_eq!(told.asks(), [BodyDemand::Rest]);
    body.part(last(b"a"), Box::new(()));
    assert_eq!(running.settled(), ["97 true"]);
    running.stop();
}

/// The client's answer and the ask cross: the part that waits answers it.
#[test]
fn an_ask_for_a_body_that_already_came_is_answered_by_it() {
    let host = Arc::new(ByHand::default());
    let (mut running, release) = Running::holding(
        exposed(
            &format!(
                "{SHOW} send(parts())[1].then(response => {{ globalThis.held = response; ask(response, false); }});"
            ),
            Some(host.clone()),
        ),
        |output| matches!(output, Output::Ready),
    );
    let (reply, told) = host.only();
    reply.head(head(200)).part(last(b"a"), Box::new(()));
    release.send(()).unwrap();
    assert_eq!(running.settled(), ["97 true"]);
    assert_eq!(told.asks(), [BodyDemand::Next]);
    running.stop();
}

#[test]
fn a_read_that_makes_no_sense_throws_and_reaches_no_client() {
    let (mut running, mut body, told) = opened(
        "ask(response); ask(response, 1); ask(response, null); ask(response, {});
         console.log('then one that does');
         ask(response, false);
         ask(response, false); ask(response, true);",
    );
    let mut expected = vec!["threw invalid_argument"; 4];
    expected.push("then one that does");
    // While that one waits.
    expected.extend(["threw invalid_argument"; 2]);
    assert_eq!(running.settled(), expected);
    assert_eq!(told.asks(), [BodyDemand::Next]);
    body.part(more(b"a"), Box::new(()));
    assert_eq!(running.settled(), ["97 false"]);
    // Some of the body is gone, so there is no whole of it.
    running.stop();

    let (mut running, mut body, told) =
        opened("response.read(false).then(() => { ask(response, true); ask(response, false); });");
    assert_eq!(running.settled(), Vec::<String>::new());
    body.part(more(b"a"), Box::new(()));
    assert_eq!(running.settled(), ["threw invalid_argument"]);
    assert_eq!(told.asks(), [BodyDemand::Next, BodyDemand::Next]);
    body.part(last(b"b"), Box::new(()));
    assert_eq!(running.settled(), ["98 true"]);
    running.stop();
}

#[test]
fn a_failure_rejects_the_read_that_waits_or_is_thrown_by_the_next_one() {
    let (mut running, body, _) = opened("ask(response, false);");
    assert_eq!(running.settled(), Vec::<String>::new());
    body.fail(HttpError::Timeout);
    assert_eq!(running.settled(), ["rejected timeout"]);
    running.stop();

    let source = format!(
        "{ACK} __dekto.listen({{event() {{ ask(held, false); }}, fatal() {{}}}});
         ask(response, false);",
        ACK = super::http::ACK
    );
    let (mut running, mut body, told) = opened(&source);
    assert_eq!(running.settled(), Vec::<String>::new());
    body.part(more(b"a"), Box::new(()));
    // Not asked for anything: nobody is there to tell, and nothing is uncaught.
    body.fail(HttpError::Protocol);
    assert_eq!(running.settled(), ["97 false"]);
    assert_eq!(told.asks(), [BodyDemand::Next]);
    for _ in 0..2 {
        running.press();
        assert_eq!(running.settled(), ["threw protocol"]);
    }
    assert_eq!(told.asks(), []);
    running.stop();
    assert_eq!(told.cancels(), 0);
}

/// `fetch` still resolves only once the whole body is there, and asks for all of it.
#[test]
fn fetch_waits_for_the_whole_body_and_asks_for_it_with_the_head() {
    let host = Arc::new(ByHand::default());
    let mut running = Running::start(fetching(
        "fetch(target).then(async response =>
             console.log(response.status, await response.text()));",
        Some(host.clone()),
    ));
    let (reply, told) = host.only();
    let mut body = reply.head(head(200));
    assert_eq!(running.settled(), Vec::<String>::new());
    assert_eq!(told.asks(), [BodyDemand::Rest]);
    body.part(last(b"all of it"), Box::new(()));
    assert_eq!(running.settled(), ["200 all of it"]);
    running.stop();
    assert_eq!(told.cancels(), 0);
}

#[test]
fn fetch_fails_after_the_head_exactly_as_before_it() {
    const FAILURES: [HttpError; 8] = [
        HttpError::Timeout,
        HttpError::Connect,
        HttpError::Tls,
        HttpError::Certificate,
        HttpError::Protocol,
        HttpError::Redirect,
        HttpError::TooLarge,
        HttpError::Crashed,
    ];
    let host = Arc::new(ByHand::default());
    let mut running = Running::start(fetching(
        &format!(
            "for (let i = 0; i < {}; i++)
                 fetch(target).then(() => console.log('resolved'), error => console.log(
                     error instanceof TypeError, error.code, error.message,
                     Object.keys(error).join()));",
            2 * FAILURES.len() + 2
        ),
        Some(host.clone()),
    ));
    let mut sent = host.sent().into_iter().map(|(reply, _)| reply);
    let mut outcomes = |end: &dyn Fn(HttpReply, HttpError)| -> Vec<String> {
        FAILURES
            .iter()
            .flat_map(|&error| {
                end(sent.next().unwrap(), error);
                running.settled()
            })
            .collect()
    };
    let before = outcomes(&|reply, error| reply.fail(error));
    let after = outcomes(&|reply, error| reply.head(head(200)).fail(error));
    assert_eq!(before.len(), FAILURES.len());
    assert!(before[0].starts_with("true timeout "), "{before:?}");
    assert_eq!(after, before);
    // An endpoint that was lost, with the head still waiting and once JS has it.
    let crashed = before.last().unwrap().as_str();
    drop(sent.next().unwrap().head(head(200)));
    assert_eq!(running.settled(), [crashed]);
    let body = sent.next().unwrap().head(head(200));
    assert_eq!(running.settled(), Vec::<String>::new());
    drop(body);
    assert_eq!(running.settled(), [crashed]);
    running.stop();
}

#[test]
fn aborting_a_fetch_in_mid_body_rejects_it_and_cancels_the_request() {
    let host = Arc::new(ByHand::default());
    let source = format!(
        "{ACK}
         const controller = new AbortController();
         __dekto.listen({{event() {{ controller.abort(); }}, fatal() {{}}}});
         fetch(target, {{signal: controller.signal}})
             .then(() => console.log('resolved'), error => console.log(error.name));",
        ACK = super::http::ACK
    );
    let mut running = Running::start(fetching(&source, Some(host.clone())));
    let (reply, told) = host.only();
    let mut body = reply.head(head(200));
    assert_eq!(running.settled(), Vec::<String>::new());
    running.press();
    assert_eq!(running.settled(), ["AbortError"]);
    assert_eq!(told.cancels(), 1);
    let leases = Arc::new(AtomicUsize::new(0));
    body.part(last(b"late"), Box::new(Lease(leases.clone())));
    assert_eq!(leases.load(Ordering::SeqCst), 1);
    assert_eq!(running.settled(), Vec::<String>::new());
    running.stop();
    assert_eq!(told.cancels(), 1);
}

/// A promise resolved with an object reads its `then`, so one on `Object.prototype` would be
/// called with what the prelude gets, `read` included.
#[test]
fn a_then_on_the_object_prototype_never_sees_what_native_gives_the_prelude() {
    let host = Arc::new(ByHand::default());
    let mut running = Running::start(fetching(
        "Object.defineProperty(Object.prototype, 'then', {configurable: true, get() {
             if ('read' in this || 'end' in this) console.log('seen');
             return undefined;
         }});
         fetch(target).then(async response => console.log(await response.text()));",
        Some(host.clone()),
    ));
    let (reply, _) = host.only();
    let mut body = reply.head(head(200));
    assert_eq!(running.settled(), Vec::<String>::new());
    body.part(last(b"body"), Box::new(()));
    assert_eq!(running.settled(), ["body"]);
    running.stop();
}

#[test]
fn a_body_not_yet_ended_counts_as_in_flight_until_it_ends_or_is_let_go_of() {
    let host = Arc::new(ByHand::default());
    let source = format!(
        "{ACK}
         const held = [];
         const open = () => {{
             try {{ send(parts())[1].then(response => {{ held.push(response); }}); return 'sent'; }}
             catch (error) {{ return error.code; }}
         }};
         for (let i = 0; i < {MAX_IN_FLIGHT}; i++) open();
         const steps = [
             () => console.log(held.length, open()),
             // Its body has ended, so one more fits, and only one.
             () => console.log(open(), open()),
             () => {{ held.pop(); console.log(open(), open()); }},
         ];
         __dekto.listen({{event() {{ steps.shift()(); }}, fatal() {{}}}});",
        ACK = super::http::ACK
    );
    let mut running = Running::start(exposed(&source, Some(host.clone())));
    let mut bodies: Vec<HttpBody> = host
        .sent()
        .into_iter()
        .map(|(reply, _)| reply.head(head(200)))
        .collect();
    assert_eq!(running.settled(), Vec::<String>::new());
    running.press();
    assert_eq!(running.settled(), [format!("{MAX_IN_FLIGHT} busy")]);
    bodies[0].part(last(b""), Box::new(()));
    assert_eq!(running.settled(), Vec::<String>::new());
    for _ in 0..2 {
        running.press();
        assert_eq!(running.settled(), ["sent busy"]);
    }
    running.stop();
}

/// The client has sent them by then.
#[test]
fn a_request_bodys_bytes_are_given_back_when_the_head_comes() {
    let host = Arc::new(ByHand::default());
    assert_eq!(MAX_REQUEST_BYTES_IN_FLIGHT, 2 * MAX_REQUEST_BODY_BYTES);
    let source = format!(
        "globalThis.held = [];
         const post = () => {{
             try {{
                 send(parts({{method: 'POST', body: new Uint8Array({MAX_REQUEST_BODY_BYTES})}}))[1]
                     .then(response => {{ held.push(response); console.log(post(), post()); }});
                 return 'sent';
             }} catch (error) {{ return error.code; }}
         }};
         console.log(post(), post(), post());"
    );
    let mut running = Running::start(exposed(&source, Some(host.clone())));
    assert_eq!(running.settled(), ["sent sent busy"]);
    let mut sent = host.sent();
    let _body = sent.remove(0).0.head(head(200));
    assert_eq!(running.settled(), ["sent busy"]);
    running.stop();
}

/// A host whose one response has a next part ready whenever it is asked.
#[derive(Default)]
struct Flowing(Arc<Mutex<Option<HttpBody>>>);

struct FlowingTicket(Arc<Mutex<Option<HttpBody>>>);

impl HttpHost for Flowing {
    fn submit(&self, _: HttpRequest, reply: HttpReply) -> Result<Box<dyn HttpTicket>, HttpBusy> {
        *self.0.lock().unwrap() = Some(reply.head(head(200)));
        Ok(Box::new(FlowingTicket(self.0.clone())))
    }
}

impl HttpTicket for FlowingTicket {
    fn cancel(&self) {}

    fn read(&self, _: BodyDemand) {
        let mut body = self.0.lock().unwrap();
        body.as_mut().unwrap().part(more(b"x"), Box::new(()));
    }
}

/// Neither waits for the other to run dry: the body never does, and the events are all there
/// before the first part.
#[test]
fn a_body_that_always_has_a_part_and_a_queue_of_events_take_turns() {
    const EVENTS: usize = 5;
    let source = format!(
        "{ACK}
         let presses = 0;
         let parts_read = 0;
         __dekto.listen({{event() {{ presses++; console.log('press'); }}, fatal() {{}}}});
         send(parts())[1].then(response => {{
             const loop = () => response.read(false).then(() => {{
                 console.log('part');
                 // Ends also if no event ever gets its turn.
                 if (presses < {EVENTS} && ++parts_read < 100) return loop();
             }});
             return loop();
         }});",
        ACK = super::http::ACK
    );
    let (mut running, release) = Running::holding(
        exposed(&source, Some(Arc::new(Flowing::default()))),
        |output| matches!(output, Output::Ready),
    );
    for _ in 0..EVENTS {
        running.press();
    }
    release.send(()).unwrap();
    let lines = running.settled();
    // The first turn is the head's.
    let mut expected = vec!["press"];
    for _ in 1..EVENTS {
        expected.extend(["part", "press"]);
    }
    expected.push("part");
    assert_eq!(lines, expected);
    running.stop();
}

#[test]
fn a_session_that_ends_in_mid_body_cancels_it_and_drops_what_comes_late() {
    let (running, mut body, told) = opened("ask(response, false);");
    running.quiet();
    let leases = Arc::new(AtomicUsize::new(0));
    body.part(more(b"one"), Box::new(Lease(leases.clone())));
    running.stop();
    assert_eq!(told.cancels(), 1);
    assert_eq!(leases.load(Ordering::SeqCst), 1);
    body.part(last(b"two"), Box::new(Lease(leases.clone())));
    assert_eq!(leases.load(Ordering::SeqCst), 2);
}

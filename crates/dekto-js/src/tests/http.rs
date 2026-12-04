//! The request primitive app `fetch` is built on, through a fake HTTP host: admission,
//! decoding hostile requests, the caps, replies, cancellation and the end of a session.
use std::sync::atomic::AtomicUsize;

use super::*;
use crate::http::tests::{Lease, response};
use crate::module::tests::{Keeping as KeepingModules, Listing};
use crate::{HttpBusy, HttpHost, HttpReply, HttpTicket, NativeHttp};
use dekto_core::http::{
    Header, HeaderList, HeaderName, HeaderValue, HttpError, HttpRequest, HttpResponse, HttpStatus,
    HttpUrl, MAX_IN_FLIGHT, MAX_METHOD_BYTES, MAX_REQUEST_BODY_BYTES, MAX_REQUEST_BYTES_IN_FLIGHT,
    MAX_REQUEST_HEADER_BYTES, MAX_REQUEST_HEADERS, MAX_URL_BYTES, RedirectMode, ResponseBody,
};
use dekto_module::Module;

const ACK: &str = "__dekto.acknowledge({version:__dekto.startup.version});";

/// The primitive, and `parts(extra)`: a valid GET with `extra`'s members laid over it.
const PRIMITIVE: &str = "
    const {send, cancel} = __dektoHttpTest;
    const parts = (extra = {}) => Object.assign(
        {url: 'https://example.test/', method: 'GET', headers: [], body: null, redirect: 'follow'},
        extra);
";

/// One request the fake host kept: what JS sent, its reply, and how often its ticket was
/// cancelled.
struct Submitted {
    request: HttpRequest,
    reply: HttpReply,
    cancels: Arc<AtomicUsize>,
}

/// A host that keeps every request until the test completes it, after refusing the first
/// `refuse` requests `busy`.
#[derive(Default)]
struct Keeping {
    submitted: Mutex<Vec<Submitted>>,
    refuse: AtomicUsize,
}

impl Keeping {
    fn take(&self) -> Vec<Submitted> {
        std::mem::take(&mut *self.submitted.lock().unwrap())
    }

    fn count(&self) -> usize {
        self.submitted.lock().unwrap().len()
    }
}

struct Ticket(Arc<AtomicUsize>);

impl HttpTicket for Ticket {
    fn cancel(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

impl HttpHost for Keeping {
    fn submit(
        &self,
        request: HttpRequest,
        reply: HttpReply,
    ) -> Result<Box<dyn HttpTicket>, HttpBusy> {
        let refused = self
            .refuse
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                left.checked_sub(1)
            });
        if refused.is_ok() {
            return Err(HttpBusy(reply));
        }
        let cancels = Arc::new(AtomicUsize::new(0));
        self.submitted.lock().unwrap().push(Submitted {
            request,
            reply,
            cancels: cancels.clone(),
        });
        Ok(Box::new(Ticket(cancels)))
    }
}

/// A host that completes every request at once, on the JS thread, with a 200 whose body
/// is the request's body, holding a lease counted in `leases`.
#[derive(Default)]
struct Immediate {
    leases: Arc<AtomicUsize>,
    cancels: Arc<AtomicUsize>,
}

impl HttpHost for Immediate {
    fn submit(
        &self,
        request: HttpRequest,
        reply: HttpReply,
    ) -> Result<Box<dyn HttpTicket>, HttpBusy> {
        let body = request.body().map_or(&[][..], |body| body.as_bytes());
        reply.complete(
            Ok(response(200, body)),
            Box::new(Lease(self.leases.clone())),
        );
        Ok(Box::new(Ticket(self.cancels.clone())))
    }
}

fn with_host(source: &str, host: Option<Arc<dyn HttpHost>>) -> Options {
    Options {
        http: NativeHttp::exposed(host),
        ..options(&format!("{PRIMITIVE}{source}"))
    }
}

/// Runs `source` with a host that keeps every request, and returns what it logged and
/// what was submitted.
fn kept(source: &str) -> (Vec<String>, Vec<Submitted>) {
    let host = Arc::new(Keeping::default());
    let outputs = evaluate_options(with_host(source, Some(host.clone()))).unwrap();
    let lines = console_text(&outputs)
        .into_iter()
        .map(str::to_owned)
        .collect();
    (lines, host.take())
}

/// Logs the code of each refused `send(request)`, for each JS expression in `requests`,
/// or "admitted".
fn codes(requests: &[&str]) -> String {
    requests
        .iter()
        .map(|request| {
            format!(
                "try {{ send({request}); console.log('admitted'); }}
                 catch (error) {{ console.log(error.code); }}"
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Spawns `source` with `host` keeping its requests, and waits until the bundle has run.
fn start(source: &str, host: &Arc<Keeping>) -> Running {
    Running::start(with_host(source, Some(host.clone())))
}

#[test]
fn the_primitive_is_neither_on_dekto_nor_global_unless_a_test_exposes_it() {
    let names = "console.log(typeof __dektoHttpTest,
        Object.getOwnPropertyNames(globalThis).filter(name => name !== '__dektoHttpTest')
            .sort().join(),
        Reflect.ownKeys(__dekto).map(String).sort().join());";
    let ordinary = console_text(&evaluate(names).unwrap())
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let exposed = console_text(&evaluate_options(with_host(names, None)).unwrap())
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    assert!(ordinary[0].starts_with("undefined "), "{}", ordinary[0]);
    assert!(exposed[0].starts_with("object "), "{}", exposed[0]);
    assert_eq!(
        ordinary[0].strip_prefix("undefined "),
        exposed[0].strip_prefix("object ")
    );
}

#[test]
fn without_a_host_every_request_is_unavailable_and_nothing_is_read() {
    let outputs = evaluate_options(with_host(
        "try { send({get url() { console.log('read'); return ''; }}); }
         catch (error) {
             console.log(error.code, error instanceof Error, error.message,
                 Object.keys(error).join());
         }",
        None,
    ))
    .unwrap();
    assert_eq!(
        console_text(&outputs),
        ["unavailable true networking is unavailable message,code"]
    );
}

#[test]
fn a_request_is_admitted_before_acknowledgement_and_decoded_exactly() {
    let (lines, submitted) = kept(&format!(
        r"
        const result = send({{
            url: 'https://example.test/path?q', method: 'post',
            headers: ['X-Trace', ' \t one \t ', 'Content-Length', '9', 'latin', 'éÿ'],
            body: new Uint8Array([1, 2, 3, 4]).subarray(1, 3), redirect: 'manual'}});
        console.log(Array.isArray(result), result.length, result[0], result[1] instanceof Promise);
        try {{ __dekto.commit({{version: 0, ops: []}}); }} catch (error) {{ console.log('commit refused'); }}
        {ACK}
        console.log('acknowledged');
        const [second] = send(parts({{body: new Uint8Array(0).buffer, method: 'PATCH'}}));
        console.log(second);
        "
    ));
    assert_eq!(
        lines,
        ["true 2 1 true", "commit refused", "acknowledged", "2"]
    );
    let [first, second] = &submitted[..] else {
        panic!("two requests were submitted");
    };
    let request = &first.request;
    assert_eq!(request.method().as_str(), "POST");
    assert_eq!(request.url().as_str(), "https://example.test/path?q");
    let headers: Vec<(&str, &[u8])> = request
        .headers()
        .iter()
        .map(|header| (header.name.as_str(), header.value.as_bytes()))
        .collect();
    assert_eq!(
        headers,
        [("x-trace", &b"one"[..]), ("latin", &[0xe9, 0xff][..])]
    );
    assert_eq!(request.body().unwrap().as_bytes(), [2, 3]);
    assert_eq!(request.redirect(), RedirectMode::Manual);
    assert_eq!(second.request.method().as_str(), "PATCH");
    assert_eq!(second.request.body().unwrap().as_bytes(), [0_u8; 0]);
    assert_eq!(second.request.redirect(), RedirectMode::Follow);
}

#[test]
fn hostile_requests_are_invalid_arguments_and_no_proxy_trap_runs() {
    let requests = [
        "'https://example.test/'",
        "7",
        "null",
        "undefined",
        "[]",
        "() => {}",
        "new Proxy(parts(), {get() { console.log('trap'); }, ownKeys() { console.log('trap'); return []; }})",
        "parts({extra: 1})",
        "(({body, ...rest}) => rest)(parts())",
        "Object.assign(parts(), {[Symbol('extra')]: 1})",
        "Object.defineProperty(parts(), 'hidden', {value: 1})",
        "Object.setPrototypeOf({}, parts())",
        "parts({url: 7})",
        "parts({url: ''})",
        "parts({url: '\\ud800'})",
        "parts({method: 'CONNECT'})",
        "parts({method: 'trace'})",
        "parts({method: 'GE T'})",
        "parts({method: ''})",
        "parts({headers: {}})",
        "parts({headers: 'a: b'})",
        "parts({headers: new Proxy([], {get() { console.log('trap'); }})})",
        "parts({headers: ['a']})",
        "parts({headers: ['a', 'b', 'c']})",
        "parts({headers: [['a', 'b']]})",
        "parts({headers: [7, 'b']})",
        "parts({headers: ['a b', 'c']})",
        "parts({headers: ['', 'c']})",
        "parts({headers: ['a', 'line\\nbreak']})",
        "parts({headers: ['a', 'nul\\u0000']})",
        "parts({headers: ['a', 'bell\\u0007']})",
        "parts({headers: ['a', '\\u0100']})",
        "parts({headers: ['a', '\\ud83d\\ude00']})",
        "parts({headers: ['a', '\\ud800']})",
        "parts({headers: ['a', 7]})",
        "parts({headers: [, 'b']})",
        "parts({method: 'POST', body: undefined})",
        "parts({method: 'POST', body: 'text'})",
        "parts({method: 'POST', body: [1, 2]})",
        "parts({method: 'POST', body: {}})",
        "parts({method: 'POST', body: new Uint16Array(2)})",
        "parts({method: 'POST', body: new Uint8ClampedArray(2)})",
        "parts({method: 'POST', body: new DataView(new ArrayBuffer(2))})",
        "parts({method: 'POST', body: new Proxy(new Uint8Array(2), {})})",
        "parts({method: 'POST', body: (() => { const buffer = new ArrayBuffer(2); buffer.transfer(); return buffer; })()})",
        "parts({method: 'POST', body: (() => { const buffer = new ArrayBuffer(2); const view = new Uint8Array(buffer); buffer.transfer(); return view; })()})",
        "parts({body: new Uint8Array(1)})",
        "parts({method: 'HEAD', body: new ArrayBuffer(0)})",
        "parts({redirect: 'Follow'})",
        "parts({redirect: 'x'.repeat(100000)})",
        "parts({redirect: 7})",
    ];
    let (lines, submitted) = kept(&codes(&requests));
    assert_eq!(lines.len(), requests.len());
    for (line, request) in lines.iter().zip(requests) {
        assert_eq!(line, "invalid_argument", "{request}");
    }
    assert!(submitted.is_empty());
}

#[test]
fn getters_run_once_in_order_cannot_reenter_and_a_throwing_one_is_recoverable() {
    let (lines, submitted) = kept(
        r"
        const request = {
            get url() {
                console.log('url');
                try { send(parts()); } catch (error) { console.log('inner', error.code); }
                return 'https://example.test/';
            },
            get method() { console.log('method'); return 'GET'; },
            get headers() { console.log('headers'); return []; },
            get body() { console.log('body'); return null; },
            get redirect() { console.log('redirect'); return 'follow'; },
        };
        console.log('token', send(request)[0]);
        const throwing = Object.defineProperty(parts(), 'method',
            {get() { throw new Error('boom'); }, enumerable: true, configurable: true});
        try { send(throwing); } catch (error) { console.log(error.code, error.message); }
        console.log('token', send(parts())[0]);
        ",
    );
    assert_eq!(
        lines,
        [
            "url",
            "inner reentrant",
            "method",
            "headers",
            "body",
            "redirect",
            "token 1",
            "invalid_argument the request is invalid",
            "token 2",
        ]
    );
    assert_eq!(submitted.len(), 2);
}

#[test]
fn the_url_method_and_header_caps_admit_their_limit_and_refuse_one_past_it() {
    let url = |bytes: usize| format!("'https://e.test/' + 'a'.repeat({bytes} - 15)");
    let pairs =
        |count: usize| format!("Array.from({{length: {count}}}, (_, i) => ['h' + i, 'v']).flat()");
    // One name byte: the value may take the rest of the header bytes.
    let latin_value = |bytes: usize| format!("['a', '\\u00e9'.repeat({bytes} - 1)]");
    let requests = [
        format!("parts({{url: {}}})", url(MAX_URL_BYTES)),
        format!("parts({{url: {}}})", url(MAX_URL_BYTES + 1)),
        // Within the cap in code units, past it in UTF-8 bytes.
        format!(
            "parts({{url: 'https://e.test/' + '\\u4e00'.repeat({})}})",
            MAX_URL_BYTES / 3
        ),
        format!("parts({{method: 'X'.repeat({MAX_METHOD_BYTES})}})"),
        format!("parts({{method: 'X'.repeat({})}})", MAX_METHOD_BYTES + 1),
        format!("parts({{headers: {}}})", pairs(MAX_REQUEST_HEADERS)),
        format!("parts({{headers: {}}})", pairs(MAX_REQUEST_HEADERS + 1)),
        format!(
            "parts({{headers: {}}})",
            latin_value(MAX_REQUEST_HEADER_BYTES)
        ),
        format!(
            "parts({{headers: {}}})",
            latin_value(MAX_REQUEST_HEADER_BYTES + 1)
        ),
        format!(
            "parts({{headers: ['a', 'b', 'c', 'v'.repeat({})]}})",
            MAX_REQUEST_HEADER_BYTES - 3
        ),
        format!(
            "parts({{headers: ['a', 'b', 'c', 'v'.repeat({})]}})",
            MAX_REQUEST_HEADER_BYTES - 2
        ),
        format!(
            "parts({{headers: ['a', 'v'.repeat({})]}})",
            MAX_REQUEST_HEADER_BYTES + 1
        ),
        format!(
            "parts({{method: 'POST', body: new Uint8Array({})}})",
            MAX_REQUEST_BODY_BYTES + 1
        ),
        format!(
            "parts({{method: 'POST', body: new ArrayBuffer({})}})",
            MAX_REQUEST_BODY_BYTES + 1
        ),
    ];
    let requests: Vec<&str> = requests.iter().map(String::as_str).collect();
    let (lines, submitted) = kept(&codes(&requests));
    assert_eq!(
        lines,
        [
            "admitted",
            "too_large",
            "too_large",
            "admitted",
            "too_large",
            "admitted",
            "too_large",
            "admitted",
            "too_large",
            "admitted",
            "too_large",
            "too_large",
            "too_large",
            "too_large",
        ]
    );
    let sizes: Vec<(usize, usize)> = submitted
        .iter()
        .map(|kept| {
            (
                kept.request.url().as_str().len(),
                kept.request.headers().len(),
            )
        })
        .collect();
    assert_eq!(
        sizes,
        [
            (MAX_URL_BYTES, 0),
            (21, 0),
            (21, MAX_REQUEST_HEADERS),
            (21, 1),
            (21, 2)
        ]
    );
}

#[test]
fn at_most_max_in_flight_requests_and_settling_or_cancelling_one_admits_another() {
    let host = Arc::new(Keeping::default());
    let mut running = start(
        &format!(
            r"
            const tokens = [];
            for (let i = 0; i < {MAX_IN_FLIGHT}; i++) {{
                const [token, promise] = send(parts());
                tokens.push(token);
                promise.then(() => {{
                    console.log('settled');
                    send(parts()); console.log('admitted after settling');
                }});
            }}
            try {{ send({{get url() {{ console.log('read'); return ''; }}}}); }}
            catch (error) {{ console.log(tokens.length, error.code); }}
            console.log(cancel(tokens[5]));
            send(parts()); console.log('admitted after cancelling');
            try {{ send(parts()); }} catch (error) {{ console.log(error.code); }}
            "
        ),
        &host,
    );
    assert_eq!(MAX_IN_FLIGHT, 256);
    assert_eq!(
        running.settled(),
        ["256 busy", "true", "admitted after cancelling", "busy"]
    );
    let mut submitted = host.take();
    assert_eq!(submitted.len(), 257);
    assert_eq!(submitted[5].cancels.load(Ordering::SeqCst), 1);
    submitted
        .remove(0)
        .reply
        .complete(Ok(response(200, b"")), Box::new(()));
    assert_eq!(running.settled(), ["settled", "admitted after settling"]);
    assert_eq!(host.count(), 1);
    running.stop();
}

#[test]
fn request_bodies_in_flight_may_reach_their_cap_and_releasing_one_admits_another() {
    let host = Arc::new(Keeping::default());
    let half = MAX_REQUEST_BYTES_IN_FLIGHT / 2;
    assert_eq!(half, MAX_REQUEST_BODY_BYTES);
    let mut running = start(
        &format!(
            r"
            const big = () => parts({{method: 'POST', body: new Uint8Array({half})}});
            const one = () => parts({{method: 'POST', body: new Uint8Array(1)}});
            const [first] = send(big());
            const [, second] = send(big());
            second.then(() => {{
                try {{ send(one()); console.log('admitted after settling'); }}
                catch (error) {{ console.log(error.code); }}
            }});
            try {{ send(one()); }} catch (error) {{ console.log('over', error.code); }}
            send(parts({{method: 'POST', body: new ArrayBuffer(0)}}));
            console.log('empty admitted at the cap');
            cancel(first);
            send(one()); console.log('admitted after cancelling');
            try {{ send(big()); }} catch (error) {{ console.log('again', error.code); }}
            "
        ),
        &host,
    );
    assert_eq!(
        running.settled(),
        [
            "over busy",
            "empty admitted at the cap",
            "admitted after cancelling",
            "again busy"
        ]
    );
    let submitted = host.take();
    let bodies: Vec<usize> = submitted
        .iter()
        .map(|kept| kept.request.body().unwrap().as_bytes().len())
        .collect();
    assert_eq!(bodies, [half, half, 0, 1]);
    let mut submitted = submitted.into_iter();
    let first = submitted.next().unwrap();
    assert_eq!(first.cancels.load(Ordering::SeqCst), 1);
    // The cancelled request's reply is dropped; the second's completion frees its bytes
    // once JS takes it.
    first.reply.complete(Ok(response(200, b"")), Box::new(()));
    let second = submitted.next().unwrap();
    second.reply.complete(Ok(response(200, b"")), Box::new(()));
    assert_eq!(running.settled(), ["admitted after settling"]);
    running.stop();
}

#[test]
fn a_busy_host_refuses_busy_and_the_request_is_forgotten() {
    let host = Arc::new(Keeping::default());
    host.refuse.store(1, Ordering::SeqCst);
    let mut running = start(
        r"
        try { send(parts()); } catch (error) { console.log(error.code); }
        const [token, promise] = send(parts());
        promise.then(() => console.log('settled', token));
        ",
        &host,
    );
    assert_eq!(running.settled(), ["busy"]);
    let submitted = host.take();
    assert_eq!(submitted.len(), 1);
    for kept in submitted {
        kept.reply.complete(Ok(response(200, b"")), Box::new(()));
    }
    // The refused request's reply was disarmed: only the admitted one settles.
    assert_eq!(running.settled(), ["settled 2"]);
    running.stop();
}

fn latin_response() -> HttpResponse {
    let mut headers = HeaderList::new();
    for (name, value) in [
        ("content-type", &b"text/plain"[..]),
        ("x-latin", &[0xe9, 0x41]),
    ] {
        headers
            .push(Header {
                name: HeaderName::new(name).unwrap(),
                value: HeaderValue::new(value).unwrap(),
            })
            .unwrap();
    }
    HttpResponse {
        status: HttpStatus::new(404).unwrap(),
        headers,
        url: HttpUrl::new("https://example.test/final".into()).unwrap(),
        redirected: true,
        body: ResponseBody::new(vec![0, 1, 255]).unwrap(),
    }
}

#[test]
fn a_response_reaches_js_as_own_data_and_its_lease_is_released_after_the_copy() {
    let host = Arc::new(Keeping::default());
    let mut running = start(
        r"
        const settled = [];
        for (let i = 0; i < 2; i++) {
            send(parts())[1].then(response => {
                settled.push(response.body);
                console.log(Object.keys(response).join(), response.status, response.url,
                    response.redirected);
                console.log(JSON.stringify(response.headers), response.headers[3].charCodeAt(0));
                console.log(response.body instanceof ArrayBuffer,
                    Array.from(new Uint8Array(response.body)).join());
                if (settled.length === 2) console.log(settled[0] !== settled[1]);
            });
        }
        ",
        &host,
    );
    let leases = Arc::new(AtomicUsize::new(0));
    for submitted in host.take() {
        submitted
            .reply
            .complete(Ok(latin_response()), Box::new(Lease(leases.clone())));
    }
    let line = [
        "status,url,redirected,headers,body 404 https://example.test/final true",
        r#"["content-type","text/plain","x-latin","éA"] 233"#,
        "true 0,1,255",
    ];
    let mut expected: Vec<&str> = line.iter().chain(&line).copied().collect();
    expected.push("true");
    assert_eq!(running.settled(), expected);
    assert_eq!(leases.load(Ordering::SeqCst), 2);
    running.stop();
}

#[test]
fn a_failure_rejects_with_its_code_and_a_lost_reply_rejects_crashed() {
    let host = Arc::new(Keeping::default());
    let mut running = start(
        r"
        for (let i = 0; i < 2; i++) {
            send(parts())[1].catch(error => console.log(error.code, error.message,
                error instanceof Error, Object.keys(error).join()));
        }
        ",
        &host,
    );
    let mut submitted = host.take().into_iter();
    submitted
        .next()
        .unwrap()
        .reply
        .complete(Err(HttpError::Timeout), Box::new(()));
    assert_eq!(
        running.settled(),
        ["timeout the request timed out true message,code"]
    );
    drop(submitted);
    assert_eq!(
        running.settled(),
        ["crashed the network client failed true message,code"]
    );
    running.stop();
}

#[test]
fn replies_settle_in_completion_order() {
    let host = Arc::new(Keeping::default());
    let mut running = start(
        "for (const name of ['a', 'b', 'c']) send(parts())[1].then(() => console.log(name));",
        &host,
    );
    let mut submitted = host.take();
    for index in [2, 0, 0] {
        submitted
            .remove(index)
            .reply
            .complete(Ok(response(200, b"")), Box::new(()));
    }
    assert_eq!(running.settled(), ["c", "a", "b"]);
    running.stop();
}

const FILES: Listing = Listing {
    name: "files",
    version: 1,
    functions: &["read"],
};

#[test]
fn completions_take_one_native_turn_each_after_module_replies_and_before_events() {
    let http = Arc::new(Keeping::default());
    let modules = Arc::new(KeepingModules::default());
    let source = format!(
        r"
        {ACK}
        __dekto.listen({{event(event) {{ console.log(event.kind); }}, fatal() {{}}}});
        const read = name => __dekto.module({{module: 'files', function: 'read', arguments: [name]}})
            .then(() => console.log(name));
        read('module 1'); read('module 2');
        send(parts())[1].then(() => console.log('http 1'));
        send(parts())[1].then(() => console.log('http 2'));
        "
    );
    let options = Options {
        modules: NativeModules::new([(
            &FILES as &dyn Module,
            modules.clone() as Arc<dyn ModuleHost>,
        )])
        .unwrap(),
        ..with_host(&source, Some(http.clone()))
    };
    // Held as it reports ready, before its first native turn.
    let (mut running, release) =
        Running::holding(options, |output| matches!(output, Output::Ready));
    for call in std::mem::take(&mut *modules.0.lock().unwrap()) {
        call.into_parts()
            .reply
            .complete(Ok(dekto_module::Value::Null));
    }
    for submitted in http.take() {
        submitted
            .reply
            .complete(Ok(response(200, b"")), Box::new(()));
    }
    running
        .handle
        .event(Event {
            node: dekto_core::NodeId::new(1).unwrap(),
            kind: dekto_core::EventKind::Press,
        })
        .unwrap();
    release.send(()).unwrap();
    assert_eq!(
        running.settled(),
        ["module 1", "http 1", "press", "module 2", "http 2"]
    );
    running.stop();
}

#[test]
fn cancelling_before_the_reply_forgets_the_request_and_drops_its_late_completion() {
    let host = Arc::new(Keeping::default());
    let mut running = start(
        r"
        const [token, promise] = send(parts());
        promise.then(() => console.log('settled'), () => console.log('rejected'));
        console.log(cancel(token), cancel(token));
        console.log([undefined, null, 'x', '1', NaN, 1.5, -1, 0, 2, 2 ** 53, {}, [token]]
            .map(cancel).join());
        ",
        &host,
    );
    assert_eq!(
        running.settled(),
        [
            "true false",
            "false,false,false,false,false,false,false,false,false,false,false,false"
        ]
    );
    let submitted = host.take().pop().unwrap();
    assert_eq!(submitted.cancels.load(Ordering::SeqCst), 1);
    let leases = Arc::new(AtomicUsize::new(0));
    submitted
        .reply
        .complete(Ok(response(200, b"")), Box::new(Lease(leases.clone())));
    assert_eq!(leases.load(Ordering::SeqCst), 1);
    assert_eq!(running.settled(), Vec::<String>::new());
    running.stop();
}

#[test]
fn cancelling_after_the_reply_arrived_drops_the_waiting_completion_and_its_lease() {
    let host = Arc::new(Immediate::default());
    let mut running = Running::start(with_host(
        r"
        const [token, promise] = send(parts());
        promise.then(() => console.log('settled'));
        console.log(cancel(token));
        const [taken, delivered] = send(parts());
        delivered.then(() => console.log('settled', cancel(taken)));
        ",
        Some(host.clone()),
    ));
    assert_eq!(running.settled(), ["true", "settled false"]);
    assert_eq!(host.leases.load(Ordering::SeqCst), 2);
    assert_eq!(host.cancels.load(Ordering::SeqCst), 1);
    running.stop();
}

#[test]
fn a_session_that_stops_cancels_every_request_refuses_more_and_drops_late_replies() {
    let host = Arc::new(Keeping::default());
    let (running, release) = Running::holding(
        with_host(
            &format!(
                r"
                {ACK}
                for (let i = 0; i < 3; i++) send(parts())[1].then(() => console.log('settled'));
                try {{ __dekto.commit({{version: 0, ops: 7}}); }} catch (_) {{}}
                try {{ send(parts()); }} catch (error) {{ console.log(error.code); }}
                "
            ),
            Some(host.clone()),
        ),
        |output| matches!(output, Output::Ready),
    );
    // Held as it reports ready, before the run ends: the stop itself cancelled every
    // request.
    let submitted = host.take();
    let cancels: Vec<usize> = submitted
        .iter()
        .map(|kept| kept.cancels.load(Ordering::SeqCst))
        .collect();
    assert_eq!(cancels, [1, 1, 1]);
    drop(release);
    let leases = Arc::new(AtomicUsize::new(0));
    for kept in submitted {
        kept.reply
            .complete(Ok(response(200, b"")), Box::new(Lease(leases.clone())));
    }
    assert_eq!(leases.load(Ordering::SeqCst), 3);
    let mut lines = running.evaluated;
    loop {
        match running.outputs.recv().unwrap() {
            Output::Console { text, .. } => lines.push(text),
            Output::Stopped(_) => break,
            _ => {}
        }
    }
    assert_eq!(lines, ["stopped"]);
    running.handle.join().unwrap();
}

#[test]
fn shutting_down_cancels_every_request_and_a_late_reply_is_dropped() {
    let host = Arc::new(Keeping::default());
    let mut running = start("for (let i = 0; i < 2; i++) send(parts());", &host);
    assert_eq!(running.settled(), Vec::<String>::new());
    running.stop();
    let submitted = host.take();
    let leases = Arc::new(AtomicUsize::new(0));
    for kept in submitted {
        assert_eq!(kept.cancels.load(Ordering::SeqCst), 1);
        kept.reply
            .complete(Ok(response(200, b"")), Box::new(Lease(leases.clone())));
    }
    assert_eq!(leases.load(Ordering::SeqCst), 2);
}

#[test]
fn a_completion_wakes_parked_js_without_any_other_message() {
    let host = Arc::new(Keeping::default());
    let mut running = start(
        "send(parts())[1].then(response => console.log('woken', response.status));",
        &host,
    );
    // Parked and quiescent: only the completion's own wake can make it run again.
    assert_eq!(running.settled(), Vec::<String>::new());
    let kept = host.take().pop().unwrap();
    kept.reply.complete(Ok(response(204, b"")), Box::new(()));
    // A hang detector only: the completion's wake is what ends the wait.
    let line = loop {
        if let Output::Console { text, .. } = running
            .outputs
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
        {
            break text;
        }
    };
    assert_eq!(line, "woken 204");
    running.stop();
}

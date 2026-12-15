//! One request, hop by hop. ureq follows no redirect, so every 3xx comes back here, where
//! the Fetch standard's redirect rules apply: the redirect mode, the policy on each target,
//! at most [`MAX_REDIRECTS`] hops, the method rule of [`redirect_method`], the request-body
//! headers dropped with the body, and the credentials dropped on a cross-origin hop. The
//! final response is handed over at its head, with the body still to read (NET-STREAM).

use std::time::{Duration, Instant};

use dekto_core::http::{
    HeadBody, Header, HeaderList, HeaderName, HeaderValue, HttpError, HttpHead, HttpRequest,
    HttpStatus, HttpUrl, MAX_REDIRECTS, Method, RedirectMethod, RedirectMode, RequestBody,
    redirect_method,
};
use ureq::http::HeaderMap;
use ureq::http::header::{CONTENT_LENGTH, LOCATION, TRANSFER_ENCODING};
use url::Url;

use crate::body::{self, BodyReader, Limits};
use crate::classify::classify;
use crate::transport::{Deadline, Phase};
use crate::{Agent, Cancel, policy};

/// Headers that describe a request body and go with it when a redirect turns the request
/// into a GET (the Fetch standard's request-body-header names).
const BODY_HEADERS: [&str; 4] = [
    "content-encoding",
    "content-language",
    "content-location",
    "content-type",
];

/// Headers that carry credentials, dropped when a redirect leaves the origin. The Fetch
/// standard drops `authorization`; `cookie` and `proxy-authorization` go too because an app
/// sets them itself here, with no cookie jar to scope them.
const CREDENTIAL_HEADERS: [&str; 3] = ["authorization", "cookie", "proxy-authorization"];

/// The time left before `deadline`, a request's whole-time bound counted from its start.
///
/// # Errors
/// `Timeout` once none is left.
pub(crate) fn remaining(deadline: &Deadline) -> Result<Duration, HttpError> {
    deadline.remaining(Instant::now()).ok_or(HttpError::Timeout)
}

/// How much of an exchange ureq itself holds to what is left of the deadline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Bound {
    /// Everything up to the body's last byte, as one limit that can end a read in the middle
    /// of its wait. For a body that will never be a stream.
    Exchange,
    /// Each phase up to the head on its own, because ureq has no limit on just those phases
    /// together: the name lookup, the connect, sending the head, sending the body and
    /// receiving the head. The body is left to [`BodyReader`], which checks the deadline
    /// between reads until the body is a stream.
    Head,
}

/// A response whose head has arrived and whose body has not been read.
#[derive(Debug)]
pub struct OpenResponse<'cancel> {
    /// The final response's head, after redirects.
    pub head: HttpHead,
    /// Its body, still on the connection. Under [`HeadBody::None`] it has already ended.
    pub body: BodyReader<'cancel>,
}

/// The final response as ureq holds it, with what the hops before it decided.
pub(crate) struct Final {
    pub(crate) response: ureq::http::Response<ureq::Body>,
    status: HttpStatus,
    url: Url,
    method: Method,
    redirected: bool,
}

/// What the next hop sends. It starts as the request and changes only as redirects say.
struct Hop<'request> {
    url: Url,
    method: Method,
    headers: Vec<Header>,
    body: Option<&'request RequestBody>,
}

/// Runs `request` to its final response's head and leaves the body to the caller.
///
/// # Errors
/// As [`Agent::open`].
pub(crate) fn open<'cancel>(
    agent: &Agent,
    request: &HttpRequest,
    cancel: &'cancel Cancel,
    deadline: Deadline,
    bound: Bound,
) -> Result<OpenResponse<'cancel>, HttpError> {
    let Final {
        response,
        status,
        url,
        method,
        redirected,
    } = follow(agent, request, cancel, &deadline, bound)?;
    let head = HttpHead {
        status,
        headers: headers(response.headers())?,
        url: HttpUrl::new(url.as_str().to_owned())?,
        redirected,
        body: head_body(&method, status, response.headers()),
    };
    if cancel.is_cancelled() {
        return Err(HttpError::Stopped);
    }
    let gzip = body::is_gzip(response.headers());
    let announced = response.body().content_length();
    let limits = Limits::new(cancel, deadline, agent.config.stream_idle_timeout());
    let body = BodyReader::new(response.into_body().into_reader(), gzip, announced, limits);
    Ok(OpenResponse { head, body })
}

/// Whether a body follows the head of a response to `method`, as ureq reads it: never for
/// HEAD, 204 and 304, whatever the headers say (a final 1xx is refused before this), and not
/// for an announced length of 0. When in doubt it follows, and turns out empty.
fn head_body(method: &Method, status: HttpStatus, headers: &HeaderMap) -> HeadBody {
    let mut lengths = headers.get_all(CONTENT_LENGTH).iter();
    let empty = !headers.contains_key(TRANSFER_ENCODING)
        && matches!((lengths.next(), lengths.next()), (Some(length), None) if length == "0");
    if empty || *method == Method::HEAD || matches!(status.get(), 204 | 304) {
        HeadBody::None
    } else {
        HeadBody::Follows
    }
}

/// Sends `request` and follows its redirects to the final response.
///
/// # Errors
/// As [`Agent::open`], but for a response head JS could not be given exactly.
pub(crate) fn follow(
    agent: &Agent,
    request: &HttpRequest,
    cancel: &Cancel,
    deadline: &Deadline,
    bound: Bound,
) -> Result<Final, HttpError> {
    let mut url = policy::parse(request.url())?;
    url.set_fragment(None);
    policy::check(&url)?;
    let mut hop = Hop {
        url,
        method: request.method().clone(),
        headers: request.headers().iter().cloned().collect(),
        body: request.body(),
    };
    let mut redirects = 0;
    loop {
        if cancel.is_cancelled() {
            return Err(HttpError::Stopped);
        }
        let response = send(agent, &hop, deadline, bound)?;
        let status = HttpStatus::new(response.status().as_u16())?;
        if status.get() == 101 {
            return Err(HttpError::Protocol);
        }
        let target = match (redirect_method(status, &hop.method), request.redirect()) {
            (None, _) | (Some(_), RedirectMode::Manual) => None,
            (Some(_), RedirectMode::Error) => return Err(HttpError::Redirect),
            (Some(rule), RedirectMode::Follow) => {
                location(response.headers(), &hop.url)?.map(|next| (rule, next))
            }
        };
        let Some((rule, next)) = target else {
            return Ok(Final {
                response,
                status,
                url: hop.url,
                method: hop.method,
                redirected: redirects > 0,
            });
        };
        if redirects == MAX_REDIRECTS {
            return Err(HttpError::Redirect);
        }
        redirects += 1;
        if next.origin() != hop.url.origin() {
            hop.headers
                .retain(|header| !CREDENTIAL_HEADERS.contains(&header.name.as_str()));
        }
        if rule == RedirectMethod::Get {
            hop.method = Method::GET;
            hop.body = None;
            hop.headers
                .retain(|header| !BODY_HEADERS.contains(&header.name.as_str()));
        }
        hop.url = next;
    }
}

/// The target of a redirect response from `base`, with response headers `headers`, checked
/// by the policy, or `None` when it has no `Location` (the response is then the result).
/// Crate-visible so a test can give it a `base` elsewhere than 127.0.0.1, where every test
/// server is.
///
/// # Errors
/// `Protocol` for more than one `Location` or one that does not parse against `base` (an
/// empty one is `base` itself, as in the Fetch standard);
/// `TooLarge` for a target over the URL limit; `Denied` for a target the policy refuses,
/// judged as a redirect from `base`.
pub(crate) fn location(headers: &HeaderMap, base: &Url) -> Result<Option<Url>, HttpError> {
    let mut values = headers.get_all(LOCATION).iter();
    let value = match (values.next(), values.next()) {
        (None, _) => return Ok(None),
        (Some(value), None) => value,
        (Some(_), Some(_)) => return Err(HttpError::Protocol),
    };
    let text = std::str::from_utf8(value.as_bytes()).map_err(|_| HttpError::Protocol)?;
    let mut next = base.join(text).map_err(|_| HttpError::Protocol)?;
    next.set_fragment(None);
    HttpUrl::check_len(next.as_str().len())?;
    policy::check_redirect(base, &next)?;
    Ok(Some(next))
}

/// Sends one hop and returns its response head with the body still unread.
fn send(
    agent: &Agent,
    hop: &Hop<'_>,
    deadline: &Deadline,
    bound: Bound,
) -> Result<ureq::http::Response<ureq::Body>, HttpError> {
    let remaining = remaining(deadline)?;
    let method = ureq::http::Method::from_bytes(hop.method.as_str().as_bytes())
        .map_err(|_| HttpError::InvalidArgument)?;
    let mut builder = ureq::http::Request::builder()
        .method(method)
        .uri(hop.url.as_str());
    for header in &hop.headers {
        builder = builder.header(header.name.as_str(), header.value.as_bytes());
    }
    let result = match (hop.body, &hop.method) {
        (Some(body), _) => run_with(agent, builder.body(body.as_bytes()), remaining, bound),
        // The Fetch standard sends `Content-Length: 0` for a POST or PUT with no body.
        (None, method) if *method == Method::POST || *method == Method::PUT => {
            run_with(agent, builder.body(&[][..]), remaining, bound)
        }
        (None, _) => run_with(agent, builder.body(()), remaining, bound),
    };
    result.map_err(|error| classify(&error, Phase::Exchange))
}

/// Runs a built request under the deadline's remaining time, applied as `bound` says.
fn run_with<Body: ureq::AsSendBody>(
    agent: &Agent,
    request: Result<ureq::http::Request<Body>, ureq::http::Error>,
    remaining: Duration,
    bound: Bound,
) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
    let config = agent.agent.configure_request(request?);
    let config = match bound {
        Bound::Exchange => config.timeout_global(Some(remaining)),
        Bound::Head => {
            let connect = agent.config.connect_timeout().min(remaining);
            config
                .timeout_resolve(Some(connect))
                .timeout_connect(Some(connect))
                .timeout_send_request(Some(remaining))
                .timeout_send_body(Some(remaining))
                .timeout_recv_response(Some(remaining))
        }
    };
    agent.agent.run(config.build())
}

/// The response's headers as dekto-core holds them.
///
/// # Errors
/// `Protocol` when a name or value breaks dekto-core's grammar or the list is over its
/// bounds: a head ureq accepted but JS could not be given exactly.
fn headers(map: &HeaderMap) -> Result<HeaderList, HttpError> {
    let mut list = HeaderList::new();
    for (name, value) in map {
        let header = Header {
            name: HeaderName::new(name.as_str()).map_err(|_| HttpError::Protocol)?,
            value: HeaderValue::new(value.as_bytes()).map_err(|_| HttpError::Protocol)?,
        };
        list.push(header).map_err(|_| HttpError::Protocol)?;
    }
    Ok(list)
}

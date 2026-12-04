//! One request, hop by hop. ureq follows no redirect, so every 3xx comes back here, where
//! the Fetch standard's redirect rules apply: the redirect mode, the policy on each target,
//! at most [`MAX_REDIRECTS`] hops, the method rule of [`redirect_method`], the request-body
//! headers dropped with the body, and the credentials dropped on a cross-origin hop.

use std::time::{Duration, Instant};

use dekto_core::http::{
    Header, HeaderList, HeaderName, HeaderValue, HttpError, HttpRequest, HttpResponse, HttpStatus,
    HttpUrl, MAX_REDIRECTS, Method, RedirectMethod, RedirectMode, RequestBody, ResponseBody,
    redirect_method,
};
use ureq::http::header::LOCATION;
use url::Url;

use crate::classify::{Phase, classify};
use crate::{Agent, Cancel, body, policy};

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

/// A request's whole-time bound, counted from its start. It never overflows: no instant is
/// computed from the limit.
pub(crate) struct Deadline {
    start: Instant,
    limit: Duration,
}

impl Deadline {
    /// A bound of `limit` from now.
    pub(crate) fn start(limit: Duration) -> Self {
        Self {
            start: Instant::now(),
            limit,
        }
    }

    /// The time left.
    ///
    /// # Errors
    /// `Timeout` once none is left.
    pub(crate) fn remaining(&self) -> Result<Duration, HttpError> {
        match self.limit.checked_sub(self.start.elapsed()) {
            Some(left) if !left.is_zero() => Ok(left),
            _ => Err(HttpError::Timeout),
        }
    }
}

/// What the next hop sends. It starts as the request and changes only as redirects say.
struct Hop<'request> {
    url: Url,
    method: Method,
    headers: Vec<Header>,
    body: Option<&'request RequestBody>,
}

/// Runs `request` to its final response.
pub(crate) fn run(
    agent: &Agent,
    request: &HttpRequest,
    cancel: &Cancel,
    deadline: &Deadline,
) -> Result<HttpResponse, HttpError> {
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
        let response = send(agent, &hop, deadline)?;
        let status = HttpStatus::new(response.status().as_u16())?;
        if status.get() == 101 {
            return Err(HttpError::Protocol);
        }
        let Some(rule) = redirect_method(status, &hop.method) else {
            return finish(response, status, &hop, redirects, cancel, deadline);
        };
        match request.redirect() {
            RedirectMode::Error => return Err(HttpError::Redirect),
            RedirectMode::Manual => {
                return finish(response, status, &hop, redirects, cancel, deadline);
            }
            RedirectMode::Follow => {}
        }
        let Some(next) = location(response.headers(), &hop.url)? else {
            return finish(response, status, &hop, redirects, cancel, deadline);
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
pub(crate) fn location(
    headers: &ureq::http::HeaderMap,
    base: &Url,
) -> Result<Option<Url>, HttpError> {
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
) -> Result<ureq::http::Response<ureq::Body>, HttpError> {
    let remaining = deadline.remaining()?;
    let method = ureq::http::Method::from_bytes(hop.method.as_str().as_bytes())
        .map_err(|_| HttpError::InvalidArgument)?;
    let mut builder = ureq::http::Request::builder()
        .method(method)
        .uri(hop.url.as_str());
    for header in &hop.headers {
        builder = builder.header(header.name.as_str(), header.value.as_bytes());
    }
    let result = match (hop.body, &hop.method) {
        (Some(body), _) => run_with(agent, builder.body(body.as_bytes()), remaining),
        // The Fetch standard sends `Content-Length: 0` for a POST or PUT with no body.
        (None, method) if *method == Method::POST || *method == Method::PUT => {
            run_with(agent, builder.body(&[][..]), remaining)
        }
        (None, _) => run_with(agent, builder.body(()), remaining),
    };
    result.map_err(|error| classify(&error, Phase::Exchange))
}

/// Runs a built request under the deadline's remaining time.
fn run_with<Body: ureq::AsSendBody>(
    agent: &Agent,
    request: Result<ureq::http::Request<Body>, ureq::http::Error>,
    remaining: Duration,
) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
    let request = agent
        .agent
        .configure_request(request?)
        .timeout_global(Some(remaining))
        .build();
    agent.agent.run(request)
}

/// The final response: its head converted and its body read.
fn finish(
    response: ureq::http::Response<ureq::Body>,
    status: HttpStatus,
    hop: &Hop<'_>,
    redirects: usize,
    cancel: &Cancel,
    deadline: &Deadline,
) -> Result<HttpResponse, HttpError> {
    let headers = headers(response.headers())?;
    let url = HttpUrl::new(hop.url.as_str().to_owned())?;
    let gzip = body::is_gzip(response.headers());
    if cancel.is_cancelled() {
        return Err(HttpError::Stopped);
    }
    // Refused before reading; a smaller announcement is not trusted either, since the body
    // reader counts what actually arrives. HEAD, 204 and 304 responses have no body to
    // ureq, so neither their `Content-Length` nor their `Content-Encoding` applies.
    if let Some(bytes) = response.body().content_length() {
        ResponseBody::check_len(usize::try_from(bytes).map_err(|_| HttpError::TooLarge)?)?;
    }
    let body = body::read(response.into_body().into_reader(), gzip, cancel, deadline)?;
    Ok(HttpResponse {
        status,
        headers,
        url,
        redirected: redirects > 0,
        body,
    })
}

/// The response's headers as dekto-core holds them.
///
/// # Errors
/// `Protocol` when a name or value breaks dekto-core's grammar or the list is over its
/// bounds: a head ureq accepted but JS could not be given exactly.
fn headers(map: &ureq::http::HeaderMap) -> Result<HeaderList, HttpError> {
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

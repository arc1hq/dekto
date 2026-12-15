//! The client against the loopback server of [`crate::testing`] (and, for certificates,
//! dekto-updates' loopback HTTPS server). Nothing here reaches the network. Timeouts are
//! exercised with short limits against a server that holds its connection open, and
//! asserted by class, never by duration.

use std::time::Duration;

use dekto_core::http::{
    Header, HeaderList, HeaderName, HeaderValue, HttpError, HttpRequest, HttpResponse, HttpUrl,
    Method, RedirectMode, RequestBody,
};

use crate::{Cancel, Config, execute};

mod bodies;
mod exchange;
mod failures;
mod redirects;
mod streaming;
mod unification;

/// A request with these parts; `headers` are `(name, value)` pairs.
fn request(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
    redirect: RedirectMode,
) -> HttpRequest {
    let mut list = HeaderList::new();
    for (name, value) in headers {
        list.push(Header {
            name: HeaderName::new(name).unwrap(),
            value: HeaderValue::new(value.as_bytes()).unwrap(),
        })
        .unwrap();
    }
    HttpRequest::new(
        Method::new(method).unwrap(),
        HttpUrl::new(url.to_owned()).unwrap(),
        list,
        body.map(|bytes| RequestBody::new(bytes.to_vec()).unwrap()),
        redirect,
    )
    .unwrap()
}

/// A plain GET of `url` that follows redirects.
fn get(url: &str) -> HttpRequest {
    request("GET", url, &[], None, RedirectMode::Follow)
}

/// Runs `request` with the default configuration and no cancel.
fn run(request: &HttpRequest) -> Result<HttpResponse, HttpError> {
    execute(request, &Cancel::new(), &Config::default())
}

/// A configuration whose every limit is short, for a server that holds its connection
/// open: what would otherwise wait 15, 60 or 300 s ends in a moment.
fn impatient() -> Config {
    Config::default()
        .with_connect_timeout(Duration::from_millis(500))
        .with_idle_timeout(Duration::from_millis(200))
        .with_deadline(Duration::from_secs(5))
}

/// The response's header lines as `name: value`, in order.
fn header_lines(response: &HttpResponse) -> Vec<String> {
    response
        .headers
        .iter()
        .map(|header| {
            format!(
                "{}: {}",
                header.name.as_str(),
                String::from_utf8_lossy(header.value.as_bytes())
            )
        })
        .collect()
}

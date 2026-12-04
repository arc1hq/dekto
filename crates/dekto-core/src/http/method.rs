use super::{HttpError, HttpStatus, MAX_METHOD_BYTES, is_token};

/// Methods the Fetch standard upper-cases when they match case-insensitively. `PATCH` is
/// not one of them, so `patch` is sent as written.
const NORMALIZED: [(&str, Method); 6] = [
    ("DELETE", Method::DELETE),
    ("GET", Method::GET),
    ("HEAD", Method::HEAD),
    ("OPTIONS", Method::OPTIONS),
    ("POST", Method::POST),
    ("PUT", Method::PUT),
];

/// Methods the Fetch standard forbids, matched case-insensitively.
const FORBIDDEN: [&str; 3] = ["CONNECT", "TRACE", "TRACK"];

/// A request method: an RFC 9110 token of at most [`MAX_METHOD_BYTES`] bytes, never
/// CONNECT, TRACE or TRACK in any case. The six methods Fetch normalizes are always
/// upper-case; any other keeps its exact case.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Method(Repr);

/// The six normalized methods, and the rest. `Extension` never equals one of the six or a
/// forbidden method, ignoring case: [`Method::new`] is its only constructor.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Repr {
    Delete,
    Get,
    Head,
    Options,
    Post,
    Put,
    Extension(Box<str>),
}

impl Method {
    /// `DELETE`.
    pub const DELETE: Self = Self(Repr::Delete);
    /// `GET`, the default; it never carries a body.
    pub const GET: Self = Self(Repr::Get);
    /// `HEAD`; it never carries a body.
    pub const HEAD: Self = Self(Repr::Head);
    /// `OPTIONS`.
    pub const OPTIONS: Self = Self(Repr::Options);
    /// `POST`.
    pub const POST: Self = Self(Repr::Post);
    /// `PUT`.
    pub const PUT: Self = Self(Repr::Put);

    /// Checks and normalizes a method as the Fetch standard does.
    ///
    /// # Errors
    /// `TooLarge` over [`MAX_METHOD_BYTES`], checked before anything else;
    /// `InvalidArgument` when empty, when any byte is not a token character, or for
    /// CONNECT, TRACE or TRACK in any case.
    pub fn new(method: &str) -> Result<Self, HttpError> {
        if method.len() > MAX_METHOD_BYTES {
            return Err(HttpError::TooLarge);
        }
        if !is_token(method.as_bytes()) {
            return Err(HttpError::InvalidArgument);
        }
        if let Some((_, normalized)) = NORMALIZED
            .iter()
            .find(|(name, _)| method.eq_ignore_ascii_case(name))
        {
            return Ok(normalized.clone());
        }
        if FORBIDDEN
            .iter()
            .any(|name| method.eq_ignore_ascii_case(name))
        {
            return Err(HttpError::InvalidArgument);
        }
        Ok(Self(Repr::Extension(method.into())))
    }

    /// The method as sent.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match &self.0 {
            Repr::Delete => "DELETE",
            Repr::Get => "GET",
            Repr::Head => "HEAD",
            Repr::Options => "OPTIONS",
            Repr::Post => "POST",
            Repr::Put => "PUT",
            Repr::Extension(name) => name,
        }
    }
}

/// How the next request of a followed redirect is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedirectMethod {
    /// Same method, and the same body if there is one.
    Keep,
    /// GET with no body. The Fetch standard also drops the request-body headers
    /// (`content-encoding`, `content-language`, `content-location`, `content-type`).
    Get,
}

/// The Fetch standard's method rule for following a redirect: 301 or 302 after POST and
/// 303 after anything but GET or HEAD become GET without a body; every other redirect,
/// 307 and 308 always, keeps the method and body. `None` when `status` is not a redirect
/// status (301, 302, 303, 307, 308), so the response is the result.
#[must_use]
pub fn redirect_method(status: HttpStatus, method: &Method) -> Option<RedirectMethod> {
    match status.get() {
        301 | 302 if *method == Method::POST => Some(RedirectMethod::Get),
        303 if *method != Method::GET && *method != Method::HEAD => Some(RedirectMethod::Get),
        301 | 302 | 303 | 307 | 308 => Some(RedirectMethod::Keep),
        _ => None,
    }
}

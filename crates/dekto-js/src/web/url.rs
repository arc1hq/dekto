//! URL parsing, setters and serialisation through the `url` crate. `url::quirks` implements
//! the URL standard's API: one getter and one setter per `URL` attribute, with the
//! standard's rules for which values a setter ignores.

use super::{MAX_URL_BYTES, WebError};
use crate::properties::define_own;
use ::url::{Url, quirks};
use rquickjs::{Ctx, Object};

/// Parses `input`, against `base` when there is one. The URL standard's parser fails for
/// a base that does not parse and for an input that does not parse against it.
///
/// # Errors
///
/// [`WebError::InvalidUrl`] when either fails, and [`WebError::TooLarge`] when the
/// serialised URL is over [`MAX_URL_BYTES`]: percent-encoding and IDNA can make it longer
/// than its input.
pub(super) fn parse(input: &str, base: Option<&str>) -> Result<Url, WebError> {
    let parsed = match base {
        Some(base) => Url::parse(base).and_then(|base| base.join(input)),
        None => Url::parse(input),
    };
    bounded(parsed.map_err(|_| WebError::InvalidUrl)?)
}

/// Refuses a URL whose `href` is over [`MAX_URL_BYTES`], so every URL a helper returns can
/// be passed back to [`set`].
fn bounded(url: Url) -> Result<Url, WebError> {
    if url.as_str().len() > MAX_URL_BYTES {
        return Err(WebError::TooLarge {
            limit: MAX_URL_BYTES,
        });
    }
    Ok(url)
}

/// A `URL` attribute with a setter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Component {
    Href,
    Protocol,
    Username,
    Password,
    Host,
    Hostname,
    Port,
    Pathname,
    Search,
    Hash,
}

impl Component {
    /// The component a `URL` attribute name names.
    ///
    /// # Errors
    ///
    /// [`WebError::UnknownComponent`] for any other name, `origin` and `searchParams`
    /// included: they have no setter.
    pub(super) fn named(name: &str) -> Result<Self, WebError> {
        Ok(match name {
            "href" => Self::Href,
            "protocol" => Self::Protocol,
            "username" => Self::Username,
            "password" => Self::Password,
            "host" => Self::Host,
            "hostname" => Self::Hostname,
            "port" => Self::Port,
            "pathname" => Self::Pathname,
            "search" => Self::Search,
            "hash" => Self::Hash,
            _ => return Err(WebError::UnknownComponent),
        })
    }
}

/// Runs the URL standard's setter for `component` with `value` on the URL `href`.
///
/// # Errors
///
/// [`WebError::InvalidUrl`] when `href` does not parse, or when `component` is
/// [`Component::Href`] and `value` does not; [`WebError::TooLarge`] when the result's
/// `href` is over [`MAX_URL_BYTES`].
pub(super) fn set(href: &str, component: Component, value: &str) -> Result<Url, WebError> {
    let mut url = Url::parse(href).map_err(|_| WebError::InvalidUrl)?;
    // Every setter but `href`'s ignores a value it cannot use and leaves the URL as it was,
    // as the standard says; `quirks` reports that as `Err(())`, which is not a failure here.
    let _: Result<(), ()> = match component {
        Component::Href => {
            quirks::set_href(&mut url, value).map_err(|_| WebError::InvalidUrl)?;
            Ok(())
        }
        Component::Protocol => quirks::set_protocol(&mut url, value),
        Component::Username => quirks::set_username(&mut url, value),
        Component::Password => quirks::set_password(&mut url, value),
        Component::Host => quirks::set_host(&mut url, value),
        Component::Hostname => quirks::set_hostname(&mut url, value),
        Component::Port => quirks::set_port(&mut url, value),
        Component::Pathname => {
            quirks::set_pathname(&mut url, value);
            Ok(())
        }
        Component::Search => {
            quirks::set_search(&mut url, value);
            Ok(())
        }
        Component::Hash => {
            quirks::set_hash(&mut url, value);
            Ok(())
        }
    };
    bounded(url)
}

/// The URL's attributes as the `URL` getters return them: an object with own data
/// properties `href`, `origin`, `protocol`, `username`, `password`, `host`, `hostname`,
/// `port`, `pathname`, `search` and `hash`, all strings. `origin` is `"null"` for an
/// opaque origin, as the standard serialises it.
///
/// # Errors
///
/// [`WebError::Engine`] when the engine cannot allocate the object or its strings.
pub(super) fn components<'js>(ctx: &Ctx<'js>, url: &Url) -> Result<Object<'js>, WebError> {
    let object = Object::new(ctx.clone())?;
    define_own(&object, "href", quirks::href(url))?;
    define_own(&object, "origin", quirks::origin(url))?;
    define_own(&object, "protocol", quirks::protocol(url))?;
    define_own(&object, "username", quirks::username(url))?;
    define_own(&object, "password", quirks::password(url))?;
    define_own(&object, "host", quirks::host(url))?;
    define_own(&object, "hostname", quirks::hostname(url))?;
    define_own(&object, "port", quirks::port(url))?;
    define_own(&object, "pathname", quirks::pathname(url))?;
    define_own(&object, "search", quirks::search(url))?;
    define_own(&object, "hash", quirks::hash(url))?;
    Ok(object)
}

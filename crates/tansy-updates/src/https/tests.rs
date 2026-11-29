use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::PathBuf;
use std::rc::Rc;

use super::*;

/// The base URL the fake server answers under.
pub(crate) const BASE: &str = "https://updates.test/apps/notes/";

/// What the fake server sends for one path.
#[derive(Debug, Clone)]
pub(crate) struct Reply {
    pub(crate) status: u16,
    pub(crate) content_length: Vec<Vec<u8>>,
    pub(crate) content_encoding: Vec<Vec<u8>>,
    pub(crate) body: Vec<u8>,
}

impl Reply {
    /// 200 with `body` and its exact `Content-Length`.
    pub(crate) fn ok(body: &[u8]) -> Self {
        Self {
            status: 200,
            content_length: vec![body.len().to_string().into_bytes()],
            content_encoding: Vec::new(),
            body: body.to_vec(),
        }
    }

    /// 200 with `body` and no `Content-Length`, as a chunked or close-delimited body arrives.
    pub(crate) fn without_length(body: &[u8]) -> Self {
        Self {
            content_length: Vec::new(),
            ..Self::ok(body)
        }
    }

    /// `status` with an empty body.
    pub(crate) fn status(status: u16) -> Self {
        Self {
            status,
            ..Self::ok(b"")
        }
    }
}

/// An in-memory HTTPS source. It serves the files of a directory laid out as `tansy
/// publish` writes one, under [`BASE`], unless a path has its own [`Reply`]. It logs every
/// request, counts every body byte it hands out, and advances its clock by `step` per
/// request.
pub(crate) struct FakeServer {
    root: PathBuf,
    replies: RefCell<HashMap<String, Reply>>,
    requests: RefCell<Vec<String>>,
    remaining: RefCell<Vec<Duration>>,
    served: Rc<Cell<u64>>,
    now: Cell<Instant>,
    step: Duration,
}

impl FakeServer {
    pub(crate) fn new(root: PathBuf) -> Self {
        Self::with_step(root, Duration::ZERO)
    }

    /// A server whose clock advances `step` with every request.
    pub(crate) fn with_step(root: PathBuf, step: Duration) -> Self {
        Self {
            root,
            replies: RefCell::default(),
            requests: RefCell::default(),
            remaining: RefCell::default(),
            served: Rc::default(),
            now: Cell::new(Instant::now()),
            step,
        }
    }

    /// Sends `reply` for the source-relative `path` instead of the file there.
    pub(crate) fn reply(&self, path: &str, reply: Reply) {
        self.replies.borrow_mut().insert(path.to_owned(), reply);
    }

    /// Every request so far, as the path below [`BASE`] exactly as sent.
    pub(crate) fn requests(&self) -> Vec<String> {
        self.requests.borrow().clone()
    }

    /// The time each request was given to complete.
    pub(crate) fn remaining(&self) -> Vec<Duration> {
        self.remaining.borrow().clone()
    }

    /// Body bytes handed out so far.
    pub(crate) fn served(&self) -> u64 {
        self.served.get()
    }
}

impl Transport for FakeServer {
    fn now(&self) -> Instant {
        self.now.get()
    }

    fn get(&self, url: &str, remaining: Duration) -> Result<Response, FetchError> {
        let sent = url
            .strip_prefix(BASE)
            .expect("every request is below the base");
        self.requests.borrow_mut().push(sent.to_owned());
        self.remaining.borrow_mut().push(remaining);
        self.now.set(self.now.get() + self.step);
        let path = sent.replace("%2B", "+");
        let reply = self
            .replies
            .borrow()
            .get(&path)
            .cloned()
            .unwrap_or_else(|| {
                std::fs::read(self.root.join(&path))
                    .map_or_else(|_| Reply::status(404), |body| Reply::ok(&body))
            });
        Ok(Response {
            status: reply.status,
            content_length: reply.content_length,
            content_encoding: reply.content_encoding,
            body: Box::new(Counted {
                body: Cursor::new(reply.body),
                served: Rc::clone(&self.served),
            }),
        })
    }
}

/// A body that counts the bytes it hands out.
struct Counted {
    body: Cursor<Vec<u8>>,
    served: Rc<Cell<u64>>,
}

impl Read for Counted {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = self.body.read(buffer)?;
        self.served.set(self.served.get() + count as u64);
        Ok(count)
    }
}

fn parsed(url: &str) -> Result<String, UrlError> {
    HttpsSource::new(url, HttpsConfig::default()).map(|source| source.base().to_owned())
}

#[test]
fn only_https_is_accepted() {
    for url in [
        "http://example.com/updates/",
        "file:///Users/me/updates",
        "ftp://example.com/",
        "/Users/me/updates",
        "example.com/updates",
        "https:/example.com/",
        "",
    ] {
        assert_eq!(parsed(url), Err(UrlError::Scheme), "{url}");
    }
    assert_eq!(
        parsed("HTTPS://Example.com/u").unwrap(),
        "https://Example.com/u/"
    );
}

#[test]
fn a_user_query_or_fragment_is_refused() {
    for (url, error) in [
        ("https://user@example.com/", UrlError::Userinfo),
        ("https://user:secret@example.com/u/", UrlError::Userinfo),
        ("https://example.com/u/?app=notes", UrlError::Query),
        ("https://example.com?x", UrlError::Query),
        ("https://example.com/u/#top", UrlError::Fragment),
        ("https://example.com/u/?a#b", UrlError::Fragment),
    ] {
        assert_eq!(parsed(url), Err(error), "{url}");
    }
}

#[test]
fn the_host_and_port_are_checked() {
    for (url, error) in [
        ("https:///updates/", UrlError::Host),
        ("https://exa_mple.com/", UrlError::Host),
        ("https://exa%6dple.com/", UrlError::Host),
        ("https://[]/", UrlError::Host),
        ("https://[::1/", UrlError::Host),
        ("https://[::1]x/", UrlError::Host),
        ("https://example.com:/", UrlError::Port),
        ("https://example.com:0/", UrlError::Port),
        ("https://example.com:65536/", UrlError::Port),
        ("https://example.com:+443/", UrlError::Port),
        ("https://[::1]:x/", UrlError::Port),
    ] {
        assert_eq!(parsed(url), Err(error), "{url}");
    }
    for url in [
        "https://127.0.0.1:8443/",
        "https://[::1]/",
        "https://[::1]:443/",
        "https://cdn-1.example.com:65535/",
    ] {
        assert_eq!(parsed(url).unwrap(), url);
    }
}

#[test]
fn the_path_is_checked() {
    for url in [
        "https://example.com/a b/",
        "https://example.com/a\\b/",
        "https://example.com/%zz/",
        "https://example.com/%2",
        "https://example.com/caf\u{e9}/",
        "https://example.com/a\"b/",
    ] {
        assert_eq!(parsed(url), Err(UrlError::Path), "{url}");
    }
    assert_eq!(
        parsed("https://example.com/%41~!$&'()*+,;=:@/").unwrap(),
        "https://example.com/%41~!$&'()*+,;=:@/"
    );
}

#[test]
fn a_slash_is_added_so_the_url_names_a_directory() {
    assert_eq!(
        parsed("https://example.com").unwrap(),
        "https://example.com/"
    );
    assert_eq!(
        parsed("https://example.com/updates").unwrap(),
        "https://example.com/updates/"
    );
    assert_eq!(
        parsed("https://example.com/updates/").unwrap(),
        "https://example.com/updates/"
    );
    let server = FakeServer::new(PathBuf::new());
    let source =
        HttpsSource::new("https://updates.test/apps/notes", HttpsConfig::default()).unwrap();
    let files = HttpsFiles::root(&server, &source);
    files
        .open("latest.json", Bound::AtMost(10))
        .err()
        .expect("nothing is served");
    assert_eq!(server.requests(), ["latest.json"]);
}

#[test]
fn a_path_is_joined_segment_by_segment_with_plus_escaped() {
    let server = FakeServer::new(PathBuf::new());
    let source = HttpsSource::new(BASE, HttpsConfig::default()).unwrap();
    let package = HttpsFiles::root(&server, &source)
        .subdirectory(&PackagePath::parse("releases/v5+b@x".to_owned()).unwrap());
    let url = package.url("assets/logo@2x+dark_1.png");
    assert_eq!(
        url,
        format!("{BASE}releases/v5%2Bb@x/assets/logo@2x%2Bdark_1.png")
    );
    // The HTTP client sends the path exactly as joined: nothing it parses is re-encoded.
    let uri = ureq::http::Uri::try_from(url.as_str()).unwrap();
    assert_eq!(
        uri.path(),
        "/apps/notes/releases/v5%2Bb@x/assets/logo@2x%2Bdark_1.png"
    );
    assert_eq!(uri.query(), None);
}

#[test]
fn a_content_length_is_one_plain_decimal_number() {
    assert_eq!(decimal(b"0"), Some(0));
    assert_eq!(decimal(b" 1024 "), Some(1024));
    assert_eq!(decimal(b"18446744073709551615"), Some(u64::MAX));
    for value in [
        &b""[..],
        b" ",
        b"+1",
        b"-1",
        b"1e3",
        b"0x10",
        b"1,2",
        b"18446744073709551616",
    ] {
        assert_eq!(decimal(value), None, "{value:?}");
    }
}

/// Opens `path` below the fake's root with `bound` and returns the refusal.
fn refusal(reply: Reply, bound: Bound) -> FileError {
    let server = FakeServer::new(PathBuf::new());
    server.reply("file", reply);
    let source = HttpsSource::new(BASE, HttpsConfig::default()).unwrap();
    let error = HttpsFiles::root(&server, &source)
        .open("file", bound)
        .err()
        .expect("refused");
    assert_eq!(server.served(), 0, "{error:?}: no body byte is read");
    error
}

#[test]
fn a_status_other_than_200_is_refused_before_the_body() {
    for status in [301, 302, 303, 307, 308, 300, 399] {
        let error = refusal(Reply::status(status), Bound::AtMost(10));
        assert!(
            matches!(error, FileError::Fetch(FetchError::Redirect { status: found }) if found == status),
            "{error:?}"
        );
    }
    for status in [201, 204, 206, 404, 500] {
        let error = refusal(Reply::status(status), Bound::AtMost(10));
        assert!(
            matches!(error, FileError::Fetch(FetchError::Status { status: found }) if found == status),
            "{error:?}"
        );
    }
}

#[test]
fn only_the_identity_encoding_is_accepted() {
    for encodings in [
        vec![b"gzip".to_vec()],
        vec![b"br".to_vec()],
        vec![b"identity".to_vec(), b"gzip".to_vec()],
        vec![b"identity, gzip".to_vec()],
        vec![Vec::new()],
    ] {
        let reply = Reply {
            content_encoding: encodings.clone(),
            ..Reply::ok(b"abc")
        };
        let error = refusal(reply, Bound::Exactly(3));
        assert!(
            matches!(error, FileError::Fetch(FetchError::ContentEncoding)),
            "{encodings:?}: {error:?}"
        );
    }
    let server = FakeServer::new(PathBuf::new());
    server.reply(
        "file",
        Reply {
            content_encoding: vec![b"identity".to_vec(), b" IDENTITY ".to_vec()],
            ..Reply::ok(b"abc")
        },
    );
    let source = HttpsSource::new(BASE, HttpsConfig::default()).unwrap();
    let mut body = Vec::new();
    HttpsFiles::root(&server, &source)
        .open("file", Bound::Exactly(3))
        .unwrap()
        .read_to_end(&mut body)
        .unwrap();
    assert_eq!(body, b"abc");
}

#[test]
fn a_content_length_must_agree_with_what_is_known() {
    let error = refusal(Reply::ok(b"abcd"), Bound::Exactly(3));
    assert!(
        matches!(
            error,
            FileError::Fetch(FetchError::LengthMismatch {
                declared: 4,
                signed: 3
            })
        ),
        "{error:?}"
    );
    let error = refusal(Reply::ok(b"ab"), Bound::Exactly(3));
    assert!(
        matches!(
            error,
            FileError::Fetch(FetchError::LengthMismatch {
                declared: 2,
                signed: 3
            })
        ),
        "{error:?}"
    );
    let error = refusal(Reply::ok(b"abcd"), Bound::AtMost(3));
    assert!(matches!(error, FileError::TooLarge), "{error:?}");
    for lengths in [
        vec![b"3".to_vec(), b"3".to_vec()],
        vec![b"three".to_vec()],
        vec![b"3, 3".to_vec()],
    ] {
        let reply = Reply {
            content_length: lengths.clone(),
            ..Reply::ok(b"abc")
        };
        let error = refusal(reply, Bound::Exactly(3));
        assert!(
            matches!(error, FileError::Fetch(FetchError::ContentLength)),
            "{lengths:?}: {error:?}"
        );
    }
}

#[test]
fn the_deadline_covers_the_whole_check() {
    let server = FakeServer::with_step(PathBuf::new(), Duration::from_secs(4));
    let source = HttpsSource::new(
        BASE,
        HttpsConfig::default().with_deadline(Duration::from_secs(10)),
    )
    .unwrap();
    let root = HttpsFiles::root(&server, &source);
    let package = root.subdirectory(&PackagePath::parse("7".to_owned()).unwrap());
    for path in ["a", "b", "c"] {
        let error = package.open(path, Bound::AtMost(10)).err().expect("404");
        assert!(matches!(
            error,
            FileError::Fetch(FetchError::Status { status: 404 })
        ));
    }
    // 12 s have passed: the fourth file is refused without a request.
    let error = root.open("d", Bound::AtMost(10)).err().expect("too late");
    assert!(
        matches!(
            error,
            FileError::Fetch(FetchError::Timeout(Timeout::Deadline))
        ),
        "{error:?}"
    );
    assert_eq!(server.requests(), ["7/a", "7/b", "7/c"]);
    assert_eq!(
        server.remaining(),
        [10, 6, 2].map(Duration::from_secs),
        "each request is given what is left, not a fresh budget"
    );
}

#[test]
fn the_default_config_is_the_named_limits() {
    let config = HttpsConfig::default();
    assert_eq!(config.connect_timeout(), CONNECT_TIMEOUT);
    assert_eq!(config.read_timeout(), READ_TIMEOUT);
    assert_eq!(config.deadline(), CHECK_DEADLINE);
    assert_eq!(
        USER_AGENT,
        concat!("tansy-updates/", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn the_client_follows_no_redirect_and_uses_no_proxy() {
    let agent = Agent::new(&HttpsConfig::default());
    let config = agent.agent.config();
    assert!(config.proxy().is_none());
    assert!(config.https_only());
    assert_eq!(config.max_redirects(), 0);
    assert!(!config.http_status_as_error());
}

/// Set in the child process of [`no_proxy_is_read_from_the_environment`].
const PROXY_CHILD: &str = "TANSY_UPDATES_PROXY_CHILD";

#[test]
fn no_proxy_is_read_from_the_environment() {
    if std::env::var_os(PROXY_CHILD).is_some() {
        // The child: every variable ureq reads a proxy from is set.
        assert!(
            Agent::new(&HttpsConfig::default())
                .agent
                .config()
                .proxy()
                .is_none()
        );
        return;
    }
    // Setting a variable in this process would race the other tests (and is unsafe), so
    // the test runs again in a child process whose environment names a proxy.
    let proxy = "http://127.0.0.1:9";
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "https::tests::no_proxy_is_read_from_the_environment",
            "--exact",
            "--test-threads=1",
        ])
        .env(PROXY_CHILD, "1")
        .env("ALL_PROXY", proxy)
        .env("HTTPS_PROXY", proxy)
        .env("https_proxy", proxy)
        .env("HTTP_PROXY", proxy)
        .env_remove("NO_PROXY")
        .env_remove("no_proxy")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}");
    assert!(stdout.contains("1 passed"), "{stdout}");
}

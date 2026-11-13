// Fixtures use asserted valid native identities; no handler lookup or open is real.
#![allow(clippy::unwrap_used)]
use super::*;
use tansy_core::{LinkRequest, LinkRequestId};

fn command(op: LinkOperation, url: &str) -> LinkCommand {
    LinkCommand {
        id: LinkRequestId::FIRST,
        request: LinkRequest {
            root: NodeId::new(0).unwrap(),
            op,
            url: url.into(),
        },
    }
}

#[test]
fn handler_results_denial_and_query_open_race() {
    let root = NodeId::new(0).unwrap();
    let policy = HostApiPolicy::default();
    let stopped = AtomicBool::new(false);
    for found in [true, false] {
        assert_eq!(
            execute(
                &command(LinkOperation::CanOpenUrl, "https://example.com"),
                0,
                root,
                &policy,
                &stopped,
                |_, _| Ok(found)
            ),
            Ok(LinkResult::CanOpen(found))
        );
    }
    assert_eq!(
        execute(
            &command(LinkOperation::CanOpenUrl, "file:///secret"),
            0,
            root,
            &policy,
            &stopped,
            |_, _| unreachable!("denied")
        ),
        Ok(LinkResult::CanOpen(false))
    );
    assert_eq!(
        execute(
            &command(LinkOperation::OpenUrl, "https://example.com"),
            1,
            root,
            &policy,
            &stopped,
            |_, _| Ok(false)
        ),
        Err(HostApiError::OpenFailed)
    );
    let revoked = HostApiPolicy {
        allow_https: false,
        ..policy
    };
    assert_eq!(
        execute(
            &command(LinkOperation::OpenUrl, "https://example.com"),
            1,
            root,
            &revoked,
            &stopped,
            |_, _| unreachable!("revoked")
        ),
        Err(HostApiError::Denied)
    );
}

#[test]
fn native_clock_bursts_session_ordinals_and_no_double_charge() {
    let root = NodeId::new(0).unwrap();
    let policy = HostApiPolicy::default();
    let stopped = AtomicBool::new(false);
    let mut session = Admission::new(root, policy.clone());
    let query = command(LinkOperation::CanOpenUrl, "https://example.com");
    for _ in 0..2 {
        assert_eq!(session.admit_at(&query, &stopped, Duration::ZERO), Ok(0));
    }
    assert_eq!(
        session.admit_at(&query, &stopped, Duration::from_millis(99)),
        Err(HostApiError::RateLimited)
    );
    assert_eq!(
        session.admit_at(&query, &stopped, Duration::from_millis(100)),
        Ok(0)
    );
    let open = command(LinkOperation::OpenUrl, "https://example.com");
    assert_eq!(session.admit_at(&open, &stopped, Duration::ZERO), Ok(1));
    assert_eq!(
        session.admit_at(&open, &stopped, Duration::ZERO),
        Err(HostApiError::RateLimited)
    );
    for ordinal in 2..=60 {
        let admitted = session.admit_at(&open, &stopped, Duration::from_secs(u64::from(ordinal)));
        assert_eq!(admitted, Ok(ordinal));
        assert_eq!(
            execute(
                &open,
                admitted.unwrap(),
                root,
                &policy,
                &stopped,
                |_, _| Ok(true)
            ),
            Ok(LinkResult::Opened)
        );
    }
    assert_eq!(
        session.admit_at(&open, &stopped, Duration::from_secs(61)),
        Err(HostApiError::RateLimited)
    );
    for ordinal in [0, 61] {
        assert_eq!(
            execute(
                &open,
                ordinal,
                root,
                &policy,
                &stopped,
                |_, _| unreachable!("bad ordinal")
            ),
            Err(HostApiError::RateLimited)
        );
    }
    stopped.store(true, Ordering::Release);
    assert_eq!(
        execute(&open, 1, root, &policy, &stopped, |_, _| unreachable!(
            "fatal"
        )),
        Err(HostApiError::Stopped)
    );
}

#[cfg(target_os = "macos")]
#[test]
fn foundation_uses_exact_checked_input() {
    for original in [
        "https://example.com/a%2Fb?token=a%2520#part",
        "HTTPS://example.com:00443/",
        "https://[::1]:0/",
        "mailto:name@example.com",
    ] {
        let policy = HostApiPolicy {
            allow_mailto: true,
            ..HostApiPolicy::default()
        };
        let checked = check_url(original, &policy).unwrap();
        let url = platform_url(&checked).unwrap();
        assert_eq!(url.absoluteString().unwrap().to_string(), original);
    }
}

#[test]
fn invalid_denied_and_stopped_admissions_preserve_shared_family_buckets() {
    let root = NodeId::new(0).unwrap();
    let stopped = AtomicBool::new(false);
    let mut session = Admission::new(root, HostApiPolicy::default());
    let denied = command(LinkOperation::OpenUrl, "http://example.com");
    assert_eq!(
        session.admit_at(&denied, &stopped, Duration::ZERO),
        Err(HostApiError::Denied)
    );
    assert_eq!(
        session.admit_at(
            &command(LinkOperation::CanOpenUrl, "https://bad host"),
            &stopped,
            Duration::ZERO
        ),
        Err(HostApiError::InvalidArgument)
    );
    let mut wrong_root = command(LinkOperation::OpenUrl, "https://example.com");
    wrong_root.request.root = NodeId::new(1).unwrap();
    assert_eq!(
        session.admit_at(&wrong_root, &stopped, Duration::ZERO),
        Err(HostApiError::InvalidRoot)
    );
    let open = command(LinkOperation::OpenUrl, "https://example.com");
    stopped.store(true, Ordering::Release);
    assert_eq!(
        session.admit_at(&open, &stopped, Duration::ZERO),
        Err(HostApiError::Stopped)
    );
    stopped.store(false, Ordering::Release);
    assert_eq!(session.admit_at(&open, &stopped, Duration::ZERO), Ok(1));
    assert_eq!(
        execute(&open, 1, root, &session.policy, &stopped, |_, _| Ok(false)),
        Err(HostApiError::OpenFailed)
    );
    assert_eq!(
        session.admit_at(&open, &stopped, Duration::ZERO),
        Err(HostApiError::RateLimited)
    );
    let mut shared = session.limiter.lock().unwrap();
    for _ in 0..2 {
        assert_eq!(
            shared.admit(HostApiRateKind::Clipboard, Duration::ZERO, Ok(())),
            Ok(())
        );
    }
    assert_eq!(
        shared.admit(HostApiRateKind::Clipboard, Duration::ZERO, Ok(())),
        Err(HostApiError::RateLimited)
    );
    assert_eq!(
        shared.admit(HostApiRateKind::CanOpenUrl, Duration::ZERO, Ok(())),
        Ok(())
    );
}

#[test]
fn foundation_rewritten_mailto_is_invalid_before_charging_a_token() {
    let root = NodeId::new(0).unwrap();
    let policy = HostApiPolicy {
        allow_mailto: true,
        ..HostApiPolicy::default()
    };
    let stopped = AtomicBool::new(false);
    let mut session = Admission::new(root, policy);
    for url in [
        "mailto:a{b@example.com",
        "mailto:a|b@example.com",
        "mailto:a}b@example.com",
        "mailto:a`b@example.com",
        "mailto:a^b@example.com",
        "mailto://x@example.com",
    ] {
        for op in [LinkOperation::OpenUrl, LinkOperation::CanOpenUrl] {
            assert_eq!(
                session.admit_at(&command(op, url), &stopped, Duration::ZERO),
                Err(HostApiError::InvalidArgument),
                "{url}"
            );
        }
    }
    // Invalid requests consume no token: the open and both query burst tokens remain.
    let limiter = session.limiter.lock().unwrap().accepted_opens();
    assert_eq!(limiter, 0);
    let open = command(LinkOperation::OpenUrl, "mailto:a@example.com");
    assert_eq!(session.admit_at(&open, &stopped, Duration::ZERO), Ok(1));
    let query = command(LinkOperation::CanOpenUrl, "mailto:a@example.com");
    for _ in 0..2 {
        assert_eq!(session.admit_at(&query, &stopped, Duration::ZERO), Ok(1));
    }
}

/// Asserts that Foundation reproduces `original` unchanged whenever core accepts it.
/// Returns whether core accepted it, so callers can prove each probe exercised something.
#[cfg(target_os = "macos")]
fn foundation_agrees(original: &str, policy: &HostApiPolicy) -> bool {
    let Ok(checked) = check_url(original, policy) else {
        return false;
    };
    let url = platform_url(&checked);
    assert!(
        url.is_ok(),
        "core accepts but Foundation rewrites: {original}"
    );
    assert_eq!(url.unwrap().absoluteString().unwrap().to_string(), original);
    true
}

/// Core's URL grammar must be a subset of what Foundation keeps unchanged, or admission
/// charges requests that execution always refuses. Every printable ASCII byte is tried in
/// each position, so a byte added to any core character class is checked here too.
#[cfg(target_os = "macos")]
#[test]
fn foundation_reproduces_every_character_core_accepts() {
    let policy = HostApiPolicy {
        allow_http: true,
        allow_mailto: true,
        ..HostApiPolicy::default()
    };
    let printable: Vec<String> = (0x21_u8..=0x7e)
        .map(|byte| char::from(byte).to_string())
        .chain(["%25", "%2F", "%2e%2E", "%7E", "%C3%A9"].map(String::from))
        .collect();
    let mut accepted = std::collections::BTreeMap::<&str, usize>::new();
    for piece in &printable {
        for (class, url) in [
            ("path", format!("https://example.com/a{piece}b")),
            ("path start", format!("https://example.com/{piece}")),
            ("path double", format!("http://example.com/{piece}{piece}")),
            ("after authority", format!("https://example.com{piece}x")),
            ("query", format!("https://example.com/?a{piece}b")),
            ("query start", format!("https://example.com?{piece}")),
            ("fragment", format!("https://example.com/#a{piece}b")),
            ("fragment start", format!("https://example.com#{piece}")),
            ("host", format!("https://a{piece}b.example/")),
            ("host end", format!("https://example.com{piece}/")),
            ("mailto local", format!("mailto:a{piece}b@example.com")),
            ("mailto local start", format!("mailto:{piece}a@example.com")),
            (
                "mailto local double",
                format!("mailto:{piece}{piece}a@example.com"),
            ),
            ("mailto local end", format!("mailto:a{piece}@example.com")),
            ("mailto domain", format!("mailto:a@a{piece}b.example")),
        ] {
            if foundation_agrees(&url, &policy) {
                *accepted.entry(class).or_default() += 1;
            }
        }
    }
    // Each class accepted something, so no probe silently tested nothing.
    assert_eq!(accepted.len(), 15, "{accepted:?}");
    for url in [
        "https://example.com",
        "https://example.com/",
        "HTTPS://EXAMPLE.COM.:00443/a/../b/./c//d",
        "Http://x-1.0a.example:65535",
        "https://127.0.0.1:0/",
        "https://0.0.0.0/",
        "https://255.255.255.255./",
        "https://[::1]/",
        "https://[::]:8080/",
        "https://[2001:DB8::1]/",
        "https://[2001:0db8:0000:0000:0000:0000:0000:0001]/",
        "https://[::ffff:192.0.2.1]/",
        "https://[::FFFF:C000:0201]/",
        "https://localhost/%250a",
        "https://xn--bcher-kva.example/",
        "https://a.b.c.d.e.f.example/",
        "https://example.com/:@:@?:@/?#:@/?",
        "https://example.com/!$&'()*+,;=-._~",
        "mailto:name@example.com",
        "MailTo:Name@EXAMPLE.COM.",
        "mailto:a@127.0.0.1",
        "mailto:/a@example.com",
        "mailto:a/b/c@example.com",
        "mailto:!$&'*+-/=_~.x@example.com",
    ] {
        assert!(foundation_agrees(url, &policy), "core rejects {url}");
    }
}

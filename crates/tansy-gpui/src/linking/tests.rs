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

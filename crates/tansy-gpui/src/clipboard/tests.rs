// Test fixtures use asserted valid identities and successful channel/window operations.
#![allow(clippy::unwrap_used)]

use super::*;
use tansy_core::{ClipboardRequest, ClipboardRequestId, MAX_CLIPBOARD_BYTES};

fn root() -> NodeId {
    NodeId::new(0).unwrap()
}

fn command(operation: ClipboardOperation) -> ClipboardCommand {
    ClipboardCommand {
        id: ClipboardRequestId::FIRST,
        request: ClipboardRequest {
            root: root(),
            operation,
        },
    }
}

fn run(
    controller: &mut Controller,
    operation: ClipboardOperation,
    now: Duration,
    writes: &mut Vec<String>,
) -> Result<ClipboardResult, HostApiError> {
    controller.execute_at(
        command(operation),
        root(),
        &AtomicBool::new(false),
        now,
        |text| {
            writes.push(text);
            Ok(())
        },
    )
}

#[test]
fn exact_bounded_writes_and_invalid_admissions() {
    for text in [
        String::new(),
        "NUL\0\r\n😀".into(),
        "😀".repeat(MAX_CLIPBOARD_BYTES / 4),
    ] {
        let mut controller = Controller::default();
        let mut writes = vec![];
        assert_eq!(
            run(
                &mut controller,
                ClipboardOperation::SetString { text: text.clone() },
                Duration::ZERO,
                &mut writes
            ),
            Ok(ClipboardResult::Written)
        );
        assert_eq!(writes, [text]);
    }
    let mut controller = Controller::default();
    let mut writes = vec![];
    assert_eq!(
        run(
            &mut controller,
            ClipboardOperation::SetString {
                text: "x".repeat(MAX_CLIPBOARD_BYTES + 1)
            },
            Duration::ZERO,
            &mut writes
        ),
        Err(HostApiError::TooLarge)
    );
    controller.policy.write_clipboard = false;
    assert_eq!(
        run(
            &mut controller,
            ClipboardOperation::SetString {
                text: "secret".into()
            },
            Duration::ZERO,
            &mut writes
        ),
        Err(HostApiError::PermissionDenied)
    );
    assert!(writes.is_empty());
    controller.policy.write_clipboard = true;
    for text in ["first", "second"] {
        assert_eq!(
            run(
                &mut controller,
                ClipboardOperation::SetString { text: text.into() },
                Duration::ZERO,
                &mut writes
            ),
            Ok(ClipboardResult::Written)
        );
    }
    assert_eq!(
        run(
            &mut controller,
            ClipboardOperation::SetString {
                text: "third".into()
            },
            Duration::ZERO,
            &mut writes
        ),
        Err(HostApiError::RateLimited)
    );
}

#[test]
fn reads_never_call_platform_and_share_write_rate() {
    let mut controller = Controller::default();
    let mut writes = vec![];
    assert_eq!(
        run(
            &mut controller,
            ClipboardOperation::GetString,
            Duration::ZERO,
            &mut writes
        ),
        Err(HostApiError::PermissionDenied)
    );
    controller.policy.read_clipboard = true;
    assert_eq!(
        run(
            &mut controller,
            ClipboardOperation::GetString,
            Duration::ZERO,
            &mut writes
        ),
        Err(HostApiError::Unavailable)
    );
    assert!(writes.is_empty());
    assert_eq!(
        run(
            &mut controller,
            ClipboardOperation::SetString {
                text: "first".into()
            },
            Duration::ZERO,
            &mut writes
        ),
        Ok(ClipboardResult::Written)
    );
    assert_eq!(
        run(
            &mut controller,
            ClipboardOperation::SetString {
                text: "limited".into()
            },
            Duration::from_millis(99),
            &mut writes
        ),
        Err(HostApiError::RateLimited)
    );
    assert_eq!(
        run(
            &mut controller,
            ClipboardOperation::SetString {
                text: "refilled".into()
            },
            Duration::from_millis(100),
            &mut writes
        ),
        Ok(ClipboardResult::Written)
    );
    assert_eq!(writes, ["first", "refilled"]);
}

#[test]
fn revoked_session_and_wrong_root_never_call_platform() {
    let mut controller = Controller::default();
    let stopped = Arc::new(AtomicBool::new(false));
    let queued = command(ClipboardOperation::SetString {
        text: "queued".into(),
    });
    stopped.store(true, Ordering::Release);
    assert_eq!(
        controller.execute_at(queued, root(), &stopped, Duration::ZERO, |_| unreachable!(
            "stopped"
        )),
        Err(HostApiError::Stopped)
    );
    assert_eq!(
        controller.execute_at(
            command(ClipboardOperation::GetString),
            NodeId::new(1).unwrap(),
            &AtomicBool::new(false),
            Duration::ZERO,
            |_| unreachable!("wrong root")
        ),
        Err(HostApiError::InvalidRoot)
    );
}

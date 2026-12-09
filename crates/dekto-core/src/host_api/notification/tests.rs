use std::time::Duration;

use super::*;
use crate::{HostApiRateKind, HostApiRateLimiter, WireEnum};

const FIELDS: [NotificationField; 5] = [
    NotificationField::Title,
    NotificationField::Subtitle,
    NotificationField::Body,
    NotificationField::Id,
    NotificationField::Data,
];

fn post(title: &str) -> NotificationRequest {
    NotificationRequest {
        title: title.into(),
        subtitle: None,
        body: None,
        id: None,
        data: None,
        sound: false,
    }
}

#[test]
fn each_field_takes_its_cap_in_utf8_bytes_and_refuses_one_more() {
    for (field, cap) in [
        (NotificationField::Title, 1024),
        (NotificationField::Subtitle, 1024),
        (NotificationField::Body, 4096),
        (NotificationField::Id, 256),
        (NotificationField::Data, 4096),
    ] {
        assert_eq!(field.max_bytes(), cap, "{field:?}");
        // Four-byte scalars: the cap counts bytes, not characters.
        let at_cap = "😀".repeat(cap / 4);
        assert_eq!(field.validate(&at_cap), Ok(()), "{field:?}");
        assert_eq!(
            field.validate(&format!("{at_cap}a")),
            Err(HostApiError::TooLarge),
            "{field:?}"
        );
    }
}

#[test]
fn the_utf16_precheck_refuses_only_more_units_than_the_cap() {
    for field in FIELDS {
        let cap = field.max_bytes();
        assert_eq!(field.check_utf16_units(cap), Ok(()), "{field:?}");
        assert_eq!(
            field.check_utf16_units(cap + 1),
            Err(HostApiError::TooLarge),
            "{field:?}"
        );
        // One unit, three bytes: the pre-check passes and the exact check refuses.
        let wide = "€".repeat(cap);
        assert_eq!(field.check_utf16_units(wide.encode_utf16().count()), Ok(()));
        assert_eq!(field.validate(&wide), Err(HostApiError::TooLarge));
    }
}

#[test]
fn title_and_id_must_not_be_empty_and_the_rest_may_be() {
    for field in FIELDS {
        let required = matches!(field, NotificationField::Title | NotificationField::Id);
        let expected = if required {
            Err(HostApiError::InvalidArgument)
        } else {
            Ok(())
        };
        assert_eq!(field.validate(""), expected, "{field:?}");
    }
}

#[test]
fn control_characters_follow_each_fields_rule() {
    use NotificationField::{Body, Data, Id, Subtitle, Title};
    let refused = Err(HostApiError::InvalidArgument);
    for field in FIELDS {
        assert_eq!(field.validate("a\0b"), refused, "NUL in {field:?}");
        // DEL and C1 controls are not C0 and pass everywhere.
        assert_eq!(field.validate("a\u{7f}\u{85}b"), Ok(()), "{field:?}");
        assert_eq!(field.validate("a b"), Ok(()), "{field:?}");
    }
    for field in [Title, Subtitle, Id] {
        for control in ['\u{1}', '\n', '\t', '\r', '\u{1f}'] {
            assert_eq!(
                field.validate(&format!("a{control}b")),
                refused,
                "{field:?}"
            );
        }
    }
    assert_eq!(Body.validate("line\nnext\tcolumn"), Ok(()));
    for control in ['\u{1}', '\r', '\u{1b}', '\u{1f}'] {
        assert_eq!(Body.validate(&format!("a{control}b")), refused);
    }
    assert_eq!(Data.validate("{\"a\":\"\u{1}\r\n\t\u{1f}\"}"), Ok(()));
}

#[test]
fn a_request_reports_its_first_bad_field_in_order() {
    let mut request = NotificationRequest {
        title: "New message".into(),
        subtitle: Some("From Sam".into()),
        body: Some("Lunch?\nAt noon".into()),
        id: Some("chat-7".into()),
        data: Some("{\"chat\":7}".into()),
        sound: true,
    };
    assert_eq!(request.validate(), Ok(()));
    assert_eq!(post("Title only").validate(), Ok(()));
    request.data = Some("\0".into());
    assert_eq!(request.validate(), Err(HostApiError::InvalidArgument));
    request.id = Some("a".repeat(MAX_NOTIFICATION_ID_BYTES + 1));
    assert_eq!(request.validate(), Err(HostApiError::TooLarge));
    request.body = Some("\r".into());
    request.subtitle = Some("a".repeat(MAX_NOTIFICATION_SUBTITLE_BYTES + 1));
    assert_eq!(request.validate(), Err(HostApiError::TooLarge));
    request.title = String::new();
    assert_eq!(request.validate(), Err(HostApiError::InvalidArgument));
}

#[test]
fn commands_name_their_op_bucket_and_check_only_post_fields() {
    let bad = NotificationCommand::Post(post(""));
    for (command, op, kind) in [
        (NotificationCommand::Listen, NotificationOp::Listen, None),
        (
            NotificationCommand::GetPermission,
            NotificationOp::GetPermission,
            Some(HostApiRateKind::NotificationQuery),
        ),
        (
            NotificationCommand::RequestPermission,
            NotificationOp::RequestPermission,
            Some(HostApiRateKind::NotificationQuery),
        ),
        (
            NotificationCommand::Post(post("Hi")),
            NotificationOp::Post,
            Some(HostApiRateKind::NotificationPost),
        ),
    ] {
        assert_eq!(command.op(), op);
        assert_eq!(command.rate_kind(), kind);
        assert_eq!(command.validate(), Ok(()));
    }
    assert_eq!(bad.validate(), Err(HostApiError::InvalidArgument));
}

#[test]
fn ops_and_permissions_have_fixed_spellings() {
    assert_eq!(
        NotificationOp::SPELLINGS,
        ["listen", "get_permission", "request_permission", "post"]
    );
    assert_eq!(
        NotificationPermission::SPELLINGS,
        ["granted", "denied", "undetermined", "unavailable"]
    );
}

#[test]
fn authorization_status_maps_unknown_values_to_denied() {
    use NotificationPermission::{Denied, Granted, Undetermined};
    for (status, permission) in [
        (0, Undetermined),
        (1, Denied),
        (2, Granted),
        (3, Granted),
        (4, Granted),
        (5, Denied),
        (-1, Denied),
        (isize::MAX, Denied),
        (isize::MIN, Denied),
    ] {
        assert_eq!(
            NotificationPermission::from_authorization_status(status),
            permission,
            "{status}"
        );
    }
}

#[test]
fn new_error_codes_and_policy_default() {
    assert_eq!(HostApiError::NotAllowed.code(), "not_allowed");
    assert_eq!(
        HostApiError::NotificationFailed.code(),
        "notification_failed"
    );
    assert_eq!(
        HostApiError::NotificationFailed.to_string(),
        "host API: notification_failed"
    );
    assert!(crate::HostApiPolicy::default().notifications);
}

#[test]
fn the_post_bucket_holds_ten_and_refills_one_every_three_seconds() {
    let post = HostApiRateKind::NotificationPost;
    let mut limiter = HostApiRateLimiter::new(Duration::ZERO);
    for _ in 0..10 {
        assert_eq!(limiter.admit(post, Duration::ZERO, Ok(())), Ok(()));
    }
    assert_eq!(
        limiter.admit(post, Duration::ZERO, Ok(())),
        Err(HostApiError::RateLimited)
    );
    let refill = Duration::from_secs(3);
    assert_eq!(
        limiter.admit(
            post,
            refill.checked_sub(Duration::from_nanos(1)).unwrap(),
            Ok(())
        ),
        Err(HostApiError::RateLimited)
    );
    assert_eq!(limiter.admit(post, refill, Ok(())), Ok(()));
    assert_eq!(
        limiter.admit(post, refill, Ok(())),
        Err(HostApiError::RateLimited)
    );
    // A long pause refills to the burst, never past it.
    let later = refill * 100;
    for _ in 0..10 {
        assert_eq!(limiter.admit(post, later, Ok(())), Ok(()));
    }
    assert_eq!(
        limiter.admit(post, later, Ok(())),
        Err(HostApiError::RateLimited)
    );
}

#[test]
fn the_query_bucket_is_its_own_and_takes_ten_a_second_with_burst_two() {
    let query = HostApiRateKind::NotificationQuery;
    let mut limiter = HostApiRateLimiter::new(Duration::ZERO);
    for _ in 0..2 {
        assert_eq!(limiter.admit(query, Duration::ZERO, Ok(())), Ok(()));
    }
    assert_eq!(
        limiter.admit(query, Duration::ZERO, Ok(())),
        Err(HostApiError::RateLimited)
    );
    assert_eq!(
        limiter.admit(query, Duration::from_nanos(99_999_999), Ok(())),
        Err(HostApiError::RateLimited)
    );
    assert_eq!(
        limiter.admit(query, Duration::from_millis(100), Ok(())),
        Ok(())
    );
    // Spent notification buckets leave every other bucket full.
    for kind in [
        HostApiRateKind::NotificationPost,
        HostApiRateKind::Clipboard,
        HostApiRateKind::CanOpenUrl,
        HostApiRateKind::OpenUrl,
    ] {
        assert_eq!(
            limiter.admit(kind, Duration::from_millis(100), Ok(())),
            Ok(()),
            "{kind:?}"
        );
    }
    // A refused prerequisite takes no token.
    let mut limiter = HostApiRateLimiter::new(Duration::ZERO);
    for _ in 0..3 {
        assert_eq!(
            limiter.admit(query, Duration::ZERO, Err(HostApiError::NotAllowed)),
            Err(HostApiError::NotAllowed)
        );
    }
    assert_eq!(limiter.admit(query, Duration::ZERO, Ok(())), Ok(()));
}

#[test]
fn results_must_answer_their_op_and_bound_the_posted_id() {
    let permission = NotificationResult::Permission(NotificationPermission::Granted);
    let posted = NotificationResult::Posted("a".repeat(MAX_NOTIFICATION_ID_BYTES));
    assert_eq!(
        NotificationResult::Listening.validate(NotificationOp::Listen),
        Ok(())
    );
    assert_eq!(permission.validate(NotificationOp::GetPermission), Ok(()));
    assert_eq!(
        permission.validate(NotificationOp::RequestPermission),
        Ok(())
    );
    assert_eq!(posted.validate(NotificationOp::Post), Ok(()));
    for (result, op) in [
        (&NotificationResult::Listening, NotificationOp::Post),
        (&permission, NotificationOp::Listen),
        (&permission, NotificationOp::Post),
        (&posted, NotificationOp::GetPermission),
    ] {
        assert_eq!(result.validate(op), Err(HostApiReplyError::Kind), "{op:?}");
    }
    assert_eq!(
        NotificationResult::Posted("a".repeat(MAX_NOTIFICATION_ID_BYTES + 1))
            .validate(NotificationOp::Post),
        Err(HostApiReplyError::TooLarge)
    );
}

#[test]
fn a_click_is_dropped_for_a_bad_id_and_loses_only_bad_data() {
    let response = NotificationResponse::from_os("chat-7".into(), Some("7".into())).unwrap();
    assert_eq!((response.id(), response.data()), ("chat-7", Some("7")));
    assert_eq!(
        response.into_parts(),
        ("chat-7".to_owned(), Some("7".to_owned()))
    );
    for id in [
        String::new(),
        "a".repeat(MAX_NOTIFICATION_ID_BYTES + 1),
        "a\nb".into(),
        "a\0b".into(),
    ] {
        assert_eq!(NotificationResponse::from_os(id, None), None);
    }
    let at_cap = "a".repeat(MAX_NOTIFICATION_DATA_BYTES);
    let kept = NotificationResponse::from_os("a".into(), Some(at_cap.clone())).unwrap();
    assert_eq!(kept.data(), Some(at_cap.as_str()));
    for data in ["a".repeat(MAX_NOTIFICATION_DATA_BYTES + 1), "a\0b".into()] {
        let nulled = NotificationResponse::from_os("a".into(), Some(data)).unwrap();
        assert_eq!((nulled.id(), nulled.data()), ("a", None));
    }
}

#[test]
fn debug_shows_byte_lengths_never_text() {
    let secret = "secret";
    let request = NotificationRequest {
        title: secret.into(),
        subtitle: Some(secret.into()),
        body: Some(secret.into()),
        id: Some(secret.into()),
        data: Some(secret.into()),
        sound: true,
    };
    let command = NotificationCommand::Post(request.clone());
    let result = NotificationResult::Posted(secret.into());
    let response = NotificationResponse::from_os(secret.into(), Some(secret.into())).unwrap();
    for debug in [
        format!("{request:?}"),
        format!("{command:#?}"),
        format!("{result:?}"),
        format!("{response:?}"),
    ] {
        assert!(!debug.contains(secret), "{debug}");
        assert!(debug.contains("_bytes"), "{debug}");
    }
    assert!(format!("{request:?}").contains("title_bytes: 6"));
    assert_eq!(format!("{:?}", NotificationResult::Listening), "Listening");
}

#[test]
fn call_and_click_queues_hold_the_design_numbers() {
    assert_eq!(MAX_PENDING_NOTIFICATION_REQUESTS, 8);
    assert_eq!(MAX_QUEUED_NOTIFICATION_RESPONSES, 16);
}

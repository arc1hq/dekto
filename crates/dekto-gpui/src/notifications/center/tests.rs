//! The macOS notification centre's plain rules (ntf-2b): the eligibility guard, what a
//! post sets on its content, the data's round trip through user info, a click bounded
//! before it is converted, the error domain mapping, generated ids and the once-only
//! completion. No test names `UNUserNotificationCenter` or creates a `UserNotifications`
//! object (only the error domain constant is read): in a test binary, outside any `.app`,
//! the centre's first touch aborts the process. Prompting, posting and clicks are checked on screen.

use crate::notifications::{
    ErrorDomain, OsError,
    center::{
        Content, Done, Once, bounded, clicked, eligible, new_id, os_error, plan, posted_data,
        process_eligible, text, user_info,
    },
};
use dekto_core::{
    MAX_NOTIFICATION_DATA_BYTES, MAX_NOTIFICATION_ID_BYTES, NotificationField, NotificationRequest,
};
use objc2_foundation::{NSDictionary, NSNumber, NSString};
use std::{
    cell::Cell,
    sync::{Arc, Mutex},
};

#[test]
fn only_a_bundle_with_an_identifier_and_an_app_path_is_eligible() {
    for (identifier, path) in [
        (None, "/Applications/Gallery.app"),
        (Some(""), "/Applications/Gallery.app"),
        (Some("dev.dekto.gallery"), "/a/b"),
        // A bare executable with an embedded Info.plist: its bundle is its directory.
        (Some("dev.dekto.gallery"), "/tmp/target/debug"),
        (Some("dev.dekto.gallery"), "/a/app"),
        (Some("dev.dekto.gallery"), "/a/Gallery.app.backup"),
        (Some("dev.dekto.gallery"), "/a/.app"),
        (Some("dev.dekto.gallery"), ""),
    ] {
        assert!(!eligible(identifier, path), "{identifier:?} {path}");
    }
    for path in [
        "/Applications/Gallery.app",
        "/a/B.APP",
        "/a/B.App/",
        "/Users/me/app/node_modules/.cache/dekto/dev-app.noindex/Gallery Dev.app",
    ] {
        assert!(eligible(Some("dev.dekto.gallery"), path), "{path}");
    }
}

#[test]
fn this_test_process_is_not_eligible() {
    // The test binary is a bare executable: the guard must refuse it, or the first
    // notification call of any test that reaches the production platform would abort.
    assert!(!process_eligible());
}

fn request() -> NotificationRequest {
    NotificationRequest {
        title: "Saved".into(),
        subtitle: None,
        body: None,
        id: None,
        data: None,
        sound: false,
    }
}

#[test]
fn a_post_sets_only_its_title_when_it_gives_nothing_else() {
    assert_eq!(plan(&request()), [Content::Title("Saved".into())]);
}

#[test]
fn a_post_sets_every_field_it_gives_in_order() {
    let full = NotificationRequest {
        subtitle: Some("Report".into()),
        body: Some("All 3 files".into()),
        id: Some("save-1".into()),
        data: Some("{\"file\":1}".into()),
        sound: true,
        ..request()
    };
    assert_eq!(
        plan(&full),
        [
            Content::Title("Saved".into()),
            Content::Subtitle("Report".into()),
            Content::Body("All 3 files".into()),
            Content::Data("{\"file\":1}".into()),
            Content::Sound,
        ]
    );
}

#[test]
fn an_empty_subtitle_or_body_is_never_passed_but_empty_data_is_kept() {
    let empty = NotificationRequest {
        subtitle: Some(String::new()),
        body: Some(String::new()),
        data: Some(String::new()),
        ..request()
    };
    assert_eq!(
        plan(&empty),
        [Content::Title("Saved".into()), Content::Data(String::new()),]
    );
}

#[test]
fn data_posted_in_user_info_reads_back_as_the_same_string() {
    for data in [
        "",
        "plain",
        "ünïcode ✓ 🎉",
        &"x".repeat(MAX_NOTIFICATION_DATA_BYTES),
    ] {
        let read = posted_data(&user_info(data)).unwrap();
        assert_eq!(read.to_string(), data);
    }
}

#[test]
fn user_info_without_data_has_none() {
    assert!(posted_data(&NSDictionary::new()).is_none());
}

#[test]
fn only_a_string_is_text() {
    let string = NSString::from_str("data");
    assert_eq!(text(&string).map(ToString::to_string), Some("data".into()));
    let number = NSNumber::new_i32(7);
    assert!(text(&number).is_none());
}

#[test]
fn text_over_its_cap_is_never_converted() {
    let conversions = Cell::new(0);
    let convert = || {
        conversions.set(conversions.get() + 1);
        "converted".to_owned()
    };
    assert_eq!(
        bounded(
            NotificationField::Id,
            MAX_NOTIFICATION_ID_BYTES + 1,
            convert
        ),
        None
    );
    assert_eq!(conversions.get(), 0);
    assert_eq!(
        bounded(NotificationField::Id, MAX_NOTIFICATION_ID_BYTES, convert),
        Some("converted".into())
    );
    assert_eq!(conversions.get(), 1);
}

#[test]
fn a_click_on_the_notification_gives_its_id_and_data() {
    let id = NSString::from_str("save-1");
    let data = NSString::from_str("{\"file\":1}");
    assert_eq!(
        clicked(true, &id, Some(&data)),
        Some(("save-1".into(), Some("{\"file\":1}".into())))
    );
    assert_eq!(clicked(true, &id, None), Some(("save-1".into(), None)));
}

#[test]
fn another_action_is_not_a_click() {
    let id = NSString::from_str("save-1");
    assert_eq!(clicked(false, &id, None), None);
}

#[test]
fn a_click_whose_id_is_over_its_cap_is_dropped() {
    let at_cap = NSString::from_str(&"i".repeat(MAX_NOTIFICATION_ID_BYTES));
    assert!(clicked(true, &at_cap, None).is_some());
    let over = NSString::from_str(&"i".repeat(MAX_NOTIFICATION_ID_BYTES + 1));
    assert_eq!(clicked(true, &over, None), None);
}

#[test]
fn data_over_its_cap_becomes_none() {
    let id = NSString::from_str("save-1");
    let at_cap = NSString::from_str(&"d".repeat(MAX_NOTIFICATION_DATA_BYTES));
    assert_eq!(
        clicked(true, &id, Some(&at_cap)).map(|(_, data)| data.map(|data| data.len())),
        Some(Some(MAX_NOTIFICATION_DATA_BYTES))
    );
    let over = NSString::from_str(&"d".repeat(MAX_NOTIFICATION_DATA_BYTES + 1));
    assert_eq!(
        clicked(true, &id, Some(&over)),
        Some(("save-1".into(), None))
    );
}

#[test]
fn the_notification_framework_s_domain_is_told_apart() {
    assert_eq!(
        os_error(&NSString::from_str("UNErrorDomain"), 1),
        OsError {
            domain: ErrorDomain::UserNotifications,
            code: 1,
        }
    );
    assert_eq!(
        os_error(&NSString::from_str("NSCocoaErrorDomain"), 1),
        OsError {
            domain: ErrorDomain::Other,
            code: 1,
        }
    );
}

#[test]
fn generated_ids_are_unique_and_pass_the_id_rule() {
    let first = new_id();
    let second = new_id();
    assert_ne!(first, second);
    for id in [first, second] {
        assert_eq!(id.len(), 36, "{id}");
        assert_eq!(NotificationField::Id.validate(&id), Ok(()));
    }
}

/// The values a [`recorder`]'s `done` was called with.
type Recorded = Arc<Mutex<Vec<u32>>>;

/// A `done` that records what it was called with.
fn recorder() -> (Done<u32>, Recorded) {
    let calls = Recorded::default();
    let recorded = calls.clone();
    (
        Box::new(move |value| recorded.lock().unwrap().push(value)),
        calls,
    )
}

#[test]
fn a_completion_settles_once_with_the_first_answer() {
    let (done, calls) = recorder();
    let once = Once::new(done, || 0);
    once.call(1);
    once.call(2);
    drop(once);
    assert_eq!(*calls.lock().unwrap(), [1]);
}

#[test]
fn a_completion_released_unanswered_settles_with_its_fallback() {
    let (done, calls) = recorder();
    drop(Once::new(done, || 9));
    assert_eq!(*calls.lock().unwrap(), [9]);
}

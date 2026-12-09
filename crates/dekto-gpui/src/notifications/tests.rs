//! The process's notification centre (ntf-2a): installed at the first call and never at
//! launch, refusals in order before the system is asked, the process-wide rate buckets
//! on the executor's clock, second steps taken back to the main thread, clicks bounded
//! and delivered there, the command-loop arms that queue, run and refuse calls, the
//! production platform refusing a test process (ntf-2b), and a `dekto dev` quit removing
//! delivered notifications (ntf-6).
use super::session_support::{Stage, first_batch};
use super::*;
use crate::notifications::{
    Centre, ErrorDomain, FOLLOW_UP_QUEUE, Notifications, OsError, Pending, Platform,
    RESPONSE_QUEUE, Responses, create, execute, native, remove_all_delivered,
};
use crate::{Handle, NotificationResponses, Options, RunHooks};
use dekto_core::{
    HostApiError, HostApiPolicy, MAX_NOTIFICATION_DATA_BYTES, MAX_NOTIFICATION_ID_BYTES,
    NOTIFICATION_POST_BURST, NOTIFICATION_POST_INTERVAL, NotificationCommand,
    NotificationPermission, NotificationRequest, NotificationResponse, NotificationResult,
};
use gpui::TestAppContext;
use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, atomic::AtomicBool, atomic::Ordering, mpsc};
use std::time::Duration;

type Answer = Result<NotificationResult, HostApiError>;
type PermissionDone = Box<dyn FnOnce(NotificationPermission) + Send>;
type OsDone = Box<dyn FnOnce(Result<(), OsError>) + Send>;

/// What the fake platform was asked, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Call {
    Install,
    Permission,
    Request,
    Add {
        id: String,
        request: NotificationRequest,
    },
    NewId,
    RemoveAll,
}

/// A platform that records every call and holds each completion until the test gives
/// the system's answer.
#[derive(Default)]
struct Fake {
    /// The process cannot use notifications: installing gives no centre.
    ineligible: bool,
    calls: RefCell<Vec<Call>>,
    permissions: RefCell<VecDeque<PermissionDone>>,
    requests: RefCell<VecDeque<OsDone>>,
    adds: RefCell<VecDeque<OsDone>>,
    responses: RefCell<Option<Responses>>,
    ids: Cell<u32>,
}

impl Fake {
    fn record(&self, call: Call) {
        self.calls.borrow_mut().push(call);
    }

    /// The calls since the last time they were taken.
    fn take_calls(&self) -> Vec<Call> {
        self.calls.take()
    }

    /// Answers the oldest permission read still waiting.
    fn answer_permission(&self, permission: NotificationPermission) {
        self.answer_permission_at(0, permission);
    }

    fn answer_permission_at(&self, index: usize, permission: NotificationPermission) {
        let done = self.permissions.borrow_mut().remove(index).unwrap();
        done(permission);
    }

    fn answer_request(&self, result: Result<(), OsError>) {
        let done = self.requests.borrow_mut().pop_front().unwrap();
        done(result);
    }

    fn answer_add(&self, result: Result<(), OsError>) {
        let done = self.adds.borrow_mut().pop_front().unwrap();
        done(result);
    }

    /// Where the installed centre posts clicks, as the system's delegate does.
    fn responses(&self) -> Responses {
        self.responses.borrow().clone().unwrap()
    }
}

struct FakePlatform(Rc<Fake>);

impl Platform for FakePlatform {
    fn install(&self, responses: Responses) -> Option<Rc<dyn Centre>> {
        self.0.record(Call::Install);
        if self.0.ineligible {
            return None;
        }
        *self.0.responses.borrow_mut() = Some(responses);
        Some(self.0.clone())
    }
}

impl Centre for Fake {
    fn permission(&self, done: PermissionDone) {
        self.record(Call::Permission);
        self.permissions.borrow_mut().push_back(done);
    }

    fn request_permission(&self, done: OsDone) {
        self.record(Call::Request);
        self.requests.borrow_mut().push_back(done);
    }

    fn add(&self, request: &NotificationRequest, id: &str, done: OsDone) {
        self.record(Call::Add {
            id: id.into(),
            request: request.clone(),
        });
        self.adds.borrow_mut().push_back(done);
    }

    fn new_id(&self) -> String {
        self.record(Call::NewId);
        self.ids.set(self.ids.get() + 1);
        format!("fake-{}", self.ids.get())
    }

    fn remove_all_delivered(&self) {
        self.record(Call::RemoveAll);
    }
}

/// Where one call's replies land.
#[derive(Clone, Default)]
struct Reply(Arc<Mutex<Vec<Answer>>>);

impl Reply {
    fn taken(&self) -> Vec<Answer> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}

/// A test app with the process's notification slot on a fake platform.
struct Bench {
    app: TestAppContext,
    fake: Rc<Fake>,
    clicks: Arc<Mutex<Vec<NotificationResponse>>>,
}

impl Bench {
    fn new() -> Self {
        Self::with(Fake::default(), HostApiPolicy::default())
    }

    fn with(fake: Fake, host_api_policy: HostApiPolicy) -> Self {
        Self::configured(
            fake,
            Options {
                host_api_policy,
                ..Options::default()
            },
        )
    }

    /// A bench whose quit removes delivered notifications, as `dekto dev`'s does.
    fn removing_at_quit(fake: Fake) -> Self {
        Self::configured(
            fake,
            Options {
                remove_delivered_notifications_at_quit: true,
                ..Options::default()
            },
        )
    }

    fn configured(fake: Fake, options: Options) -> Self {
        let fake = Rc::new(fake);
        Self::on_with(Rc::new(FakePlatform(fake.clone())), fake, options)
    }

    /// A bench on `platform`; `fake` records only what `platform` sends it.
    fn on(platform: Rc<dyn Platform>, fake: Rc<Fake>, host_api_policy: HostApiPolicy) -> Self {
        let options = Options {
            host_api_policy,
            ..Options::default()
        };
        Self::on_with(platform, fake, options)
    }

    /// A bench on `platform` with `options`, whose clicks it records.
    fn on_with(platform: Rc<dyn Platform>, fake: Rc<Fake>, options: Options) -> Self {
        let app = TestAppContext::single();
        let clicks = Arc::<Mutex<Vec<NotificationResponse>>>::default();
        let delivered = clicks.clone();
        let options = Options {
            notification_responses: NotificationResponses::new(move |response| {
                delivered.lock().unwrap().push(response);
            }),
            ..options
        };
        app.update(|cx| create(platform, &options, cx));
        Self { app, fake, clicks }
    }

    /// Runs `command` for a session that has not stopped.
    fn call(&mut self, command: NotificationCommand) -> Reply {
        self.call_for(command, &Arc::default())
    }

    fn call_for(&mut self, command: NotificationCommand, stopped: &Arc<AtomicBool>) -> Reply {
        let reply = Reply::default();
        let answers = reply.0.clone();
        let pending = Pending {
            command,
            stopped: stopped.clone(),
            complete: Box::new(move |answer| answers.lock().unwrap().push(answer)),
        };
        self.app.update(|cx| execute(pending, cx));
        reply
    }

    /// The main thread's turn: second steps and clicks are taken off their queues.
    fn park(&mut self) {
        self.app.run_until_parked();
    }

    fn advance(&mut self, duration: Duration) {
        self.app.executor().advance_clock(duration);
        self.app.run_until_parked();
    }

    fn clicks(&self) -> Vec<NotificationResponse> {
        std::mem::take(&mut *self.clicks.lock().unwrap())
    }
}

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

fn post_with_id(id: &str) -> NotificationCommand {
    NotificationCommand::Post(NotificationRequest {
        id: Some(id.into()),
        ..post("Hello")
    })
}

fn permission(permission: NotificationPermission) -> NotificationResult {
    NotificationResult::Permission(permission)
}

fn posted(id: &str) -> NotificationResult {
    NotificationResult::Posted(id.into())
}

const NOT_ALLOWED: OsError = OsError {
    domain: ErrorDomain::UserNotifications,
    code: 1,
};

/// Every op, in the order the tests run them.
fn every_op() -> [NotificationCommand; 4] {
    [
        NotificationCommand::Listen,
        NotificationCommand::GetPermission,
        NotificationCommand::RequestPermission,
        NotificationCommand::Post(post("Hello")),
    ]
}

/// What each of [`every_op`] answers where notifications are unavailable.
fn unavailable_answers() -> Vec<Vec<Answer>> {
    vec![
        vec![Ok(NotificationResult::Listening)],
        vec![Ok(permission(NotificationPermission::Unavailable))],
        vec![Err(HostApiError::Unavailable)],
        vec![Err(HostApiError::Unavailable)],
    ]
}

#[test]
fn the_slot_touches_nothing_until_the_first_call() {
    let mut bench = Bench::new();
    bench.advance(Duration::from_secs(10));
    assert_eq!(bench.fake.take_calls(), []);
    bench.call(NotificationCommand::GetPermission);
    assert_eq!(bench.fake.take_calls(), [Call::Install, Call::Permission]);
}

#[test]
fn listen_installs_the_centre_once_takes_no_token_and_resolves() {
    let mut bench = Bench::new();
    for _ in 0..5 {
        let reply = bench.call(NotificationCommand::Listen);
        assert_eq!(reply.taken(), [Ok(NotificationResult::Listening)]);
    }
    assert_eq!(bench.fake.take_calls(), [Call::Install]);
    for _ in 0..2 {
        bench.call(NotificationCommand::GetPermission);
    }
    assert_eq!(
        bench.fake.take_calls(),
        [Call::Permission, Call::Permission]
    );
}

#[test]
fn an_ineligible_process_answers_unavailable_and_is_never_asked_again() {
    let mut bench = Bench::with(
        Fake {
            ineligible: true,
            ..Fake::default()
        },
        HostApiPolicy::default(),
    );
    for _ in 0..3 {
        let answers: Vec<_> = every_op()
            .into_iter()
            .map(|command| bench.call(command).taken())
            .collect();
        assert_eq!(answers, unavailable_answers());
    }
    assert_eq!(bench.fake.take_calls(), [Call::Install]);
}

#[test]
fn the_production_platform_is_unavailable_in_a_test_process() {
    // A test binary is not inside a `.app`. On macOS the guard must refuse it before the
    // system's centre is touched: a touch aborts this process instead of failing here.
    let mut bench = Bench::on(native(), Rc::default(), HostApiPolicy::default());
    for _ in 0..2 {
        let answers: Vec<_> = every_op()
            .into_iter()
            .map(|command| bench.call(command).taken())
            .collect();
        assert_eq!(answers, unavailable_answers());
    }
}

#[test]
fn policy_off_answers_unavailable_without_asking_the_platform() {
    let mut bench = Bench::with(
        Fake::default(),
        HostApiPolicy {
            notifications: false,
            ..HostApiPolicy::default()
        },
    );
    let answers: Vec<_> = every_op()
        .into_iter()
        .map(|command| bench.call(command).taken())
        .collect();
    assert_eq!(answers, unavailable_answers());
    assert_eq!(bench.fake.take_calls(), []);
}

#[test]
fn a_process_with_no_slot_answers_as_an_unavailable_one() {
    let app = TestAppContext::single();
    let answers: Vec<_> = every_op()
        .into_iter()
        .map(|command| {
            let reply = Reply::default();
            let answers = reply.0.clone();
            let pending = Pending {
                command,
                stopped: Arc::default(),
                complete: Box::new(move |answer| answers.lock().unwrap().push(answer)),
            };
            app.update(|cx| execute(pending, cx));
            reply.taken()
        })
        .collect();
    assert_eq!(answers, unavailable_answers());
}

#[test]
fn a_stopped_session_s_call_reaches_nothing_and_takes_no_token() {
    let mut bench = Bench::new();
    let stopped = Arc::new(AtomicBool::new(true));
    for _ in 0..3 {
        for command in every_op() {
            assert_eq!(
                bench.call_for(command, &stopped).taken(),
                [Err(HostApiError::Stopped)]
            );
        }
    }
    assert_eq!(bench.fake.take_calls(), []);
    for _ in 0..2 {
        assert_eq!(bench.call(NotificationCommand::GetPermission).taken(), []);
    }
}

#[test]
fn a_post_is_checked_again_after_the_install_and_before_its_token() {
    let mut bench = Bench::new();
    for refused in [post(""), post("a\u{1}b")] {
        assert_eq!(
            bench.call(NotificationCommand::Post(refused)).taken(),
            [Err(HostApiError::InvalidArgument)]
        );
    }
    let over = "x".repeat(dekto_core::MAX_NOTIFICATION_TITLE_BYTES + 1);
    assert_eq!(
        bench.call(NotificationCommand::Post(post(&over))).taken(),
        [Err(HostApiError::TooLarge)]
    );
    assert_eq!(bench.fake.take_calls(), [Call::Install]);
    for _ in 0..NOTIFICATION_POST_BURST {
        assert_eq!(bench.call(post_with_id("a")).taken(), []);
    }
}

#[test]
fn posts_share_one_process_bucket_whatever_the_session() {
    let mut bench = Bench::new();
    let sessions = [Arc::default(), Arc::default()];
    for index in 0..NOTIFICATION_POST_BURST {
        let session = &sessions[usize::from(index % 2 == 1)];
        assert_eq!(bench.call_for(post_with_id("a"), session).taken(), []);
    }
    assert_eq!(
        bench.call_for(post_with_id("a"), &sessions[1]).taken(),
        [Err(HostApiError::RateLimited)]
    );
    bench.advance(
        NOTIFICATION_POST_INTERVAL
            .checked_sub(Duration::from_millis(1))
            .unwrap(),
    );
    assert_eq!(
        bench.call_for(post_with_id("a"), &sessions[0]).taken(),
        [Err(HostApiError::RateLimited)]
    );
    bench.advance(Duration::from_millis(1));
    assert_eq!(bench.call_for(post_with_id("a"), &sessions[0]).taken(), []);
    assert_eq!(
        bench.call_for(post_with_id("a"), &sessions[1]).taken(),
        [Err(HostApiError::RateLimited)]
    );
}

#[test]
fn permission_reads_and_requests_share_the_query_bucket() {
    let mut bench = Bench::new();
    assert_eq!(bench.call(NotificationCommand::GetPermission).taken(), []);
    assert_eq!(
        bench.call(NotificationCommand::RequestPermission).taken(),
        []
    );
    for command in [
        NotificationCommand::GetPermission,
        NotificationCommand::RequestPermission,
    ] {
        assert_eq!(
            bench.call(command).taken(),
            [Err(HostApiError::RateLimited)]
        );
    }
    // Posts have their own bucket, and `listen` takes no token.
    assert_eq!(bench.call(post_with_id("a")).taken(), []);
    assert_eq!(
        bench.call(NotificationCommand::Listen).taken(),
        [Ok(NotificationResult::Listening)]
    );
    bench.advance(Duration::from_millis(100));
    assert_eq!(bench.call(NotificationCommand::GetPermission).taken(), []);
}

#[test]
fn get_permission_resolves_what_the_system_reads_where_it_answers() {
    let mut bench = Bench::new();
    let reply = bench.call(NotificationCommand::GetPermission);
    assert_eq!(reply.taken(), []);
    let done = bench.fake.permissions.borrow_mut().pop_front().unwrap();
    std::thread::spawn(move || done(NotificationPermission::Granted))
        .join()
        .unwrap();
    // Settled on the system's thread, before the main thread's turn.
    assert_eq!(
        reply.taken(),
        [Ok(permission(NotificationPermission::Granted))]
    );
}

#[test]
fn a_request_reads_the_permission_it_left_on_the_main_thread() {
    let mut bench = Bench::new();
    let reply = bench.call(NotificationCommand::RequestPermission);
    assert_eq!(bench.fake.take_calls(), [Call::Install, Call::Request]);
    let done = bench.fake.requests.borrow_mut().pop_front().unwrap();
    std::thread::spawn(move || done(Ok(()))).join().unwrap();
    assert_eq!(bench.fake.take_calls(), []);
    bench.park();
    assert_eq!(bench.fake.take_calls(), [Call::Permission]);
    assert_eq!(reply.taken(), []);
    bench.fake.answer_permission(NotificationPermission::Denied);
    assert_eq!(
        reply.taken(),
        [Ok(permission(NotificationPermission::Denied))]
    );
}

#[test]
fn a_refused_request_rejects_notification_failed_and_reads_nothing() {
    let mut bench = Bench::new();
    for error in [
        NOT_ALLOWED,
        OsError {
            domain: ErrorDomain::Other,
            code: 7,
        },
    ] {
        let reply = bench.call(NotificationCommand::RequestPermission);
        bench.fake.answer_request(Err(error));
        bench.park();
        assert_eq!(reply.taken(), [Err(HostApiError::NotificationFailed)]);
        bench.advance(Duration::from_millis(100));
    }
    assert_eq!(
        bench.fake.take_calls(),
        [Call::Install, Call::Request, Call::Request]
    );
}

#[test]
fn a_post_without_permission_is_not_allowed_and_never_added() {
    let mut bench = Bench::new();
    for refused in [
        NotificationPermission::Undetermined,
        NotificationPermission::Denied,
        NotificationPermission::Unavailable,
    ] {
        let reply = bench.call(post_with_id("a"));
        bench.fake.answer_permission(refused);
        bench.park();
        assert_eq!(reply.taken(), [Err(HostApiError::NotAllowed)]);
    }
    assert_eq!(
        bench.fake.take_calls(),
        [
            Call::Install,
            Call::Permission,
            Call::Permission,
            Call::Permission
        ]
    );
}

#[test]
fn an_allowed_post_is_added_with_its_id_and_fields_on_the_main_thread() {
    let mut bench = Bench::new();
    let request = NotificationRequest {
        title: "Ada".into(),
        subtitle: Some("Lovelace".into()),
        body: Some("Line one\nline two".into()),
        id: Some("chat-1".into()),
        data: Some("{\"chat\":1}".into()),
        sound: true,
    };
    let reply = bench.call(NotificationCommand::Post(request.clone()));
    let done = bench.fake.permissions.borrow_mut().pop_front().unwrap();
    std::thread::spawn(move || done(NotificationPermission::Granted))
        .join()
        .unwrap();
    assert_eq!(bench.fake.take_calls(), [Call::Install, Call::Permission]);
    bench.park();
    assert_eq!(
        bench.fake.take_calls(),
        [Call::Add {
            id: "chat-1".into(),
            request
        }]
    );
    assert_eq!(reply.taken(), []);
    bench.fake.answer_add(Ok(()));
    assert_eq!(reply.taken(), [Ok(posted("chat-1"))]);
}

#[test]
fn a_post_without_an_id_is_added_under_a_new_one() {
    let mut bench = Bench::new();
    let reply = bench.call(NotificationCommand::Post(post("Hello")));
    bench
        .fake
        .answer_permission(NotificationPermission::Granted);
    bench.park();
    bench.fake.answer_add(Ok(()));
    assert_eq!(reply.taken(), [Ok(posted("fake-1"))]);
    assert_eq!(
        bench.fake.take_calls(),
        [
            Call::Install,
            Call::NewId,
            Call::Permission,
            Call::Add {
                id: "fake-1".into(),
                request: post("Hello")
            }
        ]
    );
}

#[test]
fn a_refused_add_rejects_by_the_system_s_error() {
    let mut bench = Bench::new();
    for (error, refusal) in [
        (NOT_ALLOWED, HostApiError::NotAllowed),
        (
            OsError {
                domain: ErrorDomain::UserNotifications,
                code: 1401,
            },
            HostApiError::NotificationFailed,
        ),
        (
            OsError {
                domain: ErrorDomain::Other,
                code: 1,
            },
            HostApiError::NotificationFailed,
        ),
    ] {
        let reply = bench.call(post_with_id("a"));
        bench
            .fake
            .answer_permission(NotificationPermission::Granted);
        bench.park();
        bench.fake.answer_add(Err(error));
        assert_eq!(reply.taken(), [Err(refusal)]);
    }
}

#[test]
fn posts_are_added_in_the_order_the_system_allowed_them() {
    let mut bench = Bench::new();
    let first = bench.call(post_with_id("first"));
    let second = bench.call(post_with_id("second"));
    bench.fake.take_calls();
    bench
        .fake
        .answer_permission_at(1, NotificationPermission::Granted);
    bench.park();
    bench
        .fake
        .answer_permission(NotificationPermission::Granted);
    bench.park();
    let added: Vec<_> = bench
        .fake
        .take_calls()
        .into_iter()
        .map(|call| match call {
            Call::Add { id, .. } => id,
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    assert_eq!(added, ["second", "first"]);
    bench.fake.answer_add(Ok(()));
    assert_eq!(second.taken(), [Ok(posted("second"))]);
    assert_eq!(first.taken(), []);
    bench.fake.answer_add(Ok(()));
    assert_eq!(first.taken(), [Ok(posted("first"))]);
}

#[test]
fn a_session_stopped_while_the_permission_is_read_adds_nothing() {
    let mut bench = Bench::new();
    let stopped = Arc::new(AtomicBool::new(false));
    let reply = bench.call_for(post_with_id("a"), &stopped);
    stopped.store(true, Ordering::Release);
    bench
        .fake
        .answer_permission(NotificationPermission::Granted);
    bench.park();
    assert_eq!(reply.taken(), [Err(HostApiError::Stopped)]);
    assert_eq!(bench.fake.take_calls(), [Call::Install, Call::Permission]);
}

#[test]
fn second_steps_that_find_their_queue_full_reject_busy() {
    let mut bench = Bench::new();
    let replies: Vec<_> = (0..=FOLLOW_UP_QUEUE)
        .map(|_| {
            let reply = bench.call(NotificationCommand::RequestPermission);
            bench.advance(Duration::from_millis(100));
            reply
        })
        .collect();
    for reply in &replies {
        assert_eq!(reply.taken(), []);
        bench.fake.answer_request(Ok(()));
    }
    let (last, queued) = replies.split_last().unwrap();
    assert_eq!(last.taken(), [Err(HostApiError::Busy)]);
    bench.fake.take_calls();
    bench.park();
    assert_eq!(
        bench.fake.take_calls(),
        vec![Call::Permission; FOLLOW_UP_QUEUE]
    );
    for reply in queued {
        bench
            .fake
            .answer_permission(NotificationPermission::Granted);
        assert_eq!(
            reply.taken(),
            [Ok(permission(NotificationPermission::Granted))]
        );
    }
}

#[test]
fn a_second_step_after_the_slot_is_gone_rejects_stopped() {
    let mut bench = Bench::new();
    let reply = bench.call(NotificationCommand::RequestPermission);
    let slot = bench.app.update(gpui::App::remove_global::<Notifications>);
    drop(slot);
    bench.park();
    bench.fake.answer_request(Ok(()));
    assert_eq!(reply.taken(), [Err(HostApiError::Stopped)]);
}

#[test]
fn clicks_reach_the_sink_in_order_on_the_main_thread() {
    let mut bench = Bench::new();
    bench.call(NotificationCommand::Listen);
    let responses = bench.fake.responses();
    std::thread::spawn(move || {
        responses.offer("a".into(), Some("one".into()));
        responses.offer("b".into(), None);
    })
    .join()
    .unwrap();
    assert_eq!(bench.clicks(), []);
    bench.park();
    let clicks: Vec<_> = bench
        .clicks()
        .into_iter()
        .map(NotificationResponse::into_parts)
        .collect();
    assert_eq!(
        clicks,
        [("a".into(), Some("one".into())), ("b".into(), None)]
    );
}

#[test]
fn clicks_are_bounded_before_they_queue() {
    let mut bench = Bench::new();
    bench.call(NotificationCommand::Listen);
    let responses = bench.fake.responses();
    responses.offer("x".repeat(MAX_NOTIFICATION_ID_BYTES + 1), None);
    responses.offer(String::new(), Some("data".into()));
    responses.offer("x".repeat(MAX_NOTIFICATION_ID_BYTES), None);
    responses.offer(
        "long".into(),
        Some("d".repeat(MAX_NOTIFICATION_DATA_BYTES + 1)),
    );
    responses.offer("nul".into(), Some("a\0b".into()));
    bench.park();
    let clicks: Vec<_> = bench
        .clicks()
        .into_iter()
        .map(NotificationResponse::into_parts)
        .collect();
    assert_eq!(
        clicks,
        [
            ("x".repeat(MAX_NOTIFICATION_ID_BYTES), None),
            ("long".into(), None),
            ("nul".into(), None)
        ]
    );
}

#[test]
fn a_full_click_queue_drops_later_clicks() {
    let mut bench = Bench::new();
    bench.call(NotificationCommand::Listen);
    let responses = bench.fake.responses();
    for index in 0..=RESPONSE_QUEUE {
        responses.offer(format!("click-{index}"), None);
    }
    bench.park();
    let ids: Vec<_> = bench
        .clicks()
        .iter()
        .map(|click| click.id().to_owned())
        .collect();
    let expected: Vec<_> = (0..RESPONSE_QUEUE)
        .map(|index| format!("click-{index}"))
        .collect();
    assert_eq!(ids, expected);
}

#[test]
fn removing_delivered_notifications_never_installs_the_centre() {
    let mut bench = Bench::new();
    bench.app.update(|cx| remove_all_delivered(cx));
    assert_eq!(bench.fake.take_calls(), []);
    bench.call(NotificationCommand::Listen);
    bench.app.update(|cx| remove_all_delivered(cx));
    assert_eq!(bench.fake.take_calls(), [Call::Install, Call::RemoveAll]);
    let mut ineligible = Bench::with(
        Fake {
            ineligible: true,
            ..Fake::default()
        },
        HostApiPolicy::default(),
    );
    ineligible.call(NotificationCommand::Listen);
    ineligible.app.update(|cx| remove_all_delivered(cx));
    assert_eq!(ineligible.fake.take_calls(), [Call::Install]);
}

/// Quits the app with the process's shutdown hook installed, as the runner installs it,
/// and returns what the centre had been asked, after the calls taken before, when the
/// hook ran; the hook may end the process, so nothing after it counts.
fn quit_with_shutdown_hook(bench: &mut Bench) -> Vec<Call> {
    let (_commands, receiver) = async_channel::bounded(1);
    let seen = Rc::new(RefCell::new(None));
    let hook_saw = seen.clone();
    let fake = bench.fake.clone();
    bench.app.update(|cx| {
        crate::application::install_shutdown(
            cx,
            crate::session::Submissions::of(receiver),
            Rc::new(RefCell::new(Ok(()))),
            Box::new(move |_| *hook_saw.borrow_mut() = Some(fake.take_calls())),
        );
        cx.shutdown();
    });
    assert_eq!(bench.fake.take_calls(), [], "nothing after the hook");
    seen.take().expect("the shutdown hook ran")
}

#[test]
fn a_dev_quit_removes_delivered_notifications_before_the_shutdown_hook_once_installed() {
    let mut installed = Bench::removing_at_quit(Fake::default());
    installed.call(NotificationCommand::Listen);
    assert_eq!(installed.fake.take_calls(), [Call::Install]);
    assert_eq!(quit_with_shutdown_hook(&mut installed), [Call::RemoveAll]);

    // A quit never installs the centre.
    let mut untouched = Bench::removing_at_quit(Fake::default());
    assert_eq!(quit_with_shutdown_hook(&mut untouched), []);

    let mut ineligible = Bench::removing_at_quit(Fake {
        ineligible: true,
        ..Fake::default()
    });
    ineligible.call(NotificationCommand::Listen);
    assert_eq!(ineligible.fake.take_calls(), [Call::Install]);
    assert_eq!(quit_with_shutdown_hook(&mut ineligible), []);
}

#[test]
fn a_quit_without_the_dev_option_leaves_delivered_notifications() {
    let mut packaged = Bench::new();
    packaged.call(NotificationCommand::Listen);
    assert_eq!(packaged.fake.take_calls(), [Call::Install]);
    assert_eq!(quit_with_shutdown_hook(&mut packaged), []);
}

/// Queues `command` through `handle` for a running session.
fn queue(handle: &Handle, command: NotificationCommand) -> mpsc::Receiver<Answer> {
    let (sender, answers) = mpsc::channel();
    handle.notification(command, Arc::default(), move |answer| {
        sender.send(answer).expect("test receiver");
    });
    answers
}

#[test]
fn a_call_runs_behind_every_commit_queued_before_it() -> TestResult {
    let log = Arc::new(Mutex::new(Vec::new()));
    let applied = log.clone();
    let mut native = crate::headless::Headless::observed(
        |_| {},
        |_| {},
        RunHooks {
            applied: Some(Box::new(move |revision| {
                applied.lock().unwrap().push(format!("applied {revision}"));
            })),
            ..RunHooks::default()
        },
    )?;
    native.handle().submit(batch(vec![Op::Create {
        id: id(65_536),
        kind: Kind::Raw("one".into()),
    }]))?;
    let answered = log.clone();
    native.handle().notification(
        NotificationCommand::GetPermission,
        Arc::default(),
        move |answer| {
            answered.lock().unwrap().push(format!("{answer:?}"));
        },
    );
    assert!(log.lock().unwrap().is_empty());
    native.apply_pending()?;
    assert_eq!(
        *log.lock().unwrap(),
        [
            "applied 2".to_owned(),
            format!(
                "{:?}",
                Ok::<_, HostApiError>(permission(NotificationPermission::Unavailable))
            )
        ]
    );
    Ok(())
}

#[test]
fn a_full_or_closed_queue_refuses_a_call_at_once() -> TestResult {
    let native = crate::headless::Headless::new()?;
    let handle = native.handle();
    for _ in 0..crate::session::QUEUED_COMMANDS {
        handle.submit(batch(vec![]))?;
    }
    let full = queue(&handle, NotificationCommand::Listen);
    assert_eq!(full.try_recv(), Ok(Err(HostApiError::Submission)));
    handle.close_submissions();
    let closed = queue(&handle, NotificationCommand::Listen);
    assert_eq!(closed.try_recv(), Ok(Err(HostApiError::Stopped)));
    Ok(())
}

#[test]
fn a_closed_queue_of_a_gone_window_refuses_a_call_window_closed() -> TestResult {
    let native = crate::headless::Headless::new()?;
    let handle = native.handle();
    handle.window_gone.store(true, Ordering::Release);
    handle.close_submissions();
    let closed = queue(&handle, NotificationCommand::GetPermission);
    assert_eq!(closed.try_recv(), Ok(Err(HostApiError::WindowClosed)));
    Ok(())
}

#[test]
fn a_call_queued_before_a_commit_is_answered_while_that_commit_is_taken() -> TestResult {
    let log = Arc::new(Mutex::new(Vec::new()));
    let applied = log.clone();
    let mut native = crate::headless::Headless::observed(
        |_| {},
        |_| {},
        RunHooks {
            applied: Some(Box::new(move |revision| {
                applied.lock().unwrap().push(format!("applied {revision}"));
            })),
            ..RunHooks::default()
        },
    )?;
    let answered = log.clone();
    native
        .handle()
        .notification(NotificationCommand::Listen, Arc::default(), move |answer| {
            answered.lock().unwrap().push(format!("{answer:?}"));
        });
    native.handle().submit(batch(vec![Op::Create {
        id: id(65_536),
        kind: Kind::Raw("one".into()),
    }]))?;
    native.apply_next()?;
    assert_eq!(
        *log.lock().unwrap(),
        [
            format!("{:?}", Ok::<_, HostApiError>(NotificationResult::Listening)),
            "applied 2".to_owned(),
        ]
    );
    Ok(())
}

#[test]
fn a_call_queued_before_its_session_stopped_is_refused() -> TestResult {
    let mut stage = Stage::open()?;
    stage.commit(first_batch().ops);
    let answers = queue(&stage.handle(), NotificationCommand::GetPermission);
    stage.handle().close_submissions();
    stage.park();
    assert_eq!(answers.try_recv(), Ok(Err(HostApiError::Stopped)));
    Ok(())
}

#[test]
fn a_held_session_s_calls_are_answered_without_showing_it() -> TestResult {
    let mut stage = Stage::open()?;
    stage.handle().submit(first_batch())?;
    stage.park();
    stage.replace();
    let answers = queue(&stage.handle(), NotificationCommand::Listen);
    stage.park();
    assert!(stage.held().is_some());
    assert_eq!(answers.try_recv(), Ok(Ok(NotificationResult::Listening)));
    Ok(())
}

#[test]
fn a_superseded_session_s_queued_call_completes_stopped() -> TestResult {
    let mut stage = Stage::open()?;
    stage.handle().submit(first_batch())?;
    stage.park();
    stage.replace_now()?;
    let answers = queue(&stage.handle(), NotificationCommand::GetPermission);
    stage.replace_now()?;
    stage.park();
    assert_eq!(answers.try_recv(), Ok(Err(HostApiError::Stopped)));
    assert!(answers.try_recv().is_err());
    Ok(())
}

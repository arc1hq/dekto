//! The HTTP lane, replies and tokens, without an engine; and the response and lease
//! helpers the engine tests share.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

use dekto_core::http::{HeaderList, HttpStatus, HttpUrl, ResponseBody};

use super::*;

/// A response with `status` and `body`, no headers, from `https://example.test/`.
pub(crate) fn response(status: u16, body: &[u8]) -> HttpResponse {
    HttpResponse {
        status: HttpStatus::new(status).unwrap(),
        headers: HeaderList::new(),
        url: HttpUrl::new("https://example.test/".into()).unwrap(),
        redirected: false,
        body: ResponseBody::new(body.to_vec()).unwrap(),
    }
}

/// A lease that counts its drops in the shared counter.
pub(crate) struct Lease(pub(crate) Arc<AtomicUsize>);

impl Drop for Lease {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

fn connected() -> (Arc<HttpLane>, mpsc::Receiver<Message>) {
    let lane = Arc::new(HttpLane::default());
    let (sender, receiver) = mpsc::sync_channel(4);
    lane.connect(&sender);
    (lane, receiver)
}

/// A reply for `token`, admitted in `lane`.
fn admitted(lane: &Arc<HttpLane>, token: u64) -> HttpReply {
    assert!(lane.admit(HttpToken(token)));
    HttpReply::new(lane.clone(), HttpToken(token))
}

fn taken(lane: &HttpLane) -> Option<(u64, Result<u16, HttpError>)> {
    lane.take().map(|completion| {
        (
            completion.token.0,
            completion.result.map(|response| response.status.get()),
        )
    })
}

fn sizes(lane: &HttpLane) -> (usize, usize) {
    let state = lane.lock();
    (state.waiting.len(), state.ready.len())
}

#[test]
fn tokens_are_safe_integers_that_never_wrap() {
    assert_eq!(HttpToken::FIRST.next(), Some(HttpToken(2)));
    assert_eq!(HttpToken::LAST, HttpToken(9_007_199_254_740_991));
    assert_eq!(
        HttpToken(HttpToken::LAST.0 - 1).next(),
        Some(HttpToken::LAST)
    );
    assert_eq!(HttpToken::LAST.next(), None);
    // Compared bit for bit: the conversion must be exact.
    assert_eq!(
        HttpToken::LAST.number().to_bits(),
        9_007_199_254_740_991_f64.to_bits()
    );
    for number in [1.0_f64, 2.0, 9_007_199_254_740_991.0] {
        let token = HttpToken::from_number(number).unwrap();
        assert_eq!(token.number().to_bits(), number.to_bits());
    }
    for number in [
        0.0,
        -0.0,
        -1.0,
        1.5,
        f64::NAN,
        f64::INFINITY,
        9_007_199_254_740_992.0,
    ] {
        assert_eq!(HttpToken::from_number(number), None, "{number}");
    }
}

#[test]
fn completions_reach_the_lane_in_completion_order_and_each_wakes() {
    let (lane, wakes) = connected();
    let first = admitted(&lane, 1);
    let second = admitted(&lane, 2);
    assert!(!lane.ready());
    second.complete(Ok(response(201, b"")), Box::new(()));
    first.complete(Err(HttpError::Timeout), Box::new(()));
    assert_eq!(wakes.try_iter().count(), 2);
    assert!(lane.ready());
    assert_eq!(taken(&lane), Some((2, Ok(201))));
    assert_eq!(taken(&lane), Some((1, Err(HttpError::Timeout))));
    assert_eq!(taken(&lane), None);
    assert_eq!(sizes(&lane), (0, 0));
}

#[test]
fn a_reply_dropped_uncompleted_completes_as_crashed_and_a_disarmed_one_posts_nothing() {
    let (lane, wakes) = connected();
    drop(admitted(&lane, 1));
    admitted(&lane, 2).disarm();
    assert_eq!(taken(&lane), Some((1, Err(HttpError::Crashed))));
    assert_eq!(taken(&lane), None);
    assert_eq!(wakes.try_iter().count(), 1);
}

#[test]
fn a_forgotten_request_s_completion_is_dropped_at_once_with_its_lease_and_wakes_nothing() {
    let (lane, wakes) = connected();
    let leases = Arc::new(AtomicUsize::new(0));
    let reply = admitted(&lane, 1);
    assert!(lane.forget(HttpToken(1)).is_none());
    reply.complete(Ok(response(200, b"body")), Box::new(Lease(leases.clone())));
    assert_eq!(leases.load(Ordering::SeqCst), 1);
    assert_eq!(wakes.try_iter().count(), 0);
    assert_eq!(sizes(&lane), (0, 0));
    // Lost after it was forgotten: dropped as well.
    let lost = admitted(&lane, 2);
    drop(lane.forget(HttpToken(2)));
    drop(lost);
    assert_eq!(sizes(&lane), (0, 0));
}

#[test]
fn forgetting_a_waiting_completion_hands_it_back_and_leaves_the_others() {
    let (lane, _wakes) = connected();
    let leases = Arc::new(AtomicUsize::new(0));
    for token in 1..=3 {
        admitted(&lane, token).complete(Ok(response(200, b"")), Box::new(Lease(leases.clone())));
    }
    let forgotten = lane.forget(HttpToken(2)).unwrap();
    assert_eq!(forgotten.token, HttpToken(2));
    assert_eq!(leases.load(Ordering::SeqCst), 0);
    drop(forgotten);
    assert_eq!(leases.load(Ordering::SeqCst), 1);
    assert!(lane.forget(HttpToken(2)).is_none());
    assert!(lane.forget(HttpToken(9)).is_none());
    assert_eq!(taken(&lane), Some((1, Ok(200))));
    assert_eq!(taken(&lane), Some((3, Ok(200))));
}

#[test]
fn sending_and_cancelling_in_a_loop_never_grows_the_lane() {
    let (lane, _wakes) = connected();
    let leases = Arc::new(AtomicUsize::new(0));
    for token in 1..=10_000 {
        let reply = admitted(&lane, token);
        if token % 2 == 0 {
            reply.complete(Ok(response(200, b"x")), Box::new(Lease(leases.clone())));
            drop(lane.forget(HttpToken(token)));
        } else {
            drop(lane.forget(HttpToken(token)));
            drop(reply);
        }
        assert_eq!(sizes(&lane), (0, 0));
    }
    assert_eq!(leases.load(Ordering::SeqCst), 5_000);
}

#[test]
fn a_closed_lane_drops_what_waits_and_every_later_completion_and_admits_nothing() {
    let (lane, wakes) = connected();
    let leases = Arc::new(AtomicUsize::new(0));
    admitted(&lane, 1).complete(Ok(response(200, b"")), Box::new(Lease(leases.clone())));
    let unfinished = admitted(&lane, 2);
    assert_eq!(wakes.try_iter().count(), 1);
    lane.close();
    assert_eq!(leases.load(Ordering::SeqCst), 1);
    assert!(!lane.ready());
    unfinished.complete(Ok(response(200, b"")), Box::new(Lease(leases.clone())));
    assert_eq!(leases.load(Ordering::SeqCst), 2);
    assert_eq!(taken(&lane), None);
    assert!(!lane.admit(HttpToken(3)));
    assert_eq!(sizes(&lane), (0, 0));
    assert_eq!(wakes.try_iter().count(), 0);
}

#[test]
fn debug_names_the_token_and_whether_a_host_is_present_never_more() {
    let lane = Arc::new(HttpLane::default());
    let reply = HttpReply::new(lane, HttpToken(7));
    assert_eq!(
        format!("{reply:?}"),
        "HttpReply { token: HttpToken(7), .. }"
    );
    reply.disarm();
    assert_eq!(
        format!("{:?}", NativeHttp::default()),
        "NativeHttp { available: false, .. }"
    );
}

//! The HTTP lane, replies and tokens, without an engine; and the response and lease
//! helpers the engine tests share.
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use dekto_core::http::{HeadBody, HeaderList, HttpResponse, HttpStatus, HttpUrl, ResponseBody};

use super::*;
use crate::lane::tests::connected;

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

impl HttpReply {
    /// Delivers a whole response, its body unasked in one part as a client may, or a failure.
    /// `lease` goes with the body.
    pub(crate) fn complete(self, result: Result<HttpResponse, HttpError>, lease: Box<dyn Send>) {
        match result {
            Ok(response) => {
                let bytes = response.body.as_bytes().to_vec();
                let mut body = self.head(HttpHead {
                    status: response.status,
                    headers: response.headers,
                    url: response.url,
                    redirected: response.redirected,
                    body: HeadBody::Follows,
                });
                body.part(BodyPart { bytes, end: true }, lease);
            }
            Err(error) => self.fail(error),
        }
    }
}

/// The head of a response with `status`, no headers, from `https://example.test/`.
pub(crate) fn head(status: u16) -> HttpHead {
    HttpHead {
        status: HttpStatus::new(status).unwrap(),
        headers: HeaderList::new(),
        url: HttpUrl::new("https://example.test/".into()).unwrap(),
        redirected: false,
        body: HeadBody::Follows,
    }
}

/// `bytes` as a part that others follow.
pub(crate) fn more(bytes: &[u8]) -> BodyPart {
    BodyPart {
        bytes: bytes.to_vec(),
        end: false,
    }
}

/// `bytes` as a part that is the body's last.
pub(crate) fn last(bytes: &[u8]) -> BodyPart {
    BodyPart {
        bytes: bytes.to_vec(),
        end: true,
    }
}

/// A lease that counts its drops in the shared counter.
pub(crate) struct Lease(pub(crate) Arc<AtomicUsize>);

impl Drop for Lease {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// What the ticket of one request was told.
#[derive(Default)]
pub(crate) struct Told {
    cancels: AtomicUsize,
    asks: Mutex<Vec<BodyDemand>>,
}

impl Told {
    pub(crate) fn cancels(&self) -> usize {
        self.cancels.load(Ordering::SeqCst)
    }

    /// What was asked for since the last call.
    pub(crate) fn asks(&self) -> Vec<BodyDemand> {
        std::mem::take(&mut *self.asks.lock().unwrap())
    }
}

impl HttpTicket for Arc<Told> {
    fn cancel(&self) {
        self.cancels.fetch_add(1, Ordering::SeqCst);
    }

    fn read(&self, demand: BodyDemand) {
        self.asks.lock().unwrap().push(demand);
    }
}

/// A host whose responses the test sends itself, piece by piece.
#[derive(Default)]
pub(crate) struct ByHand(Mutex<Vec<(HttpReply, Arc<Told>)>>);

impl HttpHost for ByHand {
    fn submit(&self, _: HttpRequest, reply: HttpReply) -> Result<Box<dyn HttpTicket>, HttpBusy> {
        let told = Arc::new(Told::default());
        self.0.lock().unwrap().push((reply, told.clone()));
        Ok(Box::new(told))
    }
}

impl ByHand {
    /// The requests sent since the last call, oldest first.
    pub(crate) fn sent(&self) -> Vec<(HttpReply, Arc<Told>)> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }

    /// The one request sent since the last call.
    pub(crate) fn only(&self) -> (HttpReply, Arc<Told>) {
        let mut sent = self.sent();
        assert_eq!(sent.len(), 1);
        sent.remove(0)
    }
}

/// A reply for `token`, admitted in `lane`.
fn admitted(lane: &Arc<HttpLane>, token: u64) -> HttpReply {
    assert!(lane.admit(HttpToken(token)));
    HttpReply::new(lane.clone(), HttpToken(token))
}

/// What JS takes from the lane, without its lease.
#[derive(Debug, PartialEq, Eq)]
enum Taken {
    Head(u16),
    More(Vec<u8>),
    Last(Vec<u8>),
    Failed(HttpError),
}

fn taken(lane: &HttpLane) -> Option<(u64, Taken)> {
    lane.take().map(|Arrival { token, piece }| {
        let piece = match piece {
            Piece::Head(head) => Taken::Head(head.status.get()),
            Piece::Part { part, .. } if part.end => Taken::Last(part.bytes),
            Piece::Part { part, .. } => Taken::More(part.bytes),
            Piece::Failure(error) => Taken::Failed(error),
        };
        (token.0, piece)
    })
}

/// How many requests JS waits for and how many arrivals wait for JS, or
/// `None` once the lane is closed, which holds nothing.
fn sizes(lane: &HttpLane) -> Option<(usize, usize)> {
    lane.with_open(|waiting, ready| (waiting.0.len(), ready.len()))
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
fn arrivals_reach_the_lane_in_the_order_they_came_and_each_wakes() {
    let (lane, wakes) = connected();
    let first = admitted(&lane, 1);
    let second = admitted(&lane, 2);
    assert!(!lane.ready());
    let mut body = second.head(head(201));
    first.fail(HttpError::Timeout);
    body.part(last(b"late"), Box::new(()));
    assert_eq!(wakes.try_iter().count(), 3);
    assert!(lane.ready());
    assert_eq!(taken(&lane), Some((2, Taken::Head(201))));
    assert_eq!(taken(&lane), Some((1, Taken::Failed(HttpError::Timeout))));
    assert_eq!(taken(&lane), Some((2, Taken::Last(b"late".to_vec()))));
    assert_eq!(taken(&lane), None);
    assert_eq!(sizes(&lane), Some((0, 0)));
}

#[test]
fn a_reply_dropped_unused_fails_crashed_and_a_disarmed_one_posts_nothing() {
    let (lane, wakes) = connected();
    drop(admitted(&lane, 1));
    admitted(&lane, 2).disarm();
    assert_eq!(taken(&lane), Some((1, Taken::Failed(HttpError::Crashed))));
    assert_eq!(taken(&lane), None);
    assert_eq!(wakes.try_iter().count(), 1);
}

#[test]
fn a_forgotten_request_s_response_is_dropped_at_once_with_its_lease_and_wakes_nothing() {
    let (lane, wakes) = connected();
    let leases = Arc::new(AtomicUsize::new(0));
    let reply = admitted(&lane, 1);
    assert!(lane.forget(HttpToken(1)).is_empty());
    reply.complete(Ok(response(200, b"body")), Box::new(Lease(leases.clone())));
    assert_eq!(leases.load(Ordering::SeqCst), 1);
    assert_eq!(wakes.try_iter().count(), 0);
    assert_eq!(sizes(&lane), Some((0, 0)));
    // Lost after it was forgotten: dropped as well.
    let lost = admitted(&lane, 2);
    drop(lane.forget(HttpToken(2)));
    drop(lost);
    assert_eq!(sizes(&lane), Some((0, 0)));
}

#[test]
fn forgetting_a_request_hands_back_all_that_waits_for_it_and_leaves_the_others() {
    let (lane, _wakes) = connected();
    let leases = Arc::new(AtomicUsize::new(0));
    for token in 1..=3 {
        admitted(&lane, token).complete(Ok(response(200, b"")), Box::new(Lease(leases.clone())));
    }
    let forgotten = lane.forget(HttpToken(2));
    let [
        Arrival {
            piece: Piece::Head(_),
            token: HttpToken(2),
        },
        Arrival {
            piece: Piece::Part { .. },
            token: HttpToken(2),
        },
    ] = &forgotten[..]
    else {
        panic!("{} arrivals came back", forgotten.len());
    };
    // Dropping a lease can run client code, which may use the lane.
    assert_eq!(leases.load(Ordering::SeqCst), 0);
    drop(forgotten);
    assert_eq!(leases.load(Ordering::SeqCst), 1);
    assert!(lane.forget(HttpToken(2)).is_empty());
    assert!(lane.forget(HttpToken(9)).is_empty());
    for token in [1, 3] {
        assert_eq!(taken(&lane), Some((token, Taken::Head(200))));
        assert_eq!(taken(&lane), Some((token, Taken::Last(Vec::new()))));
    }
    assert_eq!(sizes(&lane), Some((0, 0)));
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
        assert_eq!(sizes(&lane), Some((0, 0)));
    }
    assert_eq!(leases.load(Ordering::SeqCst), 5_000);
}

#[test]
fn a_closed_lane_drops_what_waits_and_everything_later_and_admits_nothing() {
    let (lane, wakes) = connected();
    let leases = Arc::new(AtomicUsize::new(0));
    admitted(&lane, 1).complete(Ok(response(200, b"")), Box::new(Lease(leases.clone())));
    let unfinished = admitted(&lane, 2);
    assert_eq!(wakes.try_iter().count(), 2);
    lane.close();
    assert_eq!(leases.load(Ordering::SeqCst), 1);
    assert!(!lane.ready());
    unfinished.complete(Ok(response(200, b"")), Box::new(Lease(leases.clone())));
    assert_eq!(leases.load(Ordering::SeqCst), 2);
    assert_eq!(taken(&lane), None);
    assert!(!lane.admit(HttpToken(3)));
    assert_eq!(
        lane.ask(HttpToken(2), BodyDemand::Rest),
        Err(AskRefusal::Forgotten)
    );
    assert_eq!(sizes(&lane), None);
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
    let body = admitted(&Arc::default(), 8).head(head(200));
    assert_eq!(
        format!("{body:?}"),
        "HttpBody { token: Some(HttpToken(8)), .. }"
    );
    assert_eq!(
        format!("{:?}", NativeHttp::default()),
        "NativeHttp { available: false, .. }"
    );
}

/// Where a test brings request 1 before it looks at what the ledger does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    /// Nothing came.
    Sent,
    HeadQueued,
    /// JS took the head.
    HeadTaken,
    AskedForRest,
    AskedForNext,
    PartQueued,
    /// JS took a part that others follow.
    PartTaken,
}

impl At {
    const ALL: [Self; 7] = [
        Self::Sent,
        Self::HeadQueued,
        Self::HeadTaken,
        Self::AskedForRest,
        Self::AskedForNext,
        Self::PartQueued,
        Self::PartTaken,
    ];

    /// A lane with request 1 this far.
    fn lane(self) -> Arc<HttpLane> {
        let lane = Arc::new(HttpLane::default());
        assert!(lane.admit(HttpToken(1)));
        if self == Self::Sent {
            return lane;
        }
        offer(&lane, Piece::Head(head(200))).unwrap();
        if self == Self::HeadQueued {
            return lane;
        }
        assert_eq!(taken(&lane), Some((1, Taken::Head(200))));
        match self {
            Self::Sent | Self::HeadQueued | Self::HeadTaken => return lane,
            Self::AskedForRest => {
                lane.ask(HttpToken(1), BodyDemand::Rest).unwrap();
                return lane;
            }
            Self::AskedForNext | Self::PartQueued | Self::PartTaken => {
                lane.ask(HttpToken(1), BodyDemand::Next).unwrap();
            }
        }
        if self == Self::AskedForNext {
            return lane;
        }
        offer(&lane, part(more(b"one"))).unwrap();
        if self == Self::PartTaken {
            assert_eq!(taken(&lane), Some((1, Taken::More(b"one".to_vec()))));
        }
        lane
    }
}

fn part(part: BodyPart) -> Piece {
    Piece::Part {
        part,
        lease: Box::new(()),
    }
}

/// Offers `piece` for request 1, past what the endpoints make of a refusal.
fn offer(lane: &HttpLane, piece: Piece) -> Result<(), Refusal> {
    let token = HttpToken(1);
    lane.offer(Arrival { token, piece })
        .map_err(|unqueued| match unqueued {
            Unqueued::Refused(_, refusal) => refusal,
            Unqueued::Closed(_) => panic!("the lane is open"),
        })
}

/// What [`offer`] answers for the piece `build` makes, wherever the request may be.
fn offered(build: impl Fn() -> Piece) -> [(At, Result<(), Refusal>); 7] {
    At::ALL.map(|at| (at, offer(&at.lane(), build())))
}

#[test]
fn a_second_head_is_refused_wherever_the_body_is() {
    for (at, answer) in offered(|| Piece::Head(head(200))) {
        let expected = match at {
            At::Sent => Ok(()),
            _ => Err(Refusal::SecondHead),
        };
        assert_eq!(answer, expected, "{at:?}");
    }
}

#[test]
fn a_part_is_refused_before_the_head_while_one_waits_and_unasked() {
    for (at, answer) in offered(|| part(more(b"two"))) {
        let expected = match at {
            At::Sent => Err(Refusal::BeforeHead),
            At::PartQueued => Err(Refusal::PartWaits),
            At::AskedForNext => Ok(()),
            At::HeadQueued | At::HeadTaken | At::AskedForRest | At::PartTaken => {
                Err(Refusal::Unasked)
            }
        };
        assert_eq!(answer, expected, "{at:?}");
    }
}

#[test]
fn a_last_part_needs_an_ask_only_once_js_reads_in_parts() {
    for (at, answer) in offered(|| part(last(b"two"))) {
        let expected = match at {
            At::Sent => Err(Refusal::BeforeHead),
            At::PartQueued => Err(Refusal::PartWaits),
            At::PartTaken => Err(Refusal::Unasked),
            At::HeadQueued | At::HeadTaken | At::AskedForRest | At::AskedForNext => Ok(()),
        };
        assert_eq!(answer, expected, "{at:?}");
    }
}

#[test]
fn a_failure_is_queued_wherever_the_body_is_behind_what_waits() {
    for at in At::ALL {
        let lane = at.lane();
        assert_eq!(offer(&lane, Piece::Failure(HttpError::Protocol)), Ok(()));
        let before = match at {
            At::HeadQueued => Some((1, Taken::Head(200))),
            At::PartQueued => Some((1, Taken::More(b"one".to_vec()))),
            _ => None,
        };
        if before.is_some() {
            assert_eq!(taken(&lane), before, "{at:?}");
        }
        assert_eq!(
            taken(&lane),
            Some((1, Taken::Failed(HttpError::Protocol))),
            "{at:?}"
        );
        assert_eq!(sizes(&lane), Some((0, 0)), "{at:?}");
    }
}

#[test]
fn nothing_is_queued_after_the_last_arrival_waiting_or_taken() {
    let endings: [fn() -> Piece; 2] = [
        || part(last(b"all")),
        || Piece::Failure(HttpError::Protocol),
    ];
    let later: [fn() -> Piece; 4] = [
        || Piece::Head(head(200)),
        || part(more(b"more")),
        || part(last(b"again")),
        || Piece::Failure(HttpError::Crashed),
    ];
    for ending in endings {
        let lane = At::AskedForNext.lane();
        offer(&lane, ending()).unwrap();
        for piece in later {
            assert_eq!(offer(&lane, piece()), Err(Refusal::AfterLast));
        }
        assert_eq!(sizes(&lane), Some((1, 1)));
        assert!(lane.take().is_some());
        for piece in later {
            assert_eq!(offer(&lane, piece()), Err(Refusal::Forgotten));
        }
        assert_eq!(sizes(&lane), Some((0, 0)));
    }
}

#[test]
fn an_ask_is_refused_before_js_has_the_head_while_one_is_open_and_for_the_rest_of_a_stream() {
    for demand in [BodyDemand::Rest, BodyDemand::Next] {
        for at in At::ALL {
            let expected = match at {
                At::Sent | At::HeadQueued => Err(AskRefusal::NoHead),
                At::AskedForRest | At::AskedForNext | At::PartQueued => Err(AskRefusal::Waiting),
                At::PartTaken if demand == BodyDemand::Rest => Err(AskRefusal::Streaming),
                At::HeadTaken | At::PartTaken => Ok(()),
            };
            assert_eq!(
                at.lane().ask(HttpToken(1), demand),
                expected,
                "{at:?}, {demand:?}"
            );
        }
        assert_eq!(
            At::HeadTaken.lane().ask(HttpToken(2), demand),
            Err(AskRefusal::Forgotten)
        );
    }
}

/// The client may have the body ready, so an answer could overtake the head: the refusal has
/// to leave the request as it was.
#[test]
fn an_ask_before_the_head_is_taken_changes_nothing() {
    let lane = At::HeadQueued.lane();
    for _ in 0..2 {
        assert_eq!(
            lane.ask(HttpToken(1), BodyDemand::Next),
            Err(AskRefusal::NoHead)
        );
    }
    assert_eq!(offer(&lane, part(more(b"one"))), Err(Refusal::Unasked));
    assert_eq!(taken(&lane), Some((1, Taken::Head(200))));
    assert_eq!(lane.ask(HttpToken(1), BodyDemand::Next), Ok(()));
}

#[test]
fn a_body_dropped_before_its_end_fails_crashed_behind_what_waits() {
    let (lane, _wakes) = connected();
    drop(admitted(&lane, 1).head(head(200)));
    assert_eq!(taken(&lane), Some((1, Taken::Head(200))));
    assert_eq!(taken(&lane), Some((1, Taken::Failed(HttpError::Crashed))));

    let mut body = admitted(&lane, 2).head(head(200));
    assert_eq!(taken(&lane), Some((2, Taken::Head(200))));
    lane.ask(HttpToken(2), BodyDemand::Next).unwrap();
    body.part(more(b"one"), Box::new(()));
    drop(body);
    assert_eq!(taken(&lane), Some((2, Taken::More(b"one".to_vec()))));
    assert_eq!(taken(&lane), Some((2, Taken::Failed(HttpError::Crashed))));
    assert_eq!(sizes(&lane), Some((0, 0)));
}

#[test]
fn a_body_says_nothing_after_its_last_part() {
    let (lane, wakes) = connected();
    let leases = Arc::new(AtomicUsize::new(0));
    for token in 1..=3 {
        let mut body = admitted(&lane, token).head(head(200));
        body.part(last(b"all"), Box::new(()));
        assert_eq!(wakes.try_iter().count(), 2);
        match token {
            1 => drop(body),
            2 => body.fail(HttpError::Protocol),
            _ => body.part(last(b"again"), Box::new(Lease(leases.clone()))),
        }
        assert_eq!(wakes.try_iter().count(), 0);
        assert_eq!(taken(&lane), Some((token, Taken::Head(200))));
        assert_eq!(taken(&lane), Some((token, Taken::Last(b"all".to_vec()))));
        assert_eq!(sizes(&lane), Some((0, 0)));
    }
    assert_eq!(leases.load(Ordering::SeqCst), 1);
}

/// Passed over, its bytes would be a hole in what JS reads.
#[test]
fn a_part_out_of_turn_is_dropped_with_its_lease_and_ends_the_body_crashed() {
    let (lane, _wakes) = connected();
    let leases = Arc::new(AtomicUsize::new(0));
    let mut body = admitted(&lane, 1).head(head(200));
    assert_eq!(taken(&lane), Some((1, Taken::Head(200))));
    lane.ask(HttpToken(1), BodyDemand::Next).unwrap();
    for piece in [b"one", b"two", b"six"] {
        body.part(more(piece), Box::new(Lease(leases.clone())));
    }
    assert_eq!(leases.load(Ordering::SeqCst), 2);
    body.fail(HttpError::Protocol);
    assert_eq!(taken(&lane), Some((1, Taken::More(b"one".to_vec()))));
    assert_eq!(taken(&lane), Some((1, Taken::Failed(HttpError::Crashed))));
    assert_eq!(sizes(&lane), Some((0, 0)));
}

//! The socket lane, its ledger and the events endpoint, without an engine; and the client the
//! engine tests play by hand.
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use dekto_core::socket::{CloseCode, CloseReason, MessageData};

use super::*;
use crate::http::tests::Lease;
use crate::lane::tests::connected;

pub(crate) fn text(text: &str) -> SocketMessage {
    SocketMessage::new(MessageData::Text(text.into())).unwrap()
}

pub(crate) fn binary(bytes: usize) -> SocketMessage {
    SocketMessage::new(MessageData::Binary(vec![7; bytes])).unwrap()
}

/// The end of a socket whose server closed it with `code` and `reason`.
pub(crate) fn closed(code: u16, reason: &str) -> SocketEnd {
    SocketEnd::Closed(Some(SocketClose {
        code: CloseCode::from_server(code).unwrap(),
        reason: CloseReason::new(reason).unwrap(),
    }))
}

/// What the handle of one socket was told.
#[derive(Default)]
pub(crate) struct Told {
    sent: Mutex<Vec<MessageData>>,
    /// The code and reason of each close; `None` for a close frame that says nothing.
    closes: Mutex<Vec<Option<(u16, String)>>>,
    /// Runs inside the next close, before it is recorded.
    pub(crate) on_close: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    pub(crate) buffered: AtomicUsize,
}

impl Told {
    /// The messages sent since the last call.
    pub(crate) fn sent(&self) -> Vec<MessageData> {
        std::mem::take(&mut *self.sent.lock().unwrap())
    }

    /// The closes since the last call.
    pub(crate) fn closes(&self) -> Vec<Option<(u16, String)>> {
        std::mem::take(&mut *self.closes.lock().unwrap())
    }
}

impl SocketHandle for Told {
    fn send(&self, message: SocketMessage) {
        self.sent.lock().unwrap().push(message.into_data());
    }

    fn close(&self, close: Option<SocketClose>) {
        let hook = self.on_close.lock().unwrap().take();
        if let Some(hook) = hook {
            hook();
        }
        let close = close.map(|close| (close.code.get(), close.reason.as_str().to_owned()));
        self.closes.lock().unwrap().push(close);
    }

    fn buffered(&self) -> usize {
        self.buffered.load(Ordering::SeqCst)
    }
}

/// One socket the host opened.
pub(crate) struct Opened {
    pub(crate) request: SocketRequest,
    pub(crate) events: SocketEvents,
    pub(crate) told: Arc<Told>,
}

/// A host whose sockets the test plays itself.
#[derive(Default)]
pub(crate) struct ByHand {
    opened: Mutex<Vec<Opened>>,
    /// While true it refuses every socket, after telling its events that it opened.
    pub(crate) refuses: AtomicBool,
}

impl SocketHost for ByHand {
    fn open(
        &self,
        request: SocketRequest,
        mut events: SocketEvents,
    ) -> Result<Arc<dyn SocketHandle>, SocketBusy> {
        if self.refuses.load(Ordering::SeqCst) {
            events.open(None);
            events.message(text("never"), Box::new(()));
            return Err(SocketBusy(events));
        }
        let told = Arc::new(Told::default());
        self.opened.lock().unwrap().push(Opened {
            request,
            events,
            told: told.clone(),
        });
        Ok(told)
    }
}

impl ByHand {
    /// The sockets opened since the last call, oldest first.
    pub(crate) fn opened(&self) -> Vec<Opened> {
        std::mem::take(&mut *self.opened.lock().unwrap())
    }

    /// The one socket opened since the last call.
    pub(crate) fn only(&self) -> Opened {
        let mut opened = self.opened();
        assert_eq!(opened.len(), 1);
        opened.remove(0)
    }
}

/// What JS takes from the lane, without its lease.
#[derive(Debug, PartialEq, Eq)]
enum Taken {
    Open(Option<String>),
    Text(String),
    Binary(usize),
    Closed(SocketEnd),
}

fn kind(event: SocketEvent) -> Taken {
    match event {
        SocketEvent::Open { protocol } => Taken::Open(protocol),
        SocketEvent::Message { message, .. } => match message.into_data() {
            MessageData::Text(text) => Taken::Text(text),
            MessageData::Binary(bytes) => Taken::Binary(bytes.len()),
        },
        SocketEvent::Closed(end) => Taken::Closed(end),
    }
}

/// Everything that waits, taken as JS takes it, with the number of its socket.
fn taken(lane: &SocketLane) -> Vec<(u32, Taken)> {
    std::iter::from_fn(|| lane.take())
        .map(|SocketArrival { token, event }| (token.0, kind(event)))
        .collect()
}

/// The JS thread does not sleep while the lane says that something waits, so a lane that said it
/// with nothing to take would keep the thread spinning.
#[test]
fn the_lane_is_ready_exactly_while_js_can_take_something() {
    let (lane, _wakes) = connected();
    let mut first = admitted(&lane, 1);
    let mut second = admitted(&lane, 2);
    assert!(!lane.ready());
    // All that waits was JS's to drop, when it closed the socket and when it never got it.
    first.open(None);
    first.message(text("a"), Box::new(()));
    assert!(lane.ready());
    drop(lane.hush(SocketToken(1)));
    assert!(!lane.ready());
    second.open(None);
    assert!(lane.ready());
    drop(lane.forget(SocketToken(2)));
    assert!(!lane.ready());
    // Refused, so nothing waits: a message too late, and one for a socket that is gone.
    first.message(text("b"), Box::new(()));
    second.message(text("c"), Box::new(()));
    assert!(!lane.ready());
    // Each turn takes one, down to none.
    first.closed(closed(1000, ""));
    assert!(lane.ready());
    assert!(lane.take().is_some());
    assert!(!lane.ready());
    assert!(lane.take().is_none());
    let mut third = admitted(&lane, 3);
    third.open(None);
    lane.close();
    assert!(!lane.ready());
}

const CRASHED: SocketEnd = SocketEnd::Failed(HttpError::Crashed);

/// The events of the socket `token`, which JS has.
fn admitted(lane: &Arc<SocketLane>, token: u32) -> SocketEvents {
    assert!(lane.admit(SocketToken(token)));
    SocketEvents::new(lane.clone(), SocketToken(token))
}

/// A socket of one test, whose leases it counts.
struct Counted {
    events: SocketEvents,
    returned: Arc<AtomicUsize>,
}

impl Counted {
    fn admitted(lane: &Arc<SocketLane>, token: u32) -> Self {
        Self {
            events: admitted(lane, token),
            returned: Arc::default(),
        }
    }

    fn message(&mut self, message: SocketMessage) {
        let lease = Lease(self.returned.clone());
        self.events.message(message, Box::new(lease));
    }

    /// How many leases came back.
    fn returned(&self) -> usize {
        self.returned.load(Ordering::SeqCst)
    }
}

#[test]
fn tokens_are_numbers_that_never_wrap() {
    assert_eq!(SocketToken::FIRST.next(), Some(SocketToken(2)));
    assert_eq!(SocketToken(u32::MAX).next(), None);
    for number in [1.0, 2.0, 4_294_967_295.0] {
        let token = SocketToken::from_number(number).unwrap();
        assert_eq!(token.number().to_bits(), number.to_bits());
    }
    for number in [
        0.0,
        -1.0,
        1.5,
        4_294_967_296.0,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
    ] {
        assert_eq!(SocketToken::from_number(number), None, "{number}");
    }
}

#[test]
fn events_reach_the_lane_in_the_order_they_came_and_each_wakes() {
    let (lane, wakes) = connected();
    let mut first = admitted(&lane, 1);
    let mut second = admitted(&lane, 2);
    first.open(Some("chat".into()));
    second.open(None);
    second.message(text("b"), Box::new(()));
    assert_eq!(wakes.try_iter().count(), 3);
    first.message(binary(3), Box::new(()));
    second.closed(closed(1000, "bye"));
    assert_eq!(wakes.try_iter().count(), 2);
    assert!(lane.ready());
    assert_eq!(
        taken(&lane),
        [
            (1, Taken::Open(Some("chat".into()))),
            (2, Taken::Open(None)),
            (2, Taken::Text("b".into())),
            (1, Taken::Binary(3)),
            (2, Taken::Closed(closed(1000, "bye"))),
        ]
    );
    assert!(!lane.ready());
}

/// Passing over a message would leave a hole nobody sees.
#[test]
fn a_message_before_the_opening_ends_the_socket_crashed_and_gives_its_lease_back() {
    let (lane, _wakes) = connected();
    let mut socket = Counted::admitted(&lane, 1);
    socket.message(text("early"));
    assert_eq!(socket.returned(), 1);
    // It is over for its client too.
    socket.events.open(None);
    socket.message(text("late"));
    assert_eq!(socket.returned(), 2);
    socket.events.closed(closed(1000, ""));
    assert_eq!(taken(&lane), [(1, Taken::Closed(CRASHED))]);
}

#[test]
fn a_second_opening_ends_the_socket_crashed_behind_what_waits() {
    let (lane, _wakes) = connected();
    let mut socket = admitted(&lane, 1);
    socket.open(None);
    socket.message(text("a"), Box::new(()));
    socket.open(Some("chat".into()));
    assert_eq!(
        taken(&lane),
        [
            (1, Taken::Open(None)),
            (1, Taken::Text("a".into())),
            (1, Taken::Closed(CRASHED)),
        ]
    );
}

/// Brings a socket to a point it can be at when its end comes.
type Before = fn(&Arc<SocketLane>, &mut SocketEvents);

#[test]
fn the_end_is_taken_wherever_the_socket_is_and_nothing_after_it() {
    let points: [(&str, Before); 6] = [
        ("connecting", |_, _| {}),
        ("opening waits", |_, events| events.open(None)),
        ("open", |lane, events| {
            events.open(None);
            taken(lane);
        }),
        ("full", |_, events| {
            events.open(None);
            for _ in 0..MAX_UNTAKEN_MESSAGES {
                events.message(text(""), Box::new(()));
            }
        }),
        ("closed by JS while connecting", |lane, _| {
            assert_eq!(lane.hush(SocketToken(1)).len(), 0);
        }),
        ("closed by JS", |lane, events| {
            events.open(None);
            assert_eq!(lane.hush(SocketToken(1)).len(), 1);
        }),
    ];
    for (name, before) in points {
        let (lane, _wakes) = connected();
        let mut events = admitted(&lane, 1);
        before(&lane, &mut events);
        events.closed(closed(1001, name));
        // No endpoint is left to post these, so they are offered to the lane itself.
        for event in [
            SocketEvent::Open { protocol: None },
            SocketEvent::Message {
                message: text("late"),
                lease: Box::new(()),
            },
            SocketEvent::Closed(CRASHED),
        ] {
            let token = SocketToken(1);
            let Err(Unqueued::Refused(_, refusal)) = lane.offer(SocketArrival { token, event })
            else {
                panic!("{name}: queued after the end");
            };
            assert_eq!(refusal, Refusal::AfterClosed, "{name}");
        }
        let all = taken(&lane);
        assert_eq!(
            all.last(),
            Some(&(1, Taken::Closed(closed(1001, name)))),
            "{name}"
        );
        let ends = all
            .iter()
            .filter(|(_, event)| matches!(event, Taken::Closed(_)));
        assert_eq!(ends.count(), 1, "{name}");
        // JS heard of it, so it does not have the socket any more.
        let arrival = SocketArrival::crashed(SocketToken(1));
        let Err(Unqueued::Refused(_, refusal)) = lane.offer(arrival) else {
            panic!("{name}: queued after JS took the end");
        };
        assert_eq!(refusal, Refusal::Unknown, "{name}");
    }
}

#[test]
fn what_comes_for_a_socket_js_does_not_have_is_dropped_with_its_lease_and_wakes_nothing() {
    let (lane, wakes) = connected();
    let mut gone = Counted::admitted(&lane, 1);
    gone.events.open(None);
    gone.message(text("waits"));
    let mut other = admitted(&lane, 2);
    other.open(None);
    wakes.try_iter().count();
    let forgotten = lane.forget(SocketToken(1));
    assert_eq!((forgotten.len(), gone.returned()), (2, 0));
    drop(forgotten);
    assert_eq!(gone.returned(), 1);
    gone.message(text("late"));
    assert_eq!(gone.returned(), 2);
    gone.events.open(None);
    gone.events.closed(closed(1000, ""));
    assert_eq!(wakes.try_iter().count(), 0);
    assert_eq!(taken(&lane), [(2, Taken::Open(None))]);
}

/// The client of an older session goes on for a moment after its session ended.
#[test]
fn what_comes_once_the_session_ended_is_dropped_with_its_lease() {
    let (lane, wakes) = connected();
    let mut socket = Counted::admitted(&lane, 1);
    socket.events.open(None);
    socket.message(text("waits"));
    wakes.try_iter().count();
    lane.close();
    assert_eq!(socket.returned(), 1);
    socket.message(text("late"));
    assert_eq!(socket.returned(), 2);
    socket.events.closed(closed(1000, ""));
    assert_eq!(wakes.try_iter().count(), 0);
    assert!(!lane.ready());
    assert!(!lane.admit(SocketToken(2)));
    assert_eq!(lane.hush(SocketToken(1)).len(), 0);
}

#[test]
fn a_client_that_goes_on_past_the_untaken_limits_ends_its_socket_crashed() {
    // A socket can have as many messages waiting as its client may have leases out.
    let full = [
        vec![0; MAX_UNTAKEN_MESSAGES],
        vec![MAX_UNTAKEN_MESSAGE_BYTES],
        // The last one only has to start below the limit.
        vec![MAX_UNTAKEN_MESSAGE_BYTES - 1, 2],
    ];
    for sizes in full {
        let (lane, _wakes) = connected();
        let mut socket = Counted::admitted(&lane, 1);
        let mut other = admitted(&lane, 2);
        socket.events.open(None);
        for &bytes in &sizes {
            socket.message(binary(bytes));
        }
        assert_eq!(socket.returned(), 0);
        // Another socket has limits of its own.
        other.open(None);
        other.message(text("b"), Box::new(()));
        // Room for one, as soon as JS took one.
        assert!(lane.take().is_some());
        drop(lane.take());
        assert_eq!(socket.returned(), 1);
        let last = *sizes.last().unwrap();
        socket.message(binary(last));
        assert_eq!(socket.returned(), 1, "{last}");
        if sizes.len() > 1 && last > 0 {
            // This one had its room in bytes, so it takes one more to fill the socket.
            socket.message(binary(MAX_UNTAKEN_MESSAGE_BYTES));
            assert_eq!(socket.returned(), 1);
        }
        socket.message(binary(0));
        assert_eq!(socket.returned(), 2);
        let all = taken(&lane);
        assert_eq!(all.last(), Some(&(1, Taken::Closed(CRASHED))));
        assert!(all.contains(&(2, Taken::Text("b".into()))));
    }
}

#[test]
fn a_socket_js_closed_gets_its_end_and_nothing_else() {
    let (lane, wakes) = connected();
    let mut socket = Counted::admitted(&lane, 1);
    let mut other = admitted(&lane, 2);
    socket.events.open(None);
    other.open(None);
    socket.message(text("a"));
    other.message(text("b"), Box::new(()));
    socket.message(text("c"));
    let hushed = lane.hush(SocketToken(1));
    assert_eq!((hushed.len(), socket.returned()), (3, 0));
    drop(hushed);
    assert_eq!(socket.returned(), 2);
    wakes.try_iter().count();
    // The client has not heard of it yet, so this is not its fault.
    socket.message(text("d"));
    assert_eq!(socket.returned(), 3);
    assert_eq!(wakes.try_iter().count(), 0);
    assert_eq!(lane.hush(SocketToken(1)).len(), 0);
    socket.events.closed(closed(1000, "bye"));
    // The other one's events kept their order.
    assert_eq!(
        taken(&lane),
        [
            (2, Taken::Open(None)),
            (2, Taken::Text("b".into())),
            (1, Taken::Closed(closed(1000, "bye"))),
        ]
    );
}

/// The server agreed while JS was closing.
#[test]
fn a_socket_js_closed_while_it_connected_never_opens() {
    let (lane, _wakes) = connected();
    let mut events = admitted(&lane, 1);
    assert_eq!(lane.hush(SocketToken(1)).len(), 0);
    events.open(None);
    events.closed(SocketEnd::Failed(HttpError::Stopped));
    let end = SocketEnd::Failed(HttpError::Stopped);
    assert_eq!(taken(&lane), [(1, Taken::Closed(end))]);
}

#[test]
fn an_end_that_waits_outlives_a_close_by_js() {
    let (lane, _wakes) = connected();
    let mut socket = Counted::admitted(&lane, 1);
    socket.events.open(None);
    socket.message(text("a"));
    socket.events.closed(closed(1000, "bye"));
    assert_eq!(lane.hush(SocketToken(1)).len(), 2);
    assert_eq!(socket.returned.load(Ordering::SeqCst), 1);
    assert_eq!(taken(&lane), [(1, Taken::Closed(closed(1000, "bye")))]);
}

#[test]
fn events_dropped_before_the_end_end_the_socket_crashed_and_disarmed_ones_say_nothing() {
    let (lane, _wakes) = connected();
    let mut events = admitted(&lane, 1);
    events.open(None);
    drop(events);
    admitted(&lane, 2).disarm();
    assert_eq!(
        taken(&lane),
        [(1, Taken::Open(None)), (1, Taken::Closed(CRASHED))]
    );
}

#[test]
fn debug_output_says_no_more_than_the_token_and_whether_there_is_a_client() {
    let (lane, _wakes) = connected();
    let mut events = admitted(&lane, 1);
    assert_eq!(
        format!("{events:?}"),
        "SocketEvents { token: Some(SocketToken(1)), .. }"
    );
    events.message(text("secret"), Box::new(()));
    assert_eq!(format!("{events:?}"), "SocketEvents { token: None, .. }");
    assert_eq!(
        format!("{:?}", NativeSockets::default()),
        "NativeSockets { available: false, .. }"
    );
    assert_eq!(
        format!("{:?}", NativeSockets::new(Arc::new(ByHand::default()))),
        "NativeSockets { available: true, .. }"
    );
}

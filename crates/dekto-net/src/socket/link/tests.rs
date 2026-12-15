use std::io::Read;
use std::net::TcpListener;
use std::sync::mpsc;
use std::time::Duration;

use dekto_core::socket::MessageData;

use super::*;

/// Long enough that only a hang reaches it.
const HANG: Duration = Duration::from_secs(10);

/// The app calls this on JS's thread, however far behind the socket's is.
#[test]
fn a_wake_never_waits_for_the_thread() {
    let (link, thread_end) = Link::new().unwrap();
    let (waking, woken) = mpsc::channel();
    std::thread::spawn(move || {
        // Far more than the pair holds.
        for _ in 0..100_000 {
            link.wake();
        }
        waking.send(()).unwrap();
    });
    woken.recv_timeout(HANG).unwrap();
    let mut byte = [0];
    assert_eq!((&thread_end).read(&mut byte).unwrap(), 1);
}

#[test]
fn a_connection_that_comes_after_the_end_is_closed() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endings: [fn(&Link); 3] = [
        |link| link.close(None),
        |link| link.leave(),
        |link| assert!(link.finish()),
    ];
    for end in endings {
        let (link, _thread_end) = Link::new().unwrap();
        let connection = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut server, _) = listener.accept().unwrap();
        server.set_read_timeout(Some(HANG)).unwrap();
        end(&link);
        link.dialled(Ok(connection));
        assert_eq!(server.read(&mut [0]).unwrap(), 0);
    }
}

#[test]
fn the_end_drops_what_was_not_sent_and_still_counts_it() {
    let (link, _thread_end) = Link::new().unwrap();
    let message = || SocketMessage::new(MessageData::Text("four".into()));
    link.send(message().unwrap());
    link.leave();
    link.send(message().unwrap());
    assert!(link.next_message().is_none());
    assert_eq!(link.buffered(), 8);
    assert!(!link.finish(), "the app is told nothing after its owner");
}

#[test]
fn the_queue_holds_its_limit_of_bytes_and_of_messages() {
    let message = |bytes| SocketMessage::new(MessageData::Binary(vec![0; bytes])).unwrap();
    let queue = [
        (1, MAX_SEND_QUEUE_BYTES, 1),
        (MAX_QUEUED_MESSAGES, 0, 0),
        (MAX_QUEUED_MESSAGES, 1, 1),
    ];
    for (messages, bytes, one_more) in queue {
        let (link, _thread_end) = Link::new().unwrap();
        for _ in 0..messages {
            link.send(message(bytes));
        }
        assert_eq!(link.order(), Order::GoOn);
        link.send(message(one_more));
        assert_eq!(link.order(), Order::Overflow);
        assert!(link.next_message().is_none(), "nothing is sent any more");
        // It is over, whatever the app does now.
        link.close(None);
        assert_eq!(link.order(), Order::Overflow);
        link.send(message(2));
        assert_eq!(link.buffered(), messages * bytes + one_more + 2);
        assert!(link.finish(), "the app is told");
    }
}

/// What is on its way out already counts with the rest until the connection has taken it.
#[test]
fn a_message_that_is_being_sent_counts_until_it_is_out() {
    let (link, _thread_end) = Link::new().unwrap();
    let half =
        || SocketMessage::new(MessageData::Binary(vec![0; MAX_SEND_QUEUE_BYTES / 2])).unwrap();
    link.send(half());
    link.send(half());
    assert!(link.next_message().is_some());
    link.sent(MAX_SEND_QUEUE_BYTES / 2);
    link.send(half());
    assert_eq!(link.order(), Order::GoOn);
    assert!(link.next_message().is_some());
    link.send(half());
    assert_eq!(link.order(), Order::Overflow);
}

#[test]
fn leases_hold_the_thread_back_and_wake_it_when_there_is_room() {
    let (link, thread_end) = Link::new().unwrap();
    let wakes = || (&thread_end).read(&mut [0; 8]).unwrap_or(0);

    let one = link.lease(MAX_UNTAKEN_MESSAGE_BYTES - 1).unwrap();
    assert!(!link.is_behind());
    // An empty message is let through, and then one that goes far over the limit.
    let empty = link.lease(0).unwrap();
    let large = link.lease(MAX_SEND_QUEUE_BYTES).unwrap();
    assert!(link.is_behind());
    drop((one, empty));
    assert!(link.is_behind());
    assert_eq!(wakes(), 0);
    drop(large);
    assert!(!link.is_behind());
    assert_eq!(wakes(), 1);

    let (one, another) = (link.lease(0).unwrap(), link.lease(0).unwrap());
    let others: Vec<SocketLease> = (2..MAX_UNTAKEN_MESSAGES)
        .map(|_| link.lease(0).unwrap())
        .collect();
    assert!(link.is_behind());
    drop(one);
    assert!(!link.is_behind());
    assert_eq!(wakes(), 1);
    drop(another);
    drop(others);
    assert_eq!(wakes(), 0, "the thread was not waiting for these");
}

#[test]
fn nothing_is_handed_out_or_held_back_after_the_end() {
    let endings: [fn(&Link); 4] = [
        |link| link.close(None),
        |link| link.leave(),
        |link| assert!(link.finish()),
        |link| {
            for _ in 0..2 {
                let data = MessageData::Binary(vec![0; MAX_SEND_QUEUE_BYTES]);
                link.send(SocketMessage::new(data).unwrap());
            }
        },
    ];
    for end in endings {
        let (link, thread_end) = Link::new().unwrap();
        let held = link.lease(MAX_UNTAKEN_MESSAGE_BYTES).unwrap();
        assert!(link.is_behind());
        end(&link);
        assert!(!link.is_behind());
        assert!(link.lease(0).is_none());
        let wakes = || (&thread_end).read(&mut [0; 8]).unwrap_or(0);
        wakes();
        drop(held);
        assert_eq!(wakes(), 0, "the thread waits for no lease any more");
    }
}

use std::io::Read;
use std::net::TcpListener;
use std::sync::mpsc;
use std::time::Duration;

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
    let message = || SocketMessage::new(dekto_core::socket::MessageData::Text("four".into()));
    link.send(message().unwrap());
    link.leave();
    link.send(message().unwrap());
    assert!(link.next_message().is_none());
    assert_eq!(link.buffered(), 8);
    assert!(!link.finish(), "the app is told nothing after its owner");
}

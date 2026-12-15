//! The loopback core's stop, which every test server's drop relies on.

use std::net::TcpListener;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use super::Loopback;

/// Longer than anything here takes.
const HANG: Duration = Duration::from_secs(10);

/// With every port of 127.0.0.1 in use a connection to the server fails, and a drop that
/// woke the thread with one joined it for ever. Here such a connection goes to another
/// listener, which leaves the thread as alone as a failed one.
#[test]
fn a_server_stops_without_a_connection_to_it() {
    let elsewhere = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut server = Loopback::<()>::start("stopped-server", |_, _| Ok(())).unwrap();
    server.address = elsewhere.local_addr().unwrap();
    let (stopping, stopped) = mpsc::channel();
    thread::spawn(move || {
        drop(server);
        stopping.send(()).unwrap();
    });
    stopped.recv_timeout(HANG).unwrap();
}

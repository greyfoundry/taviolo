//! Socket setup for the positively joined, loopback-only source-run producer.
use std::{net::TcpStream, time::Duration};

pub fn prepare(socket: &TcpStream) {
    // Windows preserves the listener's nonblocking mode on accepted sockets.
    // This producer uses bounded blocking I/O after a nonblocking accept loop.
    socket.set_nonblocking(false).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    socket
        .set_write_timeout(Some(Duration::from_secs(2)))
        .unwrap();
}

#[test]
fn accepted_nonblocking_stream_waits_for_a_normal_delayed_request() {
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };
    const REQUEST: &[u8] = b"GET /fixture HTTP/1.1\r\nHost: owned.test\r\n\r\n";
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut client =
        TcpStream::connect_timeout(&listener.local_addr().unwrap(), Duration::from_secs(2))
            .unwrap();
    let (mut accepted, _) = listener.accept().unwrap();
    // Represent the mode inherited from a nonblocking listener on Windows.
    // Set it explicitly so this same regression is deterministic on every OS.
    accepted.set_nonblocking(true).unwrap();
    prepare(&accepted);
    assert_eq!(
        accepted.read_timeout().unwrap(),
        Some(Duration::from_secs(2))
    );
    assert_eq!(
        accepted.write_timeout().unwrap(),
        Some(Duration::from_secs(2))
    );
    let writer = std::thread::spawn(move || {
        client
            .set_write_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        std::thread::sleep(Duration::from_millis(100));
        client.write_all(REQUEST)
    });
    let mut bytes = vec![0; REQUEST.len()];
    let read = accepted.read_exact(&mut bytes);
    // Join before asserting the result, keeping both sockets alive even on RED.
    writer.join().unwrap().unwrap();
    read.expect("the accepted fixture stream must wait for the normal request");
    assert_eq!(bytes, REQUEST);
}

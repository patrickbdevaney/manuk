//! **G_REFUSED_CONNECT_RETRY (FL.H1.2.e) — a GET survives one refused plain-http connect.**
//!
//! Only https connect errors were retried, so a server that refused one dial (restarting, full accept
//! queue) lost the whole page. Real sockets: the port is closed for the first dial and listening by
//! the retry. A POST is dialled once, and a port that stays closed is given up on.
//! Mutant: dropping `|| refused(e)` turns the GET arm red. chrome_ver=145.0.7632.116

use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

/// A free port that refuses now and, after `after`, answers 200 to every connection.
fn listens_late(after: Duration) -> u16 {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    std::thread::spawn(move || {
        std::thread::sleep(after);
        let l = TcpListener::bind(("127.0.0.1", port)).unwrap();
        for s in l.incoming() {
            let Ok(mut s) = s else { break };
            let _ = s.read(&mut [0u8; 4096]);
            let _ =
                s.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok");
        }
    });
    port
}

#[tokio::test]
async fn get_retries_a_refused_connect_post_does_not() {
    manuk_net::egress::set_allow_private_network(true);
    // Build the client (roots, cookie store) first, so the first dial below happens at once.
    let warm = listens_late(Duration::ZERO);
    manuk_net::fetch(&format!("http://127.0.0.1:{warm}/"))
        .await
        .expect("warm-up");

    let port = listens_late(Duration::from_millis(150));
    let t = Instant::now();
    let r = manuk_net::fetch(&format!("http://127.0.0.1:{port}/")).await;
    assert_eq!(&r.expect("a later dial answers").body[..], b"ok");
    assert!(t.elapsed() >= Duration::from_millis(300), "no backoff ran");

    let port = listens_late(Duration::from_millis(150));
    let r = manuk_net::post_document(
        &format!("http://127.0.0.1:{port}/"),
        "text/plain",
        bytes::Bytes::from_static(b"x"),
        None,
    )
    .await;
    assert!(r.is_err(), "POST is never replayed");

    let port = listens_late(Duration::from_secs(3600));
    let t = Instant::now();
    assert!(manuk_net::fetch(&format!("http://127.0.0.1:{port}/"))
        .await
        .is_err());
    assert!(t.elapsed() < Duration::from_secs(5), "bounded give-up");
}

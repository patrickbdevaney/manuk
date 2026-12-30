//! **G_DROPPED_RESPONSE_RETRY (FL.H1.4) — a GET survives a server that hangs up instead of answering.**
//!
//! search.yahoo.com sometimes closes a connection after the request was sent and before any response
//! byte, so `manuk render` exited 1 on the whole page. That is not a connect error, so the handshake
//! retry never saw it. A GET must redial (RFC 9110 9.2.2: idempotent); a POST must be sent once.
//! Mutant: `DROPPED_RETRIES = 0` turns the GET arms red. chrome_ver=145.0.7632.116

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// Reads each request, then closes without a byte for the first `drops` connections; 200 after.
fn hangs_up(drops: usize) -> (u16, Arc<AtomicUsize>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let h = hits.clone();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { break };
            let _ = s.read(&mut [0u8; 4096]);
            if h.fetch_add(1, Ordering::SeqCst) >= drops {
                let _ = s.write_all(
                    b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok",
                );
            }
        }
    });
    (port, hits)
}

#[tokio::test]
async fn get_retries_a_hang_up_post_does_not() {
    manuk_net::egress::set_allow_private_network(true);

    let (port, hits) = hangs_up(2);
    let r = manuk_net::fetch(&format!("http://127.0.0.1:{port}/")).await;
    assert_eq!(&r.expect("third dial answers").body[..], b"ok");
    assert_eq!(hits.load(Ordering::SeqCst), 3);

    // A server that never answers is given up on, not hammered.
    let (port, hits) = hangs_up(usize::MAX);
    assert!(manuk_net::fetch(&format!("http://127.0.0.1:{port}/"))
        .await
        .is_err());
    assert_eq!(hits.load(Ordering::SeqCst), 3);

    let (port, hits) = hangs_up(usize::MAX);
    let r = manuk_net::post_document(
        &format!("http://127.0.0.1:{port}/"),
        "text/plain",
        bytes::Bytes::from_static(b"x"),
        None,
    )
    .await;
    assert!(r.is_err());
    assert_eq!(hits.load(Ordering::SeqCst), 1, "POST is never replayed");
}

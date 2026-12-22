//! **G_AGENT_BACK_AFTER_PUSHSTATE — `back` after a `history.pushState` route change goes to the previous entry.** (FL.A1.e)
//!
//! `follow_history_ops` moved the URL but never the session history, so `back` on a one-entry
//! history answered "no earlier page in history". Red by the mutation: drop the
//! `self.history.push(..)` in `AgentBrowser::follow_history_ops`.
use manuk_agent::AgentBrowser;
use std::io::{Read, Write};
use std::net::TcpListener;

const HOME: &str = r#"<!doctype html><html><body><main id=m>Home view 9081</main>
<a href="/about" id=a onclick="event.preventDefault();history.pushState({},'','/about');document.getElementById('m').textContent='About view 2204'">About</a>
</body></html>"#;

fn serve() -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
            let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{HOME}", HOME.len()).as_bytes());
        }
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn back_after_push_state_leaves_the_routed_view() {
    let base = serve();
    let mut b = AgentBrowser::new(800, 600);
    b.navigate(&format!("{base}/")).await.unwrap();
    b.click_by_name(&manuk_a11y::Role::Link, "About")
        .await
        .unwrap();
    assert!(
        b.observe().unwrap().text.contains("About view 2204"),
        "the route change rendered"
    );
    assert!(b.can_go_back(), "pushState must add a history entry");
    b.back().await.expect("back after pushState");
    let t = b.observe().unwrap().text;
    assert!(
        t.contains("Home view 9081"),
        "back lands on the home view, got {t}"
    );
}

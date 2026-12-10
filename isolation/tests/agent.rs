//! W7.S6.a.b gate: an agent context runs in a sandboxed `manuk-renderer`. A scripted agent task (no model) —
//! navigate, observe, click a JS-driven button, type, eval, follow a link, scroll, diff — gives the SAME replies and the
//! same final a11y snapshot in-process and isolated; killing the renderer mid-task is a typed `Dead`, and the next
//! navigate respawns it. Mutation: `drop_clicks` (one act message never sent) turns the parity check red.
use manuk_isolation::proto::{AgentReply, AgentReq};
use manuk_isolation::{AgentBackend, IsolatedAgent, NetFetcher, RendererError};
use std::io::{Read, Write};
use std::path::PathBuf;

fn exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_manuk-renderer"))
}

fn page(path: &str) -> &'static str {
    match path {
        "/p2" => "<html><head><title>second</title></head><body><h1>Second page</h1><a href=/>Back home</a></body></html>",
        _ => "<html><head><title>home</title></head><body><h1>Agent fixture</h1>\
              <label for=n>Name</label><input id=n type=text>\
              <button id=b onclick=\"var h=document.createElement('h2');h.textContent='Added by click';document.body.appendChild(h);document.title='clicked'\">Add</button>\
              <a href=/p2>Next page</a><p style='margin-top:2000px'>far below</p></body></html>",
    }
}

fn serve() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let Ok(n) = s.read(&mut buf) else { return };
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let body = page(&path);
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    port
}

fn task(url: &str) -> Vec<AgentReq> {
    vec![
        AgentReq::Navigate { url: url.into() },
        AgentReq::Observe,
        AgentReq::ObserveDiff,
        AgentReq::Click {
            role: "button".into(),
            name: "Add".into(),
        },
        AgentReq::ObserveDiff,
        AgentReq::Type {
            field: "Name".into(),
            text: "ada".into(),
        },
        AgentReq::Eval {
            js: "document.title".into(),
        },
        AgentReq::Scroll { dy: 300.0 },
        AgentReq::Click {
            role: "link".into(),
            name: "Next page".into(),
        },
        AgentReq::Settle,
        AgentReq::Observe,
        AgentReq::ObserveDiff,
    ]
}

async fn run_all(b: &mut AgentBackend, url: &str) -> Vec<AgentReply> {
    let mut out = vec![];
    for q in task(url) {
        out.push(b.run(q).await.expect("renderer alive"));
    }
    out
}

/// The isolated backend blocks on the broker's own (manuk_net) runtime, so it must not be polled inside another
/// runtime; its futures never pend, so one poll with a no-op waker drives them.
fn poll_now<T>(f: impl std::future::Future<Output = T>) -> T {
    use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};
    fn raw() -> RawWaker {
        fn no(_: *const ()) {}
        fn cl(_: *const ()) -> RawWaker {
            raw()
        }
        static VT: RawWakerVTable = RawWakerVTable::new(cl, no, no, no);
        RawWaker::new(std::ptr::null(), &VT)
    }
    let w = unsafe { Waker::from_raw(raw()) };
    let mut f = Box::pin(f);
    match f.as_mut().poll(&mut Context::from_waker(&w)) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("isolated backend pended"),
    }
}

fn isolated(drop_clicks: bool) -> AgentBackend {
    let mut a = IsolatedAgent::new(exe(), Box::new(NetFetcher));
    a.drop_clicks = drop_clicks;
    AgentBackend::Isolated(a)
}

#[test]
fn scripted_agent_task_is_identical_in_process_and_isolated_and_dropping_an_act_goes_red() {
    let url = format!("http://127.0.0.1:{}/", serve());
    let rt = tokio::runtime::Runtime::new().unwrap();
    let mut inp = AgentBackend::InProcess(manuk_agent::AgentBrowser::new(800, 600));
    let a = rt.block_on(run_all(&mut inp, &url));
    let mut iso = isolated(false);
    let b = poll_now(run_all(&mut iso, &url));
    // The task must actually do things, or "same" is vacuous.
    match (&a[10], &a[1]) {
        (AgentReply::Snapshot { text: last, .. }, AgentReply::Snapshot { text: first, .. }) => {
            assert!(last.contains("Second page"), "{last}");
            assert!(!first.contains("Second page"));
        }
        o => panic!("{o:?}"),
    }
    for (i, r) in a.iter().enumerate() {
        println!("{i}: {r:?}");
    }
    assert_eq!(
        a[6],
        AgentReply::Value {
            value: "clicked".into()
        },
        "click ran the page handler"
    );
    assert!(
        matches!(&a[11], AgentReply::Diff { added, .. } if !added.is_empty()),
        "{:?}",
        a[11]
    );
    for (i, (x, y)) in a.iter().zip(&b).enumerate() {
        assert_eq!(x, y, "step {i} differs in-process vs isolated");
    }
    println!("steps={} final_nodes={:?}", a.len(), b[10]);
    // Mutation (same test: SpiderMonkey allows one in-process runtime per test process): drop one act message.
    let mut bad = isolated(true);
    let c = poll_now(run_all(&mut bad, &url));
    assert_ne!(a, c, "dropping the click must change the transcript");
}

#[test]
fn killing_the_renderer_mid_task_is_dead_and_the_next_navigate_respawns() {
    let url = format!("http://127.0.0.1:{}/", serve());
    let mut a = IsolatedAgent::new(exe(), Box::new(NetFetcher));
    a.navigate(&url).unwrap();
    let pid = a.pid().unwrap();
    unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    std::thread::sleep(std::time::Duration::from_millis(200));
    match a.click("button", "Add") {
        Err(RendererError::Dead { signal, .. }) => assert_eq!(signal, Some(libc::SIGKILL)),
        o => panic!("expected Dead, got {o:?}"),
    }
    assert!(matches!(a.observe(), Err(_)), "still dead until navigate");
    a.navigate(&url).unwrap();
    assert_ne!(a.pid().unwrap(), pid, "respawned");
    match a.observe().unwrap() {
        AgentReply::Snapshot { text, .. } => assert!(text.contains("Agent fixture")),
        o => panic!("{o:?}"),
    }
}

#[test]
fn isolated_backend_is_selected_by_env() {
    std::env::set_var("MANUK_ISOLATE", "1");
    let b = AgentBackend::from_env(exe(), Box::new(NetFetcher), 800, 600);
    assert!(b.is_isolated());
    std::env::remove_var("MANUK_ISOLATE");
    let b = AgentBackend::from_env(exe(), Box::new(NetFetcher), 800, 600);
    assert!(!b.is_isolated());
}

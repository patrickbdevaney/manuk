//! FL.S1.a gate: the model-driven loop over TWO sites (127.0.0.1 and localhost) behaves the same isolated and not:
//! a cross-site link click, a cross-site GET form submit, a cross-site POST, and back/forward across the renderers.
//! The transcript and the provenance log (observation digests included) are identical. Red controls: a broker that
//! skips the cross-site hop, and one that steps history inside a single renderer, are each visible in the transcript.
use std::io::{Read, Write};

use manuk_agent::{AgentConfig, InferenceBackend, LoopBrowser, Message};
use manuk_isolation::{AgentBackend, IsolatedAgent, NetFetcher};

fn page(path: &str, port: u16, body_in: &str) -> String {
    let (a, b) = (
        format!("http://127.0.0.1:{port}"),
        format!("http://localhost:{port}"),
    );
    match path.split('?').next().unwrap_or("/") {
        "/b" => format!("<html><head><title>site B</title></head><body><h1>Site B</h1><p>Code 4711.</p>\
            <a href=/b2>Same site</a> <a href=\"{a}/\">Back to A</a></body></html>"),
        "/b2" => "<html><head><title>site B two</title></head><body><h1>Site B page two</h1></body></html>".into(),
        "/search" => format!("<html><head><title>results</title></head><body><h1>B results</h1><p>query {}</p></body></html>",
            path.split('?').nth(1).unwrap_or("")),
        "/post" => format!("<html><head><title>posted</title></head><body><h1>B posted</h1><p>body [{body_in}]</p></body></html>"),
        _ => format!("<html><head><title>site A</title></head><body><h1>Site A</h1>\
            <a href=\"{b}/b\">Go to B</a>\
            <form action=\"{b}/search\"><label for=n>Name</label><input id=n name=q type=text></form>\
            <form method=post action=\"{b}/post\"><label for=m>Note</label><input id=m name=note type=text>\
            <input type=submit value=Send></form></body></html>"),
    }
}

fn serve() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            std::thread::spawn(move || {
                let mut buf = [0u8; 8192];
                let Ok(n) = s.read(&mut buf) else { return };
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let body_in = req.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
                let body = page(&path, port, &body_in);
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

const REPLIES: &[&str] = &[
    r#"{"action":"click_text","role":"link","name":"Go to B"}"#,
    r#"{"action":"click_text","role":"link","name":"Same site"}"#,
    r#"{"action":"back"}"#,
    r#"{"action":"back"}"#,
    r#"{"action":"forward"}"#,
    r#"{"action":"forward"}"#,
    r#"{"action":"back"}"#,
    r#"{"action":"back"}"#,
    r#"{"action":"back"}"#,
    r#"{"action":"type","field":"Name","text":"ada"}"#,
    r#"{"action":"submit","field":"Name"}"#,
    r#"{"action":"back"}"#,
    r#"{"action":"type","field":"Note","text":"hello"}"#,
    r#"{"action":"click_text","role":"button","name":"Send"}"#,
    r#"{"action":"back"}"#,
    r#"{"action":"forward"}"#,
    r#"{"action":"finish","answer":"4711"}"#,
];

struct Scripted(std::sync::Mutex<std::collections::VecDeque<&'static str>>);

#[async_trait::async_trait]
impl InferenceBackend for Scripted {
    async fn complete(&self, _m: &[Message]) -> anyhow::Result<String> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .pop_front()
            .expect("script exhausted")
            .into())
    }
    fn name(&self) -> String {
        "scripted".into()
    }
}

async fn drive(b: &mut AgentBackend, url: &str) -> (Vec<String>, String) {
    let cfg = AgentConfig {
        max_steps: REPLIES.len(),
        allow_sensitive_actions: true,
        ..Default::default()
    };
    let backend = Scripted(std::sync::Mutex::new(REPLIES.iter().copied().collect()));
    LoopBrowser::navigate(b, url).await.unwrap();
    let mut log = manuk_agent::replay::EventLog::new();
    let out = manuk_agent::run_task_recorded(b, &backend, "find the code", &cfg, &mut log)
        .await
        .unwrap();
    assert_eq!(out.answer.as_deref(), Some("4711"), "{:#?}", out.transcript);
    (out.transcript, log.to_jsonl())
}

fn isolated(skip_hops: bool, local_history_only: bool) -> AgentBackend {
    let mut a = IsolatedAgent::new(env!("CARGO_BIN_EXE_manuk-renderer"), Box::new(NetFetcher));
    a.set_viewport(1024, 768);
    a.skip_hops = skip_hops;
    a.local_history_only = local_history_only;
    AgentBackend::Isolated(a)
}

#[tokio::test(flavor = "multi_thread")]
async fn two_site_loop_is_identical_isolated_and_not() {
    let url = format!("http://127.0.0.1:{}/", serve());
    let mut inp = AgentBackend::InProcess(manuk_agent::AgentBrowser::new(1024, 768));
    let (t0, log0) = drive(&mut inp, &url).await;
    let all = t0.join("\n");
    for needle in [
        "Navigated(\"http://localhost",
        "Submitted(",
        "B results",
        "B posted",
    ] {
        assert!(
            all.contains(needle) || log0.contains(needle),
            "vacuous: no {needle:?} in\n{all}"
        );
    }
    let (t1, log1) = drive(&mut isolated(false, false), &url).await;
    assert_eq!(t0, t1, "transcript differs isolated vs in-process");
    assert_eq!(log0, log1, "provenance log differs isolated vs in-process");
    println!(
        "{} transcript lines, {} log bytes identical",
        t0.len(),
        log0.len()
    );

    // Red controls.
    let (t2, log2) = drive(&mut isolated(true, false), &url).await;
    assert!(
        t2 != t0 || log2 != log0,
        "skipping the cross-site hop went unnoticed"
    );
    let (t3, log3) = drive(&mut isolated(false, true), &url).await;
    assert!(
        t3 != t0 || log3 != log0,
        "history confined to one renderer went unnoticed"
    );
}

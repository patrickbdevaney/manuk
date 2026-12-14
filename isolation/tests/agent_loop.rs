//! W7.S6.a.b.a.a gate: the MODEL-DRIVEN loop (`run_task` / `agent-run`) over a sandboxed renderer.
//! A scripted model drives one fixture task with `MANUK_ISOLATE=1` and without: the transcript (and, at library
//! level, the whole provenance log, observation and screenshot digests included) is identical. Red controls: a
//! seam that drops clicks changes the transcript; an unset seam is not `browser: isolated`.
use std::io::{Read, Write};
use std::process::Command;

use manuk_agent::{AgentConfig, InferenceBackend, LoopBrowser, Message};
use manuk_isolation::{AgentBackend, IsolatedAgent, NetFetcher};

fn page(path: &str) -> &'static str {
    match path.split('?').next().unwrap_or("/") {
        "/p2" => "<html><head><title>second</title></head><body><h1>Second page</h1><p>The code is 4711.</p></body></html>",
        "/search" => "<html><head><title>results</title></head><body><h1>Search results</h1></body></html>",
        _ => "<html><head><title>home</title></head><body><h1>Agent fixture</h1>\
              <form action=/search><label for=n>Name</label><input id=n name=q type=text></form>\
              <button onclick=\"var h=document.createElement('h2');h.textContent='Added by click';document.body.appendChild(h);document.title='clicked'\">Add</button>\
              <a href=/p2>Next page</a><div style='height:2000px'></div><h3>Far below</h3></body></html>",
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

/// Every loop action that needs no tab session, plus an unparseable reply and a missing target.
const REPLIES: &[&str] = &[
    r#"{"action":"type","field":"Name","text":"ada"}"#,
    r#"{"action":"click_text","role":"button","name":"Add"}"#,
    r#"{"action":"scroll","dy":400}"#,
    r#"{"action":"scroll_to","role":"heading","name":"Far below"}"#,
    "not json",
    r#"{"action":"click_text","role":"link","name":"No such link"}"#,
    r#"{"action":"click_text","role":"link","name":"Next page"}"#,
    r#"{"action":"back"}"#,
    r#"{"action":"forward"}"#,
    r#"{"action":"back"}"#,
    r#"{"action":"click","index":0}"#,
    r#"{"action":"back"}"#,
    r#"{"action":"submit","field":"Name"}"#,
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
    // default `supports_images` = true: the screenshot path is part of the parity.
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

fn isolated(drop_clicks: bool) -> AgentBackend {
    let mut a = IsolatedAgent::new(env!("CARGO_BIN_EXE_manuk-renderer"), Box::new(NetFetcher));
    a.set_viewport(1024, 768);
    a.drop_clicks = drop_clicks;
    AgentBackend::Isolated(a)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_model_loop_is_identical_isolated_and_not() {
    let url = format!("http://127.0.0.1:{}/", serve());
    let mut inp = AgentBackend::InProcess(manuk_agent::AgentBrowser::new(1024, 768));
    let (t0, log0) = drive(&mut inp, &url).await;
    let (t1, log1) = drive(&mut isolated(false), &url).await;
    let all = t0.join("\n");
    for needle in [
        "click_text -> ",
        "click_text error",
        "unparseable",
        "submit -> Submitted",
    ] {
        assert!(all.contains(needle), "vacuous: no {needle:?} in\n{all}");
    }
    assert!(
        log0.contains("Added by click") && log0.contains("Search results"),
        "vacuous: the page never changed"
    );
    assert!(
        log0.contains("\"screenshot_digest\":") && !log0.contains("\"screenshot_digest\":null"),
        "no screenshots"
    );
    assert_eq!(t0, t1, "transcript differs isolated vs in-process");
    assert_eq!(log0, log1, "provenance log differs isolated vs in-process");
    println!(
        "{} transcript lines, {} log bytes identical",
        t0.len(),
        log0.len()
    );

    // Red control: a seam that drops clicks must be visible in what the model saw.
    let mut broken = isolated(true);
    let (t2, log2) = drive(&mut broken, &url).await;
    assert!(t2 != t0 && log2 != log0, "dropped clicks went unnoticed");
}

/// (the `browser:` line, everything after it)
fn agent_run(url: &str, replay: &std::path::Path, isolate: Option<&str>) -> (String, String) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_agent-run"));
    c.arg("--replay")
        .arg(replay)
        .args(["find the code", url])
        .env_remove("MANUK_ISOLATE");
    if let Some(v) = isolate {
        c.env("MANUK_ISOLATE", v);
    }
    let o = c.output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let out = String::from_utf8(o.stdout).unwrap();
    let rest = out.strip_prefix("backend: replay\n").expect("backend line");
    let (browser, rest) = rest.split_once('\n').unwrap();
    (browser.to_string(), rest.to_string())
}

#[test]
fn agent_run_completes_a_replayed_task_identically_when_isolated() {
    let url = format!("http://127.0.0.1:{}/", serve());
    let file = std::env::temp_dir().join(format!("manuk-replay-{}.jsonl", std::process::id()));
    // The default grant: the button and the submit are refused, identically on both sides.
    let replies = [
        REPLIES[0],
        REPLIES[1],
        REPLIES[6],
        r#"{"action":"finish","answer":"4711"}"#,
    ];
    std::fs::write(&file, replies.join("\n")).unwrap();
    let (b0, plain) = agent_run(&url, &file, None);
    let (b1, iso) = agent_run(&url, &file, Some("1"));
    let _ = std::fs::remove_file(&file);
    assert_eq!(b0, "browser: in-process");
    assert_eq!(b1, "browser: isolated", "MANUK_ISOLATE=1 not honoured");
    for needle in ["typed into", "BLOCKED", "Navigated", "4711"] {
        assert!(plain.contains(needle), "vacuous: no {needle:?} in\n{plain}");
    }
    assert_eq!(plain, iso, "agent-run transcript differs isolated vs not");
    println!("{iso}");
}

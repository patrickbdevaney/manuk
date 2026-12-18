//! FL.A7 gate: observations are prefix-cache friendly across agents (see `two_processes_give_byte_identical_transcripts`).

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{json, Value};

struct Client {
    child: Child,
    tx: ChildStdin,
    rx: BufReader<ChildStdout>,
    id: u64,
}

impl Client {
    fn start(log: Option<&std::path::Path>) -> Client {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_manuk-mcp"));
        cmd.env_remove("MANUK_ACTLOG_DIR");
        if let Some(l) = log {
            cmd.env("MANUK_ACTLOG_DIR", l);
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn manuk-mcp");
        let tx = child.stdin.take().unwrap();
        let rx = BufReader::new(child.stdout.take().unwrap());
        let mut c = Client {
            child,
            tx,
            rx,
            id: 0,
        };
        let init = c.rpc("initialize", json!({"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}));
        assert!(
            init["result"]["capabilities"]["tools"].is_object(),
            "{init}"
        );
        c.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        c
    }
    fn send(&mut self, v: Value) {
        writeln!(self.tx, "{v}").unwrap();
        self.tx.flush().unwrap();
    }
    fn rpc(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let id = self.id;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        loop {
            let mut line = String::new();
            assert!(
                self.rx.read_line(&mut line).unwrap() > 0,
                "server closed stdout"
            );
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["id"] == json!(id) {
                return v;
            }
        }
    }
    /// (is_error, text)
    fn tool(&mut self, name: &str, args: Value) -> (bool, String) {
        let r = self.rpc("tools/call", json!({"name": name, "arguments": args}));
        let res = &r["result"];
        let text = res["content"]
            .as_array()
            .map(|c| {
                c.iter()
                    .filter_map(|b| b["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        (res["isError"].as_bool().unwrap_or(false), text)
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

fn tmp(tag: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("manuk-cfid-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn fixture(name: &str) -> String {
    format!(
        "file://{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    )
}

fn page_of(text: &str) -> String {
    text.lines()
        .rev()
        .find_map(|l| l.strip_prefix("page: "))
        .unwrap_or_else(|| panic!("no page in:\n{text}"))
        .to_string()
}

/// One short agent conversation; returns every tool result, concatenated in order.
fn conversation(c: &mut Client) -> String {
    let mut all = String::new();
    let (_, nav) = c.tool("navigate", json!({"url": fixture("shop.html")}));
    all.push_str(&nav);
    all.push('\n');
    let page = page_of(&nav);
    let (_, f) = c.tool("find", json!({"query": "a", "page": page}));
    all.push_str(&f);
    all.push('\n');
    let page = page_of(&f);
    let (_, ex) = c.tool("extract", json!({"format": "text", "page": page}));
    all.push_str(&ex);
    all
}

/// FL.A7 gate (chrome_ver=145.0.7632.116): page ids are in every observation and every later tool call, so two
/// agents doing the same thing in separate processes only share a prompt prefix with a prefix-caching model server if
/// the ids agree. With nothing persisted (no MANUK_ACTLOG_DIR) the id is a pure function of the call sequence.
/// Red proof: restore the `SystemTime ^ pid` salt for the in-memory hub in `Hub::new` and this fails on the first line.
#[test]
fn two_processes_give_byte_identical_transcripts() {
    let t1 = {
        let mut c = Client::start(None);
        conversation(&mut c)
    };
    let t2 = {
        let mut c = Client::start(None);
        conversation(&mut c)
    };
    assert!(t1.contains("page: p"), "{t1}");
    assert_eq!(
        t1, t2,
        "same calls, different bytes: prefix cache cannot be shared"
    );
}

/// Persisted logs keep the collision guard: with MANUK_ACTLOG_DIR two processes must not mint the same id.
#[test]
fn persisted_hubs_keep_distinct_ids() {
    let d = tmp("persist");
    let a = {
        let mut c = Client::start(Some(&d));
        page_of(&c.tool("navigate", json!({"url": fixture("shop.html")})).1)
    };
    let b = {
        let mut c = Client::start(Some(&d));
        page_of(&c.tool("navigate", json!({"url": fixture("shop.html")})).1)
    };
    assert_ne!(a.split(':').next(), b.split(':').next(), "{a} vs {b}");
}

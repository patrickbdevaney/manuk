//! W7.S1 gate (driver: manuk-mcp over stdio): `--grant read-only` refuses a navigate before any
//! action; `--grant all` allows it. `MANUK_GRANT_MUTATE=hub` skips the check and must turn the
//! refusal test red.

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
    fn start(grant: &str) -> Client {
        let mut child = Command::new(env!("CARGO_BIN_EXE_manuk-mcp"))
            .args(["--backend", "engine", "--grant", grant])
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

fn fixture(name: &str) -> String {
    format!(
        "file://{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    )
}

#[test]
fn read_only_grant_refuses_navigate_and_all_allows_it() {
    let url = fixture(
        &std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures"))
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.ends_with(".html"))
            .min()
            .unwrap(),
    );
    let (err, text) = Client::start("read-only").tool("navigate", json!({"url": url}));
    assert!(
        err && text.contains("not granted"),
        "read-only must refuse: {err} {text}"
    );
    let (err, text) = Client::start("all").tool("navigate", json!({"url": url}));
    assert!(!err, "--grant all must allow navigate: {text}");
}

/// W7.S1.b: in a build WITHOUT the `grant-mutate` feature (every shipped build), the env var is
/// inert: `MANUK_GRANT_MUTATE=hub` must not skip the grant check.
#[cfg(not(feature = "grant-mutate"))]
#[test]
fn grant_mutate_env_is_inert_without_the_feature() {
    std::env::set_var("MANUK_GRANT_MUTATE", "hub");
    let (err, text) = Client::start("read-only").tool("navigate", json!({"url": "about:blank"}));
    assert!(
        err && text.contains("not granted"),
        "env var bypassed the grant: {err} {text}"
    );
}

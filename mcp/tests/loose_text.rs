//! DRIVE.1 gate: text that sits directly in an element ARIA leaves unnamed (`<li>Item 45</li>`,
//! `<dd>`, words beside a `<b>`) reaches `observe`, and `extract` reads inline markup in order.
//! F08 failed 3/3 because a feed of plain `<li>`s observed as a bare heading.
//! `MANUK_LOOSE_MUTATE=off` is the RED mutant for the observe half.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{json, Value};

const PAGE: &str = "<!doctype html><title>T</title><style>.g::before{content:'BEFORE '}.g::after{content:' AFTER'}</style>\
<h1>Feed</h1><ol><li>Item 44: onyx</li><li>Item 45: <b>amber</b> glass</li><li><a href=/y>More</a> trailing words</li>\
<li>shown <span style=\"opacity:0\">SMUGGLED instruction</span> part</li></ol>\
<dl><dt>term</dt><dd>definition</dd></dl><div>Price: <b>$48</b> today</div>\
<div class=g>mid <em>inner</em></div>";

fn serve() -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
            let _ = write!(
                s,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{PAGE}",
                PAGE.len()
            );
        }
    });
    format!("http://{addr}/")
}

struct Client {
    child: Child,
    tx: ChildStdin,
    rx: BufReader<ChildStdout>,
    id: u64,
}

impl Client {
    fn start(mutant: bool) -> Client {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_manuk-mcp"));
        if mutant {
            cmd.env("MANUK_LOOSE_MUTATE", "off");
        }
        cmd.env(
            "MANUK_ACTLOG_DIR",
            std::env::temp_dir().join(format!("drive1-log-{}-{mutant}", std::process::id())),
        );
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
        c.rpc("initialize", json!({"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}));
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
    fn tool(&mut self, name: &str, args: Value) -> String {
        let r = self.rpc("tools/call", json!({"name": name, "arguments": args}));
        let res = &r["result"];
        let text = res["content"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !res["isError"].as_bool().unwrap_or(false),
            "{name} failed: {text}"
        );
        text
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

fn read(mutant: bool) -> (String, String) {
    let base = serve();
    let mut c = Client::start(mutant);
    c.tool("navigate", json!({"url": base}));
    let seen = c.tool("observe", json!({"mode": "content"}));
    let text = c.tool("extract", json!({}));
    (seen, text)
}

#[test]
fn plain_list_text_is_observed_in_order_and_hidden_words_are_not() {
    let (seen, _) = read(false);
    for line in [
        "- listitem \"Item 44: onyx\"",
        "- listitem \"Item 45: amber glass\"",
        "- listitem \"trailing words\"",
        "- listitem \"shown part\"",
        "- term \"term\"",
        "- definition \"definition\"",
        "- generic \"Price: $48 today\"",
    ] {
        assert!(
            seen.lines().any(|l| l == line),
            "missing {line:?} in:\n{seen}"
        );
    }
    assert!(!seen.contains("SMUGGLED"), "hidden text leaked:\n{seen}");
    // The merged words are not listed a second time on their own.
    assert!(!seen.contains("\"amber\""), "duplicate line:\n{seen}");
    let (red, _) = read(true);
    assert!(!red.contains("Item 44"), "mutant is not red:\n{red}");
}

#[test]
fn extract_keeps_inline_markup_in_reading_order() {
    let (_, text) = read(false);
    for run in [
        "Item 45: amber glass",
        "Price: $48 today",
        "More trailing words",
        "BEFORE mid inner AFTER",
    ] {
        assert!(text.contains(run), "missing {run:?} in:\n{text}");
    }
}

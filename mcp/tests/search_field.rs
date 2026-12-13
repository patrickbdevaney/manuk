//! RG.S1.d gate: a search box that the agent has typed into stays listed and typeable, and the page
//! around it is not reported as an overlay. Expectations are what Chrome does on the same fixtures.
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
    fn start() -> Client {
        let mut child = Command::new(env!("CARGO_BIN_EXE_manuk-mcp"))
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

fn handle_of(text: &str, needle: &str) -> String {
    let line = text
        .lines()
        .find(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("no line with {needle:?} in:\n{text}"));
    let s = line.find("[h").unwrap();
    let e = line[s..].find(']').unwrap() + s;
    line[s + 1..e].to_string()
}

/// Open a fixture, type into the search box, and return the client, the box's handle and the view.
fn typed(fix: &str) -> (Client, String, String) {
    let mut c = Client::start();
    let url = format!(
        "file://{}/tests/fixtures/{fix}.html",
        env!("CARGO_MANIFEST_DIR")
    );
    let (err, nav) = c.tool("navigate", json!({"url": url}));
    assert!(!err, "{nav}");
    let (_, obs) = c.tool("observe", json!({"mode": "interactive"}));
    assert!(!obs.contains("OVERLAY"), "{fix} before typing:\n{obs}");
    let q = handle_of(&obs, "textbox \"Search box\"");
    let (err, t) = c.tool("type", json!({"handle": q, "text": "invoice"}));
    assert!(!err, "{t}");
    let (_, obs) = c.tool("observe", json!({"mode": "interactive"}));
    (c, q, obs)
}

#[test]
fn a_typed_search_box_on_an_image_header_stays_listed_and_typeable() {
    let (mut c, q, obs) = typed("search_field_header");
    assert!(
        obs.contains(&format!("[{q}] textbox \"Search box\" =invoice")),
        "typed box dropped:\n{obs}"
    );
    assert!(!obs.contains("OVERLAY"), "page content flagged:\n{obs}");
    let (err, t) = c.tool("type", json!({"handle": q, "text": " 2024"}));
    assert!(!err, "{t}");
}

#[test]
fn escape_closes_a_search_popover_and_the_box_is_typeable() {
    let (mut c, q, obs) = typed("search_popover");
    assert!(
        obs.contains("Suggested: invoices"),
        "popover not open:\n{obs}"
    );
    assert!(!obs.contains("CONSENT"), "{obs}");
    let (err, t) = c.tool("key", json!({"key": "Escape"}));
    assert!(!err, "{t}");
    let (_, obs) = c.tool("observe", json!({"mode": "interactive"}));
    assert!(
        !obs.contains("Suggested: invoices") && !obs.contains("OVERLAY"),
        "popover still there:\n{obs}"
    );
    assert!(
        obs.contains(&format!("[{q}] textbox \"Search box\"")),
        "{obs}"
    );
    let (err, t) = c.tool("type", json!({"handle": q, "text": "tax"}));
    assert!(!err, "{t}");
}

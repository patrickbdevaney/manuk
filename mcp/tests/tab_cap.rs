//! FL.A5.a.a gate: a page that opens a popup per click cannot grow the tab strip (and the process) without bound.
//! 10 popups are opened; the tab list must hold at most 6 rows, and with `MANUK_TABS_MUTATE=nocap` it must hold all 11.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{json, Value};

fn serve() -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            std::thread::spawn(move || {
                let mut buf = [0u8; 2048];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let page = if path.starts_with("/pop") {
                    format!("<html><head><title>pop{path}</title></head><body>popup {path}</body></html>")
                } else {
                    "<html><head><title>main</title></head><body><button onclick=\"window.open('pop'+(window.n=(window.n||0)+1))\">Launch</button></body></html>".to_string()
                };
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len());
            });
        }
    });
    format!("http://{addr}")
}

struct Client {
    child: Child,
    tx: ChildStdin,
    rx: BufReader<ChildStdout>,
    id: u64,
}

impl Client {
    fn start(env: &[(&str, &str)]) -> Client {
        let mut child = Command::new(env!("CARGO_BIN_EXE_manuk-mcp"))
            .envs(env.iter().copied())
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
    fn call(&mut self, name: &str, args: Value) -> String {
        let r = self.rpc("tools/call", json!({"name": name, "arguments": args}));
        r["result"]["content"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

fn tab_rows(env: &[(&str, &str)]) -> usize {
    let app = serve();
    let mut c = Client::start(env);
    let nav = c.call("navigate", json!({"url": format!("{app}/")}));
    let line = nav
        .lines()
        .find(|l| l.contains("button \"Launch\""))
        .unwrap_or_else(|| panic!("no Launch button:\n{nav}"));
    let s = line.find("[h").unwrap();
    let h = line[s + 1..line[s..].find(']').unwrap() + s].to_string();
    for _ in 0..10 {
        c.call("act", json!({"handle": h, "action": "click"}));
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
    let tabs = c.call("tabs", json!({"action": "list"}));
    eprintln!("{tabs}");
    tabs.lines()
        .filter(|l| l.contains(": ") && l.contains('<'))
        .count()
}

#[test]
fn ten_popups_keep_at_most_six_tabs() {
    let n = tab_rows(&[]);
    assert!(
        (2..=6).contains(&n),
        "tab strip holds {n} tabs after 10 popups"
    );
}

#[test]
fn uncapped_control_keeps_every_popup() {
    let n = tab_rows(&[("MANUK_TABS_MUTATE", "nocap")]);
    assert!(
        n >= 8,
        "the nocap control only kept {n} tabs: the cap test cannot go red"
    );
}

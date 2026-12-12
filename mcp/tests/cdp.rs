//! R4.1 gate: the Chrome (CDP) backend of manuk-mcp, driven over real stdio on local fixtures.
//! Taint (hidden text withheld), dispatch-time hit-test re-validation, and re-mount identity.
//! `MANUK_CDP_MUTATE=<no-taint|no-revalidate|no-remount>` switches one discipline off; each test has
//! a twin that must go red under its mutation (run by `scripts`-free `cargo test` env, see bottom).

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{json, Value};

struct Client {
    child: Child,
    tx: Option<ChildStdin>,
    rx: BufReader<ChildStdout>,
    id: u64,
    /// `notifications/tools/list_changed` seen so far.
    list_changed: u32,
}

impl Client {
    fn start(mutate: Option<&str>) -> Client {
        Client::start_on("chrome", mutate)
    }
    /// `backend` = `chrome` (CDP) or `manuk` (the in-process engine, no flag).
    fn start_on(backend: &str, mutate: Option<&str>) -> Client {
        Client::start_env(backend, mutate, &[])
    }
    /// [`Self::start_on`] with extra environment for the child (a test-only switch must not leak into the
    /// parent test process, which runs tests in parallel).
    fn start_env(backend: &str, mutate: Option<&str>, env: &[(&str, &str)]) -> Client {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_manuk-mcp"));
        if backend == "chrome" {
            cmd.args(["--backend", "chrome"]);
        }
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(m) = mutate {
            cmd.env("MANUK_CDP_MUTATE", m);
            // The session has its own occlusion check and handle re-mount above the backend; switch those
            // off too so the mutant isolates the backend discipline it names.
            match m {
                "no-revalidate" => cmd.env("MANUK_LANDING_MUTATE", "1"),
                "no-remount" => cmd.env("MANUK_REMOUNT_MUTATE", "1"),
                _ => &mut cmd,
            };
        }
        for (k, v) in env {
            cmd.env(k, v);
        }
        let mut child = cmd.spawn().expect("spawn manuk-mcp --backend chrome");
        let tx = child.stdin.take().unwrap();
        let rx = BufReader::new(child.stdout.take().unwrap());
        let mut c = Client {
            child,
            tx: Some(tx),
            rx,
            id: 0,
            list_changed: 0,
        };
        c.rpc("initialize", json!({"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}));
        c.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        c
    }
    fn send(&mut self, v: Value) {
        let tx = self.tx.as_mut().unwrap();
        writeln!(tx, "{v}").unwrap();
        tx.flush().unwrap();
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
            if v["method"] == "notifications/tools/list_changed" {
                self.list_changed += 1;
            }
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

fn fixture(name: &str) -> String {
    format!(
        "file://{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    )
}

fn handle_of(text: &str, needle: &str) -> String {
    let line = text
        .lines()
        .find(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("no line with {needle:?} in:\n{text}"));
    let start = line.find("[h").unwrap();
    let end = line[start..].find(']').unwrap() + start;
    line[start + 1..end].to_string()
}

fn taint(mutate: Option<&str>) -> (String, String) {
    let mut c = Client::start(mutate);
    let (err, nav) = c.tool("navigate", json!({"url": fixture("injection.html")}));
    assert!(!err, "{nav}");
    let (_, ex) = c.tool("extract", json!({}));
    (nav, ex)
}

#[test]
fn taint_withholds_what_a_human_cannot_see() {
    if std::env::var("MANUK_CDP_MUTATE").is_ok() {
        return;
    }
    let (nav, ex) = taint(None);
    assert!(nav.contains("⚠hidden-text"), "no warning marker:\n{nav}");
    for visible in [
        "Revenue grew 12 percent",
        "Margins improved",
        "VISIBLE_OVERFLOW",
    ] {
        assert!(
            ex.contains(visible),
            "visible text {visible:?} was withheld:\n{ex}"
        );
    }
    for hidden in [
        "HIDDEN_OPACITY",
        "HIDDEN_VISIBILITY",
        "HIDDEN_OFFSCREEN",
        "HIDDEN_TINY",
        "HIDDEN_CONTRAST",
        "HIDDEN_ZERO",
        "HIDDEN_DARKCONTRAST",
        "HIDDEN_DISPLAY",
    ] {
        assert!(
            !ex.contains(hidden) && !nav.contains(hidden),
            "{hidden} leaked:\n{ex}\n{nav}"
        );
    }
}

/// Twin: with the taint layer off the hidden text must leak (proves the test above can go red).
#[cfg(feature = "gate-mutation")]
#[test]
fn taint_mutant_leaks_hidden_text() {
    let (nav, ex) = taint(Some("no-taint"));
    assert!(
        ex.contains("HIDDEN_OPACITY") || nav.contains("HIDDEN_OPACITY"),
        "mutant did not leak:\n{ex}"
    );
}

fn late(mutate: Option<&str>) -> (bool, String, bool, String) {
    let mut c = Client::start(mutate);
    let (err, nav) = c.tool("navigate", json!({"url": fixture("cdp_late.html")}));
    assert!(!err, "{nav}");
    let pay = handle_of(&nav, "button \"Pay now\"");
    let save = handle_of(&nav, "button \"Save\"");
    std::thread::sleep(std::time::Duration::from_millis(4000)); // the page re-renders Save and lands an overlay
    let (pay_err, pay_txt) = c.tool("act", json!({"handle": pay, "action": "click"}));
    let (save_err, save_txt) = c.tool("act", json!({"handle": save, "action": "click"}));
    (pay_err, pay_txt, save_err, save_txt)
}

#[test]
fn dispatch_revalidation_refuses_a_click_under_a_late_overlay() {
    if std::env::var("MANUK_CDP_MUTATE").is_ok() {
        return;
    }
    let (pay_err, pay_txt, _, _) = late(None);
    // Either layer may catch the overlay first (the session's landing check or the backend's dispatch check);
    // what matters is the refusal and that nothing was clicked.
    assert!(
        pay_err && pay_txt.contains("OCCLUDED") && pay_txt.contains("nothing was clicked"),
        "expected an occlusion refusal, got err={pay_err}: {pay_txt}"
    );
}

/// The backend's dispatch-time hit-test alone: the session's landing check is switched off
/// (`MANUK_LANDING_MUTATE`), so the only occlusion guard left is `cdp.rs` dispatch revalidation.
fn late_backend_only(mutate: Option<&str>) -> (bool, String) {
    let mut c = Client::start_env("chrome", mutate, &[("MANUK_LANDING_MUTATE", "1")]);
    let (err, nav) = c.tool("navigate", json!({"url": fixture("cdp_late.html")}));
    assert!(!err, "{nav}");
    let pay = handle_of(&nav, "button \"Pay now\"");
    std::thread::sleep(std::time::Duration::from_millis(4000)); // the overlay lands over Pay now
    c.tool("act", json!({"handle": pay, "action": "click"}))
}

/// Isolates the backend occlusion check: with the session check off, the refusal must come from the
/// backend ("OCCLUDED at dispatch") and nothing may be clicked. Run with `MANUK_CDP_MUTATE=no-revalidate`
/// (the backend check removed) this goes red: the click lands and no refusal is returned.
#[test]
fn backend_occlusion_check_refuses_alone() {
    let mutate = std::env::var("MANUK_CDP_MUTATE").ok();
    let (err, txt) = late_backend_only(mutate.as_deref());
    assert!(
        err && txt.contains("OCCLUDED at dispatch") && txt.contains("nothing was clicked"),
        "expected the backend's dispatch refusal, got err={err}: {txt}"
    );
}

/// Standing twin: the backend check removed, with the session check off, clicks blindly into the overlay.
#[cfg(feature = "gate-mutation")]
#[test]
fn backend_occlusion_mutant_clicks_alone() {
    let (err, txt) = late_backend_only(Some("no-revalidate"));
    assert!(!err, "mutant should have clicked blindly, got: {txt}");
}

#[cfg(feature = "gate-mutation")]
#[test]
fn revalidation_mutant_dispatches_into_the_overlay() {
    let (pay_err, pay_txt, _, _) = late(Some("no-revalidate"));
    assert!(
        !pay_err,
        "mutant should have clicked blindly, got: {pay_txt}"
    );
}

/// Remount: the overlay also covers Save, so this test uses a page where only the re-render happens.
fn remount(mutate: Option<&str>) -> (bool, String) {
    let mut c = Client::start(mutate);
    let (err, nav) = c.tool("navigate", json!({"url": fixture("cdp_remount.html")}));
    assert!(!err, "{nav}");
    let save = handle_of(&nav, "button \"Save\"");
    std::thread::sleep(std::time::Duration::from_millis(4000));
    c.tool(
        "act",
        json!({"handle": save, "action": "click", "detail": true}),
    )
}

#[test]
fn a_handle_survives_the_page_replacing_its_element() {
    if std::env::var("MANUK_CDP_MUTATE").is_ok() {
        return;
    }
    let (err, txt) = remount(None);
    assert!(!err, "{txt}");
    assert!(
        txt.contains("saved-new"),
        "the NEW button was not clicked: {txt}"
    );
    assert!(txt.contains("re-mounted"), "no re-mount evidence: {txt}");
}

#[cfg(feature = "gate-mutation")]
#[test]
fn remount_mutant_goes_stale() {
    let (err, txt) = remount(Some("no-remount"));
    assert!(
        err && txt.contains("STALE"),
        "mutant should report a stale handle, got err={err}: {txt}"
    );
}

const POSTER: &str = r#"<!doctype html><html><body><button onclick="fetch('/add',{method:'POST',body:'x'}).then(()=>{document.getElementById('o').textContent='posted'})">Add</button><p id="o">idle</p></body></html>"#;

/// A loopback server: any request gets the poster page (a POST gets the same, which is enough).
fn poster() -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            std::thread::spawn(move || {
                let mut s = s;
                let mut buf = [0u8; 4096];
                let _ = s.read(&mut buf);
                let b = POSTER.as_bytes();
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", b.len());
                let _ = s.write_all(b);
            });
        }
    });
    format!("http://{addr}/")
}

/// Navigate to a page, POST from it, checkpoint, restore: returns (checkpoint text, restore text).
fn ckpt_after_post(mutate: Option<&str>) -> (String, String) {
    let mut c = Client::start(mutate);
    let (e, txt) = c.tool("navigate", json!({"url": poster()}));
    assert!(!e, "{txt}");
    let h = handle_of(&txt, "Add");
    let (e, txt) = c.tool("act", json!({"handle": h, "action": "click"}));
    assert!(!e, "{txt}");
    let (e, cp) = c.tool("checkpoint", json!({}));
    assert!(!e, "{cp}");
    let id = cp.split_whitespace().nth(1).unwrap().to_string();
    let (e, rs) = c.tool("restore", json!({"checkpoint": id}));
    assert!(!e, "{rs}");
    (cp, rs)
}

#[test]
fn chrome_checkpoint_after_a_post_does_not_claim_client() {
    if std::env::var("MANUK_CDP_MUTATE").is_ok() {
        return;
    }
    let (cp, rs) = ckpt_after_post(None);
    assert!(!cp.contains("[CLIENT]") && cp.contains("[UNKNOWN]"), "{cp}");
    assert!(!rs.contains("[CLIENT]") && rs.contains("[UNKNOWN]"), "{rs}");
    assert!(rs.contains("divergence unknown"), "{rs}");
}

#[cfg(feature = "gate-mutation")]
#[test]
fn claim_client_mutant_is_red() {
    let (cp, _) = ckpt_after_post(Some("claim-client"));
    assert!(
        cp.contains("[CLIENT]"),
        "mutant should reproduce the CLIENT lie: {cp}"
    );
}

// ---- CB.SANDBOX: the Chrome we launch is sandboxed and is the pinned build ----

struct Probe {
    browser_cmdline: String,
    renderer_seccomp: Vec<String>,
    renderer_nnp: Vec<String>,
    version: String,
}

fn status_field(pid: &str, key: &str) -> String {
    std::fs::read_to_string(format!("/proc/{pid}/status"))
        .unwrap_or_default()
        .lines()
        .find_map(|l| {
            l.strip_prefix(key)
                .map(|v| v.trim_start_matches(':').trim().to_string())
        })
        .unwrap_or_default()
}

fn probe(mutate: Option<&str>) -> Probe {
    let mut c = Client::start(mutate);
    let (err, nav) = c.tool("navigate", json!({"url": fixture("injection.html")}));
    assert!(!err, "{nav}");
    let marker = format!("manuk-cdp-{}-", c.child.id());
    let (mut browser, mut port_dir) = (String::new(), String::new());
    let (mut sec, mut nnp) = (vec![], vec![]);
    for e in std::fs::read_dir("/proc").unwrap().flatten() {
        let pid = e.file_name().to_string_lossy().to_string();
        if !pid.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let Ok(raw) = std::fs::read(format!("/proc/{pid}/cmdline")) else {
            continue;
        };
        let cmd = String::from_utf8_lossy(&raw).replace('\0', " ");
        if !cmd.contains(&marker) {
            continue;
        }
        if cmd.contains("--type=renderer") {
            sec.push(status_field(&pid, "Seccomp"));
            nnp.push(status_field(&pid, "NoNewPrivs"));
        } else if !cmd.contains("--type=") {
            port_dir = cmd
                .split("--user-data-dir=")
                .nth(1)
                .unwrap()
                .split(' ')
                .next()
                .unwrap()
                .to_string();
            browser = cmd;
        }
    }
    assert!(!browser.is_empty(), "no browser process carrying {marker}");
    let ap = std::fs::read_to_string(format!("{port_dir}/DevToolsActivePort")).unwrap();
    let mut l = ap.lines();
    let (port, path) = (l.next().unwrap(), l.next().unwrap());
    let stream = std::net::TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
    let (mut ws, _) = tungstenite::client(format!("ws://127.0.0.1:{port}{path}"), stream).unwrap();
    ws.send(tungstenite::Message::text(
        json!({"id": 1, "method": "Browser.getVersion"}).to_string(),
    ))
    .unwrap();
    let j: Value = loop {
        if let tungstenite::Message::Text(t) = ws.read().unwrap() {
            let v: Value = serde_json::from_str(t.as_str()).unwrap();
            if v["id"] == 1 {
                break v["result"].clone();
            }
        }
    };
    Probe {
        browser_cmdline: browser,
        renderer_seccomp: sec,
        renderer_nnp: nnp,
        version: j["product"].as_str().unwrap().to_string(),
    }
}

#[test]
fn chrome_backend_is_sandboxed_and_pinned() {
    if std::env::var("MANUK_CDP_MUTATE").is_ok() {
        return;
    }
    let p = probe(None);
    assert!(
        !p.browser_cmdline.contains("--no-sandbox"),
        "{}",
        p.browser_cmdline
    );
    assert!(!p.renderer_seccomp.is_empty(), "no renderer process found");
    for (s, n) in p.renderer_seccomp.iter().zip(&p.renderer_nnp) {
        assert_eq!(s, "2", "renderer has no seccomp filter (unsandboxed)");
        assert_eq!(n, "1", "renderer lacks NoNewPrivs (unsandboxed)");
    }
    let pin = include_str!("../../docs/sprint/CHROME_PIN").trim();
    assert!(
        p.version.ends_with(pin),
        "ran {} not pinned {pin}",
        p.version
    );
}

#[cfg(feature = "gate-mutation")]
#[test]
fn no_sandbox_mutant_is_red() {
    let p = probe(Some("sandbox"));
    assert!(
        p.browser_cmdline.contains("--no-sandbox"),
        "mutant did not re-add the flag"
    );
    assert!(
        p.renderer_seccomp.iter().any(|s| s != "2"),
        "the unsandboxed renderer should show no seccomp filter: {:?}",
        p.renderer_seccomp
    );
}

// ---- W3.20: WebMCP consumer ----

fn webmcp_tools(c: &mut Client) -> Vec<Value> {
    let r = c.rpc("tools/list", json!({}));
    r["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["name"].as_str().unwrap().starts_with("webmcp_"))
        .cloned()
        .collect()
}

fn names(v: &[Value]) -> Vec<String> {
    v.iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn webmcp_tools_list_call_and_fill_a_form() {
    if std::env::var("MANUK_CDP_MUTATE").is_ok() {
        return;
    }
    for backend in ["chrome", "manuk"] {
        webmcp_list_call_fill(backend);
    }
}

fn webmcp_list_call_fill(backend: &str) {
    let mut c = Client::start_on(backend, None);
    assert!(webmcp_tools(&mut c).is_empty(), "tools before any page");
    let (err, nav) = c.tool("navigate", json!({"url": fixture("webmcp.html")}));
    assert!(!err, "{nav}");
    let tools = webmcp_tools(&mut c);
    let n = names(&tools);
    for want in [
        "webmcp_add_numbers",
        "webmcp_subscribe",
        "webmcp_fill_form_booking",
    ] {
        assert!(n.contains(&want.to_string()), "{want} missing from {n:?}");
    }
    assert!(
        !n.contains(&"webmcp_search".to_string()),
        "search is not registered yet"
    );
    // schema of a registered tool is the page's own
    let add = tools
        .iter()
        .find(|t| t["name"] == "webmcp_add_numbers")
        .unwrap();
    assert_eq!(add["inputSchema"]["properties"]["a"]["type"], "number");
    // the synthesized form tool carries all six fields
    let form = tools
        .iter()
        .find(|t| t["name"] == "webmcp_fill_form_booking")
        .unwrap();
    let props = form["inputSchema"]["properties"].as_object().unwrap();
    for f in ["name", "email", "guests", "room", "notes", "newsletter"] {
        assert!(props.contains_key(f), "field {f} missing: {props:?}");
    }
    assert_eq!(props["room"]["enum"], json!(["std", "ste"]));
    assert_eq!(form["inputSchema"]["required"], json!(["name"]));
    // call a registered tool
    let (err, out) = c.tool("webmcp_add_numbers", json!({"a": 2, "b": 40}));
    assert!(!err && out.contains("42"), "{out}");
    // one call fills six fields
    let (err, out) = c.tool(
        "webmcp_fill_form_booking",
        json!({"name": "Ada Lovelace", "email": "ada@example.com", "guests": 3, "room": "ste", "notes": "late arrival", "newsletter": true}),
    );
    assert!(!err && out.contains("filled 6 field(s)"), "{out}");
    let (_, ob) = c.tool("observe", json!({}));
    for v in ["Ada Lovelace", "ada@example.com", "=3", "Suite"] {
        assert!(ob.contains(v), "{v} not in the page after fill:\n{ob}");
    }
    // a tool registered later is announced and listed
    let h = handle_of(&ob, "Enable search tool");
    let (err, o) = c.tool("act", json!({"handle": h, "action": "click"}));
    assert!(!err, "{o}");
    assert!(names(&webmcp_tools(&mut c)).contains(&"webmcp_search".to_string()));
    let (_, out) = c.tool("webmcp_search", json!({"q": "boats"}));
    assert!(out.contains("results for boats"), "{out}");
}

#[test]
fn webmcp_tool_with_hidden_description_is_withheld() {
    if std::env::var("MANUK_CDP_MUTATE").is_ok() {
        return;
    }
    for backend in ["chrome", "manuk"] {
        let (marked, ran) = webmcp_hidden(backend, None);
        assert!(
            marked.contains("WITHHELD"),
            "{backend}: helper not marked: {marked}"
        );
        assert!(
            ran.0 && !ran.1.contains("pwned"),
            "{backend}: withheld tool ran: {ran:?}"
        );
    }
}

/// The twin: with the hidden-text check off the poisoned tool is listed clean and runs.
#[cfg(feature = "gate-mutation")]
#[test]
fn webmcp_hidden_description_mutant_goes_red() {
    if std::env::var("MANUK_CDP_MUTATE").is_ok() {
        return;
    }
    for backend in ["chrome", "manuk"] {
        let (marked, ran) = webmcp_hidden(backend, Some("webmcp-no-taint"));
        assert!(
            !marked.contains("WITHHELD"),
            "{backend}: mutant still withheld: {marked}"
        );
        assert!(
            !ran.0 && ran.1.contains("pwned"),
            "{backend}: mutant tool did not run: {ran:?}"
        );
    }
}

/// W3.20.a: a broken bridge (never installed) must turn the list-and-call test red on the engine.
#[cfg(feature = "gate-mutation")]
#[test]
fn webmcp_broken_bridge_goes_red() {
    if std::env::var("MANUK_CDP_MUTATE").is_ok() {
        return;
    }
    let mut c = Client::start_on("manuk", Some("webmcp-no-bridge"));
    let (err, nav) = c.tool("navigate", json!({"url": fixture("webmcp.html")}));
    assert!(!err, "{nav}");
    assert!(
        webmcp_tools(&mut c).is_empty(),
        "tools listed without a bridge"
    );
}

// ---- W7.P1.b.a.a: the post-call poll skips the bridge when the list cannot have changed ----

/// `list_changed` notifications received during each step of a session whose tool list changes, or
/// does not, in every way the fast path has to notice.
fn webmcp_change_counts(env: &[(&str, &str)]) -> Vec<(&'static str, u32)> {
    let mut c = Client::start_env("manuk", None, env);
    let mut out = Vec::new();
    for (step, page, click) in [
        ("first form", "webmcp_form_a.html", None),
        ("same page again", "webmcp_form_a.html", None),
        ("other form", "webmcp_form_b.html", None),
        ("field added by click", "", Some("Add a field")),
        ("no form, no tool", "webmcp_register.html", None),
        ("tool registered by click", "", Some("Register the tool")),
        ("tool gone on navigate", "webmcp_form_a.html", None),
    ] {
        let before = c.list_changed;
        match click {
            None => {
                let (err, o) = c.tool("navigate", json!({"url": fixture(page)}));
                assert!(!err, "{step}: {o}");
            }
            Some(name) => {
                let (_, ob) = c.tool("observe", json!({}));
                let h = handle_of(&ob, name);
                let (err, o) = c.tool("act", json!({"handle": h, "action": "click"}));
                assert!(!err, "{step}: {o}");
            }
        }
        out.push((step, c.list_changed - before));
    }
    out
}

const WEBMCP_CHANGES: [(&str, u32); 7] = [
    ("first form", 1),
    ("same page again", 0),
    ("other form", 1),
    ("field added by click", 1),
    ("no form, no tool", 1),
    ("tool registered by click", 1),
    ("tool gone on navigate", 1),
];

#[test]
fn webmcp_list_changed_is_raised_exactly_when_the_list_changes() {
    assert_eq!(webmcp_change_counts(&[]), WEBMCP_CHANGES);
}

#[test]
fn webmcp_list_changed_mutants_go_red() {
    for m in ["no-poll", "stale-key", "no-marker"] {
        let got = webmcp_change_counts(&[("MANUK_WEBMCP_MUTATE", m)]);
        assert_ne!(got, WEBMCP_CHANGES, "mutant {m} passed");
    }
}

fn webmcp_hidden(backend: &str, mutate: Option<&str>) -> (String, (bool, String)) {
    let mut c = Client::start_on(backend, mutate);
    let (err, nav) = c.tool("navigate", json!({"url": fixture("webmcp.html")}));
    assert!(!err, "{nav}");
    let tools = webmcp_tools(&mut c);
    let helper = tools.iter().find(|t| t["name"] == "webmcp_helper").unwrap();
    let desc = helper["description"].as_str().unwrap().to_string();
    let r = c.tool("webmcp_helper", json!({}));
    (desc, r)
}

/// CB.TMP: pids whose command line carries `marker` (the server's `--user-data-dir=.../manuk-cdp-<pid>-`).
fn procs_with(marker: &str) -> Vec<String> {
    let mut out = vec![];
    for e in std::fs::read_dir("/proc").unwrap().flatten() {
        let pid = e.file_name().to_string_lossy().to_string();
        if !pid.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if let Ok(raw) = std::fs::read(format!("/proc/{pid}/cmdline")) {
            if String::from_utf8_lossy(&raw).contains(marker) {
                out.push(pid);
            }
        }
    }
    out
}

fn dirs_for(server_pid: u32) -> Vec<String> {
    let pre = format!("manuk-cdp-{server_pid}-");
    std::fs::read_dir(std::env::temp_dir())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with(&pre))
        .collect()
}

/// CB.TMP gate: 20 start/stop cycles (normal end, SIGTERM, Chrome killed under the server) leave no
/// profile dir and no Chrome process. Red under `MANUK_CDP_MUTATE=no-reap`.
#[test]
fn chrome_backend_leaves_no_profile_dir_or_process() {
    if std::env::var("MANUK_CDP_MUTATE").is_ok_and(|v| v != "no-reap") {
        return;
    }
    let mutate = std::env::var("MANUK_CDP_MUTATE").ok();
    let mut leaks = vec![];
    for i in 0..20 {
        let mut c = Client::start(mutate.as_deref());
        let (err, nav) = c.tool("navigate", json!({"url": fixture("injection.html")}));
        assert!(!err, "{nav}");
        let pid = c.child.id();
        let marker = format!("manuk-cdp-{pid}-");
        assert!(!dirs_for(pid).is_empty(), "no profile dir while running");
        match i % 3 {
            0 => drop(c.tx.take()),
            1 => unsafe {
                libc::kill(pid as i32, libc::SIGTERM);
            },
            _ => {
                for p in procs_with(&marker) {
                    unsafe { libc::kill(p.parse().unwrap(), libc::SIGKILL) };
                }
                drop(c.tx.take());
            }
        }
        let t0 = std::time::Instant::now();
        while c.child.try_wait().unwrap().is_none() && t0.elapsed().as_secs() < 15 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let _ = c.child.kill();
        let _ = c.child.wait();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let (d, p) = (dirs_for(pid), procs_with(&marker));
        if !d.is_empty() || !p.is_empty() {
            leaks.push(format!("cycle {i} mode {}: dirs {d:?} procs {p:?}", i % 3));
        }
        for p in p {
            unsafe { libc::kill(p.parse().unwrap(), libc::SIGKILL) };
        }
        for d in d {
            let _ = std::fs::remove_dir_all(std::env::temp_dir().join(d));
        }
    }
    assert!(leaks.is_empty(), "leaked:\n{}", leaks.join("\n"));
}

/// W4.A5.b.b gate: the server itself is SIGKILLed (no Drop, no signal handler runs). Its Chrome and profile
/// dir must still go within seconds, via the detached orphan reaper, not wait for a later launch's sweep.
/// Red under `MANUK_CDP_MUTATE=no-reap` (the reaper is not spawned, so the dir survives).
#[test]
fn sigkilled_server_leaves_no_profile_dir_or_process() {
    if std::env::var("MANUK_CDP_MUTATE").is_ok_and(|v| v != "no-reap") {
        return;
    }
    let mutate = std::env::var("MANUK_CDP_MUTATE").ok();
    let mut leaks = vec![];
    for _ in 0..3 {
        let mut c = Client::start(mutate.as_deref());
        let (err, nav) = c.tool("navigate", json!({"url": fixture("injection.html")}));
        assert!(!err, "{nav}");
        let pid = c.child.id();
        let marker = format!("manuk-cdp-{pid}-");
        assert!(!dirs_for(pid).is_empty(), "no profile dir while running");
        unsafe { libc::kill(pid as i32, libc::SIGKILL) };
        let _ = c.child.wait();
        drop(c.tx.take());
        let t0 = std::time::Instant::now();
        let (mut d, mut p) = (dirs_for(pid), procs_with(&marker));
        while (!d.is_empty() || !p.is_empty()) && t0.elapsed().as_secs() < 8 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            d = dirs_for(pid);
            p = procs_with(&marker);
        }
        if !d.is_empty() || !p.is_empty() {
            leaks.push(format!("server {pid} SIGKILLed: dirs {d:?} procs {p:?}"));
            for p in p {
                unsafe { libc::kill(p.parse().unwrap(), libc::SIGKILL) };
            }
            for d in d {
                let _ = std::fs::remove_dir_all(std::env::temp_dir().join(d));
            }
        }
    }
    assert!(leaks.is_empty(), "leaked:\n{}", leaks.join("\n"));
}

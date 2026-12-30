//! The MCP stdio server: our own minimal JSON-RPC 2.0 loop (initialize, ping, tools/list, tools/call,
//! notifications; FL.D1.3 replaced rmcp). The engine's page state is not `Send`, so the session lives on
//! one dedicated thread with its own runtime; the (Send + Sync) handler forwards each call over a channel.

use std::sync::Arc;

use anyhow::Result;
use manuk_agent::AgentBrowser;
use serde_json::{json, Map, Value};
use std::time::Instant;
use tokio::sync::{mpsc, oneshot};

use crate::hub::Hub;
use crate::session::Output;
use crate::Backend;

/// `_meta` of a tool (`anthropic/alwaysLoad`, `manuk/webmcpSource`).
#[derive(Clone, Debug)]
pub struct Meta(pub Map<String, Value>);

/// MCP tool annotations; unset hints are omitted from the wire.
#[derive(Clone, Debug, Default)]
pub struct Annotations {
    pub read_only_hint: Option<bool>,
    pub destructive_hint: Option<bool>,
    pub open_world_hint: Option<bool>,
}

/// One entry of `tools/list`.
#[derive(Clone, Debug)]
pub struct Tool {
    pub name: String,
    pub description: Option<String>,
    pub input_schema: Arc<Map<String, Value>>,
    pub annotations: Option<Annotations>,
    pub meta: Option<Meta>,
}

impl Tool {
    fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("name".into(), json!(self.name));
        if let Some(d) = &self.description {
            m.insert("description".into(), json!(d));
        }
        m.insert(
            "inputSchema".into(),
            Value::Object((*self.input_schema).clone()),
        );
        if let Some(a) = &self.annotations {
            let mut o = Map::new();
            for (k, v) in [
                ("readOnlyHint", a.read_only_hint),
                ("destructiveHint", a.destructive_hint),
                ("openWorldHint", a.open_world_hint),
            ] {
                if let Some(v) = v {
                    o.insert(k.into(), json!(v));
                }
            }
            m.insert("annotations".into(), Value::Object(o));
        }
        if let Some(meta) = &self.meta {
            m.insert("_meta".into(), Value::Object(meta.0.clone()));
        }
        Value::Object(m)
    }
}

type Reply = Result<Output, String>;
struct Job {
    tool: String,
    args: Map<String, Value>,
    reply: oneshot::Sender<(Reply, Option<Box<Stamps>>)>,
}

/// FL.P1.9.b: contiguous stamps along one job's path (MANUK_PHASE_TIMING only).
struct Stamps {
    /// When the session thread last started waiting for a job.
    waiting: Instant,
    got: Instant,
    /// `Session::call`'s span; a job the hub answered itself has an empty one at `done`.
    call: (Instant, Instant),
    done: Instant,
}

/// The six disjoint stages of one `ask`, in ms; they add up to send -> reply received.
type AskStages = [(&'static str, f64); 6];

fn ask_stages(sent: Instant, s: &Stamps, received: Instant) -> AskStages {
    let ms = |a: Instant, b: Instant| b.saturating_duration_since(a).as_secs_f64() * 1000.0;
    [
        // sent while the session thread was still doing other work (idle GC, spare realm)
        ("queue_busy", ms(sent, s.waiting)),
        ("queue_wake", ms(sent.max(s.waiting), s.got)),
        ("hub_pre", ms(s.got, s.call.0)),
        ("session_call", ms(s.call.0, s.call.1)),
        ("hub_post", ms(s.call.1, s.done)),
        ("reply_wake", ms(s.done, received)),
    ]
}

fn phase_timing() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MANUK_PHASE_TIMING").is_some())
}

/// W4.E4.a.a.b: set in a pool-forked session, whose first navigation otherwise pays the JS runtime's
/// ~9 ms creation (the parent cannot hand one over: the engine is thread-affine). The session thread
/// builds it as soon as it starts, while the agent is still deciding what to open.
pub static EAGER_PREWARM: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// How long the agent must be quiet before the spare realm is built (a model's think time is far longer).
const SPARE_IDLE_MS: u64 = 20;

fn spare_realm_wanted() -> bool {
    std::env::var("MANUK_SPARE_REALM").map_or(true, |v| v != "0")
}

/// The session loop: one `Hub` serving jobs until every sender is dropped. Runs on the calling thread.
fn session_loop<B: Backend + 'static>(
    make: impl Fn() -> B + 'static,
    log_dir: Option<std::path::PathBuf>,
    grants: crate::policy::Grants,
    mut rx: mpsc::UnboundedReceiver<Job>,
) {
    let mut rtb = tokio::runtime::Builder::new_current_thread();
    rtb.enable_all();
    if let Some(h) = manuk_net::phase_unpark_hook() {
        rtb.on_thread_unpark(h);
    }
    if let Some(h) = manuk_net::phase_park_hook() {
        rtb.on_thread_park(h);
    }
    let rt = rtb.build().expect("session runtime");
    if EAGER_PREWARM.load(std::sync::atomic::Ordering::Relaxed) {
        manuk_js::prewarm();
    }
    rt.block_on(manuk_net::RootProbe(async move {
        let mut s = Hub::new(make, log_dir).with_grants(grants);
        // FL.P1.1.b: once the agent has been quiet for SPARE_IDLE_MS, build the next document's JS realm so the
        // next navigate adopts it instead of paying the ~9 ms build. MANUK_SPARE_REALM=0 turns it off.
        let mut spare_on = spare_realm_wanted();
        loop {
            // FL.P1.3.a: the agent has been quiet: collect the last navigation's dropped realm and trim the heap.
            let gc_due = manuk_js::gc_pending();
            let waiting = phase_timing().then(Instant::now);
            let job = if gc_due
                || (spare_on && manuk_js::spare_hint() && !manuk_js::spare_realm_ready())
            {
                match tokio::time::timeout(
                    std::time::Duration::from_millis(SPARE_IDLE_MS),
                    rx.recv(),
                )
                .await
                {
                    Ok(j) => j,
                    Err(_) => {
                        if manuk_agent::run_idle_gc() {
                            continue;
                        }
                        if !spare_on || !manuk_js::spare_hint() || manuk_js::spare_realm_ready() {
                            continue;
                        }
                        if !manuk_js::build_spare_realm() {
                            spare_on = false; // off, or this engine builds none: stop asking
                        }
                        continue;
                    }
                }
            } else {
                rx.recv().await
            };
            let Some(job) = job else { break };
            let got = waiting.map(|w| (w, Instant::now()));
            crate::hub::take_run_span();
            let r = s
                .call(&job.tool, &job.args)
                .await
                .map_err(|e| format!("{e:#}"));
            let stamps = got.map(|(waiting, got)| {
                let span = crate::hub::take_run_span();
                let done = Instant::now();
                Box::new(Stamps {
                    waiting,
                    got,
                    call: span.unwrap_or((done, done)),
                    done,
                })
            });
            let _ = job.reply.send((r, stamps));
        }
    }));
}

/// Spawn the session thread around any backend built *on that thread* (it need not be `Send`).
pub fn spawn_session<B: Backend + 'static>(
    make: impl Fn() -> B + Send + 'static,
    log_dir: Option<std::path::PathBuf>,
    grants: crate::policy::Grants,
) -> mpsc::UnboundedSender<Job> {
    let (tx, rx) = mpsc::unbounded_channel::<Job>();
    std::thread::Builder::new()
        .name("manuk-session".into())
        // The engine recurses deeply on real pages.
        .stack_size(256 * 1024 * 1024)
        .spawn(move || session_loop(make, log_dir, grants, rx))
        .expect("spawn session thread");
    tx
}

#[derive(Clone)]
pub struct ManukMcp {
    tx: mpsc::UnboundedSender<Job>,
    tools: Arc<Vec<Tool>>,
    /// W3.20: hash of the page's WebMCP tool list as last announced, for `list_changed`.
    webmcp_sig: Arc<std::sync::atomic::AtomicU64>,
}

/// One WebMCP tool the page offers, as an MCP tool `webmcp_<name>`. A withheld one stays listed, marked, and
/// refuses to run.
pub fn webmcp_tool(t: &Value) -> Option<Tool> {
    let name = t["name"].as_str()?;
    let mut desc = t["description"].as_str().unwrap_or("").to_string();
    if let Some(why) = t["withheld"].as_str() {
        desc = format!("⚠ WITHHELD (not runnable): {why}");
    }
    let schema = match &t["inputSchema"] {
        Value::Object(m) => m.clone(),
        _ => schema(json!({}), &[]),
    };
    let mut tool = Tool {
        name: format!("webmcp_{name}"),
        description: Some(desc),
        input_schema: Arc::new(schema),
        annotations: Some(Annotations {
            read_only_hint: Some(t["annotations"]["readOnlyHint"] == json!(true)),
            ..Default::default()
        }),
        meta: None,
    };
    // Provenance label (declarative | registerTool | synthesized), set by the bridge, never by page text.
    if let Some(src) = t["source"].as_str() {
        let mut m = Map::new();
        m.insert("manuk/webmcpSource".into(), json!(src));
        tool.meta = Some(Meta(m));
    }
    Some(tool)
}

fn schema(props: Value, required: &[&str]) -> Map<String, Value> {
    let Value::Object(m) = json!({"type": "object", "properties": props, "required": required})
    else {
        unreachable!()
    };
    m
}

pub fn tools() -> Vec<Tool> {
    let t = |n: &'static str, d: &'static str, mut s: Map<String, Value>| {
        if let Some(Value::Object(p)) = s.get_mut("properties") {
            if matches!(n, "act" | "type" | "fill_form") {
                p.insert(
                    "detail".into(),
                    json!({"type": "boolean", "description": "full effect diff"}),
                );
            }
            if matches!(
                n,
                "navigate" | "act" | "type" | "fill_form" | "commit" | "upload"
            ) {
                p.insert(
                    "confirm".into(),
                    json!({"type": "boolean", "description": "approved CONFIRM REQUIRED"}),
                );
            }
            p.insert(
                "page".into(),
                json!({"type": "string", "description": "page id or new"}),
            );
        }
        let (ro, destructive) = crate::policy::annotations(n);
        let ann = Annotations {
            read_only_hint: Some(ro),
            destructive_hint: Some(destructive),
            open_world_hint: Some(matches!(
                n,
                "navigate" | "act" | "type" | "commit" | "fill_form"
            )),
        };
        let mut tool = Tool {
            name: n.to_string(),
            description: Some(d.to_string()),
            input_schema: Arc::new(s),
            annotations: Some(ann),
            meta: None,
        };
        // R-B1/W5.T3: the six core tools load upfront (Claude Code otherwise defers every MCP tool behind a ToolSearch turn).
        if matches!(
            n,
            "navigate" | "observe" | "act" | "fill_form" | "extract" | "type" | "evaluate"
        ) {
            let Value::Object(m) = json!({"anthropic/alwaysLoad": true}) else {
                unreachable!()
            };
            tool.meta = Some(Meta(m));
        }
        tool
    };
    vec![
        t("navigate", "Load a URL; one line per node: `[hN] role \"name\" [state]`. `query` keeps matching passages. E.g. navigate(url=\"https://a.com\", query=\"shipping cost\")", schema(json!({"url": {"type": "string"}, "query": {"type": "string"}}), &["url"])),
        t("observe", "Re-read the page; mode: full (default), diff (changes only), viewport, interactive, content (text). E.g. observe(mode=\"diff\")", schema(json!({"mode": {"type": "string", "enum": ["full", "diff", "viewport", "interactive", "content"]}, "budget_tokens": {"type": "integer"}, "include_hidden": {"type": "boolean", "description": "include invisible text"}}), &[])),
        t("act", "Click, check, select, focus or hover a handle, or run `steps` in one call (stops at first failure). E.g. act(handle=\"h5\", action=\"click\")", schema(json!({"handle": {"type": "string"}, "at": {"type": "object", "description": "click px {x,y}"}, "force": {"type": "boolean"}, "action": {"type": "string", "enum": ["click", "check", "select", "focus", "hover", "dismiss"]}, "value": {"type": "string", "description": "option; false unchecks"}, "steps": {"type": "array", "description": "instead of handle: [{\"tool\":\"type\",\"handle\":\"h3\",\"text\":\"x\"}]", "items": {"type": "object"}}}), &[])),
        t("evaluate", "Read-only JS in the page; returns its value.", schema(json!({"expression": {"type": "string"}}), &["expression"])),
        t("fill_form", "Fill several fields, optionally submit, in one call. E.g. fill_form(fields=[{\"handle\":\"h3\",\"value\":\"A\"}], submit=\"h9\")", schema(json!({"fields": {"type": "array", "items": {"type": "object", "properties": {"handle": {"type": "string"}, "value": {}, "action": {"type": "string", "enum": ["type", "check", "select"]}}, "required": ["handle", "value"]}}, "submit": {"type": "string", "description": "handle clicked last"}}), &["fields"])),
        t("back", "Go back one history entry.", schema(json!({}), &[])),
        t("wait_for", "Wait for `text` or `handle` (`timeout` s, default 10).", schema(json!({"text": {"type": "string"}, "handle": {"type": "string"}, "timeout": {"type": "number"}}), &[])),
        t("type", "Type text into a field handle, replacing its value; submit=true submits the form. `secret` = operator-held credential name, instead of `text`. E.g. type(handle=\"h3\", text=\"hi\", submit=true)", schema(json!({"handle": {"type": "string"}, "text": {"type": "string"}, "secret": {"type": "string"}, "submit": {"type": "boolean"}}), &["handle"])),
        t("key", "Press a key or chord (Enter, Tab, Control+a) on the focused element or `handle`.", schema(json!({"key": {"type": "string"}, "handle": {"type": "string"}}), &["key"])),
        t("upload", "Attach local file(s) (`path` or `paths`) to a file-input handle.", schema(json!({"handle": {"type": "string"}, "path": {"type": "string"}, "paths": {"type": "array", "items": {"type": "string"}}}), &["handle"])),
        t("drag", "Drag handle `from` onto handle `to`.", schema(json!({"from": {"type": "string"}, "to": {"type": "string"}}), &["from", "to"])),
        t("dialog", "Answer the next alert/confirm/prompt; `text` for a prompt.", schema(json!({"action": {"type": "string", "enum": ["accept", "dismiss"]}, "text": {"type": "string"}}), &["action"])),
        t("tabs", "List (default), switch or close tabs (`index` 1-based).", schema(json!({"action": {"type": "string", "enum": ["list", "switch", "close"]}, "index": {"type": "integer"}}), &[])),
        t("download", "Click `handle`, wait for its download (needs --download-dir).", schema(json!({"handle": {"type": "string"}}), &[])),
        t("scroll", "Scroll to handle `to` or by `dy` px (at most one screen per call); returns new nodes.", schema(json!({"to": {"type": "string"}, "dy": {"type": "number"}}), &[])),
        t("extract", "Read page content: format text (default), markdown or table; `query` keeps top passages; long output pages by offset. E.g. extract(format=\"table\", scope=\"h12\")", schema(json!({"format": {"type": "string", "enum": ["markdown", "text", "table"]}, "scope": {"type": "string"}, "offset": {"type": "integer"}, "query": {"type": "string"}, "include_hidden": {"type": "boolean"}}), &[])),
        t("page_data", "JSON the page itself fetched (same-origin, <=64 KB) with URLs.", schema(json!({}), &[])),
        t("find", "Rank nodes for a query; up to 8 handles.", schema(json!({"query": {"type": "string"}}), &["query"])),
        t("storage_state", "Export (default) or import cookies + localStorage JSON.", schema(json!({"action": {"type": "string", "enum": ["export", "import"]}, "path": {"type": "string"}}), &[])),
        t("handoff", "Ask the human to act (log in, CAPTCHA, card); returns the effect diff after Resume. Needs the GUI shell.", schema(json!({"reason": {"type": "string", "description": "shown to the human"}, "timeout_ms": {"type": "integer"}}), &["reason"])),
        t("recall", "Last stored tree for a site (needs MANUK_PAGE_STORE).", schema(json!({"site": {"type": "string", "description": "host, default current page's"}}), &[])),
        t("checkpoint", "Save this page's position; returns an id.", schema(json!({}), &[])),
        t("restore", "Rewind to a checkpoint in a fresh default page.", schema(json!({"checkpoint": {"type": "string"}}), &["checkpoint"])),
        t("fork", "Like restore, but a new page; the current one stays.", schema(json!({"checkpoint": {"type": "string"}}), &["checkpoint"])),
        t("note", "Task note kept across navigate/restore/fork. No key lists; empty value deletes.", schema(json!({"key": {"type": "string"}, "value": {"type": "string"}}), &[])),
        t("commit", "Show this fork's held POST/PUT/DELETE requests (method, origin, body size); send them with confirm=true.", schema(json!({}), &[])),
        t("screenshot", "PNG of the viewport (opt-in; expensive).", schema(json!({"handle": {"type": "string"}}), &[])),
    ]
}

impl ManukMcp {
    pub fn new(tx: mpsc::UnboundedSender<Job>) -> Self {
        ManukMcp {
            tx,
            tools: Arc::new(tools()),
            webmcp_sig: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        }
    }

    async fn ask(
        &self,
        tool: &str,
        args: Map<String, Value>,
    ) -> Result<(Reply, Option<AskStages>), String> {
        let (reply, rx) = oneshot::channel();
        let sent = phase_timing().then(Instant::now);
        self.tx
            .send(Job {
                tool: tool.to_string(),
                args,
                reply,
            })
            .map_err(|_| "session thread is gone".to_string())?;
        let (r, stamps) = rx
            .await
            .map_err(|_| "session thread dropped the call".to_string())?;
        let stages = sent
            .zip(stamps)
            .map(|(sent, s)| ask_stages(sent, &s, Instant::now()));
        Ok((r, stages))
    }

    /// The page's current WebMCP tools; empty when there is no page or the backend cannot say.
    /// With `poll`, `None` means "unchanged since the last listing" (W7.P1.b.a.a); else always `Some`.
    async fn webmcp(&self, poll: bool) -> (Option<Vec<Value>>, Option<AskStages>) {
        let mut args = Map::new();
        if poll {
            args.insert("poll".into(), json!(true));
        }
        let (reply, stages) = match self.ask("webmcp_list", args).await {
            Ok((r, s)) => (Ok(r), s),
            Err(e) => (Err(e), None),
        };
        let list = Some(match reply {
            Ok(Ok(Output::Text(t))) => {
                // The hub appends a `page:` footer line.
                let body = t.lines().next().unwrap_or("[]");
                if body == crate::session::WEBMCP_UNCHANGED {
                    return (None, stages);
                }
                serde_json::from_str(body).unwrap_or_default()
            }
            _ => Vec::new(),
        });
        (list, stages)
    }
}

static BACKEND_NAME: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();

/// W6.D1.a: which backend this process serves; reported as `serverInfo.title` on `initialize`.
pub fn set_backend_name(n: &'static str) {
    let _ = BACKEND_NAME.set(n);
}

/// Protocol revisions we answer for. A client naming one of these gets it echoed; any other gets the newest.
const SUPPORTED_VERSIONS: [&str; 4] = ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"];

/// A JSON-RPC error: (code, message).
type RpcErr = (i64, String);

/// Where server-initiated messages (notifications) and responses go: one line of JSON on stdout.
#[derive(Clone)]
struct Out(Arc<std::sync::Mutex<Box<dyn std::io::Write + Send>>>);

impl Out {
    fn send(&self, v: &Value) {
        use std::io::Write;
        let mut w = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let _ = writeln!(w, "{v}");
        let _ = w.flush();
    }
}

fn result_text(is_error: bool, content: Vec<Value>) -> Value {
    let mut m = Map::new();
    m.insert("content".into(), Value::Array(content));
    m.insert("isError".into(), json!(is_error));
    Value::Object(m)
}

impl ManukMcp {
    fn initialize(&self, params: &Value) -> Value {
        let asked = params["protocolVersion"].as_str().unwrap_or("");
        let v = SUPPORTED_VERSIONS
            .iter()
            .find(|s| **s == asked)
            .unwrap_or(&SUPPORTED_VERSIONS[SUPPORTED_VERSIONS.len() - 1]);
        json!({
            "protocolVersion": v,
            "capabilities": {"tools": {"listChanged": true}},
            "serverInfo": {
                "name": "manuk-mcp",
                "title": format!("backend={}", BACKEND_NAME.get().unwrap_or(&"engine")),
                "version": env!("CARGO_PKG_VERSION"),
            },
        })
    }

    async fn list_tools(&self) -> Value {
        // W5.L2: manual checkpoint is not in the default set (the hub checkpoints before state changes); still callable.
        let mut tools: Vec<Value> = self
            .tools
            .iter()
            .filter(|t| t.name != "checkpoint")
            .map(Tool::to_json)
            .collect();
        let dynamic = self.webmcp(false).await.0.unwrap_or_default();
        self.webmcp_sig.store(
            crate::hub::fnv(Value::Array(dynamic.clone()).to_string().as_bytes()),
            std::sync::atomic::Ordering::SeqCst,
        );
        tools.extend(dynamic.iter().filter_map(webmcp_tool).map(|t| t.to_json()));
        json!({ "tools": tools })
    }

    async fn call_tool(&self, params: &Value, out: &Out) -> Result<Value, RpcErr> {
        let Some(name) = params["name"].as_str() else {
            return Err((-32602, "tools/call needs a string `name`".into()));
        };
        let args = match &params["arguments"] {
            Value::Object(m) => m.clone(),
            Value::Null => Map::new(),
            _ => return Err((-32602, "`arguments` must be an object".into())),
        };
        let name = name.to_string();
        let (tool, args) = match name.strip_prefix("webmcp_") {
            Some(n) if !self.tools.iter().any(|t| t.name == name) => {
                let mut a = Map::new();
                a.insert("name".into(), json!(n));
                a.insert("arguments".into(), Value::Object(args));
                ("webmcp_call".to_string(), a)
            }
            _ => (name.clone(), args),
        };
        let t_call = Instant::now();
        let (res, ask_stages) = self.ask(&tool, args).await.map_err(|e| (-32603, e))?;
        let ask_ms = t_call.elapsed().as_secs_f64() * 1000.0;
        let mut poll_stages = None;
        // W3.20: a page that registers or drops a tool announces it, so the client re-lists.
        let mutating = !matches!(
            tool.as_str(),
            "observe"
                | "extract"
                | "evaluate"
                | "page_data"
                | "find"
                | "screenshot"
                | "storage_state"
                | "checkpoint"
                | "note"
                | "recall"
        );
        let mutating =
            mutating && !std::env::var("MANUK_WEBMCP_MUTATE").is_ok_and(|v| v == "no-poll");
        if mutating {
            let (listed, stages) = self.webmcp(true).await;
            poll_stages = stages;
            if let Some(tools) = listed {
                let now = crate::hub::fnv(Value::Array(tools).to_string().as_bytes());
                if self
                    .webmcp_sig
                    .swap(now, std::sync::atomic::Ordering::SeqCst)
                    != now
                {
                    out.send(
                        &json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"}),
                    );
                }
            }
        }
        let total_ms = t_call.elapsed().as_secs_f64() * 1000.0;
        // Printed only now, so no stage is billed for another's line. `call_total` stays last.
        for (prefix, stages) in [("ask", ask_stages), ("poll", poll_stages)] {
            for (name, ms) in stages.into_iter().flatten() {
                manuk_agent::phase_log(&format!("{prefix}_{name}"), ms);
            }
        }
        manuk_agent::phase_log("call_ask", ask_ms);
        manuk_agent::phase_log("call_total", total_ms);
        let text = |t: String| json!({"type": "text", "text": t});
        Ok(match res {
            Ok(Output::Text(t)) => result_text(false, vec![text(t)]),
            Ok(Output::Image { png, note }) => {
                use base64::Engine;
                let b64 = base64::engine::general_purpose::STANDARD.encode(png);
                result_text(
                    false,
                    vec![
                        text(note),
                        json!({"type": "image", "data": b64, "mimeType": "image/png"}),
                    ],
                )
            }
            Err(e) => result_text(true, vec![text(e)]),
        })
    }

    /// One request; `None` = a notification (or a client response), which gets no reply.
    async fn handle(&self, msg: &Value, out: &Out) -> Option<Value> {
        let method = msg["method"].as_str()?;
        let id = msg.get("id").filter(|i| !i.is_null())?.clone();
        let params = msg.get("params").unwrap_or(&Value::Null);
        let r: Result<Value, RpcErr> = match method {
            "initialize" => Ok(self.initialize(params)),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(self.list_tools().await),
            "tools/call" => self.call_tool(params, out).await,
            other => Err((-32601, other.to_string())),
        };
        Some(match r {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err((code, message)) => {
                json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
            }
        })
    }
}

/// R3.3.a: the scripted human (test-only), read once at startup, before OS confinement closes the
/// filesystem. Its text is JS run in the live page when the agent calls `handoff`; a first line of
/// `//timeout` makes the human never press Resume. Without the env var there is no surface and
/// `handoff` errors.
static HANDOFF_SCRIPT: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// R3.3.a.a: the connection to a running shell's human surface (`MANUK_HANDOFF_SOCKET=<unix socket>`),
/// opened at startup BEFORE confinement (a later connect() would be a filesystem write). If the shell is
/// not listening, startup fails loudly rather than letting `handoff` pretend. Protocol, one JSON object
/// per line: we send `{"type":"handoff","reason","timeout_ms","url"}`; the shell answers any number of
/// `{"type":"eval","js"}` (the human's input, applied to the page we hold) then `{"type":"resume"}`.
#[cfg(unix)]
static HANDOFF_SOCKET: std::sync::Mutex<Option<std::os::unix::net::UnixStream>> =
    std::sync::Mutex::new(None);

#[cfg(unix)]
struct SocketHuman(std::os::unix::net::UnixStream);

#[cfg(unix)]
#[async_trait::async_trait(?Send)]
impl manuk_agent::HumanSurface for SocketHuman {
    async fn turn(
        &mut self,
        b: &mut AgentBrowser,
        req: &manuk_agent::HandoffRequest,
    ) -> manuk_agent::HumanTurn {
        use std::io::{BufRead, Write};
        let msg = serde_json::json!({"type": "handoff", "reason": req.reason,
            "timeout_ms": req.timeout_ms, "url": b.current_url()});
        if writeln!(self.0, "{msg}").is_err() {
            return manuk_agent::HumanTurn::TimedOut; // shell went away
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(req.timeout_ms);
        let mut rd = std::io::BufReader::new(match self.0.try_clone() {
            Ok(s) => s,
            Err(_) => return manuk_agent::HumanTurn::TimedOut,
        });
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() || self.0.set_read_timeout(Some(left)).is_err() {
                return manuk_agent::HumanTurn::TimedOut;
            }
            let mut line = String::new();
            match rd.read_line(&mut line) {
                Ok(0) | Err(_) => return manuk_agent::HumanTurn::TimedOut,
                Ok(_) => {}
            }
            let v: serde_json::Value = serde_json::from_str(&line).unwrap_or_default();
            match v["type"].as_str() {
                Some("resume") => return manuk_agent::HumanTurn::Resumed,
                Some("eval") => {
                    if let Some(js) = v["js"].as_str() {
                        let _ = b.eval_value(js).await;
                    }
                }
                _ => {}
            }
        }
    }
}

pub fn load_handoff_script() -> Result<()> {
    #[cfg(unix)]
    if let Some(p) = std::env::var_os("MANUK_HANDOFF_SOCKET") {
        let s = std::os::unix::net::UnixStream::connect(&p)
            .map_err(|e| anyhow::anyhow!("MANUK_HANDOFF_SOCKET {p:?}: no shell listening: {e}"))?;
        *HANDOFF_SOCKET.lock().unwrap() = Some(s);
    }
    if let Some(p) = std::env::var_os("MANUK_HANDOFF_SCRIPT") {
        let s = std::fs::read_to_string(&p)
            .map_err(|e| anyhow::anyhow!("MANUK_HANDOFF_SCRIPT {p:?}: {e}"))?;
        let _ = HANDOFF_SCRIPT.set(s);
    }
    Ok(())
}

/// FL.S1.b.a.a: the scripted human's turn, for a backend whose page is not an in-process `AgentBrowser`:
/// `(timed_out, js to run on the page)`; `None` without a `MANUK_HANDOFF_SCRIPT`.
pub(crate) fn scripted_turn() -> Option<(bool, &'static str)> {
    let s = HANDOFF_SCRIPT.get()?;
    Some(match s.strip_prefix("//timeout") {
        Some(rest) => (true, rest),
        None => (false, s.as_str()),
    })
}

/// FL.S1.b.a.a.a: a handle on the shell socket (the human surface), for a backend whose page is not an
/// in-process `AgentBrowser`; `None` when no `MANUK_HANDOFF_SOCKET` is configured.
#[cfg(unix)]
pub(crate) fn socket_human() -> Option<std::os::unix::net::UnixStream> {
    HANDOFF_SOCKET
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|s| s.try_clone().ok())
}

struct ScriptedHuman(String);

#[async_trait::async_trait(?Send)]
impl manuk_agent::HumanSurface for ScriptedHuman {
    async fn turn(
        &mut self,
        b: &mut AgentBrowser,
        _req: &manuk_agent::HandoffRequest,
    ) -> manuk_agent::HumanTurn {
        let (timeout, js) = match self.0.strip_prefix("//timeout") {
            Some(rest) => (true, rest),
            None => (false, self.0.as_str()),
        };
        if !js.trim().is_empty() {
            let _ = b.eval_value(js).await;
        }
        if timeout {
            manuk_agent::HumanTurn::TimedOut
        } else {
            manuk_agent::HumanTurn::Resumed
        }
    }
}

/// The browser a stdio session drives: bridge + (when configured) the scripted human surface.
pub fn new_agent_browser(width: u32, height: u32) -> AgentBrowser {
    let mut b = AgentBrowser::new(width, height);
    if let Some(d) = crate::downloads::granted() {
        manuk_agent::set_download_scratch(d.join(".partial"));
    }
    // W7.A1: an aria-hidden labelled icon (a hover-revealed 'More options') is a control to an agent.
    manuk_a11y::set_expose_labelled_hidden_icons(true);
    // W3.20.a: the WebMCP bridge runs before page script, as on the chrome backend.
    b.set_init_script(crate::cdp::webmcp_bridge());
    if let Some(js) = HANDOFF_SCRIPT.get() {
        b.set_human(Box::new(ScriptedHuman(js.clone())));
    }
    #[cfg(unix)]
    if let Some(s) = HANDOFF_SOCKET
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|s| s.try_clone().ok())
    {
        b.set_human(Box::new(SocketHuman(s)));
    }
    b
}

pub fn run_stdio(width: u32, height: u32, grants: crate::policy::Grants) -> Result<()> {
    let log_dir = std::env::var_os("MANUK_ACTLOG_DIR").map(std::path::PathBuf::from);
    let tx = spawn_session(move || new_agent_browser(width, height), log_dir, grants);
    serve(tx)
}

/// R3.4.a: serve stdio from a browser that was loaded BEFORE this (forked) process existed. SpiderMonkey
/// is thread-affine, so the session runs on the calling thread - the one that loaded the page - and
/// the stdio transport runs on a fresh thread. The first page the hub opens is `browser`; later ones
/// are built fresh.
pub fn run_stdio_preloaded(
    browser: AgentBrowser,
    width: u32,
    height: u32,
    grants: crate::policy::Grants,
) -> Result<()> {
    let log_dir = std::env::var_os("MANUK_ACTLOG_DIR").map(std::path::PathBuf::from);
    let (tx, rx) = mpsc::unbounded_channel::<Job>();
    let transport = std::thread::Builder::new()
        .name("manuk-stdio".into())
        .spawn(move || serve(tx))?;
    let slot = std::cell::RefCell::new(Some(browser));
    session_loop(
        move || {
            slot.borrow_mut()
                .take()
                .unwrap_or_else(|| new_agent_browser(width, height))
        },
        log_dir,
        grants,
        rx,
    );
    transport
        .join()
        .map_err(|_| anyhow::anyhow!("stdio thread panicked"))?
}

/// FL.S1.b.a: the same tool surface with the page in a sandboxed renderer (`MANUK_ISOLATE=1`).
pub fn run_stdio_isolated(width: u32, height: u32, grants: crate::policy::Grants) -> Result<()> {
    let log_dir = std::env::var_os("MANUK_ACTLOG_DIR").map(std::path::PathBuf::from);
    manuk_a11y::set_expose_labelled_hidden_icons(true);
    let tx = spawn_session(
        move || {
            crate::isolated::IsolatedBackend::new(width, height)
                .expect("start the isolated backend (MANUK_ISOLATE=1)")
        },
        log_dir,
        grants,
    );
    serve(tx)
}

/// R4.1: the same tool surface over Chrome (CDP) instead of the in-process engine.
pub fn run_stdio_chrome(width: u32, height: u32, grants: crate::policy::Grants) -> Result<()> {
    set_backend_name("chrome");
    let log_dir = std::env::var_os("MANUK_ACTLOG_DIR").map(std::path::PathBuf::from);
    let tx = spawn_session(
        move || {
            crate::cdp::CdpBackend::launch(width, height).expect("launch Chrome (set MANUK_CHROME)")
        },
        log_dir,
        grants,
    );
    // CB.TMP: the session thread owns the backend and is not joined at exit, so its Drop never runs on
    // a normal end (stdin EOF); reap Chrome and its profile dir here.
    let r = serve(tx);
    crate::cdp::reap_all();
    r
}

/// Serve JSON-RPC over stdin/stdout: one JSON object per line. A blocking thread reads stdin; every
/// request is handled on its own task (a `ping` is answered while a slow `tools/call` runs). Lines that
/// are not JSON are skipped. Returns once stdin is closed and the in-flight requests have answered.
fn serve(tx: mpsc::UnboundedSender<Job>) -> Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let (line_tx, mut line_rx) = mpsc::unbounded_channel::<String>();
    // The stdin reader is a blocking thread; do not wait for it.
    std::thread::Builder::new()
        .name("manuk-stdin".into())
        .spawn(move || {
            use std::io::BufRead;
            for l in std::io::stdin().lock().lines() {
                match l {
                    Ok(l) => {
                        if line_tx.send(l).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        })?;
    let out = Out(Arc::new(std::sync::Mutex::new(Box::new(std::io::stdout()))));
    let svc = ManukMcp::new(tx);
    rt.block_on(async move {
        let mut inflight = tokio::task::JoinSet::new();
        while let Some(line) = line_rx.recv().await {
            let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let (svc, out) = (svc.clone(), out.clone());
            inflight.spawn(async move {
                if let Some(resp) = svc.handle(&msg, &out).await {
                    out.send(&resp);
                }
            });
        }
        while inflight.join_next().await.is_some() {}
    });
    rt.shutdown_background();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::tools;

    /// R-B1 gate: the six core tools carry `_meta["anthropic/alwaysLoad"]`, nothing else does.
    #[test]
    fn core_tools_are_always_loaded() {
        for t in tools() {
            let always = t
                .meta
                .as_ref()
                .and_then(|m| m.0.get("anthropic/alwaysLoad"))
                .and_then(|v| v.as_bool());
            let core = matches!(
                t.name.as_str(),
                "navigate" | "observe" | "act" | "fill_form" | "extract" | "type" | "evaluate"
            );
            assert_eq!(
                always == Some(true),
                core,
                "tool {} alwaysLoad mismatch",
                t.name
            );
        }
    }
}

//! FL.S1.b.a: `MANUK_ISOLATE=1 manuk-mcp`. The same tool surface, with the page in a sandboxed `manuk-renderer`
//! (one per site, via `manuk-isolation`); the policy, the injection shield's pruning, the Action-Guard and the
//! network stay in this process.
//!
//! The broker (`IsolatedAgent`) blocks on the net runtime while it serves a renderer, which tokio forbids inside
//! the session's runtime, so it lives on its own plain thread and this backend sends it closures.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::sync::mpsc;

use anyhow::{anyhow, bail, Result};
use async_trait::async_trait;
use manuk_a11y::{A11yNode, Rect};
use manuk_agent::{LoopBrowser, NodeFacts, Observation};
use manuk_dom::NodeId;
use manuk_isolation::proto::{AgentReply, AgentReq};
use manuk_isolation::{IsolatedAgent, NetFetcher};

use crate::backend::{describe, Backend};

type Job = Box<dyn FnOnce(&mut IsolatedAgent) + Send>;

/// FL.S1.b.a.a gate-only red controls: `MANUK_ISOLATE_MUTATE=storage|tabs|webmcp` drops that feature from the
/// isolated backend, so `isolate_parity.py` must see the transcripts diverge.
fn mutated(what: &str) -> bool {
    std::env::var("MANUK_ISOLATE_MUTATE").is_ok_and(|v| v == what)
}

/// `MANUK_ISOLATE=1`: the page runs in a sandboxed renderer.
pub fn requested() -> bool {
    manuk_isolation::agent_isolate_requested()
}

/// FL.S1.c.a.a: the GUI's human turn for a page held by a renderer (the in-window twin of
/// `manuk_agent::HumanSurface`).
#[async_trait(?Send)]
pub trait TabHuman {
    async fn turn(
        &mut self,
        b: &mut IsolatedBackend,
        reason: &str,
        timeout_ms: u64,
    ) -> manuk_agent::HumanTurn;
}

pub struct IsolatedBackend {
    human: Option<Box<dyn TabHuman>>,
    tx: mpsc::Sender<Job>,
    /// The last observation; cleared by everything that can change the page.
    look: RefCell<Option<Observation>>,
    pid: RefCell<Option<u32>>,
}

impl IsolatedBackend {
    pub fn new(width: u32, height: u32) -> Result<IsolatedBackend> {
        let exe = std::env::current_exe()?.with_file_name("manuk-renderer");
        anyhow::ensure!(
            exe.exists(),
            "MANUK_ISOLATE=1 needs {} (cargo build -p manuk-isolation)",
            exe.display()
        );
        IsolatedBackend::with_exe(exe, width, height)
    }

    /// [`IsolatedBackend::new`] with the renderer binary named by the caller (the GUI can be its own renderer).
    pub fn with_exe(exe: std::path::PathBuf, width: u32, height: u32) -> Result<IsolatedBackend> {
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("manuk-broker".into())
            .stack_size(16 * 1024 * 1024)
            .spawn(move || {
                let mut a = IsolatedAgent::new(exe, Box::new(NetFetcher));
                a.set_viewport(width, height);
                a.renderer_args.push("--mcp");
                // FL.S1.b.a.a: the WebMCP bridge runs before page script in every renderer, as in-process.
                if !mutated("webmcp") {
                    a.init_script = Some(crate::cdp::webmcp_bridge());
                }
                while let Ok(job) = rx.recv() {
                    job(&mut a);
                }
            })?;
        Ok(IsolatedBackend {
            human: None,
            tx,
            look: RefCell::new(None),
            pid: RefCell::new(None),
        })
    }

    pub fn set_human(&mut self, h: Box<dyn TabHuman>) {
        self.human = Some(h);
    }

    /// FL.S1.c.a.a: drive a GUI tab's renderer (see [`IsolatedAgent::adopt_renderer`]).
    pub fn adopt_tab(&mut self, r: manuk_isolation::Renderer, history: Vec<String>) -> Result<()> {
        self.dirty();
        self.run(move |a| a.adopt_renderer(r, history))?
    }

    /// FL.S1.c.a.a: the renderer and its page back: `(renderer, url, title)`; `None` when it was lost.
    pub fn release_tab(&mut self) -> Option<(manuk_isolation::Renderer, String, String)> {
        self.dirty();
        self.run(|a| a.release_renderer()).ok().flatten()
    }

    /// The observation as the agent's prompt renders it (for the take-over / resume effect diff).
    pub fn prompt_observation(
        &self,
        policy: &manuk_agent::observation_policy::ObservationPolicy,
    ) -> Option<String> {
        self.observation().ok().map(|o| o.to_prompt_with(policy))
    }

    /// The agent's page painted read-only, for the window: `(w, h, rgba)`.
    pub fn frame(&self, w: u32, h: u32, top: f32) -> Option<(u32, u32, Vec<u8>)> {
        match self.ask(AgentReq::Frame { w, h, top }) {
            Ok(AgentReply::Pixels { w, h, rgba }) => Some((w, h, rgba)),
            _ => None,
        }
    }

    fn run<R: Send + 'static>(
        &self,
        f: impl FnOnce(&mut IsolatedAgent) -> R + Send + 'static,
    ) -> Result<R> {
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .send(Box::new(move |a| {
                let _ = rtx.send(f(a));
            }))
            .map_err(|_| anyhow!("the broker thread is gone"))?;
        let r = rrx.recv().map_err(|_| anyhow!("the broker thread died"))?;
        Ok(r)
    }

    fn ask(&self, req: AgentReq) -> Result<AgentReply> {
        self.run(move |a| a.call(req))?
    }

    fn value(&self, req: AgentReq) -> Result<String> {
        match self.ask(req)? {
            AgentReply::Value { value } => Ok(value),
            other => bail!("unexpected renderer reply {other:?}"),
        }
    }

    fn query(&self, what: &str, node: Option<NodeId>) -> Result<serde_json::Value> {
        let v = self.value(AgentReq::Query {
            what: what.into(),
            node: node.map(|n| n.0),
        })?;
        Ok(serde_json::from_str(&v)?)
    }

    fn dirty(&self) {
        *self.look.borrow_mut() = None;
    }

    fn observation(&self) -> Result<Observation> {
        if let Some(o) = self.look.borrow().as_ref() {
            return Ok(o.clone());
        }
        let o = self.run(|a| LoopBrowser::observe(a))??;
        *self.look.borrow_mut() = Some(o.clone());
        Ok(o)
    }

    fn activation(&self, req: AgentReq) -> Result<String> {
        self.dirty();
        let a = self.run(move |a| a.call_activation(req))??;
        Ok(describe(a))
    }
}

/// `Shield` reasons are `&'static str`; the set is tiny, so each distinct one is leaked once.
fn intern(s: &str) -> &'static str {
    use std::sync::{Mutex, OnceLock};
    static T: OnceLock<Mutex<HashMap<String, &'static str>>> = OnceLock::new();
    let mut t = T.get_or_init(Default::default).lock().unwrap();
    if let Some(v) = t.get(s) {
        return v;
    }
    let v: &'static str = Box::leak(s.to_string().into_boxed_str());
    t.insert(s.to_string(), v);
    v
}

#[cfg(unix)]
impl IsolatedBackend {
    /// FL.S1.b.a.a.a: the shell's human surface (`MANUK_HANDOFF_SOCKET`) for a page held by a renderer: the
    /// same line protocol as the in-process `SocketHuman` (`handoff` out; `eval`* then `resume` back), the
    /// human's `eval` lines run in the renderer's page.
    async fn socket_turn(
        &mut self,
        mut sock: std::os::unix::net::UnixStream,
        reason: &str,
        timeout_ms: u64,
    ) -> Result<String> {
        use std::io::{BufRead, Write};
        let timed_out = || format!("TIMED OUT after {timeout_ms} ms (the human did not resume)");
        let msg = serde_json::json!({"type": "handoff", "reason": reason,
            "timeout_ms": timeout_ms, "url": self.url()});
        if writeln!(sock, "{msg}").is_err() {
            return Ok(timed_out());
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
        let Ok(rd) = sock.try_clone() else {
            return Ok(timed_out());
        };
        let mut rd = std::io::BufReader::new(rd);
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() || sock.set_read_timeout(Some(left)).is_err() {
                return Ok(timed_out());
            }
            let mut line = String::new();
            match rd.read_line(&mut line) {
                Ok(0) | Err(_) => return Ok(timed_out()),
                Ok(_) => {}
            }
            let v: serde_json::Value = serde_json::from_str(&line).unwrap_or_default();
            match v["type"].as_str() {
                Some("resume") => {
                    self.dirty();
                    return Ok("resumed".into());
                }
                Some("eval") => {
                    if let Some(js) = v["js"].as_str() {
                        if !mutated("human") {
                            let _ = self.page_eval(js).await;
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

#[async_trait(?Send)]
impl Backend for IsolatedBackend {
    async fn navigate(&mut self, url: &str) -> Result<()> {
        self.dirty();
        let url = url.to_string();
        let r = self.run(move |a| a.navigate(&url))?;
        // The renderer's error text is the in-process one.
        match r {
            Ok(AgentReply::Err { error }) => bail!(error),
            Ok(_) => Ok(()),
            Err(e) => bail!("renderer: {e:?}"),
        }
    }
    fn tree(&self) -> Result<A11yNode> {
        match self.ask(AgentReq::Tree)? {
            AgentReply::Tree { root } => root.into_node(),
            other => bail!("unexpected renderer reply {other:?}"),
        }
    }
    fn url(&self) -> String {
        self.observation().map(|o| o.url).unwrap_or_default()
    }
    fn title(&self) -> String {
        self.observation().map(|o| o.title).unwrap_or_default()
    }
    fn viewport(&self) -> Rect {
        let o = self.observation().ok();
        let (w, h) = o.as_ref().map(|o| o.viewport).unwrap_or((0, 0));
        Rect {
            x: 0.0,
            y: o.as_ref().map_or(0.0, |o| o.scroll_y),
            width: w as f32,
            height: h as f32,
        }
    }
    fn scroll_y(&self) -> f32 {
        self.observation().map_or(0.0, |o| o.scroll_y)
    }
    fn content_height(&self) -> f32 {
        self.observation().map_or(0.0, |o| o.content_height)
    }
    fn scroll_by(&mut self, dy: f32) {
        self.dirty();
        let _ = self.run(move |a| LoopBrowser::scroll_by(a, dy));
    }
    fn reveal(&mut self, node: NodeId) {
        self.dirty();
        let _ = self.ask(AgentReq::RevealNode { node: node.0 });
    }
    async fn settle(&mut self) {
        self.dirty();
        let _ = self.ask(AgentReq::Settle);
    }
    fn begin_act(&mut self) {
        let _ = self.ask(AgentReq::BeginAct);
    }
    async fn settle_line(&mut self) -> String {
        self.dirty();
        self.value(AgentReq::SettleLine)
            .unwrap_or_else(|_| "settled".into())
    }
    async fn click(&mut self, node: NodeId) -> Result<String> {
        self.activation(AgentReq::ActivateNode { node: node.0 })
    }
    fn type_text(&mut self, node: NodeId, text: &str) -> Result<()> {
        self.dirty();
        self.ask(AgentReq::TypeNode {
            node: node.0,
            text: text.into(),
        })
        .map(drop)
    }
    async fn focus(&mut self, node: NodeId) -> Result<bool> {
        self.dirty();
        Ok(self.value(AgentReq::FocusNode { node: node.0 })? == "true")
    }
    async fn hover(&mut self, node: NodeId) -> Result<()> {
        self.dirty();
        self.ask(AgentReq::HoverNode { node: node.0 }).map(drop)
    }
    async fn submit(&mut self, node: NodeId) -> Result<String> {
        self.activation(AgentReq::SubmitNode { node: node.0 })
    }
    fn page_text(&self) -> Result<String> {
        Ok(self.observation()?.text)
    }
    async fn press_key(&mut self, key: &str) -> Result<String> {
        self.dirty();
        let go = self.value(AgentReq::PressKey { key: key.into() })? == "true";
        Ok(format!(
            "pressed {key}{}",
            if go { "" } else { " (the page cancelled it)" }
        ))
    }
    async fn back(&mut self) -> Result<()> {
        self.dirty();
        self.run(|a| a.go_history(false))?
    }
    async fn page_eval(&mut self, js: &str) -> Result<String> {
        self.dirty();
        self.value(AgentReq::Eval { js: js.into() })
    }
    fn links(&self) -> Result<Vec<(String, String)>> {
        Ok(self
            .observation()?
            .links
            .into_iter()
            .map(|l| (l.text, l.href))
            .collect())
    }
    fn screenshot_png(&mut self) -> Result<Vec<u8>> {
        match self.ask(AgentReq::Screenshot)? {
            AgentReply::Png { bytes: Some(b) } => Ok(b),
            _ => bail!("the renderer could not paint a screenshot"),
        }
    }
    fn shield(&self) -> Result<Option<manuk_agent::shield::Shield>> {
        let v = self.query("shield", None)?;
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        let withheld = v["withheld"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|e| {
                (
                    intern(e[0].as_str().unwrap_or("")),
                    e[1].as_str().unwrap_or("").to_string(),
                )
            })
            .collect();
        let nodes = v["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| Some((NodeId(e[0].as_u64()?), intern(e[1].as_str()?))))
            .collect();
        Ok(Some(manuk_agent::shield::Shield {
            text: s("text"),
            marked: s("marked"),
            withheld,
            nodes,
        }))
    }
    fn hidden_labels(&self) -> Vec<String> {
        self.value(AgentReq::HiddenLabels)
            .ok()
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default()
    }
    fn node_facts(&mut self, node: NodeId) -> Option<NodeFacts> {
        let v = self.query("node_facts", Some(node)).ok()?;
        if v.is_null() {
            return None;
        }
        let o = |k: &str| v[k].as_str().map(str::to_string);
        Some(NodeFacts {
            tag: o("tag").unwrap_or_default(),
            input_type: o("input_type"),
            autocomplete: o("autocomplete"),
            name: o("name"),
            href: o("href"),
            form_method: o("form_method"),
            form_action: o("form_action"),
            download: v["download"].as_bool().unwrap_or(false),
        })
    }
    fn document_id(&self) -> u64 {
        // doc_gen counts per renderer, so a hop to another site's renderer must not collide with the last one.
        let gen = self
            .value(AgentReq::DocGen)
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        let pid = self
            .run(|a| a.renderer_pid())
            .ok()
            .flatten()
            .map_or(0, u64::from);
        *self.pid.borrow_mut() = Some(pid as u32);
        (pid << 32) ^ gen
    }
    fn clickables(&self) -> HashMap<NodeId, String> {
        self.value(AgentReq::Clickables)
            .ok()
            .and_then(|v| serde_json::from_str::<Vec<(u64, String)>>(&v).ok())
            .unwrap_or_default()
            .into_iter()
            .map(|(n, t)| (NodeId(n), t))
            .collect()
    }
    fn act_errors(&mut self) -> Vec<String> {
        self.query("act_errors", None)
            .ok()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default()
    }
    fn click_handlers(&mut self, node: NodeId) -> Option<usize> {
        self.query("click_handlers", Some(node))
            .ok()?
            .as_u64()
            .map(|n| n as usize)
    }
    fn class_attr(&mut self, node: NodeId) -> Option<String> {
        self.query("class_attr", Some(node))
            .ok()?
            .as_str()
            .map(str::to_string)
    }
    fn clipped_hidden_slides(&mut self) -> usize {
        self.query("clipped_hidden_slides", None)
            .ok()
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as usize
    }
    fn writes_mark(&self) -> usize {
        manuk_net::ledger::position()
    }
    fn writes_since(&self, mark: usize) -> Vec<String> {
        manuk_net::ledger::sent_since(mark)
            .iter()
            .map(|s| s.short())
            .collect()
    }
    // FL.S1.b.a.a: cookies and web storage live in this (broker) process, behind the seam, so the
    // in-process implementations are the isolated ones.
    fn export_storage_state(&mut self) -> Result<serde_json::Value> {
        if mutated("storage") {
            bail!("this backend has no storage state");
        }
        manuk_net::storage_state::export()
    }
    fn import_storage_state(&mut self, state: &serde_json::Value) -> Result<(usize, usize)> {
        manuk_net::storage_state::import(state)
    }
    fn storage_map(&mut self) -> BTreeMap<String, String> {
        use manuk_net::webstorage::{get, keys, origins, Area};
        let mut m = BTreeMap::new();
        if let Ok(st) = manuk_net::storage_state::export() {
            for c in st["cookies"].as_array().into_iter().flatten() {
                m.insert(
                    format!(
                        "cookie {}@{}",
                        c["name"].as_str().unwrap_or(""),
                        c["domain"].as_str().unwrap_or("")
                    ),
                    c["value"].as_str().unwrap_or("").to_string(),
                );
            }
        }
        for (area, name) in [(Area::Local, "local"), (Area::Session, "session")] {
            for o in origins(area) {
                for k in keys(area, &o) {
                    if let Some(v) = get(area, &o, &k) {
                        m.insert(format!("{name} {o} {k}"), v);
                    }
                }
            }
        }
        m
    }
    fn reset_storage(&mut self) {
        use manuk_net::webstorage::{clear, origins, Area};
        for area in [Area::Local, Area::Session] {
            for o in origins(area) {
                clear(area, &o);
            }
        }
    }
    fn webmcp_key(&self) -> Option<u64> {
        self.query("webmcp_key", None).ok()?.as_u64()
    }
    fn webmcp_native_list(&self) -> Option<String> {
        self.query("webmcp_native_list", None)
            .ok()?
            .as_str()
            .map(str::to_string)
    }
    async fn tabs(&mut self, action: &str, index: Option<usize>) -> Result<String> {
        if mutated("tabs") {
            bail!("this backend has a single page and no tabs");
        }
        self.dirty();
        self.value(AgentReq::Tabs {
            action: action.into(),
            index,
        })
    }
    fn take_notes(&mut self) -> Vec<String> {
        let Ok(v) = self.value(AgentReq::TakeNotes) else {
            return Vec::new();
        };
        let v: serde_json::Value = serde_json::from_str(&v).unwrap_or_default();
        let mut notes: Vec<String> = v["downloads"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|e| {
                let path = std::path::PathBuf::from(e[0].as_str().unwrap_or(""));
                match crate::downloads::finalize(&path, e[1].as_str().unwrap_or("")) {
                    Ok(l) => l,
                    Err(e) => format!("download failed: {e}"),
                }
            })
            .collect();
        notes.extend(
            v["notes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|n| n.as_str().map(str::to_string)),
        );
        notes
    }
    async fn wait_download(&mut self, _secs: u64) -> Vec<String> {
        self.take_notes()
    }
    fn arm_dialog(&mut self, accept: bool, text: Option<String>) -> Result<()> {
        match self.ask(AgentReq::ArmDialog { accept, text })? {
            AgentReply::Err { error } => bail!("{error}"),
            _ => Ok(()),
        }
    }
    async fn upload(&mut self, node: NodeId, paths: &[std::path::PathBuf]) -> Result<String> {
        // The sandboxed renderer has no filesystem: the broker reads the files and sends the bytes.
        let mut files = Vec::new();
        for p in paths {
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            files.push((
                name,
                "application/octet-stream".to_string(),
                std::fs::read(p)?,
            ));
        }
        let n = files.len();
        self.dirty();
        self.value(AgentReq::Upload {
            node: node.0,
            files,
        })?;
        Ok(format!("chose {n} file(s)"))
    }
    async fn drag(&mut self, from: NodeId, to: NodeId) -> Result<String> {
        self.dirty();
        let go = self.value(AgentReq::Drag {
            from: from.0,
            to: to.0,
        })? == "true";
        Ok(format!(
            "dragged and dropped{}",
            if go {
                ""
            } else {
                " (the page cancelled the drop)"
            }
        ))
    }
    async fn human_turn(&mut self, _reason: &str, timeout_ms: u64) -> Result<String> {
        if let Some(mut h) = self.human.take() {
            let t = h.turn(self, _reason, timeout_ms).await;
            self.human = Some(h);
            self.dirty();
            return Ok(match t {
                manuk_agent::HumanTurn::Resumed => "resumed".into(),
                manuk_agent::HumanTurn::TimedOut => {
                    format!("TIMED OUT after {timeout_ms} ms (the human did not resume)")
                }
            });
        }
        #[cfg(unix)]
        if let Some(sock) = crate::server::socket_human() {
            return self.socket_turn(sock, _reason, timeout_ms).await;
        }
        let Some((timeout, js)) = crate::server::scripted_turn() else {
            bail!("no human surface is attached to this browser");
        };
        if !js.trim().is_empty() {
            let _ = self.page_eval(js).await;
        }
        self.dirty();
        Ok(if timeout {
            format!("TIMED OUT after {timeout_ms} ms (the human did not resume)")
        } else {
            "resumed".into()
        })
    }
}

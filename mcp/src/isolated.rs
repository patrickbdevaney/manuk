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

/// `MANUK_ISOLATE=1`: the page runs in a sandboxed renderer.
pub fn requested() -> bool {
    manuk_isolation::isolate_requested()
}

pub struct IsolatedBackend {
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
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("manuk-broker".into())
            .stack_size(16 * 1024 * 1024)
            .spawn(move || {
                let mut a = IsolatedAgent::new(exe, Box::new(NetFetcher));
                a.set_viewport(width, height);
                a.renderer_args.push("--mcp");
                while let Ok(job) = rx.recv() {
                    job(&mut a);
                }
            })?;
        Ok(IsolatedBackend {
            tx,
            look: RefCell::new(None),
            pid: RefCell::new(None),
        })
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
    fn storage_map(&mut self) -> BTreeMap<String, String> {
        BTreeMap::new()
    }
}

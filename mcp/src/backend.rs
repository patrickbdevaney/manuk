//! The browser the MCP session drives. A trait so a Chrome (CDP) backend can slot in later without
//! touching the tool surface; the one implementation today is the in-process [`AgentBrowser`].

use anyhow::Result;
use async_trait::async_trait;
use manuk_a11y::{A11yNode, Rect};
use manuk_agent::{Activation, AgentBrowser, NodeFacts};
use manuk_dom::NodeId;

/// W5.L3: one JSON response a page fetched. `body` is `None` when the backend dropped it as huge.
#[derive(Debug, Clone)]
pub struct DataEntry {
    pub url: String,
    pub method: String,
    pub status: u16,
    pub len: usize,
    pub body: Option<String>,
}

/// Not `Send`: the engine's page state is single-threaded, so the server pins a backend to one
/// thread (see `server`) instead of forcing `Send` onto every implementation.
#[async_trait(?Send)]
pub trait Backend {
    async fn navigate(&mut self, url: &str) -> Result<()>;
    fn tree(&self) -> Result<A11yNode>;
    fn url(&self) -> String;
    fn title(&self) -> String;
    /// The viewport in absolute document coordinates (already offset by the scroll).
    fn viewport(&self) -> Rect;
    fn scroll_y(&self) -> f32;
    fn content_height(&self) -> f32;
    fn scroll_by(&mut self, dy: f32);
    /// Bring `node` into view inside a scroll container that clips it away (default: nothing).
    fn reveal(&mut self, _node: NodeId) {}
    /// Let the page's queued fetches/timers run (after a scroll, or while idle).
    async fn settle(&mut self) {}
    /// FL.A6.d: true only when the backend can read its own queues and they are all empty, so the
    /// page will not change until it is acted on. `false` (the default) means "cannot tell".
    fn is_idle(&self) -> bool {
        false
    }
    /// W3.12: called before an action is dispatched.
    fn begin_act(&mut self) {}
    /// W3.12: let the action's own consequences finish, then say what is still pending, read from the
    /// backend's own queues: `settled: 0 fetch, 0 timers<=2s, layout clean` or `pending: 2 fetch (/api/cart)`.
    async fn settle_line(&mut self) -> String {
        self.settle().await;
        "settled".into()
    }
    /// Activate `node`; returns a one-line description of what the engine reports happened.
    async fn click(&mut self, node: NodeId) -> Result<String>;
    fn type_text(&mut self, node: NodeId, text: &str) -> Result<()>;
    /// Move keyboard focus to `node`. `Ok(false)` when the page refuses (inert or disabled).
    async fn focus(&mut self, node: NodeId) -> Result<bool>;
    /// Move the pointer over `node`; `mouseover` and `:hover` follow.
    async fn hover(&mut self, node: NodeId) -> Result<()>;
    /// Submit the form owning `node`.
    async fn submit(&mut self, node: NodeId) -> Result<String>;
    fn page_text(&self) -> Result<String>;
    /// W3.8: press `key` (`Enter`, `Escape`, `ArrowDown`, `Control+a`, a single character) on the focused
    /// element, else the page.
    async fn press_key(&mut self, _key: &str) -> Result<String> {
        anyhow::bail!("this backend cannot press keys")
    }
    /// W4.A5: traverse one entry back in the session history; errors when there is none.
    async fn back(&mut self) -> Result<()> {
        anyhow::bail!("this backend cannot go back")
    }
    /// W3.8: choose the files at `paths` in the file input `node`.
    async fn upload(&mut self, _node: NodeId, _paths: &[std::path::PathBuf]) -> Result<String> {
        anyhow::bail!("this backend cannot upload files")
    }
    /// W3.8: drag `from` onto `to`.
    async fn drag(&mut self, _from: NodeId, _to: NodeId) -> Result<String> {
        anyhow::bail!("this backend cannot drag")
    }
    /// W3.8: answer the NEXT JS dialog (alert/confirm/prompt) this way. Unarmed, confirm and prompt are
    /// dismissed.
    fn arm_dialog(&mut self, _accept: bool, _text: Option<String>) -> Result<()> {
        anyhow::bail!("this backend has no JS dialogs to answer (the engine implements none)")
    }
    /// R3.3: hand the page to a human until they resume or `timeout_ms` passes; how the turn ended.
    async fn human_turn(&mut self, _reason: &str, _timeout_ms: u64) -> Result<String> {
        anyhow::bail!("no human surface is attached to this backend (start the GUI shell, or use a client that can ask the human)")
    }
    /// W3.8: `list` | `switch` | `close` the browser's tabs (`index` is 1-based). A popup the page opens
    /// is surfaced by the next action's result.
    async fn tabs(&mut self, _action: &str, _index: Option<usize>) -> Result<String> {
        anyhow::bail!("this backend has a single page and no tabs")
    }
    /// W3.8: things that happened on their own since the last call: dialogs answered, downloads finished.
    fn take_notes(&mut self) -> Vec<String> {
        Vec::new()
    }
    /// W3.8: wait up to `secs` for a download to finish; its result lines.
    async fn wait_download(&mut self, _secs: u64) -> Vec<String> {
        Vec::new()
    }
    /// W5.L3: JSON responses the page's own fetch/XHR received, oldest first (unfiltered: the session
    /// applies the origin and size rules).
    async fn page_data(&mut self) -> Result<Vec<DataEntry>> {
        anyhow::bail!("this backend cannot see the page's own network traffic")
    }
    /// W3.20: evaluate `js` in the page (awaiting a returned promise) and return its string result. Only a
    /// backend that can read a script's value back has it; the engine's embedder discards results.
    async fn page_eval(&mut self, _js: &str) -> Result<String> {
        anyhow::bail!(
            "this backend cannot read a script's value back (WebMCP needs the chrome backend)"
        )
    }
    /// W7.P1.b.a.a: equal values mean the page's WebMCP tool list is unchanged; `None` = cannot say.
    fn webmcp_key(&self) -> Option<u64> {
        None
    }
    /// FL.P1.2.a: the tool list of a script-less page without building a JS realm; `None` = ask the page.
    fn webmcp_native_list(&self) -> Option<String> {
        None
    }
    /// W6.C2: evaluate `js` read-only (the browser throws on any side effect) and return its value as
    /// a string (JSON for non-strings). Only a backend that can enforce read-only has it.
    async fn page_eval_readonly(&mut self, _js: &str) -> Result<String> {
        anyhow::bail!(
            "evaluate needs the chrome backend (read-only evaluation cannot be enforced here)"
        )
    }
    /// W6.C2: `act force=true`: the next click skips the dispatch-time occlusion refusal.
    fn set_force(&mut self, _on: bool) {}
    /// W6.C2: click viewport coordinates (CSS px) with no element handle.
    async fn click_at(&mut self, _x: f32, _y: f32) -> Result<String> {
        anyhow::bail!("act at={{x,y}} needs the chrome backend (this backend has no pixel pointer)")
    }
    /// The injection shield's verdict (R1.4); `None` for a backend that cannot compute paint truth.
    fn shield(&self) -> Result<Option<manuk_agent::shield::Shield>> {
        Ok(None)
    }
    /// W7.A1.b.a: aria-label-only data inside aria-hidden subtrees (`context: label`); empty if unknown.
    fn hidden_labels(&self) -> Vec<String> {
        Vec::new()
    }
    /// `(text, absolute href)` for every link on the page.
    fn links(&self) -> Result<Vec<(String, String)>>;
    fn screenshot_png(&mut self) -> Result<Vec<u8>>;
    /// W4.E2: fetch whatever a lean profile deferred (image pixels) before a screenshot. Default no-op.
    async fn load_visuals(&mut self) {}
    /// Cookies + localStorage as Playwright storage-state JSON.
    fn export_storage_state(&mut self) -> Result<serde_json::Value> {
        anyhow::bail!("this backend has no storage state")
    }
    fn import_storage_state(&mut self, _state: &serde_json::Value) -> Result<(usize, usize)> {
        anyhow::bail!("this backend has no storage state")
    }
    /// Drop the web storage a previous page left behind, so a replay starts from the empty state a
    /// fresh process has (R3.2 restore). Cookies are not cleared.
    fn reset_storage(&mut self) {}
    /// W3.16: a secret was registered; a backend that cannot see every request from the start arms its
    /// request hooks now.
    fn arm_egress(&mut self) {}
    /// W3.9: input type / autocomplete / owning form / link target of `node`, for the grant policy.
    /// `None` = this backend cannot say (the policy then treats the element as unknown).
    fn node_facts(&mut self, _node: NodeId) -> Option<NodeFacts> {
        None
    }
    /// W4.A4: an id that changes when a NEW document loads and not on same-document (`pushState`)
    /// route changes; handles stay valid while it holds.
    fn document_id(&self) -> u64 {
        0
    }
    /// W4.A4: elements an agent can click that carry no semantic role (listeners, `onclick`,
    /// `cursor:pointer`) with their text, so the observation can mark and name them.
    fn clickables(&self) -> std::collections::HashMap<NodeId, String> {
        Default::default()
    }
    /// W4.C4: every storage key now set, keyed `local <origin> <key>` / `session ...` / `cookie <name>@<domain>`.
    fn storage_map(&mut self) -> std::collections::BTreeMap<String, String> {
        let mut m = std::collections::BTreeMap::new();
        let Ok(st) = self.export_storage_state() else {
            return m;
        };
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
        for o in st["origins"].as_array().into_iter().flatten() {
            for e in o["localStorage"].as_array().into_iter().flatten() {
                m.insert(
                    format!(
                        "local {} {}",
                        o["origin"].as_str().unwrap_or(""),
                        e["name"].as_str().unwrap_or("")
                    ),
                    e["value"].as_str().unwrap_or("").to_string(),
                );
            }
        }
        m
    }
    /// W4.C4: position in the backend's non-safe request record (0 for a backend that has none).
    fn writes_mark(&self) -> usize {
        0
    }
    /// W4.C4: `POST /api/cart` for every non-safe request sent since `mark`.
    fn writes_since(&self, _mark: usize) -> Vec<String> {
        Vec::new()
    }
    /// W3.6: uncaught page errors raised during the last act (first line each).
    fn act_errors(&mut self) -> Vec<String> {
        Vec::new()
    }
    /// W3.6: click-class handlers on `node` and its ancestors; `None` = this backend cannot say.
    fn click_handlers(&mut self, _node: NodeId) -> Option<usize> {
        None
    }
    /// The `class` attribute of `node`; `None` = absent, or this backend cannot say.
    fn class_attr(&mut self, _node: NodeId) -> Option<String> {
        None
    }
    /// Slides of a clipped carousel the page marks `aria-hidden="true"`; 0 = none, or this backend cannot say.
    fn clipped_hidden_slides(&mut self) -> usize {
        0
    }
    /// Whether this process's request ledger sees the backend's network traffic. A backend whose
    /// requests bypass it (Chrome over CDP) cannot tell CLIENT from WORLD, so checkpoints say UNKNOWN.
    fn sees_network(&self) -> bool {
        true
    }
}

pub(crate) fn describe(a: Activation) -> String {
    match a {
        Activation::Navigated(u) => format!("followed link to {u}"),
        Activation::Submitted(u) => format!("submitted form to {u}"),
        Activation::Toggled(on) => format!("toggled {}", if on { "on" } else { "off" }),
        Activation::Disclosed(open) => {
            format!("disclosure {}", if open { "opened" } else { "closed" })
        }
        Activation::Selected(v) => format!("selected option {v:?}"),
        Activation::Downloaded(n) => format!("downloading {n}"),
        Activation::Inert => "dispatched click (no built-in activation behaviour)".into(),
    }
}

#[async_trait(?Send)]
impl Backend for AgentBrowser {
    fn arm_dialog(&mut self, accept: bool, text: Option<String>) -> Result<()> {
        AgentBrowser::arm_dialog(self, accept, text);
        Ok(())
    }
    async fn tabs(&mut self, action: &str, index: Option<usize>) -> Result<String> {
        self.tabs_action(action, index)
    }
    async fn human_turn(&mut self, reason: &str, timeout_ms: u64) -> Result<String> {
        let req = manuk_agent::HandoffRequest {
            reason: reason.to_string(),
            timeout_ms,
        };
        match AgentBrowser::human_turn(self, &req).await {
            None => anyhow::bail!("no human surface is attached to this browser"),
            Some(manuk_agent::HumanTurn::Resumed) => Ok("resumed".into()),
            Some(manuk_agent::HumanTurn::TimedOut) => Ok(format!(
                "TIMED OUT after {timeout_ms} ms (the human did not resume)"
            )),
        }
    }
    async fn page_data(&mut self) -> Result<Vec<DataEntry>> {
        Ok(self
            .data_responses()
            .into_iter()
            .map(|r| DataEntry {
                url: r.url,
                method: r.method,
                status: r.status,
                len: r.len,
                body: r.body,
            })
            .collect())
    }
    async fn page_eval(&mut self, js: &str) -> Result<String> {
        AgentBrowser::eval_value(self, js).await
    }
    fn webmcp_key(&self) -> Option<u64> {
        AgentBrowser::webmcp_static_key(self)
    }
    fn webmcp_native_list(&self) -> Option<String> {
        AgentBrowser::webmcp_native_list(self)
    }
    async fn navigate(&mut self, url: &str) -> Result<()> {
        AgentBrowser::navigate(self, url).await
    }
    fn tree(&self) -> Result<A11yNode> {
        if std::env::var("MANUK_TEXT_MUTATE").is_ok_and(|v| v == "off") {
            return self.a11y_tree();
        }
        self.a11y_tree_with_text()
    }
    fn url(&self) -> String {
        self.current_url().unwrap_or("").to_string()
    }
    fn title(&self) -> String {
        self.current_title().unwrap_or("").to_string()
    }
    fn viewport(&self) -> Rect {
        let (w, h) = AgentBrowser::viewport(self);
        Rect {
            x: 0.0,
            y: self.scroll_offset(),
            width: w as f32,
            height: h as f32,
        }
    }
    fn scroll_y(&self) -> f32 {
        self.scroll_offset()
    }
    fn content_height(&self) -> f32 {
        self.observe().map(|o| o.content_height).unwrap_or(0.0)
    }
    fn scroll_by(&mut self, dy: f32) {
        AgentBrowser::scroll_by(self, dy)
    }
    fn reveal(&mut self, node: NodeId) {
        AgentBrowser::reveal(self, node);
    }
    async fn settle(&mut self) {
        AgentBrowser::settle(self).await;
    }
    fn is_idle(&self) -> bool {
        AgentBrowser::is_idle(self)
    }
    fn begin_act(&mut self) {
        AgentBrowser::begin_act(self)
    }
    async fn settle_line(&mut self) -> String {
        if AgentBrowser::settle(self).await {
            // FL.P1.10: a folded settle proved the queues empty; reading them again is a second eval.
            return manuk_agent::Pending::default().line();
        }
        self.pending().line()
    }
    async fn click(&mut self, node: NodeId) -> Result<String> {
        if self.is_frame_handle(node) {
            return Ok(describe(self.click_frame_handle(node).await?));
        }
        Ok(describe(self.activate(node).await?))
    }
    fn type_text(&mut self, node: NodeId, text: &str) -> Result<()> {
        self.type_into_handle(node, text)
    }
    async fn focus(&mut self, node: NodeId) -> Result<bool> {
        self.focus_handle(node)
    }
    async fn hover(&mut self, node: NodeId) -> Result<()> {
        self.hover_handle(node)
    }
    async fn submit(&mut self, node: NodeId) -> Result<String> {
        Ok(describe(self.submit_at(node).await?))
    }
    fn page_text(&self) -> Result<String> {
        Ok(self.observe()?.text)
    }
    fn act_errors(&mut self) -> Vec<String> {
        AgentBrowser::act_errors(self)
    }
    fn click_handlers(&mut self, node: NodeId) -> Option<usize> {
        Some(self.click_handlers_on_path(node))
    }
    fn class_attr(&mut self, node: NodeId) -> Option<String> {
        AgentBrowser::class_attr(self, node)
    }
    fn clipped_hidden_slides(&mut self) -> usize {
        AgentBrowser::clipped_hidden_slides(self)
    }
    async fn back(&mut self) -> Result<()> {
        AgentBrowser::back(self).await
    }
    async fn press_key(&mut self, key: &str) -> Result<String> {
        let go = AgentBrowser::press_key(self, key)?;
        Ok(format!(
            "pressed {key}{}",
            if go { "" } else { " (the page cancelled it)" }
        ))
    }
    async fn upload(&mut self, node: NodeId, paths: &[std::path::PathBuf]) -> Result<String> {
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
        self.upload_handle_bytes(node, &files)?;
        Ok(format!("chose {} file(s)", files.len()))
    }
    async fn wait_download(&mut self, _secs: u64) -> Vec<String> {
        // The engine saves a file during the click itself, so there is nothing to wait for.
        self.take_notes()
    }
    fn take_notes(&mut self) -> Vec<String> {
        let mut notes: Vec<String> = AgentBrowser::take_downloads(self)
            .into_iter()
            .map(
                |(path, name)| match crate::downloads::finalize(&path, &name) {
                    Ok(l) => l,
                    Err(e) => format!("download failed: {e}"),
                },
            )
            .collect();
        notes.extend(AgentBrowser::take_page_notes(self));
        notes
    }
    async fn drag(&mut self, from: NodeId, to: NodeId) -> Result<String> {
        let go = self.drag_handles(from, to)?;
        Ok(format!(
            "dragged and dropped{}",
            if go {
                ""
            } else {
                " (the page cancelled the drop)"
            }
        ))
    }
    fn shield(&self) -> Result<Option<manuk_agent::shield::Shield>> {
        Ok(Some(AgentBrowser::shield(self)?))
    }
    fn hidden_labels(&self) -> Vec<String> {
        AgentBrowser::hidden_labels(self)
    }
    fn links(&self) -> Result<Vec<(String, String)>> {
        Ok(self
            .observe()?
            .links
            .into_iter()
            .map(|l| (l.text, l.href))
            .collect())
    }
    fn screenshot_png(&mut self) -> Result<Vec<u8>> {
        AgentBrowser::screenshot_png(self)
    }
    async fn load_visuals(&mut self) {
        AgentBrowser::load_visuals(self).await
    }
    fn export_storage_state(&mut self) -> Result<serde_json::Value> {
        manuk_net::storage_state::export()
    }
    fn import_storage_state(&mut self, state: &serde_json::Value) -> Result<(usize, usize)> {
        manuk_net::storage_state::import(state)
    }
    fn node_facts(&mut self, node: NodeId) -> Option<NodeFacts> {
        AgentBrowser::node_facts(self, node)
    }
    fn document_id(&self) -> u64 {
        self.doc_gen()
    }
    fn clickables(&self) -> std::collections::HashMap<NodeId, String> {
        self.clickable_nodes().into_iter().collect()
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
    fn storage_map(&mut self) -> std::collections::BTreeMap<String, String> {
        use manuk_net::webstorage::{get, keys, origins, Area};
        let mut m = std::collections::BTreeMap::new();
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
}

//! One renderer process: one site. The `manuk-renderer` binary is this module, and so is `manuk --site <site>`
//! (FL.S1.c.b: the shell is its own renderer when no `manuk-renderer` is beside it). Inherits its only link to the
//! broker, sandboxes itself, then serves requests.
//! `--no-sandbox` exists for the red control in the gate test only (a renderer started with it is unconfined).
use crate::proto::{
    self, AgentReply, AgentReq, Down, Login, PostForm, ProbeReport, TabReply, TabReq, TextRun, Up,
    WireNode,
};
use crate::sandbox;
use crate::transport::{self, RecvEnd, SendEnd};
use manuk_dom::NodeId;
use manuk_net::transport::{NetReply, NetReq, PendingReply, Transport};
use manuk_page::Page;
use manuk_text::FontContext;
use std::collections::HashMap;
use std::io::{BufReader, BufWriter};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};

/// The renderer's one socket. A single thread reads it ([`split`]) and routes each frame: `Down::Net` answers to
/// whoever asked (by id), everything else to the main loop. The engine calls the seam from background tasks too (the
/// WebSocket pump, a streaming fetch), and a caller reading the socket itself could swallow the broker's next command.
struct Chan {
    w: Mutex<BufWriter<SendEnd>>,
    /// The requests awaiting an answer; `None` once the broker's end has closed.
    waiting: Mutex<Option<HashMap<u64, Waiter>>>,
    next_id: AtomicU64,
}
type Waiter = Box<dyn FnOnce(NetReply) + Send>;
impl Chan {
    fn send(&self, m: &Up) -> std::io::Result<()> {
        proto::write(&mut *self.w.lock().unwrap(), m)
    }

    /// Send `req`; `done` gets the answer. A closed socket drops `done` uncalled.
    fn ask(&self, req: NetReq, done: Waiter) {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        match self.waiting.lock().unwrap().as_mut() {
            Some(w) => w.insert(id, done),
            None => return,
        };
        if self.send(&Up::Net { id, req }).is_err() {
            if let Some(w) = self.waiting.lock().unwrap().as_mut() {
                w.remove(&id);
            }
        }
    }
}

fn closed() -> NetReply {
    NetReply::Err("broker socket closed".into())
}

/// Start the reader thread. The main loop's receiver disconnects when the broker's end closes.
fn split(recv: RecvEnd, send: SendEnd) -> (Arc<Chan>, Receiver<Down>) {
    let mut r = BufReader::new(recv);
    let (down_tx, down_rx) = channel();
    let chan = Arc::new(Chan {
        w: Mutex::new(BufWriter::new(send)),
        waiting: Mutex::new(Some(HashMap::new())),
        next_id: AtomicU64::new(1),
    });
    let routes = chan.clone();
    std::thread::spawn(move || {
        while let Ok(Some(m)) = proto::read::<_, Down>(&mut r) {
            match m {
                Down::Net { id, reply } => {
                    let done = routes
                        .waiting
                        .lock()
                        .unwrap()
                        .as_mut()
                        .and_then(|w| w.remove(&id));
                    if let Some(done) = done {
                        done(reply);
                    }
                }
                m => {
                    if down_tx.send(m).is_err() {
                        break;
                    }
                }
            }
        }
        // Whoever is still waiting gets "closed".
        let orphans = routes.waiting.lock().unwrap().take();
        drop(orphans);
    });
    (chan, down_rx)
}

/// The renderer's only way to the network: the broker socket. Requests overlap; each gets its own answer.
struct Seam {
    chan: Arc<Chan>,
    site: String,
}
impl Seam {
    fn fill_initiator(&self, req: &mut NetReq) {
        match req {
            NetReq::StreamOpen { initiator, .. } | NetReq::Prefix { initiator, .. }
                if initiator.is_empty() =>
            {
                *initiator = format!("https://{}/", self.site);
            }
            // The engine loads scripts and stylesheets with no initiator. Here that means "this renderer's page";
            // without it the broker reads the TARGET as the initiator and refuses every cross-site (CDN) subresource.
            NetReq::FetchFrom { initiator, .. } if initiator.is_none() => {
                *initiator = Some(format!("https://{}/", self.site));
            }
            _ => {}
        }
    }
}
impl Transport for Seam {
    fn call(&self, mut req: NetReq) -> NetReply {
        self.fill_initiator(&mut req);
        seam_call(&self.chan, req)
    }
    fn start(&self, mut req: NetReq) -> PendingReply {
        self.fill_initiator(&mut req);
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.chan.ask(
            req,
            Box::new(move |r| {
                let _ = tx.send(r);
            }),
        );
        Box::pin(async move { rx.await.unwrap_or_else(|_| closed()) })
    }
}

fn seam_call(chan: &Chan, req: NetReq) -> NetReply {
    let (tx, rx) = channel();
    chan.ask(
        req,
        Box::new(move |r| {
            let _ = tx.send(r);
        }),
    );
    rx.recv().unwrap_or_else(|_| closed())
}

fn rss_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines().find_map(|l| {
                l.strip_prefix("VmRSS:")
                    .map(|v| v.trim().trim_end_matches("kB").trim().parse().unwrap_or(0))
            })
        })
        .unwrap_or(0)
}

fn count(n: &manuk_a11y::A11yNode) -> usize {
    1 + n.children.iter().map(count).sum::<usize>()
}

fn errstr<T>(r: std::io::Result<T>) -> Result<(), String> {
    r.map(|_| ()).map_err(|e| {
        e.raw_os_error()
            .map(|c| format!("errno {c}"))
            .unwrap_or_else(|| e.to_string())
    })
}

#[cfg(unix)]
fn raw_socket(domain: i32, ty: i32) -> Result<(), String> {
    let fd = unsafe { libc::socket(domain, ty, 0) };
    if fd < 0 {
        return Err(format!(
            "errno {}",
            std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
        ));
    }
    unsafe { libc::close(fd) };
    Ok(())
}

fn raw_connect(host: &str) -> Result<(), String> {
    let (ip, port) = host.rsplit_once(':').unwrap_or(("127.0.0.1", "9"));
    let a: std::net::SocketAddr = format!("{ip}:{port}")
        .parse()
        .map_err(|_| "bad addr".to_string())?;
    // std would call socket() first; a compromised renderer could equally call connect() on a socket it already had.
    errstr(std::net::TcpStream::connect_timeout(
        &a,
        std::time::Duration::from_millis(300),
    ))
}

/// TCP, UDP and Unix socket creation, in that order.
#[cfg(unix)]
fn raw_sockets() -> [Result<(), String>; 3] {
    [
        raw_socket(libc::AF_INET, libc::SOCK_STREAM),
        raw_socket(libc::AF_INET, libc::SOCK_DGRAM),
        raw_socket(libc::AF_UNIX, libc::SOCK_STREAM),
    ]
}

/// Connect to the Unix socket at `path`.
#[cfg(unix)]
fn raw_unix_connect(path: &str) -> Result<(), String> {
    errstr(std::os::unix::net::UnixStream::connect(path))
}

#[cfg(not(unix))]
fn raw_unix_connect(_path: &str) -> Result<(), String> {
    Err("unsupported".into())
}

#[cfg(not(unix))]
fn raw_sockets() -> [Result<(), String>; 3] {
    std::array::from_fn(|_| Err("unsupported".into()))
}

fn probe(file: &str, host: &str, broker_ok: bool) -> ProbeReport {
    let [tcp_socket, udp_socket, unix_socket] = raw_sockets();
    ProbeReport {
        open_file: errstr(std::fs::File::open(file)),
        write_file: errstr(std::fs::write(format!("{file}.renderer-wrote"), b"x")),
        tcp_socket,
        tcp_connect: raw_connect(host),
        udp_socket,
        unix_socket,
        exec: errstr(
            std::process::Command::new(if cfg!(target_os = "macos") {
                "/usr/bin/true"
            } else {
                "/bin/true"
            })
            .status(),
        ),
        tcp_bind: errstr(std::net::TcpListener::bind("127.0.0.1:0")),
        udp_send: errstr(
            std::net::UdpSocket::bind("127.0.0.1:0").and_then(|s| s.send_to(b"x", host)),
        ),
        unix_connect: raw_unix_connect(file),
        broker_socket_still_works: broker_ok,
    }
}

/// FL.S1.c.a.a: the tab's page moves into the agent browser (same document and script state, no reload).
fn adopt_tab(
    b: &mut manuk_agent::AgentBrowser,
    page: &mut Option<Page>,
    tab: &GuiTab,
    history: Vec<String>,
) -> AgentReply {
    let Some(p) = page.take() else {
        return AgentReply::Err {
            error: "no page in this tab".into(),
        };
    };
    // The agent sees labelled hidden icons as controls, as the in-process one does.
    manuk_a11y::set_expose_labelled_hidden_icons(true);
    b.adopt(manuk_agent::Handoff {
        page: p,
        scroll_y: tab.scroll,
        history,
    });
    AgentReply::Done {
        outcome: String::new(),
    }
}

/// FL.S1.c.a.a: the agent's page moves back to the tab, at the agent's scroll position.
fn release_tab(
    b: &mut manuk_agent::AgentBrowser,
    page: &mut Option<Page>,
    tab: &mut GuiTab,
) -> AgentReply {
    let Some(h) = b.release() else {
        return AgentReply::Err {
            error: "the agent holds no page".into(),
        };
    };
    manuk_a11y::set_expose_labelled_hidden_icons(false);
    let url = h.page.final_url.clone();
    let title = manuk_page::title_of(h.page.dom()).unwrap_or_default();
    // A hop to another site brought this page to a renderer that never had a tab: size it from the agent's.
    let (vw, vh) = if tab.vw > 0.0 {
        (tab.vw, tab.vh)
    } else {
        let (w, h) = b.viewport();
        (w as f32, h as f32)
    };
    tab.vw = vw;
    tab.vh = vh;
    tab.scroll = h.scroll_y.clamp(0.0, tab.max_scroll(&h.page));
    *page = Some(h.page);
    AgentReply::Released { url, title }
}

fn serve_agent(b: &mut manuk_agent::AgentBrowser, req: AgentReq) -> AgentReply {
    use manuk_agent::BrowserAction;
    let rt = manuk_net::runtime();
    let err = |e: anyhow::Error| AgentReply::Err {
        error: format!("{e:#}"),
    };
    let act = |b: &mut manuk_agent::AgentBrowser, a: BrowserAction| match rt.block_on(b.perform(a))
    {
        Ok(o) => AgentReply::Done {
            outcome: format!("{o:?}"),
        },
        Err(e) => err(e),
    };
    let done = |r: anyhow::Result<()>| match r {
        Ok(()) => AgentReply::Done {
            outcome: String::new(),
        },
        Err(e) => err(e),
    };
    let activated = |r: anyhow::Result<manuk_agent::Activation>| match r {
        Ok(activation) => AgentReply::Activated { activation },
        Err(e) => err(e),
    };
    let role =
        |r: &str| manuk_a11y::Role::parse(r).ok_or_else(|| anyhow::anyhow!("unknown role {r}"));
    match req {
        AgentReq::Viewport { w, h } => {
            b.set_viewport(w, h);
            done(Ok(()))
        }
        AgentReq::Look => match b.observe() {
            Ok(o) => AgentReply::Look {
                url: o.url,
                title: o.title,
                text: o.text,
                links: o.links.into_iter().map(|l| (l.text, l.href)).collect(),
                semantics: o.semantics,
                scroll_y: o.scroll_y,
                content_height: o.content_height,
                viewport: o.viewport,
            },
            Err(e) => err(e),
        },
        AgentReq::Frame { w, h, top } => match b.paint_view(w, h, top) {
            Some(c) => AgentReply::Pixels {
                w: c.width(),
                h: c.height(),
                rgba: c.rgba_bytes().to_vec(),
            },
            None => AgentReply::Err {
                error: "no page".into(),
            },
        },
        // Answered above: they need the tab's page.
        AgentReq::AdoptTab { .. } | AgentReq::ReleaseTab => AgentReply::Err {
            error: "handled by the renderer loop".into(),
        },
        AgentReq::Screenshot => {
            rt.block_on(b.load_visuals());
            AgentReply::Png {
                bytes: b.screenshot_png().ok(),
            }
        }
        AgentReq::ClickByName { role: r, name } => {
            activated(role(&r).and_then(|r| rt.block_on(b.click_by_name(&r, &name))))
        }
        AgentReq::ClickAt { x, y } => activated(rt.block_on(b.click_at(x, y))),
        AgentReq::SubmitForm { field } => activated(match field {
            Some((r, n)) => role(&r).and_then(|r| rt.block_on(b.submit(Some((&r, n.as_str()))))),
            None => rt.block_on(b.submit(None)),
        }),
        AgentReq::History => {
            let (entries, index) = b.history_snapshot();
            AgentReply::History { entries, index }
        }
        AgentReq::ResetHistory => {
            b.reset_history();
            done(Ok(()))
        }
        AgentReq::Enter { entries, index } => done(rt.block_on(b.enter_history(entries, index))),
        AgentReq::TakeDeferred => AgentReply::Deferred {
            nav: b.take_deferred(),
        },
        AgentReq::NavigatePost {
            url,
            content_type,
            body,
        } => match rt.block_on(b.post_navigate(&url, &content_type, body, None)) {
            Ok(u) => AgentReply::Done { outcome: u },
            Err(e) => err(e),
        },
        AgentReq::Back => done(rt.block_on(b.back())),
        AgentReq::Forward => done(rt.block_on(b.forward())),
        AgentReq::ScrollTo { role: r, name } => done(role(&r).and_then(|r| b.scroll_to(&r, &name))),
        AgentReq::Navigate { url } => act(b, BrowserAction::Navigate(url)),
        AgentReq::Click { role, name } => match manuk_a11y::Role::parse(&role) {
            Some(role) => act(b, BrowserAction::Click { role, name }),
            None => AgentReply::Err {
                error: format!("unknown role {role}"),
            },
        },
        AgentReq::Type { field, text } => act(b, BrowserAction::Type { field, text }),
        AgentReq::Submit => act(b, BrowserAction::Submit { near: None }),
        AgentReq::Scroll { dy } => act(b, BrowserAction::ScrollBy(dy)),
        AgentReq::Settle => {
            rt.block_on(b.settle());
            AgentReply::Done {
                outcome: "settled".into(),
            }
        }
        AgentReq::Eval { js } => match rt.block_on(b.eval_value(&js)) {
            Ok(value) => AgentReply::Value { value },
            Err(e) => err(e),
        },
        AgentReq::Observe => match b.a11y_tree() {
            Ok(t) => AgentReply::Snapshot {
                nodes: count(&t),
                text: proto::render_tree(&t),
            },
            Err(e) => err(e),
        },
        // ---- FL.S1.b.a: node-addressed requests for manuk-mcp ----
        AgentReq::Tree => match b.a11y_tree_with_text() {
            Ok(t) => AgentReply::Tree {
                root: proto::WireNode::from_node(&t),
            },
            Err(e) => err(e),
        },
        AgentReq::ActivateNode { node } => {
            activated(rt.block_on(b.activate(manuk_dom::NodeId(node))))
        }
        AgentReq::SubmitNode { node } => {
            activated(rt.block_on(b.submit_at(manuk_dom::NodeId(node))))
        }
        AgentReq::TypeNode { node, text } => {
            done(b.type_into_handle(manuk_dom::NodeId(node), &text))
        }
        AgentReq::FocusNode { node } => match b.focus_handle(manuk_dom::NodeId(node)) {
            Ok(v) => AgentReply::Value {
                value: v.to_string(),
            },
            Err(e) => err(e),
        },
        AgentReq::HoverNode { node } => done(b.hover_handle(manuk_dom::NodeId(node))),
        AgentReq::RevealNode { node } => {
            b.reveal(manuk_dom::NodeId(node));
            done(Ok(()))
        }
        AgentReq::PressKey { key } => match b.press_key(&key) {
            Ok(v) => AgentReply::Value {
                value: v.to_string(),
            },
            Err(e) => err(e),
        },
        AgentReq::BeginAct => {
            b.begin_act();
            done(Ok(()))
        }
        AgentReq::SettleLine => {
            rt.block_on(b.settle());
            AgentReply::Value {
                value: b.pending().line(),
            }
        }
        AgentReq::DocGen => AgentReply::Value {
            value: b.doc_gen().to_string(),
        },
        AgentReq::Clickables => AgentReply::Value {
            value: serde_json::to_string(
                &b.clickable_nodes()
                    .into_iter()
                    .map(|(n, t)| (n.0, t))
                    .collect::<Vec<_>>(),
            )
            .unwrap_or_default(),
        },
        AgentReq::InitScript { js } => {
            b.set_init_script(js);
            done(Ok(()))
        }
        AgentReq::Tabs { action, index } => match b.tabs_action(&action, index) {
            Ok(v) => AgentReply::Value { value: v },
            Err(e) => err(e),
        },
        AgentReq::TakeNotes => AgentReply::Value {
            value: serde_json::json!({
                "downloads": b.take_downloads().into_iter()
                    .map(|(p, n)| (p.to_string_lossy().into_owned(), n)).collect::<Vec<_>>(),
                "notes": b.take_page_notes(),
            })
            .to_string(),
        },
        AgentReq::Upload { node, files } => {
            match b.upload_handle_bytes(manuk_dom::NodeId(node), &files) {
                Ok(()) => AgentReply::Value {
                    value: files.len().to_string(),
                },
                Err(e) => err(e),
            }
        }
        AgentReq::Drag { from, to } => {
            match b.drag_handles(manuk_dom::NodeId(from), manuk_dom::NodeId(to)) {
                Ok(go) => AgentReply::Value {
                    value: go.to_string(),
                },
                Err(e) => err(e),
            }
        }
        AgentReq::ArmDialog { accept, text } => {
            b.arm_dialog(accept, text);
            done(Ok(()))
        }
        AgentReq::HiddenLabels => AgentReply::Value {
            value: serde_json::to_string(&b.hidden_labels()).unwrap_or_default(),
        },
        AgentReq::Query { what, node } => {
            let n = node.map(manuk_dom::NodeId);
            let json = |v: serde_json::Value| AgentReply::Value {
                value: v.to_string(),
            };
            match (what.as_str(), n) {
                ("shield", _) => match b.shield() {
                    Ok(sh) => json(serde_json::json!({
                        "text": sh.text,
                        "marked": sh.marked,
                        "withheld": sh.withheld.iter().map(|(r, t)| serde_json::json!([r, t])).collect::<Vec<_>>(),
                        "nodes": sh.nodes.iter().map(|(k, r)| serde_json::json!([k.0, r])).collect::<Vec<_>>(),
                    })),
                    Err(e) => err(e),
                },
                ("node_facts", Some(n)) => json(match b.node_facts(n) {
                    Some(f) => serde_json::json!({
                        "tag": f.tag, "input_type": f.input_type, "autocomplete": f.autocomplete,
                        "name": f.name, "href": f.href, "form_method": f.form_method,
                        "form_action": f.form_action, "download": f.download,
                    }),
                    None => serde_json::Value::Null,
                }),
                ("webmcp_key", _) => json(serde_json::json!(b.webmcp_static_key())),
                ("webmcp_native_list", _) => json(serde_json::json!(b.webmcp_native_list())),
                ("act_errors", _) => json(serde_json::json!(b.act_errors())),
                ("click_handlers", Some(n)) => json(serde_json::json!(b.click_handlers_on_path(n))),
                ("class_attr", Some(n)) => json(serde_json::json!(b.class_attr(n))),
                ("clipped_hidden_slides", _) => json(serde_json::json!(b.clipped_hidden_slides())),
                _ => AgentReply::Err {
                    error: format!("unknown query {what}"),
                },
            }
        }
        AgentReq::ObserveDiff => match b.observe_diff() {
            Ok(d) => {
                let f = |v: Vec<(manuk_a11y::Role, String)>| {
                    v.into_iter()
                        .map(|(r, n)| format!("{} {n:?}", r.as_str()))
                        .collect()
                };
                AgentReply::Diff {
                    added: f(d.added),
                    removed: f(d.removed),
                }
            }
            Err(e) => err(e),
        },
    }
}

/// A top-level navigation: a document, or an attachment the broker downloads (this process cannot write files).
fn navigate(url: &str) -> anyhow::Result<manuk_net::DocOrDownload> {
    manuk_net::runtime().block_on(manuk_net::fetch_document_or_download(
        url,
        &manuk_net::downloads::download_dir(),
    ))
}

/// Gate hook: both streaming entry points, run for real inside the sandbox.
fn stream_probe(url: &str, fonts: &manuk_text::FontContext) -> Up {
    let rt = manuk_net::runtime();
    let t0 = std::time::Instant::now();
    let mut first = None;
    let mut body = Vec::new();
    let meta = rt.block_on(manuk_net::request_streaming(
        "GET",
        url,
        &[],
        Default::default(),
        |_| {},
        |c| {
            first.get_or_insert_with(|| t0.elapsed().as_millis() as u64);
            body.extend_from_slice(c);
        },
    ));
    let total_ms = t0.elapsed().as_millis() as u64;
    let meta = match meta {
        Ok(m) => m,
        Err(e) => {
            return Up::Failed {
                error: format!("request_streaming: {e:#}"),
            }
        }
    };
    match rt.block_on(manuk_page::fetch_streaming_page(url, fonts, 800.0)) {
        Ok((p, _)) => Up::Streamed {
            status: meta.status,
            first_chunk_ms: first.unwrap_or(total_ms),
            total_ms,
            body,
            page_title: p
                .dom()
                .find_first("title")
                .map(|t| p.dom().text_content(t))
                .unwrap_or_default(),
        },
        Err(e) => Up::Failed {
            error: format!("fetch_streaming: {e:#}"),
        },
    }
}

/// A GUI tab's view state. The renderer owns the scroll offset and keyboard focus.
struct GuiTab {
    /// An input has reached this document: what it asks for after that is not a load-time redirect.
    touched: bool,
    scroll: f32,
    vw: f32,
    vh: f32,
    focused: Option<NodeId>,
    /// The focused field's value when it got focus, so blur fires `change` only if it moved.
    focus_value: String,
    /// Layout zoom the page is laid out at (user zoom x device pixel ratio).
    zoom: f32,
    /// The login the last human input submitted, until the reply takes it.
    login: Option<Login>,
    /// This document's `<meta http-equiv=refresh>` has been asked for.
    refreshed: bool,
}

impl Default for GuiTab {
    fn default() -> Self {
        GuiTab {
            touched: false,
            scroll: 0.0,
            vw: 800.0,
            vh: 600.0,
            focused: None,
            focus_value: String::new(),
            zoom: 1.0,
            login: None,
            refreshed: false,
        }
    }
}

type Nav = (Option<String>, Option<PostForm>);

fn value_of(p: &Page, node: NodeId) -> String {
    p.dom()
        .element(node)
        .and_then(|e| e.attr("value"))
        .unwrap_or("")
        .to_string()
}

impl GuiTab {
    /// Input dispatch and the event loop lay out at base zoom; put the user's zoom back.
    fn restore_zoom(&self, p: &mut Page, fonts: &FontContext) {
        if (self.zoom - 1.0).abs() > f32::EPSILON {
            p.relayout_zoomed(fonts, self.vw, self.zoom);
        }
    }

    fn max_scroll(&self, p: &Page) -> f32 {
        (p.content_height - 1.0).max(0.0)
    }

    fn scroll_by(&mut self, p: &Page, dy: f32) {
        self.scroll = (self.scroll + dy).clamp(0.0, self.max_scroll(p));
    }

    fn set_focused(&mut self, p: &Page, node: Option<NodeId>) {
        self.focused = node;
        self.focus_value = node.map(|n| value_of(p, n)).unwrap_or_default();
    }

    /// The scroll and focus the page's script asked for.
    fn view_requests(&mut self, p: &mut Page) {
        if let Some(&(_, y)) = p.take_scroll_requests().last() {
            self.scroll = y.clamp(0.0, self.max_scroll(p));
        }
        if let Some(&f) = p.take_focus_requests().last() {
            self.set_focused(p, f);
        }
    }

    /// The navigation the page's scripts queued while handling the last event: `form.submit()`,
    /// `form.requestSubmit()` (fires `submit` first), else `location = …`. Drain after EVERY event.
    /// `click_queued` = also perform submits a click queued (false when the click's default action will).
    fn drain_nav(&mut self, p: &mut Page, fonts: &FontContext, click_queued: bool) -> Nav {
        self.view_requests(p);
        if nav_drain_off() {
            return (None, None);
        }
        let (direct, requested) = p.take_form_submits();
        let mut nav: Nav = (None, None);
        for (form, submitter) in requested {
            if (submitter.is_none() || click_queued) && p.dispatch_submit(form, fonts, self.vw) {
                nav = form_nav(p, form, submitter);
            }
        }
        // Includes `form.submit()` called by a `submit` handler that cancelled the event just above.
        for form in direct.into_iter().chain(p.take_form_submits().0) {
            nav = form_nav(p, form, None);
        }
        let location = p.take_script_navigation();
        if nav.0.is_none() && nav.1.is_none() {
            nav.0 = location;
        }
        nav
    }

    fn history_ops(p: &Page) -> Vec<(u8, String)> {
        let ops = p.take_history_ops();
        if nav_drain_off() {
            return Vec::new();
        }
        ops.into_iter().map(|(k, _, u)| (k, u)).collect()
    }

    fn blur(&mut self, p: &mut Page, fonts: &FontContext) {
        if let Some(n) = self.focused.take() {
            let changed = value_of(p, n) != self.focus_value;
            p.dispatch_blur(n, changed, fonts, self.vw);
        }
    }

    fn insert(&mut self, p: &mut Page, fonts: &FontContext, text: &str, backspace: bool) {
        let Some(n) = self.focused else { return };
        let mut v = value_of(p, n);
        if backspace {
            v.pop();
        } else {
            v.push_str(text);
        }
        p.dispatch_input(n, &v, fonts, self.vw);
    }

    /// Submit the form owning `node`: `submit` event first, `preventDefault()` honoured.
    fn submit(&mut self, p: &mut Page, fonts: &FontContext, node: NodeId) -> Nav {
        use manuk_agent::forms;
        let Some(form) = forms::owning_form(p.dom(), node) else {
            return (None, None);
        };
        let proceed = p.dispatch_submit(form, fonts, self.vw);
        // After the event, as the in-process shell reads it; a handler that cancelled (a JS login) still counts.
        self.login = submitted_login(p);
        if !proceed {
            // The handler may have cancelled and then navigated itself (`form.submit()`, `location =`).
            return self.drain_nav(p, fonts, false);
        }
        let own = form_nav(p, form, None);
        match self.drain_nav(p, fonts, false) {
            (None, None) => own,
            scripted => scripted,
        }
    }

    fn toggle(&mut self, p: &mut Page, fonts: &FontContext, node: NodeId) {
        let dom = p.dom();
        let attr = |n: NodeId, a: &str| dom.element(n).and_then(|e| e.attr(a));
        let is_radio = attr(node, "type").is_some_and(|t| t.eq_ignore_ascii_case("radio"));
        if is_radio {
            let name = attr(node, "name");
            let group: Vec<NodeId> = dom
                .descendants(dom.root())
                .filter(|&n| {
                    dom.tag_name(n) == Some("input")
                        && attr(n, "type").is_some_and(|t| t.eq_ignore_ascii_case("radio"))
                        && attr(n, "name") == name
                })
                .collect();
            for n in group {
                p.dom_mut().remove_attr(n, "checked");
            }
            p.dom_mut().set_attr(node, "checked", "");
        } else if attr(node, "checked").is_some() {
            p.dom_mut().remove_attr(node, "checked");
        } else {
            p.dom_mut().set_attr(node, "checked", "");
        }
        p.relayout_zoomed(fonts, self.vw, 1.0);
    }

    /// A tap at document (x, y): page listeners first, then the element's default action.
    fn click(&mut self, p: &mut Page, fonts: &FontContext, x: f32, y: f32) -> Nav {
        let Some(hit) = p.a11y_tree().hit_test(x, y).map(|n| n.node) else {
            self.blur(p, fonts);
            return (None, None);
        };
        p.publish_view_state(0.0, self.scroll, self.focused);
        let proceed = p.dispatch_click_at(x, y, fonts, self.vw);
        let scripted = self.drain_nav(p, fonts, !(proceed && default_submits(p, hit)));
        if scripted.0.is_some() || scripted.1.is_some() || !proceed {
            return scripted;
        }
        let mut cur = Some(hit);
        while let Some(n) = cur {
            let attr = |a: &str| p.dom().element(n).and_then(|e| e.attr(a));
            match p.dom().tag_name(n) {
                Some("a") => {
                    if let Some(href) = attr("href") {
                        if href.starts_with('#') {
                            break;
                        }
                        let url = url::Url::parse(&p.final_url)
                            .ok()
                            .and_then(|b| b.join(href).ok())
                            .map(|u| u.to_string());
                        self.blur(p, fonts);
                        return (url, None);
                    }
                }
                Some("input") => {
                    let ty = attr("type").unwrap_or("text").to_ascii_lowercase();
                    match ty.as_str() {
                        "submit" | "button" | "image" => {
                            self.blur(p, fonts);
                            return self.submit(p, fonts, n);
                        }
                        "checkbox" | "radio" => self.toggle(p, fonts, n),
                        "hidden" | "file" | "range" | "color" => self.blur(p, fonts),
                        _ => self.focus(p, fonts, n),
                    }
                    return (None, None);
                }
                Some("textarea") => {
                    self.focus(p, fonts, n);
                    return (None, None);
                }
                Some("button") => {
                    self.blur(p, fonts);
                    return self.submit(p, fonts, n);
                }
                _ => {}
            }
            cur = p.dom().parent(n);
        }
        self.blur(p, fonts);
        (None, None)
    }

    fn focus(&mut self, p: &mut Page, fonts: &FontContext, node: NodeId) {
        if self.focused != Some(node) {
            self.blur(p, fonts);
            self.set_focused(p, Some(node));
        }
    }

    fn key(
        &mut self,
        p: &mut Page,
        fonts: &FontContext,
        key: &str,
        down: bool,
        mods: manuk_page::KeyModifiers,
    ) -> Nav {
        if let Some(n) = self.focused {
            p.publish_view_state(0.0, self.scroll, self.focused);
            let ty = if down { "keydown" } else { "keyup" };
            let prevented = !p.dispatch_key_mods(n, ty, key, mods, fonts, self.vw);
            let scripted = self.drain_nav(p, fonts, true);
            if scripted.0.is_some()
                || scripted.1.is_some()
                || prevented
                || !down
                || self.focused != Some(n)
            {
                return scripted;
            }
            match key {
                "Enter" => {
                    self.blur(p, fonts);
                    return self.submit(p, fonts, n);
                }
                "Escape" => self.blur(p, fonts),
                "Backspace" => self.insert(p, fonts, "", true),
                k if k.chars().count() == 1 => self.insert(p, fonts, k, false),
                _ => {}
            }
            // An `input` or `blur` handler run by the default action may have navigated too.
            return self.drain_nav(p, fonts, true);
        } else if down {
            match key {
                "ArrowDown" => self.scroll_by(p, 48.0),
                "ArrowUp" => self.scroll_by(p, -48.0),
                "PageDown" => self.scroll_by(p, self.vh * 0.9),
                "PageUp" => self.scroll_by(p, -self.vh * 0.9),
                _ => {}
            }
        }
        (None, None)
    }
}

/// The login form's username and password, if a password is filled in.
fn submitted_login(p: &Page) -> Option<Login> {
    let form = manuk_store::fill::find_login_form(p.dom())?;
    let password = value_of(p, form.password);
    (!password.is_empty()).then(|| Login {
        username: form.username.map(|u| value_of(p, u)).unwrap_or_default(),
        password,
    })
}

/// Type `login` into the page's login form. The broker checked the human gesture and the site.
fn fill_login(p: &mut Page, fonts: &FontContext, vw: f32, login: &Login) {
    let Some(form) = manuk_store::fill::find_login_form(p.dom()) else {
        return;
    };
    // Origin-bind the secret before typing it: redaction covers it from this instant.
    let url = p.dom().document_url().to_string();
    if manuk_net::secrets::register("vault", &login.password, &url).is_err() {
        return;
    }
    if let Some(u) = form.username {
        p.dispatch_input(u, &login.username, fonts, vw);
    }
    p.dispatch_input(form.password, &login.password, fonts, vw);
}

fn is_text_field(p: &Page, n: NodeId) -> bool {
    matches!(p.dom().tag_name(n), Some("input" | "textarea"))
}

/// Red control for the event drain (FL.H2.d): no script request is performed after any event.
fn nav_drain_off() -> bool {
    std::env::var("MANUK_NO_EVENT_NAV_DRAIN").is_ok_and(|v| v == "1")
}

/// Whether the click's default action on `hit` is a form submission.
fn default_submits(p: &Page, hit: NodeId) -> bool {
    let dom = p.dom();
    let mut cur = Some(hit);
    while let Some(n) = cur {
        let attr = |a: &str| dom.element(n).and_then(|e| e.attr(a));
        match dom.tag_name(n) {
            Some("a") if attr("href").is_some() => return false,
            Some("input") => {
                return attr("type").is_some_and(|t| {
                    ["submit", "button", "image"]
                        .iter()
                        .any(|k| t.eq_ignore_ascii_case(k))
                })
            }
            Some("textarea") => return false,
            Some("button") => return true,
            _ => {}
        }
        cur = dom.parent(n);
    }
    false
}

/// Where submitting `form` goes (no event: the caller has already decided).
fn form_nav(p: &Page, form: NodeId, submitter: Option<NodeId>) -> Nav {
    use manuk_agent::forms;
    match forms::submission_url(p.dom(), form, &p.final_url) {
        Ok(url) => (Some(url), None),
        Err(forms::SubmitError::PostUnsupported)
            if forms::file_inputs(p.dom(), form).is_empty() =>
        {
            let post =
                forms::urlencoded_submission_with_submitter(p.dom(), form, &p.final_url, submitter)
                    .ok()
                    .map(|u| PostForm {
                        url: u.url,
                        content_type: u.content_type,
                        body: u.body,
                    });
            (None, post)
        }
        Err(_) => (None, None),
    }
}

fn text_runs(p: &Page) -> Vec<TextRun> {
    let mut out = Vec::new();
    p.root_box.walk(&mut |b| {
        if let manuk_layout::BoxContent::Inline(frags) = &b.content {
            for f in frags.iter().filter(|f| !f.text.is_empty()) {
                let r = f.rect();
                out.push(TextRun {
                    text: f.text.to_string(),
                    x: f.x,
                    line_top: f.line_top,
                    width: f.width,
                    height: (f.baseline - f.line_top).max(f.style.font_size) + 3.0,
                    baseline: f.baseline,
                    rect: [r.x, r.y, r.width, r.height],
                });
            }
        }
    });
    out
}

/// Serve one GUI-tab request against this renderer's page.
fn serve_tab(
    page: &mut Option<Page>,
    tab: &mut GuiTab,
    fonts: &FontContext,
    req: TabReq,
    commit: &dyn Fn(String, String),
    interim: &dyn Fn(u32, u32, &[u8]),
) -> TabReply {
    let err = |e: &str| TabReply::Err { error: e.into() };
    let clicked = |(navigate, post): Nav, history, title, login| TabReply::Clicked {
        navigate,
        post,
        history,
        login,
        title,
    };
    match req {
        TabReq::Crash => std::process::abort(),
        TabReq::Load { url, w, h, post } => {
            let got = match &post {
                None => navigate(&url),
                Some(f) => manuk_net::runtime()
                    .block_on(manuk_net::post_document(
                        &f.url,
                        &f.content_type,
                        f.body.clone().into_bytes().into(),
                        page.as_ref().map(|p| p.final_url.as_str()),
                    ))
                    .map(manuk_net::DocOrDownload::Document),
            };
            match got {
                Ok(manuk_net::DocOrDownload::Download {
                    path,
                    filename,
                    bytes,
                    ..
                }) => TabReply::Downloaded {
                    filename,
                    path: path.to_string_lossy().into_owned(),
                    bytes,
                },
                Ok(manuk_net::DocOrDownload::Document(resp)) if resp.status < 400 => {
                    let final_url = resp.final_url.to_string();
                    let html = resp.decoded_text();
                    let title = manuk_page::title_in_html(&html).unwrap_or_default();
                    commit(final_url.clone(), title);
                    // FL.H2.g: an early paint four viewports tall, unless it would be a blank one.
                    let mut show = |p: &Page| {
                        let c = p.paint_scrolled(fonts, w, h.saturating_mul(4).min(8192), 0.0);
                        let first = &c.rgba_bytes()
                            [..(w as usize * h as usize * 4).min(c.rgba_bytes().len())];
                        let same = first
                            .chunks_exact(4)
                            .filter(|px| *px == &first[..4])
                            .count();
                        if same * 200 >= first.len() / 4 * 199 {
                            return false;
                        }
                        interim(c.width(), c.height(), c.rgba_bytes());
                        true
                    };
                    let mut p = manuk_net::runtime().block_on(Page::load_async_interim(
                        &html,
                        &final_url,
                        fonts,
                        w as f32,
                        Some(&mut show),
                    ));
                    *tab = GuiTab {
                        vw: w as f32,
                        vh: h as f32,
                        ..GuiTab::default()
                    };
                    // Load-time `el.focus()` (autofocus) and `scrollTo`. Load-time navigations stay queued
                    // for the first pump.
                    tab.view_requests(&mut p);
                    let title = manuk_page::title_of(p.dom()).unwrap_or_default();
                    let content_height = p.content_height;
                    *page = Some(p);
                    TabReply::Loaded {
                        url: final_url,
                        title,
                        content_height,
                    }
                }
                Ok(manuk_net::DocOrDownload::Document(resp)) => {
                    err(&format!("http {}", resp.status))
                }
                Err(e) => err(&format!("{e:#}")),
            }
        }
        TabReq::Frame { w, h } => match page.as_ref() {
            None => err("no page"),
            Some(p) => {
                tab.vh = h as f32;
                let c = p.paint_scrolled(fonts, w, h, tab.scroll);
                TabReply::Frame {
                    w: c.width(),
                    h: c.height(),
                    rgba: c.rgba_bytes().to_vec(),
                    scroll_y: tab.scroll,
                }
            }
        },
        TabReq::ScrollBy { dy } => match page.as_ref() {
            None => err("no page"),
            Some(p) => {
                tab.scroll_by(p, dy);
                TabReply::Scrolled {
                    scroll_y: tab.scroll,
                }
            }
        },
        TabReq::ScrollTo { y } => match page.as_ref() {
            None => err("no page"),
            Some(p) => {
                tab.scroll = y.clamp(0.0, tab.max_scroll(p));
                TabReply::Scrolled {
                    scroll_y: tab.scroll,
                }
            }
        },
        TabReq::Click { x, y } => match page.as_mut() {
            None => err("no page"),
            Some(p) => {
                let y = y + tab.scroll;
                tab.touched = true;
                let r = tab.click(p, fonts, x, y);
                tab.restore_zoom(p, fonts);
                let history = GuiTab::history_ops(p);
                clicked(
                    r,
                    history,
                    manuk_page::title_of(p.dom()).unwrap_or_default(),
                    tab.login.take(),
                )
            }
        },
        TabReq::Hover { x, y } => match page.as_mut() {
            None => err("no page"),
            Some(p) => {
                p.publish_view_state(0.0, tab.scroll, tab.focused);
                if !p.dispatch_hover_at(x, y + tab.scroll, fonts, tab.vw) {
                    return TabReply::Unchanged;
                }
                let r = tab.drain_nav(p, fonts, true);
                tab.restore_zoom(p, fonts);
                let history = GuiTab::history_ops(p);
                clicked(
                    r,
                    history,
                    manuk_page::title_of(p.dom()).unwrap_or_default(),
                    tab.login.take(),
                )
            }
        },
        TabReq::Key {
            key,
            down,
            shift,
            meta,
        } => match page.as_mut() {
            None => err("no page"),
            Some(p) => {
                let mods = manuk_page::KeyModifiers {
                    ctrl: false,
                    shift,
                    alt: false,
                    meta,
                };
                tab.touched = true;
                let r = tab.key(p, fonts, &key, down, mods);
                tab.restore_zoom(p, fonts);
                let history = GuiTab::history_ops(p);
                clicked(
                    r,
                    history,
                    manuk_page::title_of(p.dom()).unwrap_or_default(),
                    tab.login.take(),
                )
            }
        },
        TabReq::Text { text } => match page.as_mut() {
            None => err("no page"),
            Some(p) => {
                tab.touched = true;
                tab.insert(p, fonts, &text, false);
                let r = tab.drain_nav(p, fonts, true);
                tab.restore_zoom(p, fonts);
                let history = GuiTab::history_ops(p);
                clicked(
                    r,
                    history,
                    manuk_page::title_of(p.dom()).unwrap_or_default(),
                    tab.login.take(),
                )
            }
        },
        TabReq::Relayout { w, h, zoom } => match page.as_mut() {
            None => err("no page"),
            Some(p) => {
                tab.vw = w as f32;
                tab.vh = h as f32;
                tab.zoom = zoom;
                p.relayout_zoomed(fonts, tab.vw, zoom);
                tab.scroll = tab.scroll.clamp(0.0, tab.max_scroll(p));
                TabReply::Scrolled {
                    scroll_y: tab.scroll,
                }
            }
        },
        TabReq::Pump => match page.as_mut() {
            None => err("no page"),
            Some(p) => {
                let seq = p.dom().mutation_seq();
                manuk_net::runtime().block_on(p.settle_async(
                    fonts,
                    tab.vw,
                    std::time::Duration::from_millis(250),
                ));
                let stepped = p.step_transitions(fonts, tab.vw);
                let (mut navigate, post) = tab.drain_nav(p, fonts, true);
                // A sub-second `<meta refresh>` redirect, as the in-process shell follows it (once per document).
                let mut refresh = false;
                // `MANUK_NO_ISO_REFRESH=1` is the gate's red control.
                if navigate.is_none()
                    && post.is_none()
                    && !tab.refreshed
                    && std::env::var_os("MANUK_NO_ISO_REFRESH").is_none()
                {
                    if let Some((secs, url)) = p.meta_refresh() {
                        if secs < 1.0 && url != p.final_url {
                            tab.refreshed = true;
                            refresh = true;
                            navigate = Some(url);
                        }
                    }
                }
                // A submit queued by a timer is not a human's login.
                tab.login = None;
                let history = GuiTab::history_ops(p);
                let moved = stepped || p.dom().mutation_seq() != seq;
                if moved {
                    tab.restore_zoom(p, fonts);
                }
                TabReply::Pumped {
                    changed: moved,
                    navigate,
                    post,
                    history,
                    redirect: refresh || !tab.touched,
                    title: manuk_page::title_of(p.dom()).unwrap_or_default(),
                }
            }
        },
        TabReq::A11y => match page.as_ref() {
            None => err("no page"),
            Some(p) => TabReply::A11y {
                root: Box::new(WireNode::from_node(&p.a11y_tree_with_focus(tab.focused))),
            },
        },
        TabReq::Focus { node } => match page.as_mut() {
            None => err("no page"),
            Some(p) => {
                let n = NodeId(node);
                if is_text_field(p, n) {
                    tab.focus(p, fonts, n);
                }
                let r = tab.drain_nav(p, fonts, true);
                tab.restore_zoom(p, fonts);
                let history = GuiTab::history_ops(p);
                clicked(
                    r,
                    history,
                    manuk_page::title_of(p.dom()).unwrap_or_default(),
                    None,
                )
            }
        },
        TabReq::SetValue { node, value } => match page.as_mut() {
            None => err("no page"),
            Some(p) => {
                let n = NodeId(node);
                tab.touched = true;
                if is_text_field(p, n) {
                    tab.focus(p, fonts, n);
                    p.dispatch_input(n, &value, fonts, tab.vw);
                }
                let r = tab.drain_nav(p, fonts, true);
                tab.restore_zoom(p, fonts);
                let history = GuiTab::history_ops(p);
                clicked(
                    r,
                    history,
                    manuk_page::title_of(p.dom()).unwrap_or_default(),
                    None,
                )
            }
        },
        TabReq::FillLogin(login) => match page.as_mut() {
            None => err("no page"),
            Some(p) => {
                tab.touched = true;
                fill_login(p, fonts, tab.vw, &login);
                let r = tab.drain_nav(p, fonts, true);
                tab.restore_zoom(p, fonts);
                let history = GuiTab::history_ops(p);
                clicked(
                    r,
                    history,
                    manuk_page::title_of(p.dom()).unwrap_or_default(),
                    None,
                )
            }
        },
        TabReq::Runs => match page.as_ref() {
            None => err("no page"),
            Some(p) => TabReply::Runs {
                runs: text_runs(p),
                content_height: p.content_height,
            },
        },
    }
}

/// The renderer process entry point. Reads `--site` and friends from the command line, confines itself and serves
/// the broker on the inherited transport until it closes. Never call it in a process that has done anything else.
pub fn main() {
    let args: Vec<String> = std::env::args().collect();
    let site = args
        .iter()
        .position(|a| a == "--site")
        .and_then(|i| args.get(i + 1))
        .cloned()
        .unwrap_or_default();
    if args.iter().any(|a| a == "--lean") {
        // Gate hook: the lean agent profile (images deferred, sizes probed by `fetch_prefix`), set before any thread.
        std::env::set_var("MANUK_AGENT_PROFILE", "lean");
    }
    let partial = args
        .iter()
        .find_map(|a| a.strip_prefix("--only="))
        .map(str::to_string);
    let sandboxed = if let Some(h) = partial {
        // Gate-only mutation: install ONE half of the sandbox, to show each half is load-bearing.
        matches!(
            sandbox::enter_partial(h == "landlock", h == "seccomp"),
            sandbox::Outcome::Enforced { .. }
        )
    } else if args.iter().any(|a| a == "--no-sandbox") {
        false
    } else {
        match sandbox::enter() {
            sandbox::Outcome::Enforced { .. } => true,
            sandbox::Outcome::Unsupported(why) => {
                // Refuse: an unsandboxed per-site renderer would claim a boundary it does not have.
                eprintln!("manuk-renderer: sandbox unavailable ({why}); refusing to run");
                std::process::exit(78);
            }
        }
    };
    // W7.S6.a.b.a.a: the broker's `--jitless` must reach the process that actually runs the page's script.
    // FL.S1.b.a: manuk-mcp's observation exposes labelled aria-hidden icons as controls (`new_agent_browser` does the same).
    if args.iter().any(|a| a == "--mcp") {
        manuk_a11y::set_expose_labelled_hidden_icons(true);
    }
    if args.iter().any(|a| a == "--jitless") {
        manuk_js::hardening::apply_context(manuk_js::hardening::ExecContext::AgentStrict);
    } else {
        manuk_js::hardening::apply_context(manuk_js::hardening::ExecContext::AgentUntrusted);
    }
    let (recv, send) = match transport::inherited() {
        Ok(ends) => ends,
        Err(e) => {
            eprintln!("manuk-renderer: no broker transport ({e})");
            std::process::exit(78);
        }
    };
    let (chan, down) = split(recv, send);
    if let Some(e) = args.iter().find_map(|a| a.strip_prefix("--bypass-seam=")) {
        // Gate-only mutation: one entry point goes around the seam, to show the sandboxed load goes red.
        manuk_net::transport::bypass_for_gate(e);
    }
    manuk_net::transport::install(Arc::new(Seam {
        chan: chan.clone(),
        site: site.clone(),
    }));
    // The runtime (threads, epoll) is created before any request, so the first load pays no surprise.
    let _ = manuk_net::runtime();
    let fonts = manuk_text::FontContext::new();
    let mut agent: Option<manuk_agent::AgentBrowser> = None;
    let mut page: Option<manuk_page::Page> = None;
    let mut tab = GuiTab::default();
    loop {
        let Ok(msg) = down.recv() else { break };
        // Requests made during a load go out through the seam; only finished frames are written here.
        let send = |m: &Up| chan.send(m);
        match msg {
            Down::Ping => {
                let _ = send(&Up::Pong);
            }
            Down::Abort => std::process::abort(),
            Down::ProbeSyscall { nr } => {
                #[cfg(unix)]
                unsafe {
                    libc::syscall(nr as _, 0usize, 0usize, 0usize)
                };
                #[cfg(not(unix))]
                let _ = nr;
                let _ = send(&Up::Pong);
            }
            Down::FetchProbe { url } => {
                let reply = seam_call(
                    &chan,
                    NetReq::FetchFrom {
                        url,
                        initiator: Some(format!("https://{site}/")),
                    },
                );
                let bytes = match reply {
                    NetReply::Response(r) => Some(r.body.len()),
                    _ => None,
                };
                let _ = send(&Up::FetchResult { bytes });
            }
            Down::NetProbe { req } => {
                let r = seam_call(&chan, req);
                let _ = send(&Up::NetResult(r));
            }
            Down::Agent(req) => {
                let b = agent.get_or_insert_with(|| {
                    let mut b = manuk_agent::AgentBrowser::new(800, 600);
                    // FL.S1.a: a cross-site hop is the broker's to perform.
                    b.set_site_lock(Some(site.clone()));
                    b
                });
                let reply = match req {
                    AgentReq::AdoptTab { history } => adopt_tab(b, &mut page, &tab, history),
                    AgentReq::ReleaseTab => release_tab(b, &mut page, &mut tab),
                    req => serve_agent(b, req),
                };
                if send(&Up::Agent(reply)).is_err() {
                    break;
                }
            }
            Down::Tab(req) => {
                let reply = serve_tab(
                    &mut page,
                    &mut tab,
                    &fonts,
                    req,
                    &|url, title| {
                        let _ = chan.send(&Up::Commit { url, title });
                    },
                    &|w, h, rgba| {
                        use base64::Engine as _;
                        let rgba = base64::engine::general_purpose::STANDARD.encode(rgba);
                        let _ = chan.send(&Up::Interim { w, h, rgba });
                    },
                );
                if send(&Up::Tab(reply)).is_err() {
                    break;
                }
            }
            Down::Probe { file, host } => {
                let rep = probe(&file, &host, true);
                let _ = send(&Up::Probed(rep));
            }
            Down::StreamProbe { url } => {
                let up = stream_probe(&url, &fonts);
                let _ = send(&up);
            }
            Down::Navigate { url } => {
                let up = match navigate(&url) {
                    Ok(manuk_net::DocOrDownload::Download {
                        path,
                        filename,
                        bytes,
                        ..
                    }) => Up::Downloaded {
                        filename,
                        path: path.to_string_lossy().into_owned(),
                        bytes,
                    },
                    Ok(manuk_net::DocOrDownload::Document(resp)) if resp.status < 400 => {
                        let final_url = resp.final_url.to_string();
                        let html = resp.decoded_text();
                        let p = manuk_net::runtime().block_on(manuk_page::Page::load_async(
                            &html, &final_url, &fonts, 800.0,
                        ));
                        let title = p
                            .dom()
                            .find_first("title")
                            .map(|t| p.dom().text_content(t))
                            .unwrap_or_default();
                        let nodes = count(&p.a11y_tree());
                        page = Some(p);
                        Up::Loaded {
                            url,
                            title,
                            a11y_nodes: nodes,
                            rss_kb: rss_kb(),
                            sandboxed,
                        }
                    }
                    Ok(manuk_net::DocOrDownload::Document(resp)) => Up::Failed {
                        error: format!("http {}", resp.status),
                    },
                    Err(e) => Up::Failed {
                        error: format!("{e:#}"),
                    },
                };
                if send(&up).is_err() {
                    break;
                }
            }
            _ => {}
        }
    }
}

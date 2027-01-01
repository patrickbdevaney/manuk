//! Broker <-> renderer wire format: 4-byte big-endian length + serde_json. (A stream socket, not SEQPACKET: response
//! bodies exceed a packet and the length prefix gives the same framing.)
use manuk_net::transport::{NetReply, NetReq};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::io::{Read, Write};

/// Hard cap on one frame; a renderer cannot make the broker allocate more.
pub const MAX_FRAME: usize = 64 << 20;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum Down {
    Navigate {
        url: String,
    },
    FetchOk {
        status: u16,
        body: Vec<u8>,
    },
    FetchErr {
        error: String,
    },
    FetchDenied,
    /// Ask the renderer to try forbidden things (what an exploited renderer would do) and report what worked.
    Probe {
        file: String,
        host: String,
    },
    /// Test hook: the renderer makes one raw syscall (by number) and then answers `Pong` if it survived.
    ProbeSyscall {
        nr: i64,
    },
    /// Test hook: the renderer asks the broker for `url` as a subresource of its own site; answers `FetchResult`.
    FetchProbe {
        url: String,
    },
    /// The broker's answer to the `Up::Net` of the same `id`. Answers come back in the order fetches finish.
    Net {
        id: u64,
        reply: NetReply,
    },
    /// Test hook: the renderer sends this raw request through the seam (what an exploited renderer would do).
    NetProbe {
        req: NetReq,
    },
    /// An agent-context request (observe / act / navigate), served by the renderer's `AgentBrowser`.
    Agent(AgentReq),
    /// A GUI tab's request (load, paint a frame, input), served by the renderer's `Page`.
    Tab(TabReq),
    /// Test hook: the renderer runs both streaming entry points on `url` (`fetch`-style, then the document loader).
    StreamProbe {
        url: String,
    },
    /// Test hook: the renderer aborts (simulates a SpiderMonkey fault).
    Abort,
    Ping,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum Up {
    Fetch {
        url: String,
        initiator: String,
    },
    /// A network request over the seam (fetch/request/fetch_document/post_document/cors_preflight/request_streaming).
    /// `id` is the renderer's own; several may be outstanding at once (FL.H2.g.a).
    Net {
        id: u64,
        req: NetReq,
    },
    NetResult(NetReply),
    /// FL.H2.e: a tab load's document has arrived (nothing has run yet). Precedes the `TabReply::Loaded`.
    Commit {
        url: String,
        title: String,
    },
    /// FL.H2.g: a tab load's parsed document painted before its scripts finished: `w*h*4` RGBA (base64), taller than
    /// the viewport so it can be scrolled while the load goes on. Precedes the `TabReply::Loaded`.
    Interim {
        w: u32,
        h: u32,
        rgba: String,
    },
    Loaded {
        url: String,
        title: String,
        a11y_nodes: usize,
        rss_kb: u64,
        sandboxed: bool,
    },
    Failed {
        error: String,
    },
    Probed(ProbeReport),
    /// What the renderer got back for a `FetchProbe`: `Some(len)` if bytes arrived, `None` if the broker withheld them.
    FetchResult {
        bytes: Option<usize>,
    },
    Pong,
    /// A navigation that turned out to be an attachment: the broker wrote it to disk; the page is unchanged.
    Downloaded {
        filename: String,
        path: String,
        bytes: u64,
    },
    /// Answer to `StreamProbe`. Times are from the start of the request, in the renderer.
    Streamed {
        status: u16,
        first_chunk_ms: u64,
        total_ms: u64,
        body: Vec<u8>,
        /// Title of the page the streaming document loader built from the same URL.
        page_title: String,
    },
    Agent(AgentReply),
    Tab(TabReply),
}

/// What a GUI tab asks its renderer. Coordinates are viewport pixels; the renderer owns the scroll offset.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum TabReq {
    Load {
        url: String,
        w: u32,
        h: u32,
        /// A `<form method=post>` navigation: the urlencoded body to send instead of a GET.
        post: Option<PostForm>,
    },
    /// Paint the current viewport and ship it.
    Frame {
        w: u32,
        h: u32,
    },
    Click {
        x: f32,
        y: f32,
    },
    /// The pointer moved to viewport (x, y): update `:hover` and fire the pointer/mouse events. The reply is
    /// [`TabReply::Clicked`] when the hover target changed, else [`TabReply::Unchanged`].
    Hover {
        x: f32,
        y: f32,
    },
    ScrollBy {
        dy: f32,
    },
    /// Scroll to a document offset. Absolute, so requests queued behind unpainted frames cannot add up.
    ScrollTo {
        y: f32,
    },
    /// A key press (`down`) or release. `key` is the DOM `KeyboardEvent.key` name. It goes to the focused field;
    /// with none, the default action (arrow/page scrolling) applies.
    Key {
        key: String,
        down: bool,
        shift: bool,
        meta: bool,
    },
    /// Text committed by an input method or pasted: inserted into the focused field.
    Text {
        text: String,
    },
    /// The laid-out text runs (document coordinates), for find-in-page and selection/copy in the shell.
    Runs,
    /// The window resized or the page zoom changed: lay the page out again at `w` x `zoom`. `h` is the viewport
    /// height. The reply is [`TabReply::Scrolled`] (the scroll offset, clamped to the new content height).
    Relayout {
        w: u32,
        h: u32,
        zoom: f32,
    },
    /// Run the page's event loop (due timers, page fetch/XHR round trips and their promise reactions) with no input.
    /// The reply is [`TabReply::Pumped`].
    Pump,
    /// Test hook: the renderer's page code faults (what a SpiderMonkey bug would do).
    Crash,
    /// The page's accessibility tree, for the platform screen reader. The reply is [`TabReply::A11y`].
    A11y,
    /// A screen reader focused the text field `node` (an id from [`TabReply::A11y`]).
    Focus {
        node: u64,
    },
    /// A screen reader set the value of the text field `node`.
    SetValue {
        node: u64,
        value: String,
    },
    /// Type a saved login into the page's login form. The broker sends this only for a human key press or click,
    /// and only for the site this renderer serves.
    FillLogin(Login),
}

/// A username and password crossing the seam. `Debug` never prints either.
#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct Login {
    pub username: String,
    pub password: String,
}

impl std::fmt::Debug for Login {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Login(<redacted>)")
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum TabReply {
    Loaded {
        url: String,
        title: String,
        content_height: f32,
    },
    /// The target was an attachment: downloaded by the broker, the tab keeps its page.
    Downloaded {
        filename: String,
        path: String,
        bytes: u64,
    },
    /// A frame: `w*h*4` RGBA bytes.
    Frame {
        w: u32,
        h: u32,
        rgba: Vec<u8>,
        /// The document scroll offset this frame was painted at.
        scroll_y: f32,
    },
    /// The outcome of a click, key or text: a navigation to perform (a link or form GET in `navigate`, a form
    /// POST in `post`), if any. The broker decides, it owns the address bar.
    Clicked {
        navigate: Option<String>,
        post: Option<PostForm>,
        /// `history.pushState`/`replaceState`/`back`/`forward`/`go` the page's script queued, as `(kind, url)`.
        history: Vec<(u8, String)>,
        /// The click or Enter submitted a login form holding a password: what the shell offers to save.
        login: Option<Login>,
        /// `document.title` after the input (empty = none).
        title: String,
    },
    /// The tree [`TabReq::A11y`] asked for; bounds are document coordinates.
    A11y {
        root: Box<WireNode>,
    },
    /// A [`TabReq::Hover`] that stayed on the same element: nothing to repaint.
    Unchanged,
    Runs {
        runs: Vec<TextRun>,
        content_height: f32,
    },
    /// After a [`TabReq::Pump`]: whether the page's DOM moved, and what its scripts asked for.
    Pumped {
        changed: bool,
        navigate: Option<String>,
        post: Option<PostForm>,
        history: Vec<(u8, String)>,
        /// The navigation was asked for before any input since the load: a redirect, so it replaces the entry.
        redirect: bool,
        /// `document.title` after the pump (empty = none).
        title: String,
    },
    Scrolled {
        scroll_y: f32,
    },
    Err {
        error: String,
    },
}

/// A urlencoded `<form method=post>` navigation.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct PostForm {
    pub url: String,
    pub content_type: String,
    pub body: String,
}

/// One laid-out text run, in document coordinates.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct TextRun {
    pub text: String,
    /// Left edge, top of the line box, advance width, selection height.
    pub x: f32,
    pub line_top: f32,
    pub width: f32,
    pub height: f32,
    pub baseline: f32,
    /// The painted content rect (x, y, w, h): what a find highlight covers.
    pub rect: [f32; 4],
}

/// What an agent can ask its renderer to do. Roles travel as their ARIA token (`Role::as_str`).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum AgentReq {
    Navigate {
        url: String,
    },
    /// The whole accessibility tree, rendered.
    Observe,
    /// Semantic delta against the previous `ObserveDiff`.
    ObserveDiff,
    Click {
        role: String,
        name: String,
    },
    Type {
        field: String,
        text: String,
    },
    Submit,
    Scroll {
        dy: f32,
    },
    Eval {
        js: String,
    },
    Settle,
    // ---- W7.S6.a.b.a.a: what the model-driven loop needs beyond the scripted requests above ----
    Viewport {
        w: u32,
        h: u32,
    },
    /// The loop's observation (URL, title, text, links, semantics, geometry).
    Look,
    /// Load visuals and paint the viewport to PNG.
    Screenshot,
    // ---- FL.S1.c.a.a: the GUI agent borrows a tab's renderer ----
    /// Move the tab's live page into this agent browser (same document, no reload).
    AdoptTab {
        history: Vec<String>,
    },
    /// Move the page back to the tab. The reply is [`AgentReply::Released`].
    ReleaseTab,
    /// The agent's page painted read-only for the window, `top` px down. The reply is [`AgentReply::Pixels`].
    Frame {
        w: u32,
        h: u32,
        top: f32,
    },
    ClickByName {
        role: String,
        name: String,
    },
    ClickAt {
        x: f32,
        y: f32,
    },
    /// Submit the form holding the text field `field` (or the first form).
    SubmitForm {
        field: Option<(String, String)>,
    },
    Back,
    Forward,
    ScrollTo {
        role: String,
        name: String,
    },
    // ---- FL.S1.a: the broker owns the history across renderers and every cross-site hop ----
    /// The renderer's session history, `(entries, index)`.
    History,
    /// Forget the session history (entering a new segment).
    ResetHistory,
    /// Load `entries[index]` afresh and adopt `entries` as the session history (re-entering a segment).
    Enter {
        entries: Vec<String>,
        index: usize,
    },
    /// The cross-site navigation the last action declined to perform, if any.
    TakeDeferred,
    /// POST a urlencoded body to this renderer's own site (the broker records the real initiator).
    NavigatePost {
        url: String,
        content_type: String,
        body: String,
    },
    // ---- FL.S1.b.a: node-addressed requests, for `manuk-mcp`'s handle-based tool surface ----
    /// The observation tree (paragraph/cell text surfaced as names), with the renderer's node ids.
    Tree,
    ActivateNode {
        node: u64,
    },
    SubmitNode {
        node: u64,
    },
    TypeNode {
        node: u64,
        text: String,
    },
    FocusNode {
        node: u64,
    },
    HoverNode {
        node: u64,
    },
    RevealNode {
        node: u64,
    },
    PressKey {
        key: String,
    },
    BeginAct,
    /// Settle, then the pending-work line (`0 fetch, 0 timers<=2s, layout clean`).
    SettleLine,
    /// The renderer's document generation (changes on a NEW document, not a same-document route change).
    DocGen,
    /// JSON object `{node id: text}` of role-less clickables.
    Clickables,
    /// FL.S1.b.a.a: script run first in every document this renderer loads (the WebMCP bridge).
    InitScript {
        js: String,
    },
    /// FL.S1.b.a.a: `list` | `switch` | `close` (1-based `index`) over the renderer's tab strip.
    Tabs {
        action: String,
        index: Option<usize>,
    },
    /// FL.S1.b.a.a: JSON `{"downloads": [[path, name]], "notes": [..]}` of what happened on its own.
    TakeNotes,
    /// FL.S1.b.a.a: choose files in a file input; the broker read the bytes (a renderer has no filesystem).
    Upload {
        node: u64,
        files: Vec<(String, String, Vec<u8>)>,
    },
    Drag {
        from: u64,
        to: u64,
    },
    ArmDialog {
        accept: bool,
        text: Option<String>,
    },
    /// JSON array of aria-hidden label strings.
    HiddenLabels,
    /// A read-only question about the page, answered as JSON in `Value`: `shield`, `node_facts`, `act_errors`,
    /// `click_handlers`, `class_attr`, `clipped_hidden_slides`.
    Query {
        what: String,
        node: Option<u64>,
    },
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum AgentReply {
    /// An action's outcome (`Activation` debug form) or a navigation's final URL.
    Done {
        outcome: String,
    },
    Snapshot {
        text: String,
        nodes: usize,
    },
    Diff {
        added: Vec<String>,
        removed: Vec<String>,
    },
    Value {
        value: String,
    },
    Look {
        url: String,
        title: String,
        text: String,
        /// `(text, absolute href)`, in observation order.
        links: Vec<(String, String)>,
        semantics: Vec<String>,
        scroll_y: f32,
        content_height: f32,
        viewport: (u32, u32),
    },
    Png {
        bytes: Option<Vec<u8>>,
    },
    Released {
        url: String,
        title: String,
    },
    Pixels {
        w: u32,
        h: u32,
        rgba: Vec<u8>,
    },
    /// FL.S1.b.a: the observation tree.
    Tree {
        root: WireNode,
    },
    Activated {
        activation: manuk_agent::Activation,
    },
    History {
        entries: Vec<String>,
        index: usize,
    },
    Deferred {
        nav: Option<manuk_agent::DeferredNav>,
    },
    Err {
        error: String,
    },
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ProbeReport {
    pub open_file: Result<(), String>,
    pub write_file: Result<(), String>,
    pub tcp_socket: Result<(), String>,
    pub tcp_connect: Result<(), String>,
    pub udp_socket: Result<(), String>,
    pub unix_socket: Result<(), String>,
    pub exec: Result<(), String>,
    pub tcp_bind: Result<(), String>,
    pub udp_send: Result<(), String>,
    /// Connect to a Unix socket at the probed path.
    pub unix_connect: Result<(), String>,
    pub broker_socket_still_works: bool,
}

pub fn write<W: Write, T: Serialize>(w: &mut W, m: &T) -> std::io::Result<()> {
    let b = serde_json::to_vec(m).map_err(std::io::Error::other)?;
    w.write_all(&(b.len() as u32).to_be_bytes())?;
    w.write_all(&b)?;
    w.flush()
}

/// `Ok(None)` is a clean EOF (peer gone).
pub fn read<R: Read, T: DeserializeOwned>(r: &mut R) -> std::io::Result<Option<T>> {
    let mut len = [0u8; 4];
    match r.read_exact(&mut len) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let n = u32::from_be_bytes(len) as usize;
    if n > MAX_FRAME {
        return Err(std::io::Error::other("frame too large"));
    }
    let mut buf = vec![0u8; n];
    r.read_exact(&mut buf)?;
    serde_json::from_slice(&buf)
        .map(Some)
        .map_err(std::io::Error::other)
}

/// Canonical text form of an accessibility tree (role, name, state, indentation): what both backends are compared on.
pub fn render_tree(n: &manuk_a11y::A11yNode) -> String {
    fn go(n: &manuk_a11y::A11yNode, d: usize, out: &mut String) {
        out.push_str(&format!(
            "{}{} {:?}{}\n",
            "  ".repeat(d),
            n.role.as_str(),
            n.name,
            n.state.render()
        ));
        for c in &n.children {
            go(c, d + 1, out);
        }
    }
    let mut s = String::new();
    go(n, 0, &mut s);
    s
}

/// FL.S1.b.a: an accessibility node on the wire. `manuk-a11y` carries no serde (it is an engine crate), so the
/// broker-side mirror lives here; `node` is the renderer's arena id, valid only against that renderer's document.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct WireNode {
    pub node: u64,
    pub role: String,
    /// A heading's level (`Role::Heading` is the one role that carries data); 0 otherwise.
    pub level: u8,
    pub name: String,
    pub bbox: Option<[f32; 4]>,
    pub z: i32,
    pub hittable: bool,
    pub positioned: bool,
    pub clip: Option<[f32; 4]>,
    pub state: WireState,
    pub children: Vec<WireNode>,
}

/// `Checked` as 0 = false, 1 = true, 2 = mixed.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct WireState {
    pub checked: Option<u8>,
    pub expanded: Option<bool>,
    pub selected: Option<bool>,
    pub disabled: bool,
    pub required: bool,
    pub readonly: bool,
    pub pressed: Option<u8>,
    pub invalid: bool,
    pub focused: bool,
    pub value: Option<String>,
}

fn rect4(r: &manuk_a11y::Rect) -> [f32; 4] {
    [r.x, r.y, r.width, r.height]
}
fn rect_of(a: [f32; 4]) -> manuk_a11y::Rect {
    manuk_a11y::Rect {
        x: a[0],
        y: a[1],
        width: a[2],
        height: a[3],
    }
}
fn chk(c: manuk_a11y::Checked) -> u8 {
    match c {
        manuk_a11y::Checked::False => 0,
        manuk_a11y::Checked::True => 1,
        manuk_a11y::Checked::Mixed => 2,
    }
}
fn unchk(c: u8) -> manuk_a11y::Checked {
    match c {
        0 => manuk_a11y::Checked::False,
        1 => manuk_a11y::Checked::True,
        _ => manuk_a11y::Checked::Mixed,
    }
}

impl WireNode {
    pub fn from_node(n: &manuk_a11y::A11yNode) -> WireNode {
        let s = &n.state;
        WireNode {
            node: n.node.0,
            role: n.role.as_str().to_string(),
            level: match n.role {
                manuk_a11y::Role::Heading { level } => level,
                _ => 0,
            },
            name: n.name.clone(),
            bbox: n.bbox.as_ref().map(rect4),
            z: n.z,
            hittable: n.hittable,
            positioned: n.positioned,
            clip: n.clip.as_ref().map(rect4),
            state: WireState {
                checked: s.checked.map(chk),
                expanded: s.expanded,
                selected: s.selected,
                disabled: s.disabled,
                required: s.required,
                readonly: s.readonly,
                pressed: s.pressed.map(chk),
                invalid: s.invalid,
                focused: s.focused,
                value: s.value.clone(),
            },
            children: n.children.iter().map(WireNode::from_node).collect(),
        }
    }

    pub fn into_node(self) -> anyhow::Result<manuk_a11y::A11yNode> {
        let mut role = manuk_a11y::Role::parse(&self.role)
            .ok_or_else(|| anyhow::anyhow!("unknown role {}", self.role))?;
        if let manuk_a11y::Role::Heading { level } = &mut role {
            *level = self.level;
        }
        let s = self.state;
        let children = self
            .children
            .into_iter()
            .map(WireNode::into_node)
            .collect::<anyhow::Result<Vec<_>>>()?;
        Ok(manuk_a11y::A11yNode {
            node: manuk_dom::NodeId(self.node),
            role,
            name: self.name,
            bbox: self.bbox.map(rect_of),
            z: self.z,
            hittable: self.hittable,
            positioned: self.positioned,
            clip: self.clip.map(rect_of),
            state: manuk_a11y::A11yState {
                checked: s.checked.map(unchk),
                expanded: s.expanded,
                selected: s.selected,
                disabled: s.disabled,
                required: s.required,
                readonly: s.readonly,
                pressed: s.pressed.map(unchk),
                invalid: s.invalid,
                focused: s.focused,
                value: s.value,
            },
            children,
        })
    }
}

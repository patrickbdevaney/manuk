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
    /// The broker's answer to an `Up::Net`.
    Net(NetReply),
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
    Net(NetReq),
    NetResult(NetReply),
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
    ScrollBy {
        dy: f32,
    },
    /// Test hook: the renderer's page code faults (what a SpiderMonkey bug would do).
    Crash,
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
    },
    /// A click's outcome: a link target to navigate to (the broker decides, it owns the address bar), if any.
    Clicked {
        navigate: Option<String>,
    },
    Scrolled {
        scroll_y: f32,
    },
    Err {
        error: String,
    },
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
    Activated {
        activation: manuk_agent::Activation,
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

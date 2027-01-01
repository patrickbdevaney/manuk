//! The interactive GPU window (feature `gui`): `winit` for the window/event loop,
//! `wgpu` for the GPU surface.
//!
//! CLAUDE.md's paint target is Vello (GPU-compute) on `wgpu`. Vello is alpha, so
//! this window presents the CPU raster tier's canvas as a GPU-sampled fullscreen
//! quad — a real `wgpu` present path into which a `VelloGpuPainter` slots later for
//! the focused tab. Scroll re-rasterizes the visible viewport; resize reflows.

use std::sync::Arc;

use anyhow::{Context, Result};
use manuk_compositor::Viewport;
use manuk_css::Rgba;
use manuk_layout::{BoxContent, TextStyle};
use manuk_paint::{Canvas, CpuPainter};
use manuk_text::{FontContext, FontFamily, FontKey};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Window, WindowId};

use crate::agent_run::Phase;
use crate::chrome::{self, Bookmarks, History, Settings};
use crate::find::{self, FindSession};
use crate::hub_run::{Held, HubRun, Lent};
use crate::panel::{self, PanelScope};
use crate::prerender;
use crate::session::{self, SessionStore};
use crate::spell;
use crate::tab::Browser;
use manuk_agent::Handoff;
use manuk_compositor::TabId;
use manuk_consent::{HandoffConsent, HumanActivation};
use manuk_page::Page;

/// A hamburger-menu action. The menu is a fixed list of these; [`App::run_menu_action`] maps
/// each to the same operation its keyboard shortcut performs.
#[derive(Clone, Copy)]
enum MenuAction {
    NewTab,
    DuplicateTab,
    Bookmark,
    History,
    Downloads,
    Find,
    ZoomIn,
    ZoomOut,
    ZoomReset,
}

/// The hamburger menu's items, top to bottom.
const MENU: &[(&str, MenuAction)] = &[
    ("New tab", MenuAction::NewTab),
    ("Duplicate tab", MenuAction::DuplicateTab),
    ("Bookmark this page", MenuAction::Bookmark),
    ("History", MenuAction::History),
    ("Downloads", MenuAction::Downloads),
    ("Find in page", MenuAction::Find),
    ("Zoom in", MenuAction::ZoomIn),
    ("Zoom out", MenuAction::ZoomOut),
    ("Reset zoom", MenuAction::ZoomReset),
];
/// The number of hamburger-menu items — bound by the G3 affordance gate (ADR-010) so a new menu
/// item cannot ship without declaring its observable effect.
pub(crate) const MENU_LEN: usize = MENU.len();

const MENU_W: f32 = 210.0;
const MENU_ITEM_H: f32 = 30.0;
const SUGGEST_ITEM_H: f32 = 28.0;
const SCROLLBAR_W: f32 = 12.0;

/// Height of the toolbar band (nav buttons + address field), in physical px.
const CHROME_HEIGHT: f32 = 44.0;
/// Height of the tab strip drawn above the toolbar.
const TAB_STRIP_H: f32 = 32.0;
/// Total top chrome height — where the page content begins (tab strip + toolbar).
const CHROME_TOP: f32 = TAB_STRIP_H + CHROME_HEIGHT;

/// W7.H6.2.a: where page content begins, in PHYSICAL px at device pixel ratio `dpr` — the chrome
/// is laid out in CSS px and drawn `dpr`x larger, so a 2x display gets a 2x toolbar, not a sliver.
pub fn chrome_top_for(dpr: f32) -> f32 {
    CHROME_TOP * dpr
}

/// A drawing surface that takes CSS-px coordinates and paints them `scale`x larger (chrome only):
/// rects, strokes and text all scale, so the chrome code keeps its logical geometry.
pub struct Ui<'a> {
    c: &'a mut Canvas,
    s: f32,
}

impl<'a> Ui<'a> {
    fn new(c: &'a mut Canvas, s: f32) -> Self {
        Ui { c, s }
    }
    fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, col: Rgba) {
        let s = self.s;
        self.c.fill_rect(x * s, y * s, w * s, h * s, col);
    }
    fn stroke_rect(&mut self, x: f32, y: f32, w: f32, h: f32, col: Rgba, lw: f32) {
        let s = self.s;
        self.c.stroke_rect(x * s, y * s, w * s, h * s, col, lw * s);
    }
    fn draw_text(&mut self, fonts: &FontContext, x: f32, base: f32, text: &str, st: &TextStyle) {
        let s = self.s;
        let mut st = *st;
        st.font_size *= s;
        st.letter_spacing *= s;
        self.c.draw_text(fonts, x * s, base * s, text, &st);
    }
}
/// Height of the agent prompt / step-log strip along the bottom edge.
const AGENT_STRIP_H: f32 = 28.0;

/// W7.H9.b: the password manager's bottom bar.
enum PwBar {
    Save(manuk_store::prompt::SavePrompt),
    Pick(manuk_store::prompt::Picker),
    List(Vec<manuk_store::prompt::EntryRow>),
}
/// Layout of the tab strip: per-tab width cap, the `+` new-tab button width.
const TAB_MAX_W: f32 = 210.0;
const TAB_MIN_W: f32 = 90.0;
const NEWTAB_W: f32 = 30.0;

const WGSL: &str = r#"
struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs(@builtin(vertex_index) i: u32) -> VsOut {
    // Fullscreen triangle.
    var pts = array<vec2<f32>, 3>(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    let xy = pts[i];
    var out: VsOut;
    out.pos = vec4(xy, 0.0, 1.0);
    out.uv = vec2((xy.x + 1.0) * 0.5, (1.0 - xy.y) * 0.5);
    return out;
}

@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    return textureSample(tex, samp, in.uv);
}
"#;

/// Launch the browser window pointed at `url`, with an initial content width.
/// R1 — a message delivered back to the UI thread when off-thread navigation work finishes.
/// The `gen` tags the navigation it belongs to, so a result from a superseded/cancelled load
/// is ignored (the user navigated again before it returned).
enum NavEvent {
    /// W7.H6.5.b — an isolated tab's worker has a reply for the UI thread.
    IsoReady,
    /// FL.H2.e: the navigation's document arrived; its subresources and scripts have not.
    Committed {
        gen: u64,
        url: String,
        title: String,
    },
    /// W7.H2 — an assistive technology talked to us (initial tree request, or an action).
    Access(accesskit_winit::Event),
    /// The main document finished fetching off-thread: a rendered document or a download, or an
    /// error string.
    Fetched {
        gen: u64,
        result: std::result::Result<manuk_page::Loaded, String>,
    },
    /// L32 — a speculatively-prewarmed document finished fetching off-thread. `url` is the
    /// *requested* URL (the key a future click will look up). Built into the bfcache, not shown.
    Prewarmed {
        url: String,
        result: std::result::Result<manuk_page::Loaded, String>,
    },
    /// DEBT-1 — a page-issued `fetch()`/XHR completed **off-thread**. Settled on the UI thread.
    /// `gen` guards against a stale response landing in a page the user has since navigated away
    /// from. This used to `block_on` the UI thread: a slow API call froze the whole browser.
    /// Something happened to one of the page's WebSockets. `gen` guards the same way it does for
    /// fetch: a frame for a page the user has navigated away from must not be applied.
    PageWebSocket {
        gen: u64,
        id: u32,
        event: manuk_page::WsEvent,
    },
    /// One step of a page-issued `fetch()` — `Head` (where the page's promise resolves), a `Chunk`
    /// per piece of body **as it comes off the socket**, then `End`. Replaces a single buffered
    /// `PageFetch`: the whole body arriving at once meant a streamed answer could only appear when
    /// the server had finished, however real the page's `ReadableStream` was.
    PageFetchStream {
        gen: u64,
        id: u32,
        event: manuk_page::FetchStreamEvent,
    },
    /// An `<iframe>`'s document arrived — AFTER first paint, for the same reason images do. A heavy
    /// third-party embed must not hold the parent's article hostage.
    IframeReady {
        gen: u64,
        tab: manuk_compositor::TabId,
        node: usize,
        html: String,
        url: String,
    },
    /// **Images arrived AFTER first paint.** The document is already on screen; these fill it in.
    ///
    /// The load path used to fetch and decode every image before the shell was handed anything, so the
    /// window stayed blank until the last tracking pixel on a news front page had arrived or timed out.
    /// Measured on nytimes.com: the document was parsed, cascaded and laid out — everything needed to
    /// paint — in **1.7s**, and the user saw it at **14s**. No browser a person would use does that.
    ImagesReady {
        gen: u64,
        tab: manuk_compositor::TabId,
        images: std::collections::HashMap<String, manuk_paint::DecodedImage>,
    },
    /// A `<video>`/`<audio>`'s media arrived. Carries the **`NodeId`**, not just the URL, because
    /// the decoded frames belong to one element rather than to every node naming that file — a
    /// bitmap can be shared, a playback position cannot. See `shell::media`.
    MediaReady {
        gen: u64,
        tab: manuk_compositor::TabId,
        node: manuk_dom::NodeId,
        bytes: Vec<u8>,
    },
}

impl From<accesskit_winit::Event> for NavEvent {
    fn from(e: accesskit_winit::Event) -> Self {
        NavEvent::Access(e)
    }
}

/// How a native `<form>` submission navigates: a **GET** query URL, or an **urlencoded POST** body.
enum FormSubmission {
    /// `method=get` — the fields are in the URL; navigate there.
    Get(String),
    /// `method=post` — the fields are an `application/x-www-form-urlencoded` request body.
    Post(manuk_agent::forms::UrlencodedPost),
}

// `DownloadRecord` lives in `crate::session` (not here) so the headless build, which compiles
// session persistence but not this GUI module, can use it. The menu shows these records.
use crate::session::DownloadRecord;

/// Layout zoom = user zoom x device pixel ratio, clamped to the engine's zoom range.
pub fn effective_zoom(zoom: f32, dpr: f32) -> f32 {
    (zoom * dpr).clamp(manuk_page::MIN_ZOOM, manuk_page::MAX_ZOOM)
}

/// W7.H6.5.a: build a prefetched page inside the panic boundary. `fault` runs first inside the
/// boundary (production passes a no-op; the gate passes a panic to prove containment).
pub(crate) fn build_prefetched_guarded(
    pre: manuk_page::Prefetched,
    fonts: &manuk_text::FontContext,
    w: u32,
    zoom: f32,
    fault: impl FnOnce(),
) -> Option<Page> {
    manuk_page::contained("navigation(prefetched)", || {
        fault();
        let mut page = Page::from_prefetched_blocking_only(pre, fonts, w as f32);
        page.relayout_zoomed(fonts, w as f32, zoom);
        page
    })
}

/// W7.H6.5.a.a: run one GUI dispatch / relayout / deferred-script step inside the panic boundary.
/// A panic is contained (logged by `manuk_page::contained`) and `on_fail` — in production
/// `show_error` — turns the dead tab into the error page; the shell and other tabs keep running.
pub(crate) fn guarded<S>(
    state: &mut S,
    what: &str,
    f: impl FnOnce(&mut S),
    on_fail: impl FnOnce(&mut S),
) {
    if manuk_page::contained(what, || f(state)).is_none() {
        on_fail(state);
    }
}

pub fn run(url: String, width: u32, measure_frames: Option<usize>) -> Result<()> {
    // SEC.DID.3: the GUI saves a download only after a real user gesture (agent path unchanged).
    manuk_net::downloads::require_user_gesture(true);
    // W7.H3: human GUI blocks ads/trackers by default (EasyList + EasyPrivacy, network + cosmetic);
    // `MANUK_CONTENT_BLOCK=0` opts out. Agent mode never reaches here and stays off.
    manuk_net::humanblock::set_enabled(std::env::var("MANUK_CONTENT_BLOCK").as_deref() != Ok("0"));
    let event_loop = EventLoop::<NavEvent>::with_user_event()
        .build()
        .context("creating winit event loop")?;
    let proxy = event_loop.create_proxy();
    let mut app = App::new(url, width, measure_frames, proxy);
    event_loop.run_app(&mut app).context("running event loop")?;
    // **Return normally.** This used to `std::process::exit(0)` to skip SpiderMonkey's teardown
    // crash — and in doing so it skipped every destructor and every line of `main`'s ordered
    // shutdown, which is where the cookie jar and `localStorage` are flushed to the profile. The
    // browser was discarding the user's data on every quit and the exit code said 0.
    //
    // The teardown crash is fixed at its cause (`JS_ShutDown` now runs, in order). A workaround
    // that hides a crash is a data-loss bug wearing a disguise, and this one was.
    drop(app);
    Ok(())
}

/// A back-forward-cached page: the fully constructed [`Page`] plus the scroll offset to
/// restore. Held in [`App::bfcache`] so Back/Forward is instant (R2).
struct BfEntry {
    page: Page,
    scroll: f32,
}

/// Max pages kept in the back-forward cache (a small retained tier — bounded memory).
const BFCACHE_CAP: usize = 6;

struct App {
    url: String,
    width: u32,
    window: Option<Arc<Window>>,
    gpu: Option<Gpu>,
    fonts: FontContext,
    /// One process-lifetime async runtime, shared by every navigation and agent run.
    /// Rebuilding a runtime per navigation (the old behaviour) dropped the hyper
    /// connection pool, DNS cache, and TLS session cache on every load — so each
    /// navigation paid a cold DNS + TCP + TLS handshake. Keeping one runtime alive lets
    /// the process-global pooled client actually reuse warm connections.
    rt: &'static tokio::runtime::Runtime,
    page: Option<Page>,
    /// W7.S6.a.c.a: with `MANUK_ISOLATE=1`, http(s) tabs live in their own `manuk-renderer` (keyed by tab).
    /// An isolated tab has no in-process `page`; the shell blits the renderer's frame.
    iso: std::collections::HashMap<TabId, crate::iso_surface::IsoPane>,
    viewport: Viewport,
    scroll_y: f32,
    /// Set when the on-screen content is stale (scroll/edit/relayout). The actual CPU paint
    /// + texture upload is deferred to the next `RedrawRequested`, so a burst of input events
    /// in one frame coalesces into a single paint instead of re-rasterizing per event.
    needs_paint: bool,
    browser: Browser,
    tab_id: TabId,
    /// Rolling GPU-present frame timer (§8 metric #4) — real on-screen frames.
    frame: manuk_compositor::FrameTimer,
    /// If set, render this many frames back-to-back, print GPU stats, then exit.
    measure_frames: Option<usize>,
    frames_done: usize,

    // ---- E1 chrome UI state ----
    modifiers: ModifiersState,
    history: History,
    /// GUI.1 N3 — the back/forward stacks of the tabs not in focus (`history` is the focused one's).
    tab_histories: chrome::TabHistories<TabId>,
    /// L04 — completed downloads (most recent last), surfaced in the hamburger menu.
    downloads: Vec<DownloadRecord>,
    /// L32 — the URL currently being speculatively prewarmed (at most one in flight), so a hover
    /// doesn't spawn duplicate prerenders.
    prewarming: Option<String>,
    /// L03 — cross-window messaging routing. Each tab has a process-unique JS window id; a
    /// `postMessage` targets a window id, which these maps resolve back to the tab to deliver to.
    /// `tab_opener` records which window opened a tab (its `window.opener`).
    win_to_tab: std::collections::HashMap<u64, TabId>,
    tab_win: std::collections::HashMap<TabId, u64>,
    tab_opener: std::collections::HashMap<TabId, u64>,
    /// R2 back-forward cache: recently-navigated-away pages kept fully constructed (DOM +
    /// layout + scroll) so Back/Forward restores instantly instead of re-running the whole
    /// pipeline. Bounded LRU (most-recent last).
    bfcache: Vec<(String, BfEntry)>,
    /// R1 — proxy to wake the event loop when off-thread navigation work completes.
    proxy: winit::event_loop::EventLoopProxy<NavEvent>,
    /// R1 — the current navigation generation. Incremented per navigation; a `NavEvent` with
    /// a stale `gen` (the user navigated again first) is discarded, giving free cancellation.
    nav_gen: u64,
    /// FL.H2.e: the document title last put on the window, and for which tab.
    doc_title: Option<(TabId, String)>,
    /// FL.H2.e: the in-process DOM state the title was last read at: (tab, nav gen, mutation seq).
    title_key: Option<(TabId, u64, u64)>,
    /// FL.H2.e: the URL whose visit was recorded at commit, so finishing the load does not count it twice.
    committed: Option<String>,
    /// Every `<video>` on the current page that has been handed bytes. Cleared on navigation: the
    /// players are keyed by `NodeId` into a DOM that no longer exists after one.
    media: crate::media::MediaSet,
    /// When `advance_media` last ran, so the delta it advances players by is real wall-clock time
    /// rather than a fixed guess at the frame interval. A hardcoded 1/60 makes every video play at
    /// exactly the wrong speed on any machine that misses vsync.
    media_last_tick: std::time::Instant,
    /// When the page's virtual clock was last opened to real time (`pump_live_page`).
    live_clock_last: std::time::Instant,
    /// When `pump_live_page` last did work: a redraw it requests re-enters `about_to_wait` at once,
    /// so without this the pump would spin instead of stepping every `LIVE_PAGE_STEP_MS`.
    live_pump_last: std::time::Instant,
    /// The one live output stream (tick 350), bound to some playing element's [`AudioFeed`].
    /// `None` + `audio_tried` = the device probe failed (headless box) — degraded, silent, honest.
    ///
    /// [`AudioFeed`]: crate::audio::AudioFeed
    audio_out: Option<crate::audio::AudioOut>,
    /// Whether a device open was already attempted for the current page's media, so a box with no
    /// sound hardware is probed once per page rather than once per frame.
    audio_tried: bool,
    /// Open page WebSockets, by socket id. The value is the SEND half — the UI thread queues a
    /// frame onto it and the connection's own task writes it to the wire. A WebSocket is
    /// bidirectional, unlike a fetch, so it needs this channel as well as the `NavEvent` path back.
    /// Dropping the sender is what tells the task to close, so clearing this map on navigation
    /// closes every socket the old page had open.
    ws_send: std::collections::HashMap<
        u32,
        tokio::sync::mpsc::UnboundedSender<manuk_net::websocket::WsMessage>,
    >,
    /// R1 — a navigation's main-document fetch is in flight off-thread (chrome stays live).
    loading: bool,
    /// **How many `<meta http-equiv="refresh">` hops this navigation has already taken.** Reset by
    /// [`Self::goto`] — i.e. by anything the USER initiated — and bounded, because a declarative
    /// refresh is the easiest infinite loop on the web: A refreshes to B, B refreshes to A, and no
    /// script ran and nothing threw.
    redirect_hops: u8,
    bookmarks: Bookmarks,
    /// Persistent, frecency-ranked visited-site history — the source of omnibox autocomplete. Unlike
    /// `history` (this session's back/forward stack), it survives restart and ranks by visit count.
    visited: crate::visited::VisitedHistory,
    settings: Settings,
    zoom: f32,
    /// Window scale factor (physical px per CSS px) from winit; `window.devicePixelRatio`. W7.H6.2.
    dpr: f32,
    /// Find-in-page. `find_open` drives whether typed characters go to the find bar.
    find_open: bool,
    find_query: String,
    find_session: FindSession,
    /// Keyboard-driven address bar (Ctrl+L). There is no chrome *widget* yet — the
    /// query and its suggestions are surfaced through `tracing` — but the resolution,
    /// suggestion ranking, and navigation are real. The rendered widget is the
    /// tracked follow-up.
    omnibox_open: bool,
    omnibox_input: String,
    /// GUI.1 N2: the whole of `omnibox_input` is selected (set on focus), so typing replaces it.
    omnibox_selected: bool,
    /// Hamburger menu open state (the settings/actions dropdown).
    menu_open: bool,
    /// EPOCH-1 (COMPLETENESS): the Downloads panel. The menu item used to only log to stderr —
    /// a user who clicked it saw NOTHING. A dead affordance is a product bug, not backlog.
    downloads_open: bool,
    /// A brief confirmation shown to the user (e.g. "Bookmarked"). An action the user takes must be
    /// *observable* — §1.8.
    toast: Option<(String, std::time::Instant)>,
    /// While dragging the scrollbar thumb: the grab offset (cursor y − thumb top).
    scrollbar_drag: Option<f32>,
    /// Text selection anchor and cursor in **document** coordinates (`None` = no selection).
    sel_start: Option<(f32, f32)>,
    sel_end: Option<(f32, f32)>,
    /// True while a drag-select is in progress (mouse held down over the page).
    selecting: bool,

    // ---- §5 session persistence ----
    /// The on-disk tab store (session + collections), outside the repo. `None` if the state
    /// directory could not be resolved — persistence is then silently disabled.
    store: Option<SessionStore>,

    // ---- §3 in-browser agent panel ----
    /// Ctrl+J opens a task prompt; typed text goes to the agent, not the page.
    agent_open: bool,
    /// W3.17: the live agent run (one step per winit turn), if any.
    agent: Option<HubRun>,
    /// FL.S1.c.a.a: the isolated tab whose renderer the agent holds.
    agent_lent: Option<TabId>,
    /// Live-window gate measurements (set only for a fixture run).
    live: Option<LiveMetrics>,
    /// Minted from the winit input event being dispatched right now; `None` otherwise.
    consent: Option<HandoffConsent>,
    activation: Option<HumanActivation>,
    /// W7.H9.b: the password-manager bar (save prompt / related-domain picker / entries list), if open.
    pw_bar: Option<PwBar>,
    agent_input: String,

    /// Last known cursor position in physical window pixels (for click hit-testing).
    cursor: (f32, f32),
    /// The text `<input>`/`<textarea>` node currently focused for typing, if any.
    focused_input: Option<manuk_dom::NodeId>,
    /// W7.H9.c: in-progress IME composition, drawn underlined at the caret.
    ime_preedit: Option<String>,
    /// Word whose suggestions the last right-click showed (W7.H9.a).
    spell_pending: Option<String>,
    /// W7.H2 — the AccessKit adapter (AT-SPI on Linux). `None` until the window exists.
    a11y: Option<accesskit_winit::Adapter>,
    a11y_chrome_sig: u64,
    /// What the AT last saw: (tab, nav gen, DOM mutation seq, focused field, scroll, viewport w). A push
    /// happens only when this moves, so an idle page costs nothing and a mouse-move costs a compare.
    a11y_key: Option<(u64, u64, u64, Option<manuk_dom::NodeId>, i64, i64)>,
    /// The human gesture behind the last input sent to an isolated tab: the login it submits comes back later.
    iso_gesture: Option<(TabId, HumanActivation)>,
    /// The focused field's `value` at the moment it gained focus — so `blur` can fire `change` only
    /// when the value actually changed (which is exactly when the spec fires `change`).
    focus_value: Option<String>,
    /// Whether the cursor is currently over a clickable link (drives the hand cursor).
    over_link: bool,
    /// A scroll happened and the page has not been told yet. Coalesced to one notification per
    /// frame — a trackpad delivers dozens of wheel events per frame.
    scroll_dirty: bool,
    /// A pointer move over the page not yet told to it (flushed once per loop turn, and before a press).
    hover_pending: bool,
    /// In-process tabs restyle on the UI thread: no new hover before this, so motion cannot starve input.
    hover_not_before: std::time::Instant,
    /// The previous frame's canvas bytes (size + RGBA), for a row-level damage diff so
    /// `paint_and_upload` uploads only the rows that actually changed (#2). Correctness is
    /// exact — the uploaded rows are precisely those that differ — so it can't corrupt the
    /// texture; a small change (caret, hover, form edit) uploads a small band, an unchanged
    /// frame uploads nothing, and a scroll (whole canvas differs) falls back to a full upload.
    prev_canvas: Option<(u32, u32, Vec<u8>)>,
}

/// What a click on the page should do, decided from an immutable hit-test so the mutable
/// action can follow without a borrow conflict.
enum PageAction {
    /// Follow a link to this absolute URL.
    Link(String),
    /// Focus this text field for typing.
    FocusInput(manuk_dom::NodeId),
    /// Submit the form owning this button/submit node.
    Submit(manuk_dom::NodeId),
    /// Toggle this checkbox/radio.
    Toggle(manuk_dom::NodeId),
    /// Click on a `<video controls>`/`<audio controls>`: play it, or pause it if it is playing.
    Media(manuk_dom::NodeId),
    /// Nothing actionable — clear focus.
    Clear,
}

impl App {
    /// **Keep a page that moves on its own moving.** Returns whether the window should wake again
    /// soon. Two sources, both invisible to an event loop that only wakes for input:
    ///
    /// * a **playing `<video>`** — ask for a redraw; `RedrawRequested` runs `advance_media`, which
    ///   marks the paint pending only when the frame actually changed;
    /// * **armed page timers** (a `setInterval` canvas animation, a clock) — open the page's virtual
    ///   clock by the real time that passed, run what became due, and repaint if that changed the
    ///   DOM or drew into a canvas. A timer that changes nothing visible does not repaint.
    fn pump_live_page(&mut self) -> bool {
        let now = std::time::Instant::now();
        if now.duration_since(self.live_pump_last).as_millis() < u128::from(LIVE_PAGE_STEP_MS) - 3 {
            return true; // woken early (by the redraw we asked for): not a step yet
        }
        self.live_pump_last = now;
        let video = self.media.is_playing();
        let timers = self.page.as_ref().is_some_and(|p| p.has_live_timers());
        if timers {
            let dt = now.duration_since(self.live_clock_last).as_millis() as u32;
            if dt >= 16 {
                self.live_clock_last = now;
                let w = self.viewport.width;
                let mut drew = false;
                self.with_scroll_anchor(|app| {
                    let fonts = &app.fonts;
                    if let Some(page) = app.page.as_mut() {
                        drew = page.advance_live_clock(fonts, w, dt.min(250));
                    }
                });
                // A timer may have fetched, submitted or navigated, drawn or not.
                self.pump_fetches();
                self.pump_websockets();
                self.pump_messages();
                self.drain_page_requests(false);
                if drew {
                    self.rerender();
                }
            }
        } else {
            self.live_clock_last = now;
        }
        if video {
            if let Some(w) = &self.window {
                w.request_redraw();
            }
        }
        // Running CSS transitions (a menu fading in) move with time, with or without timers.
        let w = self.viewport.width;
        let fonts = &self.fonts;
        let fading = self
            .page
            .as_mut()
            .is_some_and(|p| p.step_transitions(fonts, w));
        if fading {
            self.rerender();
        }
        video || timers || fading
    }

    fn new(
        url: String,
        width: u32,
        measure_frames: Option<usize>,
        proxy: winit::event_loop::EventLoopProxy<NavEvent>,
    ) -> Self {
        let mut browser = Browser::new(8);

        // §5 — restore the prior session **hibernated** (no fetches), unless this is a
        // `--frames` benchmark run (which must not inherit or clobber a real session).
        let store = if measure_frames.is_none() {
            SessionStore::open().ok()
        } else {
            None
        };
        if let Some(store) = &store {
            match store.load_session() {
                Ok(Some(prior)) => {
                    let n = prior.tabs.len();
                    session::restore_into(&mut browser, &prior);
                    tracing::info!(
                        tabs = n,
                        "restored prior session (hibernated; only the focused tab loads)"
                    );
                }
                Ok(None) => {}
                Err(e) => tracing::warn!("session restore skipped: {e:#}"),
            }
        }

        // §5 — restore saved bookmarks (they used to evaporate on every quit: the ★ toggle
        // wrote to an in-memory `Bookmarks` that was re-created empty each launch).
        let bookmarks = store
            .as_ref()
            .and_then(|s| match s.load_bookmarks() {
                Ok(b) => b,
                Err(e) => {
                    tracing::warn!("bookmark restore skipped: {e:#}");
                    None
                }
            })
            .unwrap_or_else(Bookmarks::new);

        // §5 — restore the completed-downloads list (it used to evaporate on quit: the menu's
        // Downloads section showed only the current session's saves).
        let downloads = store
            .as_ref()
            .and_then(|s| match s.load_downloads() {
                Ok(d) => d,
                Err(e) => {
                    tracing::warn!("download-list restore skipped: {e:#}");
                    None
                }
            })
            .unwrap_or_default();

        // §5 — restore saved settings (search engine, home, and the per-origin zoom the user set
        // on each site). They used to reset to the defaults on every launch.
        let settings = store
            .as_ref()
            .and_then(|s| match s.load_settings() {
                Ok(v) => v,
                Err(e) => {
                    tracing::warn!("settings restore skipped: {e:#}");
                    None
                }
            })
            .unwrap_or_default();

        // §5 — restore the persistent visited-site history that ranks omnibox autocomplete. It used
        // to be session-only (the back/forward stack), so a fresh launch offered no completions and
        // frequency never counted.
        let visited = store
            .as_ref()
            .and_then(|s| match s.load_history() {
                Ok(v) => v,
                Err(e) => {
                    tracing::warn!("history restore skipped: {e:#}");
                    None
                }
            })
            .unwrap_or_default();

        // The CLI target is the active, eagerly-loaded tab: reuse a restored tab with the
        // same URL if present, else open a fresh focused one.
        let existing = browser.tabs().iter().find(|t| t.url == url).map(|t| t.id);
        let tab_id = match existing {
            Some(id) => {
                browser.focus(id);
                id
            }
            None => browser.open(url.clone()),
        };
        App {
            url,
            width,
            window: None,
            gpu: None,
            fonts: FontContext::new(),
            // ONE runtime for the process (Part 25.1) — this used to build a second multi-threaded
            // runtime alongside `main`'s, doubling the worker-thread pool for no reason.
            rt: manuk_net::runtime(),
            page: None,
            viewport: Viewport::new(width as f32, 768.0),
            scroll_y: 0.0,
            needs_paint: true,
            scroll_dirty: false,
            hover_pending: false,
            hover_not_before: std::time::Instant::now(),
            browser,
            tab_id,
            frame: manuk_compositor::FrameTimer::new(240),
            measure_frames,
            frames_done: 0,
            modifiers: ModifiersState::empty(),
            history: History::new(),
            tab_histories: chrome::TabHistories::default(),
            downloads,
            prewarming: None,
            win_to_tab: std::collections::HashMap::new(),
            tab_win: std::collections::HashMap::new(),
            tab_opener: std::collections::HashMap::new(),
            bfcache: Vec::new(),
            redirect_hops: 0,
            proxy,
            nav_gen: 0,
            doc_title: None,
            title_key: None,
            committed: None,
            media: crate::media::MediaSet::new(),
            media_last_tick: std::time::Instant::now(),
            live_clock_last: std::time::Instant::now(),
            live_pump_last: std::time::Instant::now(),
            audio_out: None,
            audio_tried: false,
            ws_send: std::collections::HashMap::new(),
            loading: false,
            bookmarks,
            visited,
            settings,
            zoom: 1.0,
            dpr: 1.0,
            find_open: false,
            find_query: String::new(),
            find_session: FindSession::default(),
            omnibox_open: false,
            omnibox_input: String::new(),
            omnibox_selected: false,
            menu_open: false,
            downloads_open: false,
            toast: None,
            scrollbar_drag: None,
            sel_start: None,
            sel_end: None,
            selecting: false,
            store,
            agent_open: false,
            agent: None,
            agent_lent: None,
            live: None,
            consent: None,
            activation: None,
            pw_bar: None,
            agent_input: String::new(),
            cursor: (0.0, 0.0),
            focused_input: None,
            ime_preedit: None,
            spell_pending: None,
            a11y: None,
            a11y_chrome_sig: 0,
            a11y_key: None,
            iso_gesture: None,
            focus_value: None,
            over_link: false,
            prev_canvas: None,
            iso: std::collections::HashMap::new(),
        }
    }

    /// Handle a left click at the current cursor: chrome (toolbar) if it lands in the band,
    /// else follow a link under it on the page.
    fn handle_click(&mut self) {
        let (cx, cy) = self.cursor;
        let w = self.viewport.width;
        // The chrome (menu, suggestions, tabs) is laid out in CSS px: hit-test it there.
        let (lcx, lcy, lw) = (cx / self.dpr, cy / self.dpr, w / self.dpr);

        // Open overlays intercept the click first.
        if self.downloads_open {
            self.downloads_open = false;
            self.rerender();
            return;
        }
        if self.menu_open {
            if let Some(action) = self.menu_item_at(lcx, lcy, lw) {
                self.menu_open = false;
                self.run_menu_action(action);
            } else {
                self.menu_open = false;
            }
            self.rerender();
            return;
        }
        if self.omnibox_open {
            if let Some(url) = self.suggestion_at(lcx, lcy, lw) {
                self.omnibox_open = false;
                self.omnibox_input.clear();
                self.goto(&url);
                return;
            }
        }

        // Scrollbar grab (right edge, below the chrome).
        let win_h = self.viewport.height + self.chrome_top();
        if self.scrollbar_press(cx, cy, w, win_h) {
            return;
        }

        if cy < self.chrome_top() {
            if lcy < TAB_STRIP_H {
                self.handle_tab_strip_click(lcx);
            } else {
                self.handle_chrome_click(cx);
            }
            return;
        }
        // Page mouse-down: begin a potential drag-selection. The click *action* (link/submit)
        // is deferred to mouse-up, so a drag selects text and a tap follows the link.
        let (doc_x, doc_y) = (cx, cy - self.chrome_top() + self.scroll_y);
        self.menu_open = false;
        self.sel_start = Some((doc_x, doc_y));
        self.sel_end = None;
        self.selecting = true;
        // Press feedback: `:active` matches the pressed element AND its ancestors until the button
        // comes back up (cleared on mouse-up). Fed here so a page's `button:active`/`a:active`
        // press styling actually shows — the pseudo-class was dead until it had this input.
        if let Some(page) = self.page.as_mut() {
            if let Some(hit) = page.a11y_tree().hit_test(doc_x, doc_y).map(|n| n.node) {
                page.set_active(Some(hit), &self.fonts, w);
            }
        }
        self.rerender();
    }

    /// Mouse-up on the page: if it was a tap (no meaningful drag), clear any selection and
    /// perform the click action; if it was a drag, keep the selection.
    fn finish_page_interaction(&mut self) {
        if !self.selecting {
            return;
        }
        self.selecting = false;
        let dragged = match (self.sel_start, self.sel_end) {
            (Some((sx, sy)), Some((ex, ey))) => (sx - ex).abs() > 3.0 || (sy - ey).abs() > 3.0,
            _ => false,
        };
        if dragged {
            self.rerender(); // finalize the highlighted selection
            return;
        }
        // A tap: no selection, run the click action at the anchor.
        if let Some((doc_x, doc_y)) = self.sel_start.take() {
            self.sel_end = None;
            self.perform_page_click(doc_x, doc_y);
        }
    }

    /// Tell the page where the pointer is, if it moved since the last time. `now` ignores the throttle (a press).
    fn flush_hover(&mut self, now: bool) {
        if !self.hover_pending || (!now && std::time::Instant::now() < self.hover_not_before) {
            return;
        }
        self.hover_pending = false;
        let (x, y) = (self.cursor.0, self.cursor.1 - self.chrome_top());
        // `MANUK_NO_GUI_HOVER=1` is the gate's red control.
        if y < 0.0 || std::env::var_os("MANUK_NO_GUI_HOVER").is_some() {
            return;
        }
        if let Some(tab) = self.iso.get_mut(&self.tab_id) {
            let u = tab.hover(x, y);
            self.apply_iso_update(u);
            return;
        }
        let width = self.viewport.width;
        let (sy, focus) = (self.scroll_y, self.focused_input);
        let started = std::time::Instant::now();
        let Some(page) = self.page.as_mut() else {
            return;
        };
        page.publish_view_state(0.0, sy, focus);
        if !page.dispatch_hover_at(x, y + sy, &self.fonts, width) {
            return;
        }
        self.apply_view_requests();
        self.handle_window_opens();
        self.pump_fetches();
        self.pump_websockets();
        self.handle_history_ops();
        if !self.drain_page_requests(true) {
            self.rerender();
        }
        self.hover_not_before = std::time::Instant::now() + started.elapsed() * 3;
    }

    /// The page-click action: fire JS listeners on the hit node (bubbling handles delegation),
    /// and unless a handler called `preventDefault`, perform the element's default action
    /// (follow a link, focus a field, submit, toggle).
    fn perform_page_click(&mut self, doc_x: f32, doc_y: f32) {
        if let Some(tab) = self.iso.get_mut(&self.tab_id) {
            // The renderer hit-tests, focuses, toggles and submits; where to go comes back off-thread (`IsoReady`)
            // and navigates THIS tab through `goto` (history).
            let u = tab.click_nav(doc_x, doc_y - self.scroll_y);
            self.iso_gesture = self.activation.take().map(|a| (self.tab_id, a));
            self.apply_iso_update(u);
            return;
        }
        let mut prevented = false;
        let width = self.viewport.width;
        let (sy, focus) = (self.scroll_y, self.focused_input);
        if let Some(page) = self.page.as_mut() {
            // The handler is about to read `window.scrollY` and `document.activeElement`; give
            // it the CURRENT ones, not the ones from page load.
            page.publish_view_state(0.0, sy, focus);
            // By POINT, not by node: a click landing inside an `<iframe>` must be translated into
            // that frame's own document and hit-tested there. Dispatching on the hit node would
            // fire a click on the frame BOX — which is not what the user pressed, and is why an
            // embedded payment or consent form could be re-rendered but never operated.
            prevented = !page.dispatch_click_at(doc_x, doc_y, &self.fonts, width);
        }
        // A handler may have scrolled the page (`scrollTo`, `scrollIntoView`) or moved focus.
        self.apply_view_requests();
        // A handler may have called window.open — open those as new tabs.
        self.handle_window_opens();
        // A handler may have copied to the clipboard (a "copy" button) — flush it to the OS.
        self.pump_clipboard();
        // A handler may have issued fetch/XHR — perform them and settle the page's Promises.
        self.pump_fetches();
        self.pump_websockets();
        // A handler may have routed client-side (history.pushState) — reflect it in the chrome.
        self.handle_history_ops();
        // A handler may have posted a cross-window message — route it to the target tab.
        self.pump_messages();
        // The default submit below fires the form itself, so the click's own queued submit is dropped.
        let default = (!prevented).then(|| self.classify_page_click(doc_x, doc_y));
        if matches!(default, Some(PageAction::Submit(_))) {
            if let Some(p) = self.page.as_ref() {
                p.discard_click_submits();
            }
        }
        if self.drain_page_requests(true) {
            return;
        }
        let Some(default) = default else {
            tracing::info!("click: default action prevented by page JS");
            self.rerender();
            return;
        };

        match default {
            PageAction::Media(node) => {
                self.blur_focused_input();
                tracing::info!("click: toggle media playback");
                if self.media.toggle(node) {
                    self.media_last_tick = std::time::Instant::now();
                    self.rerender();
                }
            }
            PageAction::Link(url) => {
                self.blur_focused_input();
                tracing::info!(url = %url, "click: follow link");
                self.goto(&url);
            }
            PageAction::FocusInput(node) => {
                // Focuses the new field and blurs the old one (fires its change/blur).
                self.focus_input(node);
                self.omnibox_open = false;
                tracing::info!("click: focused a text field");
                self.rerender();
            }
            PageAction::Submit(node) => {
                self.blur_focused_input();
                self.submit_owning_form(node);
            }
            PageAction::Toggle(node) => {
                self.toggle_checkbox(node);
            }
            PageAction::Clear => {
                self.blur_focused_input();
                self.rerender();
            }
        }
    }

    /// Decide what a page click does by hit-testing and walking up to the nearest actionable
    /// element (link / text field / button / checkbox). Immutable so the action can follow.
    fn classify_page_click(&self, doc_x: f32, doc_y: f32) -> PageAction {
        let Some(page) = self.page.as_ref() else {
            return PageAction::Clear;
        };
        let Some(hit) = page.a11y_tree().hit_test(doc_x, doc_y).map(|n| n.node) else {
            return PageAction::Clear;
        };
        let dom = page.dom();
        let mut cur = Some(hit);
        while let Some(n) = cur {
            match dom.tag_name(n) {
                Some("a") => {
                    if let Some(href) = dom.element(n).and_then(|e| e.attr("href")) {
                        if let Some(u) = resolve_href(&page.final_url, href) {
                            return PageAction::Link(u);
                        }
                    }
                }
                Some("input") => {
                    let ty = dom
                        .element(n)
                        .and_then(|e| e.attr("type"))
                        .unwrap_or("text")
                        .to_ascii_lowercase();
                    return match ty.as_str() {
                        "submit" | "button" | "image" => PageAction::Submit(n),
                        "checkbox" | "radio" => PageAction::Toggle(n),
                        "hidden" | "file" | "range" | "color" => PageAction::Clear,
                        _ => PageAction::FocusInput(n),
                    };
                }
                Some("textarea") => return PageAction::FocusInput(n),
                Some("button") => return PageAction::Submit(n),
                Some("video" | "audio")
                    if dom.element(n).is_some_and(|e| e.attr("controls").is_some()) =>
                {
                    return PageAction::Media(n);
                }
                _ => {}
            }
            cur = dom.parent(n);
        }
        PageAction::Clear
    }

    /// Toggle a checkbox/radio's `checked` attribute, relayout, repaint. A radio is
    /// exclusive: checking it clears every other radio with the same `name`.
    fn toggle_checkbox(&mut self, node: manuk_dom::NodeId) {
        let width = self.viewport.width;
        let eff = self.eff_zoom();
        if let Some(page) = self.page.as_mut() {
            let dom = page.dom();
            let is_radio = dom
                .element(node)
                .and_then(|e| e.attr("type"))
                .is_some_and(|t| t.eq_ignore_ascii_case("radio"));
            if is_radio {
                let name = dom
                    .element(node)
                    .and_then(|e| e.attr("name"))
                    .map(str::to_string);
                // Clear the whole radio group, then check this one.
                let group: Vec<manuk_dom::NodeId> = dom
                    .descendants(dom.root())
                    .filter(|&n| {
                        dom.tag_name(n) == Some("input")
                            && dom
                                .element(n)
                                .and_then(|e| e.attr("type"))
                                .is_some_and(|t| t.eq_ignore_ascii_case("radio"))
                            && dom
                                .element(n)
                                .and_then(|e| e.attr("name"))
                                .map(str::to_string)
                                == name
                    })
                    .collect();
                for n in group {
                    page.dom_mut().remove_attr(n, "checked");
                }
                page.dom_mut().set_attr(node, "checked", "");
            } else {
                let checked = dom
                    .element(node)
                    .is_some_and(|e| e.attr("checked").is_some());
                if checked {
                    page.dom_mut().remove_attr(node, "checked");
                } else {
                    page.dom_mut().set_attr(node, "checked", "");
                }
            }
            page.relayout_zoomed(&self.fonts, width, eff);
        }
        self.rerender();
    }

    /// Submit the form owning `node` (a button / submit input): build the GET URL from the
    /// form's successful controls and navigate. `method=post` and formless buttons are no-ops
    /// (logged), matching the agent's form model.
    fn submit_owning_form(&mut self, node: manuk_dom::NodeId) {
        let Some(form) = self
            .page
            .as_ref()
            .and_then(|page| manuk_agent::forms::owning_form(page.dom(), node))
        else {
            tracing::info!("submit: the control is in no form (ignored)");
            return;
        };

        // **Fire `submit` FIRST, and honour `preventDefault()`.**
        //
        // This was missing, and its absence broke essentially every modern form on the web. A form on a
        // React/Vue/Svelte page is not submitted by the browser at all: the page listens for `submit`,
        // cancels the default, and does its own `fetch`. With no event, that handler never ran — so we
        // performed the **full GET navigation the author had explicitly cancelled**, throwing away the
        // page and everything the user had typed. The site appeared to reload itself whenever anyone
        // pressed a button.
        let w = self.viewport.width;
        let proceed = match self.page.as_mut() {
            Some(p) => p.dispatch_submit(form, &self.fonts, w),
            None => true,
        };
        // The handler may have re-rendered the page — that is the entire point of intercepting submit.
        self.pump_fetches();
        self.pump_websockets();
        self.pump_messages();
        self.rerender();

        // W7.H9.b: a login submitted by a person offers to save it. `offer_save` needs the human activation
        // of this very click/Enter, so an agent- or script-driven submit never prompts.
        self.offer_save_prompt();

        // The handler may have navigated itself (`form.submit()`, `location =`), cancelled or not.
        if self.drain_page_requests(true) {
            return;
        }
        if !proceed {
            tracing::info!("submit: the page called preventDefault() — no navigation, as intended");
            return;
        }

        match self.form_submission(form) {
            Some(FormSubmission::Get(url)) => {
                tracing::info!(url = %url, "submit: form GET");
                self.goto(&url);
            }
            Some(FormSubmission::Post(post)) => {
                tracing::info!(url = %post.url, "submit: form POST");
                self.post_navigate(post);
            }
            None => {} // no page, or a non-navigable form — already logged by form_submission
        }
    }

    /// Decide how to submit `form`: a **GET** URL to navigate to, or an **urlencoded POST** body
    /// (the classic login/checkout case). `None` when there is no page, or the form can't be
    /// submitted here — a genuine error, or a `multipart/form-data` file upload, which goes through
    /// the OS file-picker path instead and must not be silently urlencoded (that would drop the
    /// files). Every `None` is logged so a form that does nothing never does so silently.
    fn form_submission(&self, form: manuk_dom::NodeId) -> Option<FormSubmission> {
        self.form_submission_with(form, None)
    }

    /// As [`form_submission`](Self::form_submission), carrying the **submitter** — the button that
    /// was clicked — so `<button name="action" value="delete">` reaches the server. Without it two
    /// buttons on one form post an identical body and the server cannot tell save from delete.
    fn form_submission_with(
        &self,
        form: manuk_dom::NodeId,
        submitter: Option<manuk_dom::NodeId>,
    ) -> Option<FormSubmission> {
        let page = self.page.as_ref()?;
        let base = &page.final_url;
        match manuk_agent::forms::submission_url(page.dom(), form, base) {
            Ok(url) => Some(FormSubmission::Get(url)),
            Err(manuk_agent::forms::SubmitError::PostUnsupported) => {
                // A POST with a file input is a multipart upload — handled by the file-picker path,
                // not here. Urlencoding it would drop the file, so refuse LOUDLY rather than send a
                // broken body.
                if !manuk_agent::forms::file_inputs(page.dom(), form).is_empty() {
                    tracing::info!(
                        "submit: form has a file input — a multipart upload is the picker's job, not a urlencoded POST"
                    );
                    return None;
                }
                match manuk_agent::forms::urlencoded_submission_with_submitter(
                    page.dom(),
                    form,
                    base,
                    submitter,
                ) {
                    Ok(p) => Some(FormSubmission::Post(p)),
                    Err(e) => {
                        tracing::warn!("submit: could not build the form POST body: {e}");
                        None
                    }
                }
            }
            Err(e) => {
                tracing::warn!("submit: {e}");
                None
            }
        }
    }

    /// Perform a top-level **POST navigation** (a native `<form method=post>` submission): stash the
    /// current page into the bfcache, point the URL bar at the action, record history, and fetch the
    /// action with the POST body off-thread. The result lands via `NavEvent::Fetched` and swaps in
    /// exactly as a GET navigation's page does.
    fn post_navigate(&mut self, post: manuk_agent::forms::UrlencodedPost) {
        // The submitting page is the SameSite initiator — captured BEFORE the URL bar is repointed,
        // so a cross-site auto-submitted form POST withholds the target's session cookie (CSRF).
        let initiator = self.url.clone();
        self.stash_current();
        self.url = post.url.clone();
        self.history.push(post.url.clone());
        self.start_post_nav(post.content_type, post.body, initiator);
    }

    /// **Perform what the page's scripts asked for while handling an event** — history ops,
    /// `form.submit()`/`requestSubmit()`, `location = …`. Called after every page event, not just
    /// during load. `user` = the event was a person's input. Returns whether a document navigation
    /// started (the caller then skips the default action).
    fn drain_page_requests(&mut self, user: bool) -> bool {
        if std::env::var("MANUK_NO_EVENT_NAV_DRAIN").is_ok_and(|v| v == "1") {
            return false;
        }
        self.handle_history_ops();
        let gen = self.nav_gen;
        self.pump_form_submits();
        if self.nav_gen != gen {
            return true;
        }
        if let Some(url) = self.page.as_ref().and_then(|p| p.take_script_navigation()) {
            if url != self.url {
                if user {
                    self.goto(&url);
                } else {
                    self.navigate_unprompted(&url, false);
                }
            }
        }
        self.nav_gen != gen
    }

    /// A navigation no input asked for. Bounded like the other redirect chains; a `redirect` replaces
    /// the current history entry, anything later is a new one.
    fn navigate_unprompted(&mut self, url: &str, redirect: bool) {
        if url == self.url || self.redirect_hops >= 5 {
            return;
        }
        self.redirect_hops += 1;
        tracing::info!(%url, hop = self.redirect_hops, "following a script navigation");
        self.goto_no_history(url);
        if redirect {
            self.history.replace_current(url.to_string());
        } else {
            self.history.push(url.to_string());
        }
    }

    /// Drain `form.submit()` / `form.requestSubmit()` calls that scripts queued.
    ///
    /// `submit()` does NOT fire the event (a script calling it has already decided); `requestSubmit()`
    /// does. The spec draws that distinction and it is not pedantry — one is "submit this", the other is
    /// "ask the page whether to submit this".
    fn pump_form_submits(&mut self) {
        let (direct, requested) = match self.page.as_ref() {
            Some(p) => p.take_form_submits(),
            None => (Vec::new(), Vec::new()),
        };
        let w = self.viewport.width;
        for (form, submitter) in requested {
            let proceed = match self.page.as_mut() {
                Some(p) => p.dispatch_submit(form, &self.fonts, w),
                None => true,
            };
            if proceed {
                self.navigate_form_with(form, submitter);
            }
        }
        for form in direct {
            self.navigate_form(form);
        }
    }

    /// Perform the navigation for a form, with no event — the caller has already decided.
    fn navigate_form(&mut self, form: manuk_dom::NodeId) {
        self.navigate_form_with(form, None)
    }

    /// As [`navigate_form`](Self::navigate_form), carrying the button that submitted it.
    fn navigate_form_with(
        &mut self,
        form: manuk_dom::NodeId,
        submitter: Option<manuk_dom::NodeId>,
    ) {
        match self.form_submission_with(form, submitter) {
            Some(FormSubmission::Get(url)) => self.goto(&url),
            Some(FormSubmission::Post(post)) => self.post_navigate(post),
            None => {} // already logged by form_submission
        }
    }

    /// Edit the focused text field: append `ch` (or handle backspace when `ch` is empty and
    /// `backspace` is set), update the DOM `value`, relayout, repaint.
    fn edit_focused_input(&mut self, ch: &str, backspace: bool) {
        let Some(node) = self.focused_input else {
            return;
        };
        let width = self.viewport.width;
        let zoom = self.eff_zoom();
        if let Some(page) = self.page.as_mut() {
            let mut val = page
                .dom()
                .element(node)
                .and_then(|e| e.attr("value"))
                .unwrap_or("")
                .to_string();
            if backspace {
                val.pop();
            } else {
                val.push_str(ch);
            }
            // Set the value AND fire an `input` event, so a controlled component (React `onChange`,
            // Vue `v-model`, Svelte `bind:value`) updates its state — otherwise it reverts the
            // keystroke on its next render and the field is unusable. (Was a bare `set_attr` that
            // fired nothing.)
            page.dispatch_input(node, &val, &self.fonts, width);
            // dispatch_input lays out at base zoom; restore the user's zoom (and render any DOM the
            // input handler mutated).
            if zoom != 1.0 {
                page.relayout_zoomed(&self.fonts, width, zoom);
            }
        }
        self.pump_fetches();
        self.drain_page_requests(true);
        self.rerender();
    }

    /// Focus a text field for typing, recording its value so a later blur can tell whether it
    /// changed. Blurs any previously-focused field first (focus moved away from it).
    fn focus_input(&mut self, node: manuk_dom::NodeId) {
        if self.focused_input == Some(node) {
            return;
        }
        self.blur_focused_input();
        self.focused_input = Some(node);
        self.focus_value = self
            .page
            .as_ref()
            .and_then(|p| p.dom().element(node).and_then(|e| e.attr("value")))
            .map(str::to_string)
            .or(Some(String::new()));
    }

    /// The currently-focused field lost focus (the user clicked away, tabbed out, submitted, or
    /// pressed Escape): fire its **commit** events — `change` if the value changed since focus, then
    /// `blur` — so a form's on-blur/on-change validation runs. No-op when nothing is focused.
    fn blur_focused_input(&mut self) {
        let Some(node) = self.focused_input.take() else {
            return;
        };
        let before = self.focus_value.take();
        let width = self.viewport.width;
        let zoom = self.eff_zoom();
        if let Some(page) = self.page.as_mut() {
            let now = page
                .dom()
                .element(node)
                .and_then(|e| e.attr("value"))
                .unwrap_or("")
                .to_string();
            let changed = before.as_deref() != Some(now.as_str());
            page.dispatch_blur(node, changed, &self.fonts, width);
            if zoom != 1.0 {
                page.relayout_zoomed(&self.fonts, width, zoom);
            }
        }
        self.rerender();
    }

    /// Submit the form owning the currently focused field (Enter in a text input). Enter commits the
    /// field first, so its `change`/`blur` fire (running any on-blur validation) before the submit.
    fn submit_focused_form(&mut self) {
        if let Some(node) = self.focused_input {
            self.blur_focused_input();
            self.submit_owning_form(node);
        }
    }

    /// Toolbar geometry, shared by `draw_chrome` and `handle_chrome_click` so the pixels a user
    /// sees and the regions that respond can never drift apart. Right-to-left: hamburger, bookmark
    /// star, zoom [+ / % / −]. Returns `(minus_x, pct_x, plus_x, star_x, hamburger_x, field_w)`.
    ///
    /// `w` is the surface width in the units the result is wanted in and `dpr` the scale of those
    /// units over CSS px: the chrome draws at `dpr = 1` into a [`Ui`] that scales it, and
    /// hit-testing asks in physical px (`dpr` = the display's ratio) — both read the same table.
    pub(crate) fn toolbar_geom(w: f32, dpr: f32) -> (f32, f32, f32, f32, f32, f32) {
        let hamburger_x = w - 30.0 * dpr;
        let star_x = w - 62.0 * dpr;
        let plus_x = w - 92.0 * dpr;
        let pct_x = w - 138.0 * dpr;
        let minus_x = w - 162.0 * dpr;
        // The address field ends where the right-hand controls begin.
        let field_w = (minus_x - 112.0 * dpr).max(20.0 * dpr);
        (minus_x, pct_x, plus_x, star_x, hamburger_x, field_w)
    }

    /// Where page content begins, in physical px at this window's scale factor.
    fn chrome_top(&self) -> f32 {
        chrome_top_for(self.dpr)
    }

    /// Whether the current page is bookmarked (drives the ★/☆ toggle).
    fn is_bookmarked(&self) -> bool {
        self.bookmarks.contains(&self.url)
    }

    /// Reload the current page (toolbar ○, Ctrl+R, F5).
    fn reload(&mut self) {
        let u = self.url.clone();
        if !u.is_empty() && u != "about:blank" {
            self.goto_no_history(&u);
        }
    }

    /// Toggle the bookmark for the current page **and show it** — the star flips immediately.
    /// (Before EPOCH-1/Tick-18 this only wrote a log line: the user saw nothing, so it read as
    /// broken. §1.8: a log line is not a UI.)
    fn toggle_bookmark(&mut self) {
        let title = self
            .page
            .as_ref()
            .map(|p| p.title.clone())
            .unwrap_or_default();
        let url = self.url.clone();
        if url.is_empty() || url == "about:blank" {
            return;
        }
        let on = self.bookmarks.toggle(&url, &title);
        self.toast = Some((
            if on {
                "Bookmarked".to_string()
            } else {
                "Bookmark removed".to_string()
            },
            std::time::Instant::now(),
        ));
        self.rerender();
        self.persist_bookmarks();
        tracing::info!(bookmarked = on, url = %url, "bookmark toggled");
    }

    /// Write the bookmarks to disk now — called on every toggle so a bookmark survives even a
    /// crash, not just a clean quit. Best-effort: a write failure is logged, never fatal.
    fn persist_bookmarks(&self) {
        if let Some(store) = &self.store {
            if let Err(e) = store.save_bookmarks(&self.bookmarks) {
                tracing::warn!("bookmark save failed: {e:#}");
            }
        }
    }

    /// Write the completed-downloads list to disk now — called after each save so the Downloads
    /// menu survives a crash, not just a clean quit. Best-effort: a write failure is logged.
    fn persist_downloads(&self) {
        if let Some(store) = &self.store {
            if let Err(e) = store.save_downloads(&self.downloads) {
                tracing::warn!("download-list save failed: {e:#}");
            }
        }
    }

    /// Put a download an isolated tab's broker saved into the Downloads menu, and persist the list.
    fn record_download(&mut self, path: &std::path::Path) {
        self.downloads.push(DownloadRecord {
            filename: path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
            bytes: std::fs::metadata(path).map_or(0, |m| m.len() as usize),
            path: path.to_path_buf(),
        });
        self.persist_downloads();
    }

    /// Record a completed navigation in the persistent visited-site history (for frecency-ranked
    /// omnibox autocomplete) and write it back to disk. Best-effort persistence: a write failure is
    /// logged, never fatal. `record` itself ignores `about:blank`/empty.
    fn record_visit(&mut self, url: &str, title: &str) {
        self.visited.record(url, title);
        if let Some(store) = &self.store {
            if let Err(e) = store.save_history(&self.visited) {
                tracing::warn!("history save failed: {e:#}");
            }
        }
    }

    /// FL.H2.e: put a document's title on the window.
    fn set_doc_title(&mut self, title: &str) {
        self.doc_title = Some((self.tab_id, title.to_string()));
        if let Some(win) = &self.window {
            win.set_title(&format!("{title} — manuk"));
        }
    }

    /// FL.H2.e: **navigation commit** — the document has arrived. The title, address bar, tab record and history follow
    /// it now, not after its scripts and subresources.
    fn commit_navigation(&mut self, url: String, title: String) {
        if title_sync_off() {
            return;
        }
        let title = if title.is_empty() { url.clone() } else { title };
        self.url = url.clone();
        if !self.omnibox_open {
            self.omnibox_input = url.clone();
        }
        self.set_doc_title(&title);
        self.browser
            .set_loaded(self.tab_id, url.clone(), title.clone(), 0.0);
        self.record_visit(&url, &title);
        self.committed = Some(url);
        self.rerender();
    }

    /// Record a finished load, unless its commit already counted the visit (then only the title is refreshed).
    fn record_loaded_visit(&mut self, url: &str, title: &str) {
        if self.committed.take().as_deref() == Some(url) {
            self.retitle_visit(url, title);
        } else {
            self.record_visit(url, title);
        }
    }

    fn retitle_visit(&mut self, url: &str, title: &str) {
        self.visited.retitle(url, title);
        if let Some(store) = &self.store {
            if let Err(e) = store.save_history(&self.visited) {
                tracing::warn!("history save failed: {e:#}");
            }
        }
    }

    /// FL.H2.e: keep the window title following `document.title` after the load. Cheap when nothing moved.
    fn sync_title(&mut self) {
        if title_sync_off() {
            return;
        }
        let (title, height) = match self.iso.get(&self.tab_id) {
            Some(t) if t.is_loading() || !t.is_live() => return,
            Some(t) => (t.title.clone(), t.content_height),
            None => {
                let Some(p) = self.page.as_mut() else { return };
                let key = (self.tab_id, self.nav_gen, p.dom().mutation_seq());
                if self.title_key == Some(key) {
                    return;
                }
                self.title_key = Some(key);
                p.refresh_title();
                (p.title.clone(), p.content_height)
            }
        };
        let title = if title.is_empty() {
            self.url.clone()
        } else {
            title
        };
        if self
            .doc_title
            .as_ref()
            .is_some_and(|(id, t)| *id == self.tab_id && *t == title)
        {
            return;
        }
        self.set_doc_title(&title);
        let url = self.url.clone();
        self.retitle_visit(&url, &title);
        self.browser.set_loaded(self.tab_id, url, title, height);
    }

    /// Write settings to disk now — called when the user changes one (today: per-origin zoom).
    /// Best-effort: a write failure is logged, never fatal.
    fn persist_settings(&self) {
        if let Some(store) = &self.store {
            if let Err(e) = store.save_settings(&self.settings) {
                tracing::warn!("settings save failed: {e:#}");
            }
        }
    }

    /// The zoom remembered for the page currently in the URL bar — its origin's stored zoom, or the
    /// default. Applied on navigation so every site opens at the zoom the user last set for it.
    fn remembered_zoom(&self) -> f32 {
        chrome::origin_key(&self.url)
            .and_then(|k| self.settings.zoom_by_origin.get(&k).copied())
            .unwrap_or(self.settings.default_zoom)
    }

    /// A click within the chrome band: back / forward / reload, zoom, bookmark, menu, or the field.
    fn handle_chrome_click(&mut self, x: f32) {
        let w = self.viewport.width;
        let d = self.dpr;
        let (minus_x, _pct_x, plus_x, star_x, hamburger_x, _fw) = Self::toolbar_geom(w, d);

        // Right-hand controls first (they sit inside the old "address field" region).
        if x >= hamburger_x - 10.0 * d {
            self.menu_open = !self.menu_open;
            self.rerender();
            return;
        }
        if x >= star_x - 8.0 * d && x < star_x + 20.0 * d {
            self.toggle_bookmark();
            return;
        }
        // Chromium-style zoom: − and + side by side, click either repeatedly.
        if x >= plus_x - 6.0 * d && x < plus_x + 20.0 * d {
            self.apply_zoom(chrome::zoom_in(self.zoom));
            self.rerender();
            return;
        }
        if x >= minus_x - 6.0 * d && x < minus_x + 20.0 * d {
            self.apply_zoom(chrome::zoom_out(self.zoom));
            self.rerender();
            return;
        }
        let x = x / d; // the nav buttons sit on the left, in CSS px
        if x < 30.0 {
            if let Some(u) = self.history.back().map(str::to_string) {
                // R2: instant restore from bfcache, else a fresh load.
                if !self.restore_from_bfcache(&u) {
                    self.goto_no_history(&u);
                }
            }
        } else if x < 56.0 {
            if let Some(u) = self.history.forward().map(str::to_string) {
                if !self.restore_from_bfcache(&u) {
                    self.goto_no_history(&u);
                }
            }
        } else if x < 92.0 {
            self.reload();
        } else {
            // Focus the address field: open the omnibox pre-filled with the current URL.
            self.focus_omnibox();
        }
    }

    /// R1 — begin loading `self.url`. The **main-document fetch** (the dominant blocking wait:
    /// DNS + TLS + TTFB + download) runs **off-thread** on the shared runtime; the UI thread
    /// keeps rendering the current page and stays live to chrome input. On completion a
    /// `NavEvent::Fetched` wakes the event loop and [`Self::finish_load`] builds the page. The
    /// blank/home page has no document and is handled inline (instant). Each fetch is tagged
    /// with `nav_gen`, so navigating again cancels the stale one (its result is discarded).
    fn start_fetch(&mut self) {
        let (w, h) = match &self.gpu {
            Some(g) => (g.config.width, g.config.height),
            None => (self.width, 768),
        };
        if self.url.is_empty() || self.url == "about:blank" {
            self.page = None;
            self.loading = false;
            self.viewport = Viewport::new(w as f32, (h as f32 - self.chrome_top()).max(1.0));
            if let Some(win) = &self.window {
                win.set_title("New Tab — manuk");
            }
            self.scroll_y = 0.0;
            self.rerender();
            return;
        }
        // W7.S6.a.c.a: an http(s) tab goes to its own renderer process; everything else stays in-process.
        if crate::iso_surface::enabled() && crate::iso_surface::isolatable(&self.url) {
            self.iso_load();
            return;
        }
        self.iso.remove(&self.tab_id);
        self.nav_gen += 1;
        // The players are keyed by NodeId into the OUTGOING DOM. Kept across a navigation they
        // would hand the next page's nodes the previous page's video.
        self.media.clear();
        // Dropping the stream stops the device; the next page's media re-probes it.
        self.audio_out = None;
        self.audio_tried = false;
        // Dropping every sender closes the old page's sockets: a live-chat socket must not keep
        // streaming into a document the user has navigated away from.
        self.ws_send.clear();
        let gen = self.nav_gen;
        self.loading = true;
        let url = self.url.clone();
        let proxy = self.proxy.clone();
        self.rt.spawn(async move {
            // DEBT-1: fetch the document AND all its subresources (scripts, CSS, images) here,
            // off the UI thread. The UI thread then builds the page with zero network calls.
            let committer = proxy.clone();
            let result = manuk_page::prefetch_document_committing(&url, move |url, title| {
                let _ = committer.send_event(NavEvent::Committed {
                    gen,
                    url: url.to_string(),
                    title: title.to_string(),
                });
            })
            .await
            .map_err(|e| format!("{e:#}"));
            let _ = proxy.send_event(NavEvent::Fetched { gen, result });
        });
        self.rerender(); // keep the old page visible; chrome stays responsive during the fetch
    }

    /// Start a top-level **POST navigation** off-thread (a native `<form method=post>` submission).
    /// Mirrors [`start_fetch`](Self::start_fetch), but issues a POST with `content_type` + `body`
    /// (`prefetch_document_post`, which follows the login flow's POST→redirect→GET). The result
    /// flows through the same `NavEvent::Fetched` path, so the page swaps in identically to a GET.
    /// The caller has already stashed the outgoing page, set `self.url`, and recorded history.
    fn start_post_nav(&mut self, content_type: String, body: String, initiator: String) {
        if crate::iso_surface::enabled() && crate::iso_surface::isolatable(&self.url) {
            // The renderer is the initiator: it POSTs on behalf of the page it is showing.
            self.iso_load_with(Some(manuk_isolation::proto::PostForm {
                url: self.url.clone(),
                content_type,
                body,
            }));
            return;
        }
        self.nav_gen += 1;
        // The players are keyed by NodeId into the OUTGOING DOM. Kept across a navigation they
        // would hand the next page's nodes the previous page's video.
        self.media.clear();
        // Dropping the stream stops the device; the next page's media re-probes it.
        self.audio_out = None;
        self.audio_tried = false;
        // Dropping every sender closes the old page's sockets: a live-chat socket must not keep
        // streaming into a document the user has navigated away from.
        self.ws_send.clear();
        let gen = self.nav_gen;
        self.loading = true;
        let url = self.url.clone();
        let proxy = self.proxy.clone();
        self.rt.spawn(async move {
            let committer = proxy.clone();
            let result = manuk_page::prefetch_document_post(
                &url,
                &content_type,
                body.into_bytes(),
                Some(&initiator),
                move |url, title| {
                    let _ = committer.send_event(NavEvent::Committed {
                        gen,
                        url: url.to_string(),
                        title: title.to_string(),
                    });
                },
            )
            .await
            .map_err(|e| format!("{e:#}"));
            let _ = proxy.send_event(NavEvent::Fetched { gen, result });
        });
        self.rerender(); // keep the old page visible; chrome stays responsive during the POST
    }

    /// R1 — build the page from the off-thread-fetched document and swap it in (on the UI
    /// thread, since `Page`/`FontContext` are `!Send`). External-stylesheet/image fetches
    /// still `block_on` here (a shorter, HTTP-cached + preload-warmed wait — off-threading
    /// that phase too is the documented follow-on).
    fn finish_load(&mut self, html: String, final_url: String) {
        let (w, h) = match &self.gpu {
            Some(g) => (g.config.width, g.config.height),
            None => (self.width, 768),
        };
        // Open this site at the zoom the user last set for it (per-origin, as a real browser does).
        // Set BEFORE the build, which lays the page out at `self.zoom`.
        self.zoom = self.remembered_zoom();
        // Identity BEFORE the build, not after it. The post-build `set_identity` below cannot help a
        // script that reads `window.opener` at LOAD time — which every popup-login SDK does — because
        // by then those scripts have already run against a null opener.
        self.seed_pending_identity();
        let Some(page) = self.build_page_contained(&html, &final_url, w) else {
            // The page's own content brought its build down. Show that, and keep the browser — and
            // every other tab — alive. This is the Bar 0 contract.
            tracing::error!(%final_url, "navigation panicked and was CONTAINED — showing an error page");
            self.show_error(
                &final_url,
                "This page could not be displayed (the renderer failed on it).",
            );
            return;
        };
        self.set_doc_title(&page.title);
        self.viewport = Viewport::new(w as f32, (h as f32 - self.chrome_top()).max(1.0));
        self.viewport.content_height = page.content_height;
        self.browser.set_loaded(
            self.tab_id,
            page.final_url.clone(),
            page.title.clone(),
            page.content_height,
        );
        // Record the visit for frecency-ranked omnibox autocomplete (persistent across restart).
        self.record_loaded_visit(&page.final_url, &page.title);
        self.page = Some(page);
        self.scroll_y = 0.0;
        self.loading = false;
        // Seed this tab's window identity (own id + opener) so postMessage source + window.opener
        // resolve before any load-time script posts a message.
        let win = self.win_id_for(self.tab_id);
        let opener = self.tab_opener.get(&self.tab_id).copied().unwrap_or(0);
        if let Some(p) = self.page.as_ref() {
            p.set_identity(win, opener);
        }
        // The page's load scripts may have kicked off fetch/XHR (SPA data hydration) — perform
        // and settle them so the first paint reflects the fetched data.
        self.pump_fetches();
        self.pump_websockets();
        // Load scripts may also have routed (history.replaceState on boot) — reflect it.
        self.handle_history_ops();
        // ...and may have posted to their opener (the OAuth popup pattern) — route it.
        self.pump_messages();
        if self.follow_meta_refresh() || self.follow_script_navigation() {
            return;
        }
        self.rerender();
    }

    /// **Perform the document's `<meta http-equiv="refresh">`**, if it has one. Returns `true` when
    /// a navigation was started, in which case the caller must not paint the page it is about to
    /// leave.
    ///
    /// A declarative refresh is the oldest redirect on the web and it is still how corporate
    /// portals, payment gateways and domain moves land the user somewhere else. This engine handled
    /// exactly one `http-equiv` — CSP — so those pages rendered their stub, usually an empty
    /// `<body>`, and stopped. **Three of the 200-site CrUX trend corpus are such a stub as their
    /// HOMEPAGE** (`secure.paymentech.com` at 222 bytes, `www.datacareservices.com` at 104,
    /// `linxonline.co.pierce.wa.us`).
    ///
    /// ⚠ **A REFRESH IS THE EASIEST INFINITE LOOP ON THE WEB** and nothing about it looks like one:
    /// no script runs, nothing throws, the page simply loads again. Three guards, and each answers a
    /// different loop:
    ///
    /// * **the hop bound** — A → B → A → B … , reset only by a navigation the user initiated;
    /// * **the self-target refusal** — `content="0"` means *reload this document*, which at zero
    ///   delay is a spin with no exit;
    /// * **the delay gate** — see the residue below.
    ///
    /// ⚠ **RESIDUE, NAMED: ONLY A SUB-SECOND REFRESH IS FOLLOWED.** A `content="5;url=…"` is a page
    /// asking to be *read* first, and honouring it instantly would yank the document out from under
    /// the user — strictly worse than not following it. Doing it properly needs a timer the shell
    /// does not yet expose to a page-owned deadline. Every redirect stub in the corpus is `0` or
    /// `1`, so this is the whole of the pattern and none of the polling case.
    fn follow_meta_refresh(&mut self) -> bool {
        let Some((secs, url)) = self.page.as_ref().and_then(|p| p.meta_refresh()) else {
            return false;
        };
        if secs >= 1.0 {
            tracing::info!(%url, secs, "meta refresh with a visible delay — not followed (residue)");
            return false;
        }
        if url == self.url {
            tracing::info!(%url, "meta refresh targets THIS document at zero delay — refusing the spin");
            return false;
        }
        if self.redirect_hops >= 5 {
            tracing::warn!(%url, "meta refresh chain exceeded 5 hops — stopping, this is a loop");
            return false;
        }
        self.redirect_hops += 1;
        tracing::info!(%url, hop = self.redirect_hops, "following <meta http-equiv=refresh>");
        // No history entry: a redirect stub is not somewhere the user asked to be, and leaving it in
        // the back stack makes Back bounce off it straight back to the destination.
        self.goto_no_history(&url);
        true
    }

    /// **Perform the navigation the document's SCRIPTS asked for** — `location.href = "/x"` and its
    /// three siblings. Returns `true` when a navigation was started.
    ///
    /// The imperative twin of [`Self::follow_meta_refresh`], and it shares that method's hop counter
    /// on purpose: a chain that alternates a `<meta refresh>` with a scripted redirect is ONE
    /// redirect chain, and two counters would each see half of it and let it run twice as long.
    ///
    /// ⚠⚠⚠ **THIS IS THE MOST COMMON REDIRECT IDIOM ON THE WEB AND THE SHELL COULD NOT FOLLOW IT.**
    /// `Page::take_script_navigation` documents the four spellings and how each one silently did
    /// nothing. `house.udn.com` in the 200-site CrUX trend corpus is 195 bytes of exactly this and
    /// nothing else: the user typed the address and got a blank page.
    ///
    /// ⚠ No delay gate, and the asymmetry with `follow_meta_refresh` is deliberate: a `<meta
    /// refresh>` carries a time the author chose and a page asking to be READ first must be, while
    /// an imperative assignment has no such argument — it is immediate in every browser.
    fn follow_script_navigation(&mut self) -> bool {
        let Some(url) = self.page.as_ref().and_then(|p| p.take_script_navigation()) else {
            return false;
        };
        if url == self.url {
            tracing::info!(%url, "script navigated to THIS document — refusing the spin");
            return false;
        }
        if self.redirect_hops >= 5 {
            tracing::warn!(%url, "redirect chain exceeded 5 hops — stopping, this is a loop");
            return false;
        }
        self.redirect_hops += 1;
        tracing::info!(%url, hop = self.redirect_hops, "following a script navigation");
        // `location.replace` and `location.href =` differ in whether the CURRENT entry survives, and
        // this does not yet distinguish them. No history entry is the conservative half: a redirect
        // stub left in the back stack makes Back bounce off it straight back to the destination,
        // which is the worse of the two errors. Named residue, not an oversight.
        self.goto_no_history(&url);
        true
    }

    /// L04 — the navigation resolved to a **download** (server said attachment / binary). The net
    /// layer already **streamed the file to disk** (at `path`, size `bytes`) — never buffering it in
    /// RAM nor holding it to the document deadline — so here we only record it for the menu and
    /// restore the page the user was on: a download must not replace the current page or leave the
    /// URL bar pointing at the file. Best-effort restore via the previous history entry (re-fetched
    /// from the HTTP cache); if there's none, fall back to a blank page.
    fn finish_download(&mut self, filename: String, path: std::path::PathBuf, bytes: u64) {
        tracing::info!(file = %path.display(), bytes, "download saved");
        self.downloads.push(DownloadRecord {
            filename: path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or(filename),
            path,
            bytes: bytes as usize,
        });
        self.persist_downloads();
        // Undo the navigation the download rode in on: go back to the prior page.
        if let Some(prev) = self.history.back().map(str::to_string) {
            self.goto_no_history(&prev);
        } else {
            self.url = "about:blank".to_string();
            self.start_fetch();
        }
    }

    /// Build a fully-laid-out [`Page`] from fetched HTML (parse → external CSS/images → relayout
    /// at the current zoom). Shared by [`finish_load`](Self::finish_load) (which then displays it)
    /// and the L32 prerender path (which stashes it into the bfcache). `Page`/`FontContext` are
    /// `!Send`, so this runs on the UI thread; only the network fetch that produced `html` was
    /// off-thread.
    /// DEBT-1 — the navigation completion path. Identical to [`finish_load`] except the page is
    /// built from already-fetched subresources, so **the UI thread never blocks on the network**.
    fn finish_load_prefetched(&mut self, pre: manuk_page::Prefetched) {
        let (w, h) = match &self.gpu {
            Some(g) => (g.config.width, g.config.height),
            None => (self.width, 768),
        };
        // Per-origin zoom, set BEFORE the build (which lays out at `self.zoom`). See `finish_load`.
        self.zoom = self.remembered_zoom();
        self.seed_pending_identity(); // see `finish_load` — before the build, not after.
        let final_url = pre.final_url.clone();
        let Some(page) = self.build_prefetched(pre, w) else {
            // Same Bar 0 contract as `finish_load`: the page's content brought its build down —
            // this tab shows the error page, the browser and every other tab live on.
            tracing::error!(%final_url, "prefetched navigation panicked and was CONTAINED — showing an error page");
            self.loading = false;
            self.show_error(
                &final_url,
                "This page could not be displayed (the renderer failed on it).",
            );
            return;
        };
        self.set_doc_title(&page.title);
        self.viewport = Viewport::new(w as f32, (h as f32 - self.chrome_top()).max(1.0));
        self.viewport.content_height = page.content_height;
        self.browser.set_loaded(
            self.tab_id,
            page.final_url.clone(),
            page.title.clone(),
            page.content_height,
        );
        self.record_loaded_visit(&page.final_url, &page.title);
        self.page = Some(page);
        self.scroll_y = 0.0;
        self.loading = false;
        let win = self.win_id_for(self.tab_id);
        let opener = self.tab_opener.get(&self.tab_id).copied().unwrap_or(0);
        if let Some(p) = self.page.as_ref() {
            p.set_identity(win, opener);
        }
        self.pump_fetches();
        self.pump_websockets();
        self.handle_history_ops();
        self.pump_messages();
        self.pump_form_submits();
        // Before the paint and before the deferred scripts: a redirect stub has nothing worth
        // showing and nothing worth running, and painting it is the flash of an empty page the user
        // never asked to see.
        if self.follow_meta_refresh() || self.follow_script_navigation() {
            return;
        }
        self.rerender();
        // The document is on screen NOW. Only then do the deferred scripts run and the images load.
        self.run_deferred_scripts();
        self.spawn_image_load();
        self.spawn_media_load();
        self.spawn_iframe_load();
    }

    /// Fetch each `<video>`/`<audio>`'s media on a background task. **After first paint**, for the
    /// same reason images and iframes are: a video file is the largest thing on the page by an
    /// order of magnitude, and an article must never wait on one.
    ///
    /// Mirrors [`Self::spawn_image_load`] deliberately, with one difference that is the whole point
    /// of `pending_media_urls` returning pairs: the **`NodeId` travels with the request**, because
    /// the frames that come back belong to one specific element rather than to every node naming
    /// the URL. See `shell::media` for why a player cannot be shared the way a bitmap can.
    fn spawn_media_load(&mut self) {
        let Some(page) = self.page.as_ref() else {
            return;
        };
        let wanted: Vec<(manuk_dom::NodeId, String)> = page
            .pending_media_urls()
            .into_iter()
            .filter(|(node, _)| !self.media.has(*node))
            .collect();
        if wanted.is_empty() {
            return;
        }
        let gen = self.nav_gen;
        let tab = self.tab_id;
        let proxy = self.proxy.clone();
        self.rt.spawn(async move {
            for (node, url) in wanted {
                // A fetch that fails still reports — as empty bytes, which decode to a failure and
                // reach the page as `error = MEDIA_ERR_SRC_NOT_SUPPORTED`. Dropping it silently
                // (the obvious `continue`) leaves the element in its spec-initial `error === null`
                // forever, which reads to every player as "still loading" and hangs the fallback
                // that a 404 on a video file is supposed to trigger.
                let bytes = manuk_page::fetch_media_bytes(&url)
                    .await
                    .unwrap_or_default();
                let _ = proxy.send_event(NavEvent::MediaReady {
                    gen,
                    tab,
                    node,
                    bytes,
                });
            }
        });
    }

    /// A media resource arrived. Decode it, bind it to its element, and paint the first frame.
    fn finish_media(
        &mut self,
        gen: u64,
        tab: manuk_compositor::TabId,
        node: manuk_dom::NodeId,
        bytes: Vec<u8>,
    ) {
        // A stale response must not land in a page the user has since navigated away from — the
        // `NodeId` would be resolved against a DOM that no longer exists.
        if gen != self.nav_gen || tab != self.tab_id {
            return;
        }
        // A `<video controls>` without `autoplay` waits for the person to press play (a click on it,
        // `PageAction::Media`); a bare `<video>` has no way to be started by hand, so it still plays.
        let autoplay = self.page.as_ref().is_none_or(|p| {
            p.dom()
                .element(node)
                .is_none_or(|e| e.attr("autoplay").is_some() || e.attr("controls").is_none())
        });
        let ok = self.media.load_with(node, &bytes, autoplay);
        // Tell the PAGE either way. A failure is the more important report of the two: it is what
        // lets a site show its fallback instead of a dead player, and it is the half a driver that
        // only reports success silently drops.
        // `gui` and `spidermonkey` are independent features, so a `--features gui` build with no JS
        // engine is a real configuration — and one with no `error` property for anyone to read.
        #[cfg(feature = "_sm")]
        if let Some(page) = self.page.as_mut() {
            page.set_media_outcome(node, ok);
        }
        if !ok {
            return; // recorded as a known failure inside `load`; never re-requested
        }
        self.advance_media();
        // The first frame is owed to the screen now: `advance_media` only marks the paint pending, and
        // an idle window (no input, nothing animating) never redraws on its own.
        self.rerender();
    }

    /// Push the current frame of every playing video into the page, and repaint only if the
    /// picture actually changed. Called once per frame from the redraw path.
    ///
    /// When the output device is bound, its feed is the A/V-sync master clock and the wall-clock
    /// delta is only the fallback — `MediaSet::advance` documents the mastery rules (tick 351).
    fn advance_media(&mut self) {
        // The MSE join (tick 349): streams the page's players appended since the last frame.
        // Publish-driven — an empty drain is a `Vec::new()` — and it must run BEFORE the
        // `is_empty` early-out below, because the first stream of a page with no progressive
        // media is exactly the case where `self.media` is still empty.
        #[cfg(feature = "_sm")]
        {
            let streams = match self.page.as_mut() {
                Some(p) => p.take_mse_media(),
                None => Vec::new(),
            };
            for (node, bytes) in streams {
                if self.media.load_mse(node, &bytes) {
                    self.needs_paint = true;
                }
            }
            // Live media-IDL writes (tick 360): the mute button / volume slider channel.
            let props = match self.page.as_mut() {
                Some(p) => p.take_media_props(),
                None => Vec::new(),
            };
            for (node, prop, value) in props {
                self.media.apply_prop(node, &prop, value);
            }
        }
        if self.media.is_empty() {
            return;
        }
        // Bind the output device to the first audio-carrying stream, once per page (tick 350);
        // from tick 370 every LATER feed joins the same device's mixer, so two playing elements
        // are both audible. A failed probe (no sound hardware) is remembered: video plays
        // silently, and the browser does not interrogate the hardware again every frame.
        if self.audio_out.is_none() && !self.audio_tried {
            if let Some(feed) = self.media.any_audio_feed() {
                self.audio_out = crate::audio::AudioOut::open(feed);
                self.audio_tried = true;
            }
        }
        if let Some(out) = self.audio_out.as_ref() {
            for feed in self.media.audio_feeds() {
                out.add(&feed);
            }
        }
        let now = std::time::Instant::now();
        let dt = now.duration_since(self.media_last_tick).as_secs_f64();
        self.media_last_tick = now;
        // The A/V-sync master-SET (ticks 351/370): the feeds the device's mixer is actually
        // consuming. `None` when no device bound — the wall clock stays the honest fallback.
        let master: Option<Vec<_>> = self
            .audio_out
            .as_ref()
            .and_then(|o| o.mixer().lock().ok().map(|m| m.clone()));
        let Some(page) = self.page.as_mut() else {
            return;
        };
        if self.media.advance(dt, page, master.as_deref()) {
            self.needs_paint = true;
        }
    }

    /// Fetch each `<iframe>`'s document on a background task. **After first paint**, always: an iframe is
    /// the single most likely thing on a page to be slow, and 23% of pages have one.
    fn spawn_iframe_load(&mut self) {
        let Some(page) = self.page.as_ref() else {
            return;
        };
        let frames = page.pending_iframes();
        if frames.is_empty() {
            return;
        }
        let gen = self.nav_gen;
        let tab = self.tab_id;
        for (node, url, _w, _h) in frames {
            let proxy = self.proxy.clone();
            let id = node.0 as usize;
            self.rt.spawn(async move {
                match manuk_net::fetch(&url).await {
                    Ok(resp) => {
                        let html = resp.decoded_text();
                        let final_url = resp.final_url.to_string();
                        let _ = proxy.send_event(NavEvent::IframeReady {
                            gen,
                            tab,
                            node: id,
                            html,
                            url: final_url,
                        });
                    }
                    // Named, never swallowed (G_SILENT_FAIL). An embed that silently shows nothing is
                    // indistinguishable from a page that has no embed.
                    Err(e) => tracing::warn!(%url, "iframe document fetch failed: {e}"),
                }
            });
        }
    }

    /// An iframe's document arrived: render it into its box and repaint.
    fn finish_iframe(
        &mut self,
        gen: u64,
        tab: manuk_compositor::TabId,
        node: usize,
        html: String,
        url: String,
    ) {
        if gen != self.nav_gen || tab != self.tab_id {
            return; // a stale embed must not land in a page the user has navigated away from
        }
        if let Some(p) = self.page.as_mut() {
            p.render_iframe(manuk_dom::NodeId(node as u64), &html, &url, &self.fonts, 0);
        }
        self.rerender();
    }

    /// Run the page's `defer` / `async` / `module` scripts — **after** it has been painted — and
    /// repaint if they changed anything.
    ///
    /// This is synchronous on the UI thread, which is where script execution has to happen (the JS
    /// context owns the DOM). It is not free — on a news front page it is seconds of ad and analytics
    /// JavaScript — but the user is now *reading the article* while it runs, instead of watching a blank
    /// window, and that is the entire point. Making the execution itself yield is a separate problem
    /// with a separate name (a cancellable long task), and it is not this one.
    fn run_deferred_scripts(&mut self) {
        guarded(
            self,
            "deferred scripts",
            |a| a.run_deferred_scripts_inner(),
            |a| a.fail_tab("A script on this page crashed the page."),
        );
    }

    /// Replace a tab whose event handling panicked with the error page.
    fn fail_tab(&mut self, message: &str) {
        let url = self.url.clone();
        self.show_error(&url, message);
    }

    fn run_deferred_scripts_inner(&mut self) {
        let (w, _h) = match &self.gpu {
            Some(g) => (g.config.width, g.config.height),
            None => (self.width, 768),
        };
        let mut ran = match self.page.as_mut() {
            Some(p) => p.run_deferred_scripts(&self.fonts, w as f32),
            None => 0,
        };
        // W7.H1: parsing is done and the deferred scripts have run — that IS DOMContentLoaded, and
        // `load` follows. Every other load path (`Page::load`, `load_async`, `from_prefetched`)
        // fires both; the GUI's split path fired neither, so any app that boots from
        // `DOMContentLoaded`/`load` (Mastodon, most Vite/Webpack shells) stayed an empty root.
        if let Some(p) = self.page.as_mut() {
            p.fire_lifecycle("DOMContentLoaded", &self.fonts, w as f32);
            p.fire_lifecycle("load", &self.fonts, w as f32);
            ran += 1;
        }
        if ran == 0 {
            return;
        }
        if let Some(p) = self.page.as_ref() {
            self.viewport.content_height = p.content_height;
        }
        self.pump_fetches();
        self.pump_websockets();
        self.handle_history_ops();
        self.pump_messages();
        // W7.H5.2: a redirect asked for from DOMContentLoaded/load (jQuery-ready / Drupal behaviors:
        // europa.eu `location.replace`s to the browser language there) was taken and dropped, because
        // the window only looked right after the blocking scripts. Same rules, same hop counter.
        let gen = self.nav_gen;
        self.pump_form_submits();
        if self.nav_gen != gen || self.follow_script_navigation() {
            return;
        }
        self.rerender();
    }

    /// Fetch the page's images on a background task and apply them when they land.
    ///
    /// Called only *after* the page has been painted. The URL list is taken on the UI thread (a cheap
    /// DOM walk, no network); the fetch and decode happen off-thread on owned data — not one `Rc`
    /// crosses the boundary, because an `Rc` held across an `.await` would make the future `!Send` and
    /// pin it right back to the UI thread, which is the mistake this exists to undo.
    fn spawn_image_load(&mut self) {
        let Some(page) = self.page.as_ref() else {
            return;
        };
        // W7.H5: CSS `url()` backgrounds ride the same task — `apply_images_by_url` binds both.
        let mut urls = page.pending_image_urls();
        for u in page.pending_background_urls() {
            if !urls.contains(&u) {
                urls.push(u);
            }
        }
        if urls.is_empty() {
            return;
        }
        let gen = self.nav_gen;
        let tab = self.tab_id;
        let proxy = self.proxy.clone();
        self.rt.spawn(async move {
            // Two decoders, one map: the page decodes what `image` reads; the raw remainder is
            // the shell-lane formats (AVIF over rav1d — tick 355), decoded HERE, off the UI
            // thread, and merged before the event lands.
            let (mut images, raws) = manuk_page::fetch_image_urls_with_raw(urls).await;
            images.extend(crate::media::decode_raw_images(raws));
            if !images.is_empty() {
                let _ = proxy.send_event(NavEvent::ImagesReady { gen, tab, images });
            }
        });
    }

    /// Apply images that landed after first paint, then repaint ONCE.
    fn finish_images(
        &mut self,
        gen: u64,
        tab: manuk_compositor::TabId,
        images: std::collections::HashMap<String, manuk_paint::DecodedImage>,
    ) {
        // A stale response must not land in a page the user has since navigated away from.
        if gen != self.nav_gen || tab != self.tab_id {
            return;
        }
        let (w, h) = match &self.gpu {
            Some(g) => (g.config.width, g.config.height),
            None => (self.width, 768),
        };
        let filled = match self.page.as_mut() {
            Some(p) => p.apply_images_by_url(images, &self.fonts, w as f32),
            None => 0,
        };
        if filled == 0 {
            return;
        }
        // The layout reflowed (an `<img>` without intrinsic dimensions changes the box it sits in —
        // which is what happens in a real browser too), so the scroll extent moved with it.
        if let Some(p) = self.page.as_ref() {
            self.viewport.content_height = p.content_height;
        }
        let _ = h;
        self.rerender();
    }

    /// **DEBT-1: builds a page with ZERO network calls** — the subresources were already fetched
    /// off-thread into [`manuk_page::Prefetched`]. This used to `block_on` twice (external scripts,
    /// then external CSS) *on the UI thread*, freezing the window for the whole round-trip. That is
    /// what made the reload button lag.
    /// Seed the identity the next page built on this thread is born with, so its load-time scripts
    /// can read `window.opener`.
    fn seed_pending_identity(&mut self) {
        let win = self.win_id_for(self.tab_id);
        let opener = self.tab_opener.get(&self.tab_id).copied().unwrap_or(0);
        manuk_page::set_pending_identity(win, opener);
    }

    fn build_prefetched(&self, pre: manuk_page::Prefetched, w: u32) -> Option<Page> {
        // **Only the scripts that BLOCK paint.** The deferred ones — `defer`, `async`, and
        // `type="module"` (deferred by default in every real browser, and what every Vite bundle ships
        // as) — run in `spawn_deferred_scripts`, AFTER this page is on the screen.
        //
        // Measured on nytimes.com: ~1MB of JavaScript was executing while the window sat blank, with the
        // document already parsed, cascaded and laid out. That JS has no business being between the user
        // and the article, and no browser a person would use puts it there.
        // W7.H6.5.a: inside `contained` — this is the NORMAL navigation path and a panic here used to
        // abort the whole shell.
        build_prefetched_guarded(pre, &self.fonts, w, self.eff_zoom(), || {})
    }

    /// **The supervised navigation boundary (Part 23.2).** Building a page runs the site's own
    /// scripts against our parser, cascade and layout — which is to say it runs OUR code on
    /// adversarial input, on every navigation, forever. A panic in there used to abort the process
    /// and take every other tab with it. Now it takes the page.
    /// The graceful half of Bar 0. A contained failure the user cannot see is just a blank window;
    /// the contract is "this tab tells you it failed and the browser keeps working", not "this tab
    /// silently shows nothing".
    fn show_error(&mut self, url: &str, message: &str) {
        let html = format!(
            "<html><body style=\"font:16px system-ui;padding:48px;color:#333\">\
             <h1 style=\"font-size:22px\">This page could not be displayed</h1>\
             <p>{message}</p>\
             <p style=\"color:#777;font-size:13px\">{url}</p>\
             <p style=\"color:#777;font-size:13px\">The browser is fine — only this page failed. \
             Other tabs are unaffected.</p></body></html>"
        );
        let (w, h) = match &self.gpu {
            Some(g) => (g.config.width, g.config.height),
            None => (self.width, 768),
        };
        // ⚠ Sized BEFORE the build, not after it. `publish_viewport` reads `self.viewport.height`
        // to give the cascade its `vh` basis, and the old ordering built the page against the
        // PREVIOUS window's height — so the first navigation after a resize laid every `100vh` box
        // out against the size the window used to be. Same class as the `self.zoom` and
        // `seed_pending_identity` comments at the other build site: the state a build reads has to
        // be true before the build, not after.
        self.viewport = Viewport::new(w as f32, (h as f32 - self.chrome_top()).max(1.0));
        if let Some(page) = self.build_page_contained(&html, url, w) {
            self.viewport.content_height = page.content_height;
            self.page = Some(page);
        }
        self.rerender();
    }

    /// ⚠⚠⚠ **THE CONTENT VIEWPORT HEIGHT, PUBLISHED BEFORE THE CASCADE — WITHOUT THIS EVERY `vh`
    /// IN THE SHIPPING BROWSER RESOLVES AGAINST 720 WHATEVER SIZE THE WINDOW IS.**
    ///
    /// `manuk_css::values::VP_H` is a per-process global with a 720 default, and `cascade_styles`
    /// calls `set_viewport_width` — whose own doc says it *"preserves the last-known height"*. Tick
    /// 1017 gave the measurement binary a caller; the SHELL, which is the browser a person actually
    /// uses, still had none. A `min-height: 100vh` hero was 720px tall in a 1080-tall window and
    /// 720px tall in a 600-tall one.
    ///
    /// Published HERE rather than inside `Page::load` because this is the first point that knows the
    /// answer: the content viewport is the window minus the browser chrome, which `Page::load`'s
    /// width-only signature cannot see. `vh`/`vw` is declared by **73.1%** of the burndown corpus
    /// and `min-height: 100vh` by **36.3%**.
    fn publish_viewport(&self, w: u32) {
        let (vw, vh) = content_viewport(w as f32, self.viewport.height + self.chrome_top());
        // The surface is physical px; the page's viewport (innerWidth, vw/vh, @media) is CSS px.
        // W7.H6.2.b.
        let scale = self.eff_zoom();
        manuk_css::values::set_view_scale(scale);
        manuk_css::values::set_viewport(vw / scale, vh / scale);
    }

    fn build_page_contained(&self, html: &str, final_url: &str, w: u32) -> Option<Page> {
        let fonts = &self.fonts;
        let zoom = self.eff_zoom();
        self.publish_viewport(w);
        manuk_page::contained("navigation", || {
            let mut page = Page::load(html, final_url, fonts, w as f32);
            page.relayout_zoomed(fonts, w as f32, zoom);
            page
        })
    }

    /// Fallback for a plain (non-prefetched) document — self-contained HTML only, still no network.
    fn build_page(&self, html: &str, final_url: &str, w: u32) -> Option<Page> {
        self.build_page_contained(html, final_url, w)
    }

    /// L32 — speculatively prewarm `url` (the predicted next navigation): fetch it off-thread so
    /// a `Prewarmed` event can build it into the bfcache for an instant click. Bounded to one
    /// in-flight prewarm; skips URLs already cached or currently loading. The predictor
    /// ([`prerender::predict_next`]) has already enforced same-origin `http(s)`.
    fn prewarm(&mut self, url: String) {
        if self.prewarming.is_some()
            || url == self.url
            || self.bfcache.iter().any(|(u, _)| u == &url)
        {
            return;
        }
        self.prewarming = Some(url.clone());
        let proxy = self.proxy.clone();
        tracing::debug!(%url, "prerender: prewarming predicted next navigation");
        self.rt.spawn(async move {
            let result = manuk_page::prefetch_document(&url)
                .await
                .map_err(|e| format!("{e:#}"));
            let _ = proxy.send_event(NavEvent::Prewarmed { url, result });
        });
    }

    /// L32 — a prewarm fetch landed: build the page and stash it into the bfcache keyed by the
    /// *requested* URL (what a click will look up), without disturbing the current page. Ignores
    /// downloads and errors.
    fn finish_prewarm(
        &mut self,
        url: String,
        result: std::result::Result<manuk_page::Loaded, String>,
    ) {
        if self.prewarming.as_deref() == Some(url.as_str()) {
            self.prewarming = None;
        }
        let (w, _) = match &self.gpu {
            Some(g) => (g.config.width, g.config.height),
            None => (self.width, 768),
        };
        match result {
            Ok(manuk_page::Loaded::Prefetched(pre)) => {
                if url == self.url || self.bfcache.iter().any(|(u, _)| u == &url) {
                    return; // navigated there already, or a duplicate — nothing to cache
                }
                let Some(page) = self.build_prefetched(*pre, w) else {
                    return; // a prerender that panics is dropped; the click will show the error page
                };
                self.bfcache
                    .push((url.clone(), BfEntry { page, scroll: 0.0 }));
                while self.bfcache.len() > BFCACHE_CAP {
                    self.bfcache.remove(0);
                }
                tracing::info!(%url, "prerender: page built into bfcache (next click is instant)");
            }
            Ok(manuk_page::Loaded::Document {
                html,
                final_url,
                csp,
            }) => {
                if url == self.url || self.bfcache.iter().any(|(u, _)| u == &url) {
                    return; // navigated there already, or a duplicate — nothing to cache
                }
                // A prerendered page runs its scripts like any other, so it enforces its own CSP
                // like any other. Seeded immediately before construction — see `set_pending_csp`.
                manuk_page::set_pending_csp(csp);
                let Some(page) = self.build_page(&html, &final_url, w) else {
                    return;
                };
                self.bfcache
                    .push((url.clone(), BfEntry { page, scroll: 0.0 }));
                while self.bfcache.len() > BFCACHE_CAP {
                    self.bfcache.remove(0);
                }
                tracing::info!(%url, "prerender: page built into bfcache (next click is instant)");
            }
            Ok(manuk_page::Loaded::Download { .. }) => {} // never prewarm a download
            Err(e) => tracing::debug!(%url, "prerender: prewarm failed: {e}"),
        }
    }

    /// Mark the frame stale and ask winit for a redraw; the paint itself happens in
    /// `RedrawRequested` (see [`Self::paint_and_upload`]). Cheap — safe to call per event.
    fn rerender(&mut self) {
        self.needs_paint = true;
        if let Some(win) = &self.window {
            win.request_redraw();
        }
    }

    /// Do the actual CPU paint of the current page/scroll/overlays and upload it to the GPU
    /// texture. Called once per frame from `RedrawRequested` when `needs_paint` is set.
    fn paint_and_upload(&mut self) {
        // Once per frame, tell the page it scrolled (if it asked to know). Doing this here rather
        // than per wheel event is the difference between one JS re-entry per painted frame and
        // dozens per frame that no one will ever see.
        self.flush_scroll_notification();
        let Some(gpu) = &self.gpu else {
            return;
        };
        let (w, h) = (gpu.config.width, gpu.config.height);
        // The page is painted **below** the chrome band: shifting the scroll by
        // -CHROME_HEIGHT moves page content down so its top sits just under the toolbar.
        let lent_here = self.agent_lent == Some(self.tab_id);
        if self.page.is_none()
            && (lent_here || !self.iso.contains_key(&self.tab_id))
            && self
                .agent
                .as_ref()
                .is_some_and(|r| r.agent_has_page() && r.view_busy())
        {
            // A Hub call holds the agent's browser this turn: keep the previous frame on screen
            // (a white flash here would be the W3.17.a regression).
            self.needs_paint = true;
            return;
        }
        let top = self.chrome_top() as u32;
        let mut canvas = match &self.page {
            None if self.iso.contains_key(&self.tab_id) && !lent_here => {
                let tab = self.iso.get_mut(&self.tab_id).expect("checked");
                let canvas = tab.paint(w, h, top);
                self.scroll_y = tab.scroll_y;
                canvas
            }
            // Route through the page's own painter so decoded <img> bitmaps are blitted.
            Some(page) => page.paint_scrolled(&self.fonts, w, h, self.scroll_y - self.chrome_top()),
            // The agent holds the page: show what it is working on, read-only, not a white window.
            None => self
                .agent
                .as_ref()
                .filter(|r| r.agent_has_page())
                .and_then(|r| r.paint_view(w, h, self.chrome_top()))
                .unwrap_or_else(|| Canvas::new(w, h, Rgba::WHITE)),
        };

        // Text selection highlight (offset into the page region).
        if self.sel_start.is_some() && self.sel_end.is_some() {
            const SEL: Rgba = Rgba {
                r: 66,
                g: 133,
                b: 244,
                a: 90,
            };
            let dy = self.chrome_top() - self.scroll_y;
            let (_, rects) = self.selection_text_and_rects();
            for (x, y, rw, rh) in rects {
                canvas.fill_rect_blended(x, y + dy, rw, rh, SEL);
            }
        }

        // E1 find-in-page highlights (offset into the page region).
        if self.find_open && !self.find_session.is_empty() {
            const HIGHLIGHT: Rgba = Rgba {
                r: 255,
                g: 235,
                b: 59,
                a: 110,
            };
            const ACTIVE: Rgba = Rgba {
                r: 255,
                g: 145,
                b: 0,
                a: 255,
            };
            let dy = self.chrome_top() - self.scroll_y;
            for r in self.find_session.all_rects() {
                canvas.fill_rect_blended(r.x, r.y + dy, r.width, r.height, HIGHLIGHT);
            }
            if let Some(m) = self.find_session.active_match() {
                let b = m.bounds();
                canvas.stroke_rect(b.x, b.y + dy, b.width, b.height, ACTIVE, 2.0);
            }
        }

        self.draw_focus_caret(&mut canvas);
        self.update_ime_cursor_area();
        self.draw_spell_underlines(&mut canvas);
        self.draw_scrollbar(&mut canvas, w as f32, h as f32);
        // The chrome is laid out in CSS px and painted `dpr`x larger (W7.H6.2.a).
        let d = self.dpr;
        let (lw, lh) = ((w as f32 / d).round() as u32, (h as f32 / d).round() as u32);
        {
            let mut ui = Ui::new(&mut canvas, d);
            self.draw_chrome(&mut ui, lw);
            self.draw_agent_strip(&mut ui, lw, lh);
            self.draw_pw_bar(&mut ui, lw, lh);
            self.draw_overlays(&mut ui, lw as f32);
        }

        // #2: upload only the rows that changed since last frame (exact row diff), so a
        // small update touches a small band and an unchanged frame uploads nothing.
        let (cw, ch) = (canvas.width(), canvas.height());
        let bytes = canvas.rgba_bytes();
        let damage = match &self.prev_canvas {
            Some((pw, ph, prev)) if *pw == cw && *ph == ch => row_damage(prev, bytes, cw),
            _ => Some((0, ch)), // size changed or first frame → full upload
        };
        if let Some(gpu) = &mut self.gpu {
            match damage {
                Some((y0, h)) => gpu.upload_damage(&canvas, y0, h),
                None => {} // nothing changed
            }
        }
        self.prev_canvas = Some((cw, ch, bytes.to_vec()));
    }

    /// Misspelled words in the focused field's text runs, as page-space squiggle rects plus the word
    /// and its byte range inside the run. (W7.H9.a; the checker is `spell`, bundled en-US, offline.)
    fn spell_marks(&self) -> Vec<(manuk_dom::NodeId, String, spell::Underline)> {
        let (Some(node), Some(page)) = (self.focused_input, self.page.as_ref()) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        page.root_box.walk(&mut |b| {
            if let BoxContent::Inline(frags) = &b.content {
                for f in frags.iter().filter(|f| f.node == Some(node)) {
                    let m = |t: &str| self.fonts.measure(t, f.style.font_key, f.style.font_size);
                    for (r, u) in spell::underline_rects(&f.text, f.x, f.baseline, &m) {
                        out.push((node, f.text[r].to_string(), u));
                    }
                }
            }
        });
        out
    }

    /// Red squiggle (a 1.5px red bar) under each misspelled word of the focused text field.
    fn draw_spell_underlines(&self, canvas: &mut Canvas) {
        const RED: Rgba = Rgba {
            r: 217,
            g: 48,
            b: 37,
            a: 255,
        };
        let dy = self.chrome_top() - self.scroll_y;
        for (_, _, (x, y, w, h)) in self.spell_marks() {
            canvas.fill_rect(x, y + dy, w, h, RED);
        }
    }

    /// Right-click on a misspelled word in the focused field: show its suggestions (toast); a second
    /// right-click on the same word applies the first one.
    fn spell_context_click(&mut self) {
        let (cx, cy) = (self.cursor.0 / self.dpr, self.cursor.1 / self.dpr);
        let dy = self.chrome_top() - self.scroll_y;
        let hit = self.spell_marks().into_iter().find(|(_, _, (x, y, w, h))| {
            cx >= *x && cx <= x + w && cy >= y + dy - 14.0 && cy <= y + dy + h
        });
        let Some((node, word, _)) = hit else { return };
        let sugg = spell::suggest(&word, 5);
        if sugg.is_empty() {
            self.toast = Some((
                format!("No suggestions for \"{word}\""),
                std::time::Instant::now(),
            ));
        } else if self.spell_pending.as_deref() == Some(word.as_str()) {
            self.spell_pending = None;
            let val = self
                .page
                .as_ref()
                .and_then(|p| {
                    p.dom()
                        .element(node)
                        .and_then(|e| e.attr("value"))
                        .map(String::from)
                })
                .unwrap_or_default();
            if let Some(i) = val.rfind(&word) {
                let fixed = format!("{}{}{}", &val[..i], sugg[0], &val[i + word.len()..]);
                let (width, zoom) = (self.viewport.width, self.eff_zoom());
                if let Some(page) = self.page.as_mut() {
                    page.dispatch_input(node, &fixed, &self.fonts, width);
                    if zoom != 1.0 {
                        page.relayout_zoomed(&self.fonts, width, zoom);
                    }
                }
            }
        } else {
            self.toast = Some((
                format!(
                    "\"{word}\" → {} (right-click again to apply the first)",
                    sugg.join(", ")
                ),
                std::time::Instant::now(),
            ));
            self.spell_pending = Some(word);
        }
        self.rerender();
    }

    /// Draw a text caret at the end of the focused field's value (a thin dark bar), in the
    /// page region (offset by the chrome band and scroll).
    fn draw_focus_caret(&self, canvas: &mut Canvas) {
        let Some(node) = self.focused_input else {
            return;
        };
        let Some(page) = self.page.as_ref() else {
            return;
        };
        const INK: Rgba = Rgba {
            r: 30,
            g: 30,
            b: 30,
            a: 255,
        };
        let Some((caret_x, top, h)) = caret_rect(page, node, self.chrome_top() - self.scroll_y)
        else {
            return;
        };
        match self.ime_preedit.as_deref() {
            Some(pre) if !pre.is_empty() => {
                draw_preedit(canvas, &self.fonts, (caret_x, top, h), pre, INK);
            }
            _ => canvas.fill_rect(caret_x, top, 1.5, h, INK),
        }
    }

    /// W7.H9.c: tell the platform where the caret is so the candidate window sits there (the same
    /// rect the caret is painted at, including the in-progress composition).
    fn update_ime_cursor_area(&self) {
        let (Some(win), Some(node), Some(page)) =
            (self.window.as_ref(), self.focused_input, self.page.as_ref())
        else {
            return;
        };
        let Some(c) = caret_rect(page, node, self.chrome_top() - self.scroll_y) else {
            return;
        };
        let (x, y, w, h) = ime_cursor_area(&self.fonts, c, self.ime_preedit.as_deref());
        win.set_ime_cursor_area(
            winit::dpi::PhysicalPosition::new(x as f64, y as f64),
            winit::dpi::PhysicalSize::new(w as f64, h as f64),
        );
    }

    /// Per-tab strip layout: `(id, x, width)` packed left-to-right, each width in
    /// `[TAB_MIN_W, TAB_MAX_W]` and shrunk to fit. Shared by the painter and click hit-test so
    /// they never disagree.
    fn tab_layout(&self, w: f32) -> Vec<(TabId, f32, f32)> {
        let tabs = self.browser.tabs();
        let n = tabs.len().max(1) as f32;
        let avail = (w - NEWTAB_W - 2.0).max(1.0);
        let tw = (avail / n).clamp(TAB_MIN_W.min(avail), TAB_MAX_W);
        tabs.iter()
            .enumerate()
            .map(|(i, t)| (t.id, i as f32 * tw, tw))
            .collect()
    }

    /// The x of the `+` new-tab button (just past the last tab, clamped into the window).
    fn new_tab_button_x(&self, w: f32) -> f32 {
        let end = self
            .tab_layout(w)
            .last()
            .map(|(_, x, tw)| x + tw)
            .unwrap_or(0.0);
        end.min(w - NEWTAB_W).max(0.0)
    }

    /// Draw the full top chrome: the tab strip, then the toolbar (nav buttons + address field
    /// + hamburger). Coordinates for the toolbar are offset below the strip by `TAB_STRIP_H`.
    fn draw_chrome(&self, canvas: &mut Ui, w: u32) {
        const STRIP_BG: Rgba = Rgba {
            r: 222,
            g: 223,
            b: 227,
            a: 255,
        };
        const TAB_BG: Rgba = Rgba {
            r: 236,
            g: 237,
            b: 240,
            a: 255,
        };
        const TAB_ACTIVE: Rgba = Rgba {
            r: 255,
            g: 255,
            b: 255,
            a: 255,
        };
        const BAND: Rgba = Rgba {
            r: 240,
            g: 240,
            b: 242,
            a: 255,
        };
        const FIELD: Rgba = Rgba {
            r: 255,
            g: 255,
            b: 255,
            a: 255,
        };
        const BORDER: Rgba = Rgba {
            r: 205,
            g: 205,
            b: 210,
            a: 255,
        };
        const INK: Rgba = Rgba {
            r: 40,
            g: 40,
            b: 45,
            a: 255,
        };
        const HINT: Rgba = Rgba {
            r: 150,
            g: 150,
            b: 155,
            a: 255,
        };
        let w = w as f32;

        let font = |size: f32, color: Rgba| TextStyle {
            // Browser chrome (omnibox, tabs, menus) is LTR: it is the app's own UI, not page
            // content. A page's own direction is resolved from its cascade, not from here.
            rtl: false,
            // …and horizontal, for the same reason: the chrome has no writing mode of its own.
            sideways: false,
            decoration: Default::default(),
            font_key: FontKey {
                family: FontFamily::SansSerif,
                weight: 400,
                italic: false,
                // Browser chrome names no font family, so there is no author list a
                // Private-Use-Area codepoint could be restricted to.
                pua_family: None,
            },
            font_size: size,
            color,
            line_height: size + 3.0,
            // Browser chrome sets its OWN leading, so it is never the font's `normal` and a
            // fallback face drawn into a tab title must not change the strip's line box.
            line_height_normal: false,
            letter_spacing: 0.0,
            word_spacing: 0.0,
            shadow: None,
        };

        // --- Tab strip ---
        canvas.fill_rect(0.0, 0.0, w, TAB_STRIP_H, STRIP_BG);
        let active = self.browser.active();
        let tab_base = TAB_STRIP_H / 2.0 + 4.0;
        for (i, (id, x, tw)) in self.tab_layout(w).into_iter().enumerate() {
            let is_active = active == Some(id);
            let bg = if is_active { TAB_ACTIVE } else { TAB_BG };
            canvas.fill_rect(x + 1.0, 3.0, tw - 2.0, TAB_STRIP_H - 3.0, bg);
            if !is_active {
                canvas.fill_rect(x + tw - 1.0, 7.0, 1.0, TAB_STRIP_H - 12.0, BORDER);
            }
            let title = self
                .browser
                .tabs()
                .get(i)
                .map(|t| match (t.title.trim().is_empty(), t.url.is_empty()) {
                    (false, _) => t.title.clone(),
                    (true, false) => t.url.clone(),
                    (true, true) => "New Tab".to_string(),
                })
                .unwrap_or_else(|| "Tab".to_string());
            canvas.draw_text(
                &self.fonts,
                x + 10.0,
                tab_base,
                &clip_text(&title, tw - 30.0),
                &font(13.0, INK),
            );
            canvas.draw_text(
                &self.fonts,
                x + tw - 16.0,
                tab_base,
                "\u{00D7}",
                &font(14.0, HINT),
            ); // × close
            if is_active {
                if let Some(badge) = self.agent.as_ref().and_then(HubRun::badge) {
                    canvas.fill_rect(
                        x + tw - 62.0,
                        7.0,
                        42.0,
                        TAB_STRIP_H - 14.0,
                        Rgba {
                            r: 26,
                            g: 115,
                            b: 232,
                            a: 255,
                        },
                    );
                    canvas.draw_text(
                        &self.fonts,
                        x + tw - 58.0,
                        tab_base - 1.0,
                        badge,
                        &font(10.0, Rgba::WHITE),
                    );
                }
            }
        }
        let ntx = self.new_tab_button_x(w);
        canvas.draw_text(&self.fonts, ntx + 9.0, tab_base, "+", &font(18.0, INK));

        // --- Toolbar (below the strip) ---
        let top = TAB_STRIP_H;
        canvas.fill_rect(0.0, top, w, CHROME_HEIGHT, BAND);
        canvas.fill_rect(0.0, CHROME_TOP - 1.0, w, 1.0, BORDER);
        let baseline = top + CHROME_HEIGHT / 2.0 + 5.0;
        let back_ink = if self.page.is_some() { INK } else { HINT };
        canvas.draw_text(
            &self.fonts,
            14.0,
            baseline,
            "\u{2039}",
            &font(15.0, back_ink),
        ); // ‹
        canvas.draw_text(
            &self.fonts,
            40.0,
            baseline,
            "\u{203A}",
            &font(15.0, back_ink),
        ); // ›
        canvas.draw_text(
            &self.fonts,
            68.0,
            baseline - 1.0,
            "\u{25CB}",
            &font(15.0, INK),
        ); // ○ reload

        // Address/search field — width comes from the shared geometry so it never overlaps the
        // right-hand controls.
        let (minus_x, pct_x, plus_x, star_x, _hx, field_w) = Self::toolbar_geom(w, 1.0);
        let field_x = 100.0;
        canvas.fill_rect(field_x, top + 7.0, field_w, CHROME_HEIGHT - 14.0, FIELD);
        canvas.stroke_rect(
            field_x,
            top + 7.0,
            field_w,
            CHROME_HEIGHT - 14.0,
            BORDER,
            1.0,
        );
        let omnibox_sel =
            self.omnibox_open && self.omnibox_selected && !self.omnibox_input.is_empty();
        if omnibox_sel {
            // N2: the focused URL is selected — draw the selection behind it.
            let sel_w = (clip_text(&self.omnibox_input, field_w - 20.0)
                .chars()
                .count() as f32
                * 7.5)
                .min(field_w - 16.0);
            canvas.fill_rect(
                field_x + 8.0,
                top + 11.0,
                sel_w + 4.0,
                CHROME_HEIGHT - 22.0,
                Rgba {
                    r: 179,
                    g: 215,
                    b: 255,
                    a: 255,
                },
            );
        }
        let (text, ink) = if omnibox_sel {
            (self.omnibox_input.clone(), INK)
        } else if self.omnibox_open {
            (format!("{}\u{2502}", self.omnibox_input), INK)
        } else if self.url.is_empty() || self.url == "about:blank" {
            ("Search or enter address".to_string(), HINT)
        } else {
            (self.url.clone(), INK)
        };
        canvas.draw_text(
            &self.fonts,
            field_x + 10.0,
            baseline,
            &clip_text(&text, field_w - 20.0),
            &font(15.0, ink),
        );

        // Chromium-style zoom controls: − [ 100% ] +, side by side, clickable repeatedly.
        const ACCENT: Rgba = Rgba {
            r: 26,
            g: 115,
            b: 232,
            a: 255,
        };
        let zoom_ink = if (self.zoom - 1.0).abs() > 0.01 {
            ACCENT
        } else {
            INK
        };
        canvas.draw_text(
            &self.fonts,
            minus_x,
            baseline,
            "\u{2212}",
            &font(16.0, zoom_ink),
        ); // −
        canvas.draw_text(
            &self.fonts,
            pct_x,
            baseline,
            &format!("{}%", (self.zoom * 100.0).round() as i32),
            &font(12.0, zoom_ink),
        );
        canvas.draw_text(&self.fonts, plus_x, baseline, "+", &font(16.0, zoom_ink)); // +

        // Bookmark star — FILLED when the page is bookmarked. The user must be able to SEE the
        // state, not infer it from a log line (§1.8).
        let (star, star_ink) = if self.is_bookmarked() {
            ("\u{2605}", ACCENT) // ★
        } else {
            ("\u{2606}", INK) // ☆
        };
        canvas.draw_text(&self.fonts, star_x, baseline, star, &font(16.0, star_ink));

        // Hamburger menu (three bars) at the right edge.
        let hx = w - 30.0;
        for k in 0..3 {
            canvas.fill_rect(hx, top + 15.0 + k as f32 * 6.0, 16.0, 2.0, INK);
        }
    }

    /// Re-run find over the current fragment tree (after a query edit, zoom, or resize).
    fn refresh_find(&mut self) {
        self.find_session = match (self.iso.get(&self.tab_id), &self.page) {
            (Some(tab), _) => find::find_in_runs(&tab.runs, &self.find_query, false),
            (None, Some(p)) => find::find(&p.root_box, &self.find_query, false),
            (None, None) => FindSession::default(),
        };
        self.scroll_to_active_match();
    }

    fn scroll_to_active_match(&mut self) {
        if let Some(m) = self.find_session.active_match() {
            let b = m.bounds();
            let target = b.y - self.viewport.height / 3.0;
            if let Some(tab) = self.iso.get_mut(&self.tab_id) {
                // The renderer owns the offset; the next frame reports where it landed.
                let max = (tab.content_height - self.viewport.height).max(0.0);
                let u = tab.scroll_to(target.clamp(0.0, max));
                self.apply_iso_update(u);
                return;
            }
            self.scroll_y = target;
            self.clamp_scroll();
        }
    }

    /// Rank and surface omnibox suggestions for the current input.
    fn log_suggestions(&self) {
        let s = chrome::suggestions(
            &self.omnibox_input,
            self.history.entries(),
            &self.bookmarks,
            6,
        );
        if s.is_empty() {
            tracing::info!(input = %self.omnibox_input, "omnibox: no suggestions");
        } else {
            for (i, sug) in s.iter().enumerate() {
                tracing::info!(
                    "omnibox {}: [{:?}] {} — {}",
                    i + 1,
                    sug.source,
                    sug.url,
                    sug.title
                );
            }
        }
    }

    /// Suggestions to show under the omnibox. With text typed, the ranked matches; with the
    /// box empty (e.g. opened via the History menu item), the most recent history, newest
    /// first — so the dropdown doubles as an accessible history list.
    fn current_suggestions(&self) -> Vec<chrome::Suggestion> {
        // Frecency-ranked completions from the PERSISTENT visited history (survives restart, ranks by
        // visit frequency), carrying each site's real title. An empty input yields the top sites; a
        // typed prefix yields the ranked matches. Bookmarks are layered ahead of history (a bookmark
        // is a deliberate choice), matching the address bar's long-standing bookmark-first order.
        let history_suggestions = self
            .visited
            .suggest(&self.omnibox_input, 8)
            .into_iter()
            .map(|e| chrome::Suggestion {
                url: e.url.clone(),
                title: if e.title.is_empty() {
                    e.url.clone()
                } else {
                    e.title.clone()
                },
                source: chrome::SuggestionSource::History,
            });
        if self.omnibox_input.trim().is_empty() {
            return history_suggestions.take(8).collect();
        }
        // Bookmark matches first (via the existing ranker, with no session history), then the
        // persistent-history matches; dedup by URL and cap at 8.
        let bookmark_suggestions =
            chrome::suggestions(&self.omnibox_input, &[], &self.bookmarks, 8);
        let mut seen = std::collections::HashSet::new();
        bookmark_suggestions
            .into_iter()
            .chain(history_suggestions)
            .filter(|s| seen.insert(s.url.clone()))
            .take(8)
            .collect()
    }

    /// Draw the open overlays (omnibox suggestions dropdown, hamburger menu) above the page.
    fn draw_overlays(&self, canvas: &mut Ui, w: f32) {
        const WHITE: Rgba = Rgba {
            r: 255,
            g: 255,
            b: 255,
            a: 255,
        };
        const BORDER: Rgba = Rgba {
            r: 205,
            g: 205,
            b: 210,
            a: 255,
        };
        const INK: Rgba = Rgba {
            r: 40,
            g: 40,
            b: 45,
            a: 255,
        };
        const HINT: Rgba = Rgba {
            r: 130,
            g: 130,
            b: 138,
            a: 255,
        };
        let font = |size: f32, color: Rgba| TextStyle {
            // Browser chrome (omnibox, tabs, menus) is LTR: it is the app's own UI, not page
            // content. A page's own direction is resolved from its cascade, not from here.
            rtl: false,
            // …and horizontal, for the same reason: the chrome has no writing mode of its own.
            sideways: false,
            decoration: Default::default(),
            font_key: FontKey {
                family: FontFamily::SansSerif,
                weight: 400,
                italic: false,
                // Browser chrome names no font family, so there is no author list a
                // Private-Use-Area codepoint could be restricted to.
                pua_family: None,
            },
            font_size: size,
            color,
            line_height: size + 3.0,
            // Browser chrome sets its OWN leading, so it is never the font's `normal` and a
            // fallback face drawn into a tab title must not change the strip's line box.
            line_height_normal: false,
            letter_spacing: 0.0,
            word_spacing: 0.0,
            shadow: None,
        };

        // FIND BAR (Tick 18 CRITICAL fix). Ctrl+F used to only set a flag and log "type to search"
        // — no UI was ever drawn, so the user pressed it and saw NOTHING, i.e. it read as broken.
        // A real bar: the query, a live match count, and the keys that drive it.
        if self.find_open {
            const ACCENT: Rgba = Rgba {
                r: 26,
                g: 115,
                b: 232,
                a: 255,
            };
            let bw = 380.0f32.min(w - 24.0);
            let x = w - bw - 12.0;
            let y = CHROME_TOP + 8.0;
            let bh = 38.0;
            canvas.fill_rect(x, y, bw, bh, WHITE);
            canvas.stroke_rect(x, y, bw, bh, BORDER, 1.0);

            let n = self.find_session.len();
            let cur = self.find_session.active_index();
            let q = &self.find_query;
            let label = if q.is_empty() {
                "Find in page…".to_string()
            } else {
                format!("{q}\u{2502}")
            };
            let ink = if q.is_empty() { HINT } else { INK };
            canvas.draw_text(
                &self.fonts,
                x + 12.0,
                y + 24.0,
                &clip_text(&label, bw - 150.0),
                &font(14.0, ink),
            );

            // Match count — the feedback that tells the user it is actually working.
            let count = if q.is_empty() {
                String::new()
            } else if n == 0 {
                "No results".to_string()
            } else {
                format!("{cur}/{n}")
            };
            let count_ink = if n == 0 && !q.is_empty() {
                Rgba {
                    r: 200,
                    g: 60,
                    b: 60,
                    a: 255,
                }
            } else {
                ACCENT
            };
            canvas.draw_text(
                &self.fonts,
                x + bw - 132.0,
                y + 24.0,
                &count,
                &font(13.0, count_ink),
            );
            canvas.draw_text(
                &self.fonts,
                x + bw - 66.0,
                y + 24.0,
                "\u{2039} \u{203A}  Esc",
                &font(12.0, HINT),
            );
        }

        // A brief toast (e.g. "Bookmarked") — an action the user takes must be observable.
        if let Some((msg, at)) = &self.toast {
            if at.elapsed() < std::time::Duration::from_millis(1600) {
                let tw = 150.0f32;
                let x = (w - tw) / 2.0;
                let y = CHROME_TOP + 10.0;
                canvas.fill_rect(
                    x,
                    y,
                    tw,
                    30.0,
                    Rgba {
                        r: 45,
                        g: 45,
                        b: 50,
                        a: 235,
                    },
                );
                canvas.draw_text(
                    &self.fonts,
                    x + 14.0,
                    y + 20.0,
                    msg,
                    &font(
                        13.0,
                        Rgba {
                            r: 255,
                            g: 255,
                            b: 255,
                            a: 255,
                        },
                    ),
                );
            }
        }

        // Downloads panel (EPOCH-1 COMPLETENESS fix): a real, visible surface for the menu item.
        if self.downloads_open {
            let pw = 460.0f32.min(w - 40.0);
            let x = w - pw - 12.0;
            let rows = self.downloads.len().max(1);
            let h = 34.0 + rows as f32 * 34.0;
            canvas.fill_rect(x, CHROME_TOP, pw, h, WHITE);
            canvas.stroke_rect(x, CHROME_TOP, pw, h, BORDER, 1.0);
            canvas.draw_text(
                &self.fonts,
                x + 12.0,
                CHROME_TOP + 22.0,
                "Downloads",
                &font(14.0, INK),
            );
            if self.downloads.is_empty() {
                canvas.draw_text(
                    &self.fonts,
                    x + 12.0,
                    CHROME_TOP + 52.0,
                    &clip_text(
                        &format!(
                            "No downloads yet — saved to {}",
                            manuk_net::downloads::download_dir().display()
                        ),
                        pw - 24.0,
                    ),
                    &font(12.0, HINT),
                );
            } else {
                for (i, d) in self.downloads.iter().rev().enumerate() {
                    let y = CHROME_TOP + 34.0 + i as f32 * 34.0;
                    canvas.draw_text(
                        &self.fonts,
                        x + 12.0,
                        y + 16.0,
                        &clip_text(&d.filename, pw - 24.0),
                        &font(13.0, INK),
                    );
                    let kb = (d.bytes as f64 / 1024.0).max(0.1);
                    canvas.draw_text(
                        &self.fonts,
                        x + 12.0,
                        y + 29.0,
                        &clip_text(&format!("{kb:.1} KB — {}", d.path.display()), pw - 24.0),
                        &font(11.0, HINT),
                    );
                }
            }
        }

        if self.omnibox_open {
            let sugg = self.current_suggestions();
            if !sugg.is_empty() {
                let x = 100.0;
                let iw = (w - x - 44.0).max(20.0);
                let h = sugg.len() as f32 * SUGGEST_ITEM_H + 4.0;
                canvas.fill_rect(x, CHROME_TOP, iw, h, WHITE);
                canvas.stroke_rect(x, CHROME_TOP, iw, h, BORDER, 1.0);
                for (i, s) in sugg.iter().enumerate() {
                    let y = CHROME_TOP + 2.0 + i as f32 * SUGGEST_ITEM_H;
                    canvas.draw_text(
                        &self.fonts,
                        x + 12.0,
                        y + 19.0,
                        &clip_text(&s.title, iw * 0.42),
                        &font(14.0, INK),
                    );
                    canvas.draw_text(
                        &self.fonts,
                        x + iw * 0.45,
                        y + 19.0,
                        &clip_text(&s.url, iw * 0.5),
                        &font(13.0, HINT),
                    );
                }
            }
        }

        if self.menu_open {
            let x = (w - MENU_W - 6.0).max(0.0);
            let h = MENU.len() as f32 * MENU_ITEM_H + 8.0;
            canvas.fill_rect(x, CHROME_TOP, MENU_W, h, WHITE);
            canvas.stroke_rect(x, CHROME_TOP, MENU_W, h, BORDER, 1.0);
            for (i, (label, _)) in MENU.iter().enumerate() {
                let y = CHROME_TOP + 4.0 + i as f32 * MENU_ITEM_H;
                canvas.draw_text(
                    &self.fonts,
                    x + 16.0,
                    y + MENU_ITEM_H / 2.0 + 4.0,
                    label,
                    &font(14.0, INK),
                );
            }
        }
    }

    /// Hit-test a click against the hamburger menu items. Returns the action, or `None` if the
    /// click is outside the menu panel (which the caller treats as "close the menu").
    fn menu_item_at(&self, cx: f32, cy: f32, w: f32) -> Option<MenuAction> {
        let x = (w - MENU_W - 6.0).max(0.0);
        let h = MENU.len() as f32 * MENU_ITEM_H + 8.0;
        if cx < x || cx > x + MENU_W || cy < CHROME_TOP || cy > CHROME_TOP + h {
            return None;
        }
        let idx = ((cy - CHROME_TOP - 4.0) / MENU_ITEM_H).floor();
        if idx < 0.0 {
            return None;
        }
        MENU.get(idx as usize).map(|(_, a)| *a)
    }

    /// Hit-test a click against the suggestions dropdown. Returns the URL to navigate to.
    fn suggestion_at(&self, cx: f32, cy: f32, w: f32) -> Option<String> {
        let sugg = self.current_suggestions();
        if sugg.is_empty() {
            return None;
        }
        let x = 100.0;
        let iw = (w - x - 44.0).max(20.0);
        let h = sugg.len() as f32 * SUGGEST_ITEM_H + 4.0;
        if cx < x || cx > x + iw || cy < CHROME_TOP || cy > CHROME_TOP + h {
            return None;
        }
        let idx = ((cy - CHROME_TOP - 2.0) / SUGGEST_ITEM_H).floor();
        if idx < 0.0 {
            return None;
        }
        sugg.get(idx as usize).map(|s| s.url.clone())
    }

    /// Scrollbar geometry `(track_y, track_h, thumb_y, thumb_h)` at window height `h`, or
    /// `None` when the page fits (nothing to scroll). The track spans below the chrome.
    fn scrollbar_geom(&self, h: f32) -> Option<(f32, f32, f32, f32)> {
        let vp_h = self.viewport.height;
        let content = self.viewport.content_height;
        let max = (content - vp_h).max(0.0);
        if max <= 0.5 || content <= 0.0 {
            return None;
        }
        let track_y = self.chrome_top();
        let track_h = (h - track_y).max(1.0);
        let thumb_h = (vp_h / content * track_h).clamp(24.0, track_h);
        let thumb_y = track_y + (self.scroll_y / max) * (track_h - thumb_h);
        Some((track_y, track_h, thumb_y, thumb_h))
    }

    /// Draw the scrollbar (track + thumb) on the right edge, if the page overflows.
    fn draw_scrollbar(&self, canvas: &mut Canvas, w: f32, h: f32) {
        const TRACK: Rgba = Rgba {
            r: 244,
            g: 244,
            b: 246,
            a: 255,
        };
        const THUMB: Rgba = Rgba {
            r: 178,
            g: 180,
            b: 188,
            a: 255,
        };
        if let Some((track_y, track_h, thumb_y, thumb_h)) = self.scrollbar_geom(h) {
            let sw = SCROLLBAR_W * self.dpr;
            let x = w - sw;
            canvas.fill_rect(x, track_y, sw, track_h, TRACK);
            canvas.fill_rect(
                x + 2.0 * self.dpr,
                thumb_y + self.dpr,
                sw - 4.0 * self.dpr,
                thumb_h - 2.0 * self.dpr,
                THUMB,
            );
        }
    }

    /// If `(cx, cy)` is on the scrollbar, begin a thumb drag (or page-jump toward the click) and
    /// return true so the caller stops further click handling.
    fn scrollbar_press(&mut self, cx: f32, cy: f32, w: f32, h: f32) -> bool {
        if cx < w - SCROLLBAR_W * self.dpr {
            return false;
        }
        let Some((track_y, track_h, thumb_y, thumb_h)) = self.scrollbar_geom(h) else {
            return false;
        };
        if cy >= thumb_y && cy <= thumb_y + thumb_h {
            self.scrollbar_drag = Some(cy - thumb_y); // grab offset within the thumb
        } else {
            // Click on the track above/below the thumb: jump so the thumb centers on the click.
            let max = self.viewport.max_scroll();
            let denom = (track_h - thumb_h).max(1.0);
            self.scroll_y = ((cy - track_y - thumb_h / 2.0) / denom * max).clamp(0.0, max);
            self.scrollbar_drag = Some(thumb_h / 2.0);
            self.rerender();
        }
        true
    }

    /// Continue a scrollbar thumb drag: map the cursor to a scroll offset.
    fn scrollbar_drag_to(&mut self, cy: f32, h: f32) {
        let Some(grab) = self.scrollbar_drag else {
            return;
        };
        let Some((track_y, track_h, _, thumb_h)) = self.scrollbar_geom(h) else {
            return;
        };
        let max = self.viewport.max_scroll();
        let denom = (track_h - thumb_h).max(1.0);
        self.scroll_y = ((cy - grab - track_y) / denom * max).clamp(0.0, max);
        self.rerender();
    }

    /// Put `text` on the system clipboard. Best-effort (a headless/no-clipboard environment
    /// just no-ops with a log).
    fn set_clipboard(&self, text: &str) {
        if text.is_empty() {
            return;
        }
        match arboard::Clipboard::new().and_then(|mut c| c.set_text(text.to_string())) {
            Ok(()) => tracing::info!(bytes = text.len(), "copied to clipboard"),
            Err(e) => tracing::warn!("clipboard write failed: {e}"),
        }
    }

    /// Read text from the system clipboard, if any.
    fn clipboard_text(&self) -> Option<String> {
        arboard::Clipboard::new()
            .and_then(|mut c| c.get_text())
            .ok()
    }

    /// Every laid-out text run in the current page as `(x, top, width, height, text)` in
    /// document coordinates — the basis for selection hit-testing and copy.
    fn page_text_runs(&self) -> Vec<(f32, f32, f32, f32, String)> {
        let mut out = Vec::new();
        if let Some(tab) = self.iso.get(&self.tab_id) {
            out.extend(
                tab.runs
                    .iter()
                    .filter(|r| !r.text.trim().is_empty())
                    .map(|r| (r.x, r.line_top, r.width, r.height, r.text.clone())),
            );
        } else if let Some(page) = &self.page {
            page.root_box.walk(&mut |b| {
                if let BoxContent::Inline(frags) = &b.content {
                    for f in frags {
                        if f.text.trim().is_empty() {
                            continue;
                        }
                        let h = (f.baseline - f.line_top).max(f.style.font_size) + 3.0;
                        out.push((f.x, f.line_top, f.width, h, f.text.to_string()));
                    }
                }
            });
        }
        out
    }

    /// The selected text and its highlight rects (document coords), for the current
    /// anchor→cursor selection. Flow (line-based) selection: whole lines between the endpoints,
    /// trimmed to the anchor x on the first line and the cursor x on the last.
    fn selection_text_and_rects(&self) -> (String, Vec<(f32, f32, f32, f32)>) {
        let (Some((ax, ay)), Some((bx, by))) = (self.sel_start, self.sel_end) else {
            return (String::new(), Vec::new());
        };
        // Order endpoints top-to-bottom (then left-to-right on the same line).
        let ((sx, sy), (ex, ey)) = if (ay, ax) <= (by, bx) {
            ((ax, ay), (bx, by))
        } else {
            ((bx, by), (ax, ay))
        };

        let mut runs = self.page_text_runs();
        runs.sort_by(|a, b| {
            (a.1, a.0)
                .partial_cmp(&(b.1, b.0))
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        // Which runs fall in the vertical band (by run vertical midpoint).
        let in_band: Vec<_> = runs
            .into_iter()
            .filter(|(_, y, _, h, _)| {
                let mid = y + h / 2.0;
                mid >= sy - 1.0 && mid <= ey + 1.0
            })
            .collect();
        if in_band.is_empty() {
            return (String::new(), Vec::new());
        }
        let top_line = in_band.iter().map(|r| r.1).fold(f32::MAX, f32::min);
        let bot_line = in_band.iter().map(|r| r.1).fold(f32::MIN, f32::max);
        let single_line = (bot_line - top_line).abs() < 1.0;

        let mut rects = Vec::new();
        // (line top, the line's text so far, the right edge of its last run)
        let mut lines: Vec<(f32, String, f32)> = Vec::new();
        for (x, y, w, h, text) in in_band {
            // Trim the boundary lines to the horizontal selection extent.
            let on_top = (y - top_line).abs() < 1.0;
            let on_bot = (y - bot_line).abs() < 1.0;
            if single_line {
                if x + w < sx || x > ex {
                    continue;
                }
            } else if on_top && x + w < sx {
                continue;
            } else if on_bot && x > ex {
                continue;
            }
            rects.push((x, y, w, h));
            // ⚠ A LINE-BREAK OPPORTUNITY IS NOT A SPACE. This used to collect each line's runs into
            // a `Vec<String>` and `join(" ")` them — but inline layout emits one run per break
            // OPPORTUNITY, not per line, and CSS puts one after a hyphen, after `//` and after `?`.
            // So copying `non-mainstream` pasted `non- mainstream`, and copying a URL pasted
            // `https:// example.com/? a=1`. Grouping is already per line here, so the baseline half
            // of `TextFragment::continues` is implicit and only the x-adjacency test is needed: runs
            // whose boxes touch are one word. (Third independent instance of this defect — see
            // `Page::visible_text` at tick 577 and `shell::find` in the same tick as this.)
            match lines.last_mut() {
                Some((ly, line, right)) if (*ly - y).abs() < 1.0 => {
                    if x > *right + 0.5 {
                        line.push(' ');
                    }
                    line.push_str(&text);
                    *right = x + w;
                }
                _ => lines.push((y, text, x + w)),
            }
        }
        let text = lines
            .iter()
            .map(|(_, line, _)| line.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        (text, rects)
    }

    /// Select the entire page (Ctrl+A): span from the top-left to below the last run.
    fn select_all(&mut self) {
        let runs = self.page_text_runs();
        if runs.is_empty() {
            return;
        }
        let max_y = runs.iter().map(|r| r.1 + r.3).fold(0.0_f32, f32::max);
        let max_x = runs.iter().map(|r| r.0 + r.2).fold(0.0_f32, f32::max);
        self.sel_start = Some((0.0, 0.0));
        self.sel_end = Some((max_x + 1.0, max_y + 1.0));
        self.rerender();
    }

    /// W7.H9.b: open the save prompt for the login form on this page, if a human submitted it.
    fn offer_save_prompt(&mut self) {
        let Some(page) = self.page.as_ref() else {
            return;
        };
        // N1: never touch the OS credential store for a form without a typed password.
        if !manuk_store::prompt::wants_save_offer(page.dom(), self.activation.as_ref()) {
            return;
        }
        let Some(store) = open_vault_briefly() else {
            return;
        };
        if let Some(p) =
            manuk_store::prompt::offer_save(page.dom(), &store, self.activation.as_ref())
        {
            tracing::info!(realm = %p.realm, update = p.is_update, "password manager: offering to save");
            self.pw_bar = Some(PwBar::Save(p));
        }
    }

    /// [`Self::offer_save_prompt`] for an isolated tab: the renderer says what the human's input submitted, the
    /// broker (this process) owns the vault.
    fn offer_save_isolated(&mut self, url: &str, login: manuk_isolation::proto::Login) {
        let Some((tab, activation)) = self.iso_gesture.take() else {
            return;
        };
        // `MANUK_NO_ISO_PASSWORD=1` is the gate's red control.
        if tab != self.tab_id
            || login.password.is_empty()
            || std::env::var_os("MANUK_NO_ISO_PASSWORD").is_some()
        {
            return;
        }
        let Some(store) = open_vault_briefly() else {
            return;
        };
        if let Some(p) = manuk_store::prompt::offer_save_values(
            url,
            login.username,
            login.password,
            &store,
            Some(&activation),
        ) {
            tracing::info!(realm = %p.realm, update = p.is_update, "password manager: offering to save");
            self.pw_bar = Some(PwBar::Save(p));
            self.needs_paint = true;
        }
    }

    /// [`Self::fill_saved_login`] for an isolated tab.
    fn fill_saved_login_isolated(&mut self) {
        if std::env::var_os("MANUK_NO_ISO_PASSWORD").is_some() {
            return;
        }
        let store = match crate::vault::open() {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!("password vault unavailable: {e:#}");
                return;
            }
        };
        let Some(tab) = self.iso.get_mut(&self.tab_id) else {
            return;
        };
        let Some(url) = tab.login_url().map(str::to_string) else {
            return;
        };
        match manuk_store::fill::credential_for(&store, &url, self.activation.as_ref()) {
            Ok(c) => {
                let u = tab.fill_login(manuk_isolation::proto::Login {
                    username: c.username,
                    password: c.password,
                });
                tracing::info!("password vault: filling the login form");
                self.apply_iso_update(u);
            }
            Err(e @ manuk_store::fill::FillError::NeedsPick(_)) => {
                self.pw_bar = manuk_store::prompt::Picker::from_fill_error(e).map(PwBar::Pick);
            }
            Err(e) => tracing::info!("password vault: {e}"),
        }
        self.rerender();
    }

    /// W7.H9.b: keys while the password bar is open. Returns true when consumed.
    fn pw_bar_key(&mut self, key: &Key) -> bool {
        let Some(bar) = self.pw_bar.take() else {
            return false;
        };
        let width = self.viewport.width;
        match (bar, key) {
            (PwBar::Save(p), Key::Named(NamedKey::Enter)) => {
                match p.accept(self.activation.as_ref()) {
                    Ok(c) => match crate::vault::add(&c.signon_realm, &c.username, &c.password) {
                        Ok(()) => tracing::info!("password manager: saved a login"),
                        Err(e) => tracing::warn!("password manager: could not save: {e:#}"),
                    },
                    Err(e) => tracing::info!("password manager: {e}"),
                }
            }
            (PwBar::Pick(pk), Key::Character(c)) => {
                let idx = c
                    .chars()
                    .next()
                    .and_then(|d| d.to_digit(10))
                    .map(|d| d as usize);
                let iso = self.iso.get_mut(&self.tab_id);
                match (idx, self.page.as_mut()) {
                    (Some(i), None) if i >= 1 && iso.is_some() => {
                        if let (Ok(c), Some(tab)) =
                            (pk.credential(i - 1, self.activation.as_ref()), iso)
                        {
                            let u = tab.fill_login(manuk_isolation::proto::Login {
                                username: c.username,
                                password: c.password,
                            });
                            self.apply_iso_update(u);
                        }
                    }
                    (Some(i), Some(page)) if i >= 1 => {
                        match pk.pick(i - 1, page, self.activation.as_ref(), &self.fonts, width) {
                            Ok(_) => tracing::info!("password manager: filled from a picked login"),
                            Err(e) => tracing::info!("password manager: {e}"),
                        }
                    }
                    _ => self.pw_bar = Some(PwBar::Pick(pk)), // not a pick: keep it open
                }
            }
            (_, Key::Named(NamedKey::Escape)) | (PwBar::Save(_), Key::Named(NamedKey::Enter)) => {}
            (bar, _) => {
                self.pw_bar = Some(bar);
                return false;
            }
        }
        self.rerender();
        true
    }

    /// W7.H9.b: the bar text (realm + username only, never a password).
    fn pw_bar_text(&self) -> Option<String> {
        Some(match self.pw_bar.as_ref()? {
            PwBar::Save(p) => format!(
                "{} password for {} ({})?   Enter = save, Esc = not now",
                if p.is_update { "Update" } else { "Save" },
                p.realm,
                p.username
            ),
            PwBar::Pick(pk) => {
                let rows: Vec<String> = pk
                    .rows()
                    .iter()
                    .enumerate()
                    .take(9)
                    .map(|(i, r)| format!("{}: {} ({})", i + 1, r.realm, r.username))
                    .collect();
                format!(
                    "Related sites: {}   (press a number, Esc = cancel)",
                    rows.join("   ")
                )
            }
            PwBar::List(rows) => {
                let r: Vec<String> = rows
                    .iter()
                    .map(|r| format!("{} ({})", r.realm, r.username))
                    .collect();
                format!(
                    "Saved logins: {}   (Esc = close)",
                    if r.is_empty() {
                        "none".into()
                    } else {
                        r.join("   ")
                    }
                )
            }
        })
    }

    fn draw_pw_bar(&self, canvas: &mut Ui, w: u32, h: u32) {
        let Some(text) = self.pw_bar_text() else {
            return;
        };
        let lift = if self.agent.is_some() || self.agent_open {
            AGENT_STRIP_H
        } else {
            0.0
        };
        let top = h as f32 - AGENT_STRIP_H - lift;
        canvas.fill_rect(
            0.0,
            top,
            w as f32,
            AGENT_STRIP_H,
            Rgba {
                r: 48,
                g: 52,
                b: 64,
                a: 255,
            },
        );
        let style = TextStyle {
            rtl: false,
            sideways: false,
            decoration: Default::default(),
            font_key: FontKey {
                family: FontFamily::SansSerif,
                weight: 400,
                italic: false,
                pua_family: None,
            },
            font_size: 13.0,
            color: Rgba {
                r: 235,
                g: 236,
                b: 240,
                a: 255,
            },
            line_height: 16.0,
            line_height_normal: false,
            letter_spacing: 0.0,
            word_spacing: 0.0,
            shadow: None,
        };
        canvas.draw_text(
            &self.fonts,
            12.0,
            top + AGENT_STRIP_H / 2.0 + 5.0,
            &clip_text(&text, w as f32 - 24.0),
            &style,
        );
    }

    /// W7.H9: fill the login form from the vault. The vault opens lazily (its key comes from the OS secret
    /// store); a related-domain match is only listed, never typed. Logs outcomes, never values.
    fn fill_saved_login(&mut self) {
        let width = self.viewport.width;
        let store = match crate::vault::open() {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!("password vault unavailable: {e:#}");
                return;
            }
        };
        let Some(page) = self.page.as_mut() else {
            return;
        };
        match manuk_store::fill::fill_login(
            page,
            &store,
            self.activation.as_ref(),
            &self.fonts,
            width,
        ) {
            Ok(rep) => tracing::info!(
                fields = rep.fields_filled,
                "password vault: filled the login form"
            ),
            Err(manuk_store::fill::FillError::NeedsPick(s)) => {
                self.pw_bar = manuk_store::prompt::Picker::from_fill_error(
                    manuk_store::fill::FillError::NeedsPick(s),
                )
                .map(PwBar::Pick);
            }
            Err(e) => tracing::info!("password vault: {e}"),
        }
        self.rerender();
    }

    /// W7.H9: fill address/contact fields from the autofill profile (never cards or passwords).
    fn fill_profile_fields(&mut self) {
        let width = self.viewport.width;
        let profile = crate::vault::load_profile();
        let Some(page) = self.page.as_mut() else {
            return;
        };
        match manuk_store::fill::fill_profile(
            page,
            &profile,
            self.activation.as_ref(),
            &self.fonts,
            width,
        ) {
            Ok(rep) => tracing::info!(fields = rep.fields_filled, "autofill: filled fields"),
            Err(e) => tracing::info!("autofill: {e}"),
        }
        self.rerender();
    }

    /// W7.H9: text the platform input method committed (a CJK composition, a dead-key sequence, an
    /// emoji picker). Goes where a typed character would go.
    fn commit_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if self.agent_open {
            self.agent_input.push_str(text);
            self.rerender();
        } else if self.omnibox_open {
            chrome::edit_field(
                &mut self.omnibox_input,
                &mut self.omnibox_selected,
                chrome::FieldEdit::Insert(text),
            );
            self.log_suggestions();
            self.rerender();
        } else if self.find_open {
            self.find_query.push_str(text);
            self.refresh_find();
            self.rerender();
        } else if let Some(tab) = self.iso.get_mut(&self.tab_id) {
            let u = tab.text(text);
            self.apply_iso_update(u);
        } else if self.focused_input.is_some() {
            self.edit_focused_input(text, false);
        }
    }

    /// Copy the current selection to the clipboard (Ctrl+C).
    fn copy_selection(&self) {
        let (text, _) = self.selection_text_and_rects();
        self.set_clipboard(&text);
    }

    /// Open any URLs the page requested via `window.open(...)` as new tabs (resolved against
    /// the current page), focusing the last one — the multi-window/OAuth-popup pattern.
    /// Drain `navigator.clipboard.writeText(...)` calls a handler made and write them to the real OS
    /// clipboard — how a page's "copy" button actually copies. Last write wins (one clipboard value).
    fn pump_clipboard(&mut self) {
        for text in {
            let raw = manuk_js::take_clipboard_writes();
            let n = raw.len();
            let ok = manuk_consent::admit_clipboard(raw, self.activation.as_ref());
            if ok.len() < n {
                tracing::warn!(
                    dropped = n - ok.len(),
                    "clipboard: dropped writes made outside a human gesture"
                );
            }
            ok
        } {
            self.set_clipboard(&text);
            tracing::info!(
                len = text.len(),
                "navigator.clipboard.writeText -> OS clipboard"
            );
        }
    }

    fn handle_window_opens(&mut self) {
        let opener_tab = self.tab_id;
        let opener_win = self.win_id_for(opener_tab);
        for (win_id, raw) in manuk_js::take_window_opens() {
            let resolved = url::Url::parse(&self.url)
                .ok()
                .and_then(|base| base.join(&raw).ok())
                .map(|u| u.to_string())
                .unwrap_or(raw);
            let id = self.browser.open(resolved.clone());
            // Bind the JS-allocated window id to this new tab so a later postMessage to the
            // returned handle routes here, and record its opener for `window.opener`.
            self.win_to_tab.insert(win_id, id);
            self.tab_win.insert(id, win_id);
            self.tab_opener.insert(id, opener_win);
            self.focus_tab(id);
            tracing::info!(url = %resolved, win = win_id, opener = opener_win, "window.open -> new tab");
        }
    }

    /// The process-unique JS window id for `tab`, allocating (and recording the reverse map) on
    /// first use. Every tab that runs JS needs one so `postMessage` routing + `window.opener`
    /// resolve.
    fn win_id_for(&mut self, tab: TabId) -> u64 {
        if let Some(w) = self.tab_win.get(&tab) {
            return *w;
        }
        let w = manuk_js::next_window_id();
        self.tab_win.insert(tab, w);
        self.win_to_tab.insert(w, tab);
        w
    }

    /// L03 — drain page-issued cross-window `postMessage` sends and route each to its target
    /// window's tab (the active page or a background tab), firing a `message` MessageEvent there.
    /// The send queue is a single shared thread-local, so draining via the active page collects
    /// every send regardless of which document posted. Called after dispatch / load / fetches.
    fn pump_messages(&mut self) {
        let msgs = match self.page.as_ref() {
            Some(p) => p.take_messages(),
            None => return,
        };
        if msgs.is_empty() {
            return;
        }
        let w = self.viewport.width;
        for (target_win, json, origin, source_win) in msgs {
            let Some(&tab) = self.win_to_tab.get(&target_win) else {
                tracing::debug!(
                    target_win,
                    "postMessage to an unknown/closed window; dropped"
                );
                continue;
            };
            if tab == self.tab_id {
                if let Some(p) = self.page.as_mut() {
                    p.deliver_message(&json, &origin, source_win, &self.fonts, w);
                }
            } else if let Some(p) = self.browser.page_mut(tab) {
                p.deliver_message(&json, &origin, source_win, &self.fonts, w);
            }
            tracing::info!(target_win, source_win, "postMessage routed");
        }
    }

    /// Run `f` (anything that may reflow the document) with **scroll anchoring** applied.
    ///
    /// A feed loads an image, an ad or the next page of posts *above* the user's reading position;
    /// the document grows there and every following box shifts down, so the line they were reading
    /// jumps off the screen. This captures the element at the top of the viewport first, and
    /// afterwards moves `scroll_y` by however far that element moved — so the growth happens
    /// off-screen, where it belongs, and the user's content stays still.
    ///
    /// The half-pixel threshold keeps the correction from fighting normal sub-pixel layout noise:
    /// anchoring that is not inert when nothing moved becomes its own source of drift.
    fn with_scroll_anchor<F: FnOnce(&mut Self)>(&mut self, f: F) {
        let anchor = self
            .page
            .as_ref()
            .and_then(|p| p.capture_scroll_anchor(self.scroll_y));
        f(self);
        if let (Some(a), Some(page)) = (anchor, self.page.as_ref()) {
            let delta = page.scroll_anchor_delta(&a, self.scroll_y);
            if delta.abs() > 0.5 {
                let max = self.viewport.max_scroll();
                self.scroll_y = (self.scroll_y + delta).clamp(0.0, max.max(0.0));
            }
        }
    }

    /// Drain what the page's WebSockets asked for and perform it.
    ///
    /// **A WebSocket is bidirectional, which is what makes this different from `pump_fetches`.** A
    /// fetch is one request and one response, so the worker can be a fire-and-forget task. A socket
    /// stays open and is written to long after it was opened, so each connection gets a task that
    /// owns the `WebSocketConn` and an mpsc the UI thread queues frames onto. The task selects
    /// between "the page wants to send" and "the server said something", which is the only way to
    /// service both without one starving the other.
    fn pump_websockets(&mut self) {
        let base = self
            .page
            .as_ref()
            .map(|p| p.base_url().to_string())
            .unwrap_or_else(|| self.url.clone());
        let ops = match self.page.as_ref() {
            Some(p) => p.take_ws_ops(),
            None => return,
        };
        for (id, op) in ops {
            match op {
                manuk_page::WsOp::Connect { url, protocols } => {
                    // Resolve against the document, so a page can write `new WebSocket("/live")`.
                    let abs = url::Url::parse(&base)
                        .ok()
                        .and_then(|b| b.join(&url).ok())
                        .map(|u| u.to_string())
                        .unwrap_or(url);
                    let page_origin = url::Url::parse(&base)
                        .ok()
                        .map(|b| b.origin().ascii_serialization());
                    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
                    self.ws_send.insert(id, tx);
                    let (gen, proxy) = (self.nav_gen, self.proxy.clone());
                    self.rt.spawn(async move {
                        let send = |event| {
                            let _ = proxy.send_event(NavEvent::PageWebSocket { gen, id, event });
                        };
                        let mut conn =
                            match manuk_net::websocket::WebSocketConn::connect_from(
                                &abs,
                                &protocols,
                                page_origin.as_deref(),
                            )
                            .await
                            {
                                Ok(c) => c,
                                Err(e) => {
                                    tracing::warn!(url = %abs, error = %e, "websocket connect failed");
                                    // A page is written to survive this: `error` then `close`, with
                                    // 1006 (abnormal) and wasClean=false, which is what a reconnect
                                    // loop backs off on.
                                    send(manuk_page::WsEvent::Error {
                                        message: e.to_string(),
                                    });
                                    send(manuk_page::WsEvent::Close {
                                        code: 1006,
                                        reason: String::new(),
                                        clean: false,
                                    });
                                    return;
                                }
                            };
                        send(manuk_page::WsEvent::Open {
                            protocol: conn.protocol().to_string(),
                            extensions: String::new(),
                        });
                        loop {
                            tokio::select! {
                                // The page wants to send. `None` = the UI thread dropped the
                                // sender (navigation, or the page called close()), so we close.
                                outgoing = rx.recv() => match outgoing {
                                    Some(msg) => {
                                        let n = match &msg {
                                            manuk_net::websocket::WsMessage::Text(t) => t.len(),
                                            manuk_net::websocket::WsMessage::Binary(b) => b.len(),
                                        };
                                        if let Err(e) = conn.send(msg).await {
                                            tracing::warn!(error = %e, "websocket send failed");
                                            send(manuk_page::WsEvent::Error { message: e.to_string() });
                                            break;
                                        }
                                        // Frame is on the wire — release the page's bufferedAmount.
                                        send(manuk_page::WsEvent::Sent { bytes: n });
                                    }
                                    None => {
                                        let _ = conn.close().await;
                                        send(manuk_page::WsEvent::Close {
                                            code: 1000,
                                            reason: String::new(),
                                            clean: true,
                                        });
                                        break;
                                    }
                                },
                                // The server said something — including nothing ever, which is
                                // why this must not be a polling loop.
                                incoming = conn.recv() => match incoming {
                                    Ok(Some(manuk_net::websocket::WsMessage::Text(t))) => {
                                        send(manuk_page::WsEvent::Message {
                                            data: t.into_bytes(),
                                            binary: false,
                                        });
                                    }
                                    Ok(Some(manuk_net::websocket::WsMessage::Binary(b))) => {
                                        send(manuk_page::WsEvent::Message { data: b, binary: true });
                                    }
                                    Ok(None) => {
                                        send(manuk_page::WsEvent::Close {
                                            code: 1000,
                                            reason: String::new(),
                                            clean: true,
                                        });
                                        break;
                                    }
                                    Err(e) => {
                                        tracing::warn!(error = %e, "websocket receive failed");
                                        send(manuk_page::WsEvent::Error { message: e.to_string() });
                                        send(manuk_page::WsEvent::Close {
                                            code: 1006,
                                            reason: String::new(),
                                            clean: false,
                                        });
                                        break;
                                    }
                                },
                            }
                        }
                    });
                }
                manuk_page::WsOp::Send { data, binary } => {
                    if let Some(tx) = self.ws_send.get(&id) {
                        let msg = if binary {
                            manuk_net::websocket::WsMessage::Binary(data)
                        } else {
                            manuk_net::websocket::WsMessage::Text(
                                String::from_utf8_lossy(&data).into_owned(),
                            )
                        };
                        let _ = tx.send(msg);
                    }
                }
                manuk_page::WsOp::Close { .. } => {
                    // Dropping the sender is the close signal — the task completes the closing
                    // handshake and reports it back, so the page's `onclose` reflects the real
                    // close rather than an optimistic one.
                    self.ws_send.remove(&id);
                }
            }
        }
    }

    /// Drain page-issued `fetch`/`XHR` requests, perform each over the network, and settle the
    /// page's Promise / XHR callbacks — looping so a reaction that issues a follow-on request
    /// (a common SPA pattern) also runs. Bounded to keep a runaway request chain from stalling
    /// the UI thread. Synchronous `block_on` for now (the requests are HTTP-cached); truly
    /// non-blocking async fetch is a logged follow-on.
    fn pump_fetches(&mut self) {
        let base = self
            .page
            .as_ref()
            .map(|p| p.base_url().to_string())
            .unwrap_or_else(|| self.url.clone());
        // The page's origin, for the CORS read barrier on cross-origin `fetch()`/XHR. `None` for an
        // opaque page origin (`about:`, `data:`), where CORS is not enforced.
        let page_origin = url::Url::parse(&base)
            .ok()
            .and_then(|u| manuk_net::cors::origin_of(&u));
        let mut did_any = false;
        for _ in 0..8 {
            let reqs = match self.page.as_ref() {
                Some(p) => p.take_fetches(),
                None => break,
            };
            if reqs.is_empty() {
                break;
            }
            for (id, raw_url, method, headers, body) in reqs {
                did_any = true;
                let url = url::Url::parse(&base)
                    .ok()
                    .and_then(|b| b.join(&raw_url).ok())
                    .map(|u| u.to_string())
                    .unwrap_or(raw_url);
                // DEBT-1: perform the request OFF the UI thread and settle it when it lands. This
                // used to `block_on` here — a page calling a slow API froze the entire browser.
                let gen = self.nav_gen;
                let proxy = self.proxy.clone();
                let page_origin = page_origin.clone();
                self.rt.spawn(async move {
                    // Is this a cross-origin request? If so it is subject to the CORS read barrier,
                    // and — like every browser — it carries an `Origin` header so a server doing
                    // reflective `Access-Control-Allow-Origin` can echo it back.
                    let req_url = url::Url::parse(&url).ok();
                    let cross_origin = match (&page_origin, &req_url) {
                        (Some(po), Some(ru)) => manuk_net::cors::is_cross_origin(po, ru),
                        _ => false,
                    };
                    // Replay the page's request headers onto the wire — `Authorization` and a
                    // non-JSON `Content-Type` were dropped here too, so an authenticated in-shell
                    // fetch reached the server anonymous and 401'd. Default `Content-Type` only when
                    // the page did not set one (an explicit form encoding must survive).
                    let mut hdrs: Vec<(&str, &str)> = headers
                        .iter()
                        .map(|(k, v)| (k.as_str(), v.as_str()))
                        .collect();
                    let is_get = method.eq_ignore_ascii_case("GET") || method.is_empty();
                    if !is_get
                        && !headers
                            .iter()
                            .any(|(k, _)| k.eq_ignore_ascii_case("content-type"))
                    {
                        hdrs.push(("content-type", "application/json"));
                    }
                    if cross_origin
                        && !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("origin"))
                    {
                        if let Some(po) = &page_origin {
                            hdrs.push(("origin", po.as_str()));
                        }
                    }
                    // **CORS preflight (W3.10):** a non-simple cross-origin request is not even sent
                    // unless the server's OPTIONS answer allows it; the page sees a network failure.
                    if cross_origin {
                        if let Some(po) = &page_origin {
                            let allowed = manuk_net::cors_preflight(po, &url, &method, &headers)
                                .await
                                .unwrap_or(false);
                            if !allowed {
                                tracing::info!(url = %url, "page fetch blocked: CORS preflight not allowed");
                                let _ = proxy.send_event(NavEvent::PageFetchStream {
                                    gen,
                                    id,
                                    event: manuk_page::FetchStreamEvent::Head {
                                        status: 0,
                                        headers: Vec::new(),
                                    },
                                });
                                let _ = proxy.send_event(NavEvent::PageFetchStream {
                                    gen,
                                    id,
                                    event: manuk_page::FetchStreamEvent::End,
                                });
                                return;
                            }
                        }
                    }
                    let bytes = manuk_net::Bytes::from(body.into_bytes());

                    // **Streamed, not buffered.** `Head` goes up the moment the response headers
                    // land — which is when a real `fetch()` promise resolves — and each body chunk
                    // follows as it comes off the socket, so the page renders a token stream as it
                    // types rather than in one lump when the server finishes.
                    use std::sync::atomic::{AtomicBool, Ordering};
                    use std::sync::Arc;
                    let head_sent = Arc::new(AtomicBool::new(false));
                    let blocked = Arc::new(AtomicBool::new(false));

                    let (hp, cp) = (proxy.clone(), proxy.clone());
                    let (hs, hb) = (head_sent.clone(), blocked.clone());
                    let cb = blocked.clone();
                    let (hurl, hpo, hru) = (url.clone(), page_origin.clone(), req_url.clone());

                    let result = manuk_net::request_streaming(
                        &method,
                        &url,
                        &hdrs,
                        bytes,
                        |meta| {
                            hs.store(true, Ordering::SeqCst);
                            // CORS read barrier, now applied AT THE HEADERS — which is strictly
                            // better than the buffered path did it: a cross-origin response the
                            // server did not opt in to share is refused before a single body byte
                            // is forwarded to the page, rather than after the whole body was read.
                            // Surfaced as Chromium does, a network failure (`status 0`) rejecting
                            // the promise with a TypeError. Default `fetch()` credentials mode is
                            // `same-origin`, so a cross-origin request is uncredentialed.
                            let readable = !cross_origin
                                || match (&hpo, &hru) {
                                    (Some(po), Some(ru)) => manuk_net::cors::fetch_response_readable(
                                        po,
                                        ru,
                                        &meta.headers,
                                        false,
                                    ),
                                    _ => true,
                                };
                            let event = if readable {
                                manuk_page::FetchStreamEvent::Head {
                                    status: meta.status,
                                    headers: meta.headers.clone(),
                                }
                            } else {
                                hb.store(true, Ordering::SeqCst);
                                tracing::info!(
                                    url = %hurl,
                                    "page fetch blocked by CORS (no matching Access-Control-Allow-Origin)"
                                );
                                manuk_page::FetchStreamEvent::Head {
                                    status: 0,
                                    headers: Vec::new(),
                                }
                            };
                            let _ = hp.send_event(NavEvent::PageFetchStream { gen, id, event });
                        },
                        |chunk| {
                            // A CORS-refused body is dropped on the floor here — it must never
                            // reach the page, and the promise it belongs to is already rejected.
                            if cb.load(Ordering::SeqCst) {
                                return;
                            }
                            let _ = cp.send_event(NavEvent::PageFetchStream {
                                gen,
                                id,
                                event: manuk_page::FetchStreamEvent::Chunk(chunk.to_vec()),
                            });
                        },
                    )
                    .await;

                    match result {
                        Ok(_) => {
                            let _ = proxy.send_event(NavEvent::PageFetchStream {
                                gen,
                                id,
                                event: manuk_page::FetchStreamEvent::End,
                            });
                        }
                        Err(e) => {
                            tracing::warn!(url = %url, error = %e, "page fetch failed");
                            // A failure BEFORE the headers has to reject the promise; one after
                            // them can only truncate the body, and a page that never sees `done`
                            // spins forever waiting for an answer that is not coming.
                            let event = if head_sent.load(Ordering::SeqCst) {
                                manuk_page::FetchStreamEvent::End
                            } else {
                                manuk_page::FetchStreamEvent::Head {
                                    status: 0,
                                    headers: Vec::new(),
                                }
                            };
                            let _ = proxy.send_event(NavEvent::PageFetchStream { gen, id, event });
                        }
                    }
                });
            }
            // Nothing to drain synchronously any more — the responses arrive as events.
            break;
        }
        if did_any {
            // A response may have carried Set-Cookie (e.g. a session refresh); persist it.
            manuk_net::save_cookies();
            manuk_net::webstorage::save();
            self.rerender();
        }
    }

    /// Reflect page `history` ops (SPA client-side routing) into the chrome. `pushState`/
    /// `replaceState` update the omnibox URL + the back/forward stack **without a network
    /// navigation**; JS-initiated `back`/`forward`/`go` fall back to the ordinary navigate path
    /// (correct URL, though it reloads rather than firing popstate — same-document back/forward
    /// with per-entry state restore is a logged follow-on).
    fn handle_history_ops(&mut self) {
        let ops = match self.page.as_ref() {
            Some(p) => p.take_history_ops(),
            None => return,
        };
        self.apply_history_ops(ops.into_iter().map(|(k, _, u)| (k, u)).collect());
    }

    fn apply_history_ops(&mut self, ops: Vec<(u8, String)>) {
        let mut routed = false;
        for (kind, url) in ops {
            match kind {
                0 => {
                    if !url.is_empty() {
                        self.history.push(url.clone());
                        self.url = url;
                        routed = true;
                    }
                }
                1 => {
                    if !url.is_empty() {
                        self.history.replace_current(url.clone());
                        self.url = url;
                        routed = true;
                    }
                }
                2 => {
                    if let Some(u) = self.history.back().map(str::to_string) {
                        self.goto_no_history(&u);
                    }
                }
                3 => {
                    if let Some(u) = self.history.forward().map(str::to_string) {
                        self.goto_no_history(&u);
                    }
                }
                4 => {
                    if let Ok(n) = url.parse::<i64>() {
                        if let Some(u) = self.history.traverse(n).map(str::to_string) {
                            self.goto_no_history(&u);
                        }
                    }
                }
                _ => {}
            }
        }
        if routed {
            // Keep the omnibox (unless the user is typing) + tab record in sync with the route.
            if !self.omnibox_open {
                self.omnibox_input = self.url.clone();
            }
            if !title_sync_off() {
                if let Some(p) = self.page.as_mut() {
                    p.refresh_title();
                }
            }
            let (title, height) = match (self.page.as_ref(), self.iso.get_mut(&self.tab_id)) {
                (Some(p), None) => (p.title.clone(), p.content_height),
                (_, Some(t)) => (t.title.clone(), t.content_height),
                _ => Default::default(),
            };
            // A browser records a client-side route in history like any other visit.
            let url = self.url.clone();
            self.record_visit(&url, &title);
            self.browser
                .set_loaded(self.tab_id, self.url.clone(), title, height);
            self.rerender();
        }
    }

    /// Run a hamburger-menu action (the same operations as the keyboard shortcuts).
    fn run_menu_action(&mut self, action: MenuAction) {
        match action {
            MenuAction::NewTab => self.new_tab(),
            MenuAction::DuplicateTab => self.duplicate_tab(self.tab_id),
            MenuAction::Bookmark => self.toggle_bookmark(),
            MenuAction::History => {
                // Open the omnibox empty so the dropdown shows recent history.
                self.omnibox_open = true;
                self.omnibox_input.clear();
            }
            MenuAction::Downloads => {
                // Show a real panel. (Before EPOCH-1 this only wrote to the log — the user saw
                // nothing at all, which is a dead affordance.)
                self.downloads_open = !self.downloads_open;
                self.rerender();
            }
            MenuAction::Find => {
                self.find_open = true;
                self.find_query.clear();
                self.find_session = FindSession::default();
            }
            MenuAction::ZoomIn => self.apply_zoom(chrome::zoom_in(self.zoom)),
            MenuAction::ZoomOut => self.apply_zoom(chrome::zoom_out(self.zoom)),
            MenuAction::ZoomReset => self.apply_zoom(chrome::zoom_reset()),
        }
    }

    /// E1 full-page zoom: re-lay-out at the new factor (crisp), not a bitmap scale.
    /// Layout zoom actually applied: the user's page zoom times the window scale factor, so a 2x
    /// display lays out and rasterizes every CSS px as 2 physical px.
    fn eff_zoom(&self) -> f32 {
        self.eff_zoom_for(self.zoom)
    }

    fn eff_zoom_for(&self, zoom: f32) -> f32 {
        effective_zoom(zoom, self.dpr)
    }

    /// The window's scale factor changed (or became known): publish it to JS and relayout.
    fn set_scale_factor(&mut self, dpr: f64) {
        let dpr = if dpr.is_finite() && dpr > 0.0 {
            dpr as f32
        } else {
            1.0
        };
        if (dpr - self.dpr).abs() < 1e-4 {
            return;
        }
        self.dpr = dpr;
        manuk_css::values::set_device_pixel_ratio(dpr);
        let (width, z) = (self.viewport.width, self.eff_zoom());
        if let Some(page) = &mut self.page {
            page.relayout_zoomed(&self.fonts, width, z);
            self.viewport.content_height = page.content_height;
        }
        self.clamp_scroll();
        self.rerender();
    }

    fn apply_zoom(&mut self, zoom: f32) {
        self.zoom = zoom;
        // Remember this zoom for the site (per-origin, as a real browser does): the next visit to
        // any page on this origin restores it. A return to the default zoom drops the entry so the
        // map doesn't accumulate no-op overrides.
        if let Some(key) = chrome::origin_key(&self.url) {
            if (zoom - self.settings.default_zoom).abs() < 0.001 {
                self.settings.zoom_by_origin.remove(&key);
            } else {
                self.settings.zoom_by_origin.insert(key, zoom);
            }
            self.persist_settings();
        }
        let width = self.viewport.width;
        let eff = self.eff_zoom_for(zoom);
        if let Some(tab) = self.iso.get_mut(&self.tab_id) {
            let h = self.viewport.height.max(1.0) as u32;
            let u = tab.relayout(width as u32, h, eff);
            self.apply_iso_update(u);
            self.rerender();
            return;
        }
        if let Some(page) = &mut self.page {
            page.relayout_zoomed(&self.fonts, width, eff);
            self.viewport.content_height = page.content_height;
        }
        self.clamp_scroll();
        // Rects moved, so any find highlights must be recomputed.
        if self.find_open {
            self.refresh_find();
        }
        self.rerender();
    }

    /// Navigate to `url`, recording it in the history stack. L32: if the page was speculatively
    /// prewarmed it is already in the bfcache — serve it instantly (no fetch/pipeline) instead of
    /// a fresh load.
    fn goto(&mut self, url: &str) {
        // A user-initiated navigation starts a fresh refresh budget. `goto_no_history` deliberately
        // does NOT reset it: that is the entry the refresh path itself uses, and a counter a loop
        // can reset is not a bound.
        self.redirect_hops = 0;
        if self.bfcache.iter().any(|(u, _)| u == url) && self.restore_from_bfcache(url) {
            tracing::info!(%url, "prerender: instant click served from prewarmed bfcache");
            self.history.push(url.to_string());
            return;
        }
        self.goto_no_history(url);
        self.history.push(url.to_string());
    }

    /// Load `url` without touching the history stack (used by back/forward). Stashes the
    /// outgoing page into the bfcache so a later Back/Forward to it is instant.
    fn goto_no_history(&mut self, url: &str) {
        self.stash_current();
        self.url = url.to_string();
        self.start_fetch(); // off-thread; finish_load swaps the page in when the fetch returns
    }

    /// Window size in px: (w, h).
    fn win_px(&self) -> (u32, u32) {
        match &self.gpu {
            Some(g) => (g.config.width, g.config.height),
            None => (self.width, 768),
        }
    }

    /// W7.S6.a.c.a: load `self.url` in this tab's own renderer (spawning one if the tab has none or it died).
    /// A reload of a crashed tab lands here too, which is what respawns it.
    fn iso_load(&mut self) {
        self.iso_load_with(None);
    }

    fn iso_load_with(&mut self, post: Option<manuk_isolation::proto::PostForm>) {
        let (w, h) = self.win_px();
        let top = self.chrome_top() as u32;
        let url = self.url.clone();
        // A load the human started while the agent holds this tab shows the new page (in its own renderer).
        self.agent_lent = self.agent_lent.filter(|t| *t != self.tab_id);
        self.page = None;
        self.scroll_y = 0.0;
        self.focused_input = None;
        self.sel_start = None;
        self.sel_end = None;
        self.find_session = FindSession::default();
        self.viewport = Viewport::new(w as f32, (h as f32 - self.chrome_top()).max(1.0));
        self.zoom = self.remembered_zoom();
        let zoom = self.eff_zoom();
        let proxy = self.proxy.clone();
        let tab = self.iso.entry(self.tab_id).or_insert_with(|| {
            crate::iso_surface::IsoPane::new(move || {
                let _ = proxy.send_event(NavEvent::IsoReady);
            })
        });
        // The load runs on the tab's worker; its result arrives as `IsoReady` and `apply_iso_update` shows it.
        let u = tab.load(&url, w, h.saturating_sub(top).max(1), post, zoom);
        self.apply_iso_update(u);
        self.rerender();
    }

    /// W7.H6.5.b: what an isolated tab's worker reported. Only the ACTIVE tab's load result touches the window
    /// title / toast / navigation; a background tab's reply just refreshes its own pane.
    fn apply_iso_update(&mut self, u: crate::iso_surface::PaneUpdate) {
        if let Some((url, title)) = u.committed {
            self.commit_navigation(url, title);
        }
        if let Some(final_url) = u.loaded_url {
            // The page came from its final URL (after redirects): the address bar and the tab strip follow it.
            self.url = final_url.clone();
            let title = u.loaded_title.clone().unwrap_or_default();
            let title = if title.is_empty() {
                final_url.clone()
            } else {
                title
            };
            self.record_loaded_visit(&final_url, &title);
            self.browser.set_loaded(self.tab_id, final_url, title, 0.0);
        }
        if let Some(title) = u.loaded_title {
            let title = if title.is_empty() {
                self.url.clone()
            } else {
                title
            };
            self.set_doc_title(&title);
        }
        if let Some(path) = u.downloaded {
            self.record_download(std::path::Path::new(&path));
            self.toast = Some((format!("Downloaded {path}"), std::time::Instant::now()));
        }
        if let Some(e) = u.load_failed {
            tracing::warn!(url = %self.url, "isolated tab load failed: {e}");
            self.toast = Some((
                format!("Could not load {}", self.url),
                std::time::Instant::now(),
            ));
        }
        if u.runs_changed && self.find_open {
            self.refresh_find();
            tracing::info!(
                "find {:?}: {} match(es)",
                self.find_query,
                self.find_session.len()
            );
        }
        self.apply_history_ops(u.history);
        if let Some(l) = u.navigate {
            if u.unprompted {
                self.navigate_unprompted(&l, u.redirect);
            } else {
                self.goto(&l);
            }
        }
        if u.fill_refused {
            self.toast = Some((
                "This page was redirected across sites: reload it to fill".into(),
                std::time::Instant::now(),
            ));
        }
        if let Some((url, login)) = u.login {
            self.offer_save_isolated(&url, login);
        }
        if let Some(p) = u.post {
            self.post_navigate(manuk_agent::forms::UrlencodedPost {
                url: p.url,
                content_type: p.content_type,
                body: p.body,
            });
        }
    }

    /// Apply every pending worker reply (never blocks). Returns whether any pane changed.
    fn drain_iso(&mut self) -> bool {
        let active = self.tab_id;
        let mut changed = false;
        let mut mine = None;
        for (id, t) in self.iso.iter_mut() {
            let u = t.drain();
            changed |= u.changed;
            if *id == active {
                mine = Some(u);
            }
        }
        if let Some(u) = mine {
            self.apply_iso_update(u);
        }
        changed
    }

    /// R2 — move the current page into the bfcache (bounded LRU), keyed by its URL. A no-op
    /// for the blank/home page. Called before every navigation so the page we leave can be
    /// restored instantly on Back/Forward.
    fn stash_current(&mut self) {
        // The outgoing page's last breath (tick 373): `pageswap` fires while the document is
        // still alive — exit animations and state-flush hooks listen on it.
        if let Some(p) = self.page.as_mut() {
            p.fire_pageswap(&self.fonts);
        }
        let Some(page) = self.page.take() else { return };
        let url = self.url.clone();
        if url.is_empty() || url == "about:blank" {
            return;
        }
        self.bfcache.retain(|(u, _)| u != &url);
        self.bfcache.push((
            url,
            BfEntry {
                page,
                scroll: self.scroll_y,
            },
        ));
        while self.bfcache.len() > BFCACHE_CAP {
            self.bfcache.remove(0);
        }
    }

    /// R2 — restore `url` from the bfcache instantly (swap in the constructed page + scroll,
    /// no pipeline). Returns `false` if it wasn't cached. Stashes the current page first so
    /// the page being left stays available for the opposite Back/Forward direction.
    fn restore_from_bfcache(&mut self, url: &str) -> bool {
        self.stash_current();
        let Some(pos) = self.bfcache.iter().position(|(u, _)| u == url) else {
            return false;
        };
        let (_, entry) = self.bfcache.remove(pos);
        let (w, h) = match &self.gpu {
            Some(g) => (g.config.width, g.config.height),
            None => (self.width, 768),
        };
        self.url = url.to_string();
        self.viewport = Viewport::new(w as f32, (h as f32 - self.chrome_top()).max(1.0));
        self.viewport.content_height = entry.page.content_height;
        self.scroll_y = entry.scroll;
        self.clamp_scroll();
        self.set_doc_title(&entry.page.title);
        self.page = Some(entry.page);
        tracing::info!(%url, "restored from bfcache (instant Back/Forward)");
        self.rerender();
        true
    }

    // ---- §5 session persistence + multi-tab navigation ----

    /// Persist the current tab set so the next launch can restore it. Best-effort: a write
    /// failure is logged, never fatal. The active tab's URL/title are already current in the
    /// `Browser` (kept in sync by `load_page`), and secret-bearing URLs are redacted by the
    /// store on save.
    fn save_session(&mut self) {
        if let Some(store) = &self.store {
            let sess = session::session_of(&self.browser);
            match store.save_session(&sess) {
                Ok(()) => tracing::info!(tabs = sess.tabs.len(), "session saved"),
                Err(e) => tracing::warn!("session save failed: {e:#}"),
            }
        }
        // Persist login cookies alongside the session so they survive a restart.
        manuk_net::save_cookies();
        manuk_net::webstorage::save();
        // Bookmarks too — a backstop for the per-toggle save (e.g. a bookmark added, then quit).
        self.persist_bookmarks();
        // ...and the downloads list, a backstop for the per-download save.
        self.persist_downloads();
    }

    /// Flush a pending scroll notification — called once per frame, from the paint path. A page that
    /// registered no `scroll` listener and no observer costs nothing here: `view_changed` asks
    /// before it does any work.
    fn flush_scroll_notification(&mut self) {
        if !std::mem::take(&mut self.scroll_dirty) {
            return;
        }
        self.notify_view_scrolled();
    }

    /// Notify the page that the viewport scrolled, then apply whatever its callbacks asked for
    /// (an infinite-scroll handler routinely scrolls again, or focuses the new content).
    fn notify_view_scrolled(&mut self) {
        let (sy, vw, vh, focus) = (
            self.scroll_y,
            self.viewport.width,
            self.viewport.height,
            self.focused_input,
        );
        if let Some(page) = self.page.as_mut() {
            page.publish_view_state(0.0, sy, focus);
            page.view_changed(sy, vw, vh, true);
        }
        self.apply_view_requests();
        self.handle_window_opens();
        self.pump_fetches();
        self.pump_websockets();
        self.drain_page_requests(false);
    }

    /// Apply the view changes a script asked for: scrolling and focus. The host owns the viewport
    /// and the caret, so a script *requests* and the shell *performs* — which is also what keeps a
    /// hostile page from moving the user's view behind their back at will.
    fn apply_view_requests(&mut self) {
        let (scrolls, focuses) = match self.page.as_ref() {
            Some(p) => (p.take_scroll_requests(), p.take_focus_requests()),
            None => return,
        };
        if let Some(&(_, y)) = scrolls.last() {
            let max = (self.viewport.content_height - self.viewport.height).max(0.0);
            self.scroll_y = y.clamp(0.0, max);
            self.needs_paint = true;
        }
        if let Some(&f) = focuses.last() {
            self.focused_input = f;
            // Record the newly-focused field's value so a later user blur fires `change` only if it
            // actually changed. (A programmatic focus move does not fire `blur` on the old field yet
            // — a separate mechanism.)
            self.focus_value = match (f, self.page.as_ref()) {
                (Some(n), Some(p)) => Some(
                    p.dom()
                        .element(n)
                        .and_then(|e| e.attr("value"))
                        .unwrap_or("")
                        .to_string(),
                ),
                _ => None,
            };
            self.needs_paint = true;
        }
    }

    /// Focus a tab and **wake it on focus**: a hibernated (restored/background) tab holds no
    /// `Page`, so switching to it eagerly loads its URL now — exactly the hibernation model.
    fn focus_tab(&mut self, id: TabId) {
        self.browser.focus(id);
        self.activate_tab_history(id);
        if let Some(url) = self.browser.tab(id).map(|t| t.url.clone()) {
            // An isolated tab keeps its renderer while in the background: just show it again.
            if self.iso.contains_key(&id) {
                self.page = None;
                self.url = url;
                self.focused_input = None;
                self.sel_start = None;
                self.sel_end = None;
                if self.find_open {
                    self.refresh_find();
                }
                self.rerender();
                return;
            }
            // Not a navigation (no history push); just realize the focused tab's page.
            self.goto_no_history(&url);
        }
    }

    /// Make `id` the focused tab id, swapping in its own back/forward stack (GUI.1 N3).
    fn activate_tab_history(&mut self, id: TabId) {
        let seed = self
            .browser
            .tab(id)
            .map(|t| t.url.clone())
            .unwrap_or_else(|| "about:blank".to_string());
        self.tab_histories
            .switch(&mut self.history, self.tab_id, id, &seed);
        self.tab_id = id;
    }

    /// Cycle the focused tab by `delta` (+1 next, -1 previous), wrapping.
    fn cycle_tab(&mut self, delta: i32) {
        let ids: Vec<TabId> = self.browser.tabs().iter().map(|t| t.id).collect();
        if ids.len() < 2 {
            return;
        }
        let cur = ids.iter().position(|&i| i == self.tab_id).unwrap_or(0);
        let next = (cur as i32 + delta).rem_euclid(ids.len() as i32) as usize;
        let id = ids[next];
        self.focus_tab(id);
        tracing::info!(tab = next + 1, of = ids.len(), url = %self.url, "switched tab");
    }

    /// A click in the tab strip: the `+` button opens a tab; a tab's `×` closes it; elsewhere
    /// on a tab focuses it.
    fn handle_tab_strip_click(&mut self, cx: f32) {
        let w = self.viewport.width / self.dpr;
        let ntx = self.new_tab_button_x(w);
        if cx >= ntx && cx < ntx + NEWTAB_W {
            self.new_tab();
            return;
        }
        for (id, x, tw) in self.tab_layout(w) {
            if cx >= x && cx < x + tw {
                if cx >= x + tw - 22.0 {
                    self.close_tab_by_id(id);
                } else if id != self.tab_id {
                    self.focus_tab(id);
                }
                return;
            }
        }
    }

    /// Close a specific tab by id (from the strip's `×`). Closing the last tab replaces it with
    /// a fresh blank tab so the window stays open; otherwise focus falls to the active tab.
    fn close_tab_by_id(&mut self, id: TabId) {
        // Drop the closed tab's window-id routing entries so the maps don't leak.
        if let Some(w) = self.tab_win.remove(&id) {
            self.win_to_tab.remove(&w);
        }
        self.tab_opener.remove(&id);
        self.iso.remove(&id);
        if self.browser.tabs().len() <= 1 {
            self.new_tab();
            self.browser.close(id);
            self.tab_histories.forget(id);
            if let Some(a) = self.browser.active() {
                self.focus_tab(a);
            }
            return;
        }
        let was_active = id == self.tab_id;
        self.browser.close(id);
        match self.browser.active() {
            Some(a) if was_active => self.focus_tab(a),
            _ => self.rerender(),
        }
        self.tab_histories.forget(id);
    }

    /// Duplicate a tab: open a new tab at the same URL, right after it, and focus it.
    fn duplicate_tab(&mut self, id: TabId) {
        if let Some(url) = self.browser.tab(id).map(|t| t.url.clone()) {
            let new = self.browser.open(url.clone());
            self.url = url.clone();
            self.focus_tab(new);
        }
    }

    /// Focus the address field (Ctrl+L or a click): open it with the current URL, all selected,
    /// so the first keystroke replaces it (GUI.1 N2).
    fn focus_omnibox(&mut self) {
        self.omnibox_open = true;
        self.omnibox_input = if self.url == "about:blank" {
            String::new()
        } else {
            self.url.clone()
        };
        self.omnibox_selected = !self.omnibox_input.is_empty();
        self.rerender();
    }

    /// Open a new tab and drop into the omnibox to type its destination.
    fn new_tab(&mut self) {
        let id = self.browser.open("about:blank");
        self.activate_tab_history(id);
        self.url = "about:blank".to_string();
        self.page = None;
        self.omnibox_open = true;
        self.omnibox_input.clear();
        tracing::info!("new tab: type a URL or search, Enter to go");
        self.rerender();
    }

    /// Close the focused tab. Closing the last tab saves and exits.
    fn close_tab(&mut self, event_loop: &ActiveEventLoop) {
        if self.browser.tabs().len() <= 1 {
            self.save_session();
            event_loop.exit();
            return;
        }
        let closing = self.tab_id;
        self.iso.remove(&closing);
        self.browser.close(closing);
        if let Some(id) = self.browser.active() {
            self.focus_tab(id);
        }
        self.tab_histories.forget(closing);
    }

    // ---- §3 in-browser agent panel ----

    /// URLs the agent may reopen via `open_tab`: the current tabs plus the persisted session
    /// and any saved collections. Constrains `open_tab` to places the user has actually been.
    fn known_history(&self) -> Vec<crate::session::TabRecord> {
        let mut known: Vec<crate::session::TabRecord> = self
            .browser
            .tabs()
            .iter()
            .map(|t| crate::session::TabRecord::new(t.url.clone(), t.title.clone(), t.is_pinned()))
            .collect();
        if let Some(store) = &self.store {
            if let Ok(Some(s)) = store.load_session() {
                known.extend(s.tabs);
            }
            if let Ok(names) = store.list_collections() {
                for n in names {
                    if let Ok(Some(tabs)) = store.load_collection(&n) {
                        known.extend(tabs);
                    }
                }
            }
        }
        known
    }

    /// Run one agent task over the current page — and, via the H3 tab-control seam, over the
    /// whole tab set — then hand the page back.
    ///
    /// The Ctrl+J keypress that opened the prompt **is** the consent gesture (E6/G-a): the
    /// live page moves into an [`AgentPanel`] under the **assistant** scope (read-only *page*
    /// actions plus `close_tabs`/`open_tab`/`search_tab`); the task runs against both the page
    /// and a [`crate::session::BrowserTabs`] controller over the live `Browser`; the page is
    /// handed straight back. Page content stays untrusted throughout — the panel reuses
    /// `run_task`, whose observation fence is unconditional.
    /// The agent strip's buttons, left to right: `(label, x, width)`, for the window width `w`.
    fn agent_strip_buttons(&self, w: f32) -> Vec<(&'static str, f32, f32)> {
        let labels: &[&'static str] = match self.agent.as_ref().map(HubRun::phase) {
            Some(Phase::Running) => &["Take over", "Stop"],
            Some(Phase::HumanTurn) => &["Resume", "Stop"],
            _ => &[],
        };
        let mut x = w - 8.0;
        let mut out = Vec::new();
        for &l in labels.iter().rev() {
            let bw = 14.0 + 7.5 * l.len() as f32;
            x -= bw;
            out.push((l, x, bw));
            x -= 6.0;
        }
        out.reverse();
        out
    }

    /// A press on a strip button. Consent comes from the pressed pointer event itself.
    fn agent_strip_click(&mut self) -> bool {
        let Some(gpu) = &self.gpu else { return false };
        let (w, h) = (
            gpu.config.width as f32 / self.dpr,
            gpu.config.height as f32 / self.dpr,
        );
        let (cx, cy) = (self.cursor.0 / self.dpr, self.cursor.1 / self.dpr);
        if self.agent.is_none() || cy < h - AGENT_STRIP_H {
            return false;
        }
        let hit = self
            .agent_strip_buttons(w)
            .into_iter()
            .find(|(_, x, bw)| cx >= *x && cx < *x + *bw)
            .map(|(l, _, _)| l);
        match hit {
            Some("Stop") => {
                if let Some(run) = self.agent.as_mut() {
                    run.request_stop();
                }
                self.request_redraw();
            }
            Some("Take over") => {
                if let Some(c) = self.consent.take() {
                    self.agent_take_over(c);
                }
            }
            Some("Resume") => {
                if let Some(c) = self.consent.take() {
                    self.agent_resume(c);
                }
            }
            _ => {}
        }
        true
    }

    /// The agent prompt (while open) and the step-log strip (while a run is live or just ended),
    /// along the bottom edge.
    fn draw_agent_strip(&self, canvas: &mut Ui, w: u32, h: u32) {
        let showing_run = self.agent.is_some();
        if !showing_run && !self.agent_open {
            return;
        }
        let (w, h) = (w as f32, h as f32);
        let top = h - AGENT_STRIP_H;
        let bg = Rgba {
            r: 32,
            g: 34,
            b: 40,
            a: 255,
        };
        let ink = Rgba {
            r: 235,
            g: 236,
            b: 240,
            a: 255,
        };
        let accent = Rgba {
            r: 138,
            g: 180,
            b: 248,
            a: 255,
        };
        let style = |size: f32, color: Rgba| TextStyle {
            rtl: false,
            sideways: false,
            decoration: Default::default(),
            font_key: FontKey {
                family: FontFamily::SansSerif,
                weight: 400,
                italic: false,
                pua_family: None,
            },
            font_size: size,
            color,
            line_height: size + 3.0,
            line_height_normal: false,
            letter_spacing: 0.0,
            word_spacing: 0.0,
            shadow: None,
        };
        canvas.fill_rect(0.0, top, w, AGENT_STRIP_H, bg);
        let base = top + AGENT_STRIP_H / 2.0 + 5.0;
        if self.agent_open {
            let t = format!(
                "Agent task: {}\u{2502}   (Enter to run, Esc to cancel)",
                self.agent_input
            );
            canvas.draw_text(
                &self.fonts,
                12.0,
                base,
                &clip_text(&t, w - 24.0),
                &style(13.0, ink),
            );
            return;
        }
        let Some(run) = &self.agent else { return };
        let status = match run.phase() {
            Phase::Running => format!("AGENT step {}", run.steps()),
            Phase::HumanTurn => "YOUR TURN".to_string(),
            Phase::Done(_) => "agent done".to_string(),
            Phase::Stopped => "agent stopped".to_string(),
            Phase::Failed(_) => "agent failed".to_string(),
        };
        canvas.draw_text(&self.fonts, 12.0, base, &status, &style(13.0, accent));
        let buttons = self.agent_strip_buttons(w);
        let log_right = buttons.first().map_or(w - 12.0, |(_, x, _)| *x - 10.0);
        let line = run.strip_tail().last().cloned().unwrap_or_default();
        canvas.draw_text(
            &self.fonts,
            130.0,
            base,
            &clip_text(&line, log_right - 130.0),
            &style(13.0, ink),
        );
        for (label, x, bw) in buttons {
            canvas.fill_rect(
                x,
                top + 4.0,
                bw,
                AGENT_STRIP_H - 8.0,
                Rgba {
                    r: 60,
                    g: 64,
                    b: 72,
                    a: 255,
                },
            );
            canvas.draw_text(&self.fonts, x + 7.0, base, label, &style(13.0, ink));
        }
    }

    fn run_agent(&mut self, task: &str, consent: HandoffConsent) {
        if self.agent.as_ref().is_some_and(HubRun::is_active) {
            tracing::warn!("agent: a run is already active (Esc to stop it)");
            return;
        }
        let isolated = self.page.is_none() && self.iso.contains_key(&self.tab_id);
        if self.page.is_none() && !isolated {
            tracing::warn!("agent: no page loaded");
            return;
        }
        // Live-window gate: a scripted model, chosen by env var only.
        let (backend, cfg): (Box<dyn manuk_agent::InferenceBackend>, _) = if let Some((spec, fx)) =
            std::env::var("MANUK_AGENT_FIXTURE").ok().and_then(|s| {
                let fx = crate::agent_run::FixtureBackend::from_spec(&s)?.for_hub();
                Some((s, fx))
            }) {
            let mut cfg = PanelScope::assistant().agent_config();
            // The assistant grant refuses `handoff` (FL.S1.c.a.a.a); the gate that scripts one needs it.
            if spec.ends_with(":handoff") {
                cfg.capabilities = manuk_agent::capabilities::Capabilities::all_actions();
            }
            cfg.max_steps = 40;
            cfg.send_screenshots = false;
            (Box::new(fx), cfg)
        } else {
            // Resolve a backend from the environment; if none, tell the user how to get one.
            let llama_port = std::env::var("MANUK_LLAMA_PORT")
                .ok()
                .and_then(|s| s.parse().ok());
            manuk_agent::env::load_dotenv();
            let groq_present = manuk_agent::env::single_key().is_some();
            let Some(kind) = panel::resolve_panel_backend(llama_port, groq_present) else {
                tracing::warn!(
                    "agent: no backend configured. Set MANUK_LLAMA_PORT to a local llama-server, \
                         or put GROQ_API_KEY in .env"
                );
                return;
            };
            let Some(backend) = panel::build_panel_backend(&kind) else {
                tracing::warn!("agent: backend key disappeared");
                return;
            };
            tracing::info!(backend = ?kind, task, "agent: running one step per frame (Esc stops)");
            (Box::new(backend), PanelScope::assistant().agent_config())
        };
        let size = match &self.gpu {
            Some(g) => (g.config.width, g.config.height),
            None => (self.width, 768),
        };
        if std::env::var_os("MANUK_AGENT_FIXTURE").is_some() {
            self.live = Some(LiveMetrics::default());
        }
        let run = match self.take_from_window() {
            Some(Held::Local(handoff)) => HubRun::start(task, handoff, consent, cfg, backend, size),
            Some(Held::Remote(lent)) => {
                match HubRun::start_isolated(task, lent, consent, cfg, backend, size) {
                    Ok(run) => run,
                    Err(lent) => {
                        self.show_held(Held::Remote(lent));
                        return;
                    }
                }
            }
            None => {
                self.toast = Some((
                    "The agent cannot use this page yet (still loading, or crashed)".into(),
                    std::time::Instant::now(),
                ));
                self.needs_paint = true;
                return;
            }
        };
        self.agent_lent = isolated.then_some(self.tab_id);
        self.agent = Some(run);
        self.request_redraw();
    }

    /// The page leaves the window for the agent: the in-process `Page`, or the isolated tab's renderer.
    fn take_from_window(&mut self) -> Option<Held> {
        if let Some(page) = self.page.take() {
            return Some(Held::Local(Handoff {
                page,
                scroll_y: self.scroll_y,
                history: self.history.entries().to_vec(),
            }));
        }
        // Gate-only mutation (`MANUK_NO_ISO_AGENT=1`): the agent cannot have an isolated tab.
        if std::env::var_os("MANUK_NO_ISO_AGENT").is_some() {
            return None;
        }
        let tab = self.tab_id;
        let (renderer, update) = self.iso.get_mut(&tab)?.lend();
        self.apply_iso_update(update);
        let renderer = renderer?;
        let pane = self.iso.get(&tab)?;
        Some(Held::Remote(Lent {
            tab,
            page: Some((renderer, pane.url.clone(), pane.title.clone())),
            history: self.history.entries().to_vec(),
        }))
    }

    /// The page comes back to the window: shown again, and the human's input reaches it.
    fn show_held(&mut self, held: Held) {
        match held {
            Held::Local(h) => {
                let w = self.gpu.as_ref().map_or(self.width, |g| g.config.width);
                self.scroll_y = h.scroll_y;
                let mut page = h.page;
                page.relayout_zoomed(&self.fonts, w as f32, self.eff_zoom());
                // The agent may have navigated: the address bar names the page that is shown.
                self.url = page.final_url.clone();
                self.viewport.content_height = page.content_height;
                self.page = Some(page);
                self.clamp_scroll();
                self.rerender();
            }
            Held::Remote(lent) => {
                self.agent_lent = None;
                let (w, h) = self.win_px();
                let (top, zoom) = (self.chrome_top() as u32, self.eff_zoom());
                let url = lent.page.as_ref().map(|(_, u, _)| u.clone());
                // A tab closed meanwhile: its renderer goes with it.
                let Some(tab) = self.iso.get_mut(&lent.tab) else {
                    return;
                };
                // Gate-only mutation (`MANUK_NO_ISO_AGENT_GIVEBACK=1`): the tab never gets its renderer back.
                if std::env::var_os("MANUK_NO_ISO_AGENT_GIVEBACK").is_some() {
                    return;
                }
                let u = tab.give_back(lent.page);
                let r = tab.relayout(w, h.saturating_sub(top).max(1), zoom);
                if lent.tab == self.tab_id {
                    if let Some(url) = url {
                        self.url = url;
                    }
                    self.apply_iso_update(u);
                    self.apply_iso_update(r);
                }
                self.rerender();
            }
        }
    }

    fn request_redraw(&self) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    /// One agent step per winit turn (called from `about_to_wait`). The agent and the human never
    /// hold the page at once: while the agent runs, `self.page` is `None`.
    fn pump_agent(&mut self) {
        let known = self.known_history();
        let settings = self.settings.clone();
        let Some(run) = self.agent.as_mut() else {
            return;
        };
        let changed = {
            let mut tabs = crate::session::BrowserTabs::new(&mut self.browser, known, settings);
            run.pump(&self.rt, Some(&mut tabs))
        };
        self.agent_handoff_traffic();
        if !changed {
            return;
        }
        if let Some(run) = self.agent.as_mut() {
            if let Phase::Done(a) | Phase::Failed(a) = run.phase().clone() {
                println!("\n[agent] {a}\n");
                if let Some(w) = &self.window {
                    w.set_title(&format!("[agent] {} — manuk", truncate(&a, 60)));
                }
            }
            if !run.is_active() {
                if let Some(l) = self.live.take() {
                    println!("{}", l.report(run.steps()));
                }
                self.agent_return_page();
            }
        }
        self.needs_paint = true;
        self.request_redraw();
    }

    /// W6.H1: the agent's `handoff` tool asked for the human (the page arrives in the window), or
    /// the human's turn timed out (the page goes back to the agent). Neither needs a gesture: the
    /// human's own Resume (Ctrl+Shift+R / the strip button) is what carries the consent.
    fn agent_handoff_traffic(&mut self) {
        let Some(run) = self.agent.as_mut() else {
            return;
        };
        if let Some((h, reason)) = run.take_handed_page() {
            self.show_held(h);
            if let Some(win) = &self.window {
                win.set_title(&format!(
                    "[agent needs you] {} — manuk",
                    truncate(&reason, 60)
                ));
            }
        }
        let Some(run) = self.agent.as_mut() else {
            return;
        };
        if run.wants_page_back() {
            if let Some(held) = self.take_from_window() {
                self.agent_lent = matches!(held, Held::Remote(_)).then_some(self.tab_id);
                if let Some(run) = self.agent.as_mut() {
                    run.timed_out(held);
                }
                self.needs_paint = true;
                self.request_redraw();
            }
        }
    }

    /// The run ended: the page goes back to the human view.
    fn agent_return_page(&mut self) {
        let Some(run) = self.agent.as_mut() else {
            return;
        };
        if let Some(h) = run.release_to_human() {
            self.show_held(h);
        }
    }

    /// "Take over" (strip button / Ctrl+Shift+T): the human gets the page mid-run.
    fn agent_take_over(&mut self, consent: HandoffConsent) {
        let Some(run) = self.agent.as_mut() else {
            return;
        };
        if let Some(h) = run.take_over(consent) {
            self.show_held(h);
        }
    }

    /// "Resume": back to the agent, with an effect diff of what the human changed.
    fn agent_resume(&mut self, consent: HandoffConsent) {
        let phase_ok = self
            .agent
            .as_ref()
            .is_some_and(|r| r.phase() == &Phase::HumanTurn);
        if !phase_ok {
            return;
        }
        let Some(held) = self.take_from_window() else {
            return;
        };
        self.agent_lent = matches!(held, Held::Remote(_)).then_some(self.tab_id);
        if let Some(run) = self.agent.as_mut() {
            run.resume(held, consent);
        }
        self.needs_paint = true;
        self.request_redraw();
    }

    /// Fire `keyup` on the focused field when a key is physically released — the release half of the
    /// keyboard trio (keydown+input fire on press, tick 178/175). A large slice of the web binds
    /// search-as-you-type, character counters, and shortcut-release logic to `keyup` because they
    /// want the field's *settled* value after the keystroke applied. No default action is associated
    /// with `keyup`, so `dispatch_key`'s "should the default proceed" return is irrelevant here and
    /// ignored. Modifier-only releases (Ctrl/Shift/Alt) surface no key name, so no spurious keyup
    /// fires. No focused field → nothing to notify.
    fn dispatch_keyup(&mut self, key: &Key) {
        let (shift, meta) = (self.modifiers.shift_key(), self.modifiers.super_key());
        let chrome = self.omnibox_open || self.find_open || self.agent_open;
        if let Some(tab) = self.iso.get_mut(&self.tab_id) {
            if let Some(name) = key_name_for_dispatch(key).filter(|_| !chrome) {
                let u = tab.key(&name, false, shift, meta);
                self.apply_iso_update(u);
            }
            return;
        }
        let Some(node) = self.focused_input else {
            return;
        };
        let Some(kname) = key_name_for_dispatch(key) else {
            return;
        };
        let width = self.viewport.width;
        let mods = manuk_page::KeyModifiers {
            ctrl: self.modifiers.control_key(),
            shift: self.modifiers.shift_key(),
            alt: self.modifiers.alt_key(),
            meta: self.modifiers.super_key(),
        };
        let fired = self
            .page
            .as_mut()
            .map(|p| {
                p.dispatch_key_mods(node, "keyup", &kname, mods, &self.fonts, width);
            })
            .is_some();
        if fired {
            self.pump_fetches();
            self.drain_page_requests(true);
            self.rerender();
        }
    }

    /// E1 keyboard chrome. Returns true when the key was consumed.
    fn handle_key(&mut self, key: &Key, event_loop: &ActiveEventLoop) -> bool {
        let ctrl = self.modifiers.control_key();
        let alt = self.modifiers.alt_key();
        let shift = self.modifiers.shift_key();

        if self.pw_bar.is_some() && self.pw_bar_key(key) {
            return true;
        }
        // W3.17: Esc halts a live run before its next step; Ctrl+Shift+T takes over; Ctrl+Shift+R
        // resumes. All three need a real key press (`self.consent` is minted from the winit event).
        if self.agent.as_ref().is_some_and(HubRun::is_active) {
            if matches!(key, Key::Named(NamedKey::Escape)) {
                if let Some(run) = self.agent.as_mut() {
                    if let Some(l) = self.live.as_mut() {
                        l.esc_at_step = Some(run.steps());
                    }
                    run.request_stop();
                }
                self.request_redraw();
                return true;
            }
            if ctrl && shift {
                if let Key::Character(c) = key {
                    match c.to_ascii_lowercase().as_str() {
                        "t" => {
                            if let Some(c) = self.consent.take() {
                                self.agent_take_over(c);
                            }
                            return true;
                        }
                        "r" => {
                            if let Some(c) = self.consent.take() {
                                self.agent_resume(c);
                            }
                            return true;
                        }
                        _ => {}
                    }
                }
            }
            // While the agent holds the page the human view is inert (no page to type into).
            if self.agent.as_ref().is_some_and(HubRun::agent_has_page) && !self.agent_open {
                return true;
            }
        }

        // The agent prompt captures typed text while open — this is the trusted instruction
        // channel; it never touches the page.
        if self.agent_open {
            match key {
                Key::Named(NamedKey::Escape) => {
                    self.agent_open = false;
                    self.agent_input.clear();
                    return true;
                }
                Key::Named(NamedKey::Enter) => {
                    let task = std::mem::take(&mut self.agent_input);
                    self.agent_open = false;
                    if !task.trim().is_empty() {
                        // The Enter that submits the task is the consent gesture; no human key
                        // event in scope (a synthetic one) means no run.
                        match self.consent.take() {
                            Some(c) => self.run_agent(task.trim(), c),
                            None => tracing::warn!("agent: no human gesture; not starting"),
                        }
                    }
                    return true;
                }
                Key::Named(NamedKey::Backspace) => {
                    self.agent_input.pop();
                    return true;
                }
                Key::Character(c) if !ctrl && !alt => {
                    self.agent_input.push_str(c);
                    return true;
                }
                Key::Named(NamedKey::Space) if !ctrl && !alt => {
                    self.agent_input.push(' ');
                    return true;
                }
                _ => {}
            }
        }

        // The omnibox captures typed text while open.
        if self.omnibox_open {
            match key {
                Key::Named(NamedKey::Escape) => {
                    self.omnibox_open = false;
                    self.omnibox_input.clear();
                    self.rerender();
                    return true;
                }
                Key::Named(NamedKey::Enter) => {
                    let intent = chrome::omnibox_intent(&self.omnibox_input, &self.settings);
                    tracing::info!(input = %self.omnibox_input, resolved = %intent.url(),
                                   search = matches!(intent, chrome::OmniboxIntent::Search(_)),
                                   "omnibox");
                    let url = intent.url().to_string();
                    self.omnibox_open = false;
                    self.omnibox_input.clear();
                    self.goto(&url);
                    return true;
                }
                Key::Named(NamedKey::Backspace) => {
                    chrome::edit_field(
                        &mut self.omnibox_input,
                        &mut self.omnibox_selected,
                        chrome::FieldEdit::Backspace,
                    );
                    self.log_suggestions();
                    self.rerender();
                    return true;
                }
                Key::Character(c) if !ctrl && !alt => {
                    chrome::edit_field(
                        &mut self.omnibox_input,
                        &mut self.omnibox_selected,
                        chrome::FieldEdit::Insert(c),
                    );
                    self.log_suggestions();
                    self.rerender();
                    return true;
                }
                Key::Named(NamedKey::Space) if !ctrl && !alt => {
                    chrome::edit_field(
                        &mut self.omnibox_input,
                        &mut self.omnibox_selected,
                        chrome::FieldEdit::Insert(" "),
                    );
                    self.log_suggestions();
                    self.rerender();
                    return true;
                }
                _ => {}
            }
        }

        // While the find bar is open, most keys edit the query.
        if self.find_open {
            match key {
                Key::Named(NamedKey::Escape) => {
                    self.find_open = false;
                    self.find_query.clear();
                    self.find_session = FindSession::default();
                    self.rerender();
                    return true;
                }
                Key::Named(NamedKey::Enter) => {
                    if shift {
                        self.find_session.prev();
                    } else {
                        self.find_session.next();
                    }
                    self.scroll_to_active_match();
                    self.rerender();
                    tracing::info!(
                        "find: {} / {}",
                        self.find_session.active_index(),
                        self.find_session.len()
                    );
                    return true;
                }
                Key::Named(NamedKey::Backspace) => {
                    self.find_query.pop();
                    self.refresh_find();
                    self.rerender();
                    return true;
                }
                Key::Character(c) if !ctrl && !alt => {
                    self.find_query.push_str(c);
                    self.refresh_find();
                    self.rerender();
                    tracing::info!(
                        "find {:?}: {} match(es)",
                        self.find_query,
                        self.find_session.len()
                    );
                    return true;
                }
                _ => {}
            }
        }

        // An isolated tab's focus lives in its renderer, so every unchorded key goes there: it types into the
        // focused field, or scrolls when there is none. Nothing below may act on it.
        if !ctrl && !alt && !self.omnibox_open && !self.find_open && !self.agent_open {
            let meta = self.modifiers.super_key();
            if let (Some(tab), Some(name)) =
                (self.iso.get_mut(&self.tab_id), key_name_for_dispatch(key))
            {
                let u = tab.key(&name, true, shift, meta);
                self.iso_gesture = self.activation.take().map(|a| (self.tab_id, a));
                self.apply_iso_update(u);
                // FL.H2.g: an early paint scrolls here, with no reply from the busy renderer to repaint on.
                self.rerender();
                return true;
            }
        }

        // A focused text field captures typing (unless a Ctrl/Alt chord — those still reach
        // the chrome shortcuts below, e.g. Ctrl+L).
        if let Some(node) = self.focused_input.filter(|_| !ctrl && !alt) {
            // Fire `keydown` on the field FIRST. If the page's handler calls `preventDefault()` — a
            // chat composer's `onKeyDown` swallowing Enter to send instead of submit, a listbox
            // eating ArrowDown — the browser default (submit / edit / blur) must NOT run.
            if let Some(kname) = key_name_for_dispatch(key) {
                let width = self.viewport.width;
                let mods = manuk_page::KeyModifiers {
                    ctrl,
                    shift,
                    alt,
                    meta: self.modifiers.super_key(),
                };
                let prevented = self
                    .page
                    .as_mut()
                    .map(|p| {
                        !p.dispatch_key_mods(node, "keydown", &kname, mods, &self.fonts, width)
                    })
                    .unwrap_or(false);
                // A search box that cancels Enter and calls `form.submit()` itself lands here.
                self.pump_fetches();
                if self.drain_page_requests(true) {
                    return true;
                }
                if prevented {
                    self.rerender();
                    return true;
                }
            }
            match key {
                Key::Named(NamedKey::Enter) => {
                    self.submit_focused_form();
                    return true;
                }
                Key::Named(NamedKey::Escape) => {
                    self.blur_focused_input();
                    return true;
                }
                Key::Named(NamedKey::Backspace) => {
                    self.edit_focused_input("", true);
                    return true;
                }
                Key::Named(NamedKey::Space) => {
                    self.edit_focused_input(" ", false);
                    return true;
                }
                Key::Character(c) => {
                    self.edit_focused_input(c, false);
                    return true;
                }
                _ => {}
            }
        }

        match key {
            Key::Character(c) if ctrl => match c.as_str() {
                // W7.H9: Ctrl+K fills the saved login for this page's origin, Ctrl+U fills the autofill
                // profile. Both need the human key press `self.activation` was minted from.
                // W7.H9.b: Ctrl+Alt+K lists the saved logins (realm + username, never a password).
                "k" | "K" if alt => {
                    self.pw_bar = crate::vault::open()
                        .ok()
                        .map(|s| PwBar::List(manuk_store::prompt::vault_entries(&s)));
                    self.rerender();
                    true
                }
                "k" | "K" => {
                    if self.iso.contains_key(&self.tab_id) {
                        self.fill_saved_login_isolated();
                    } else {
                        self.fill_saved_login();
                    }
                    true
                }
                "u" | "U" => {
                    self.fill_profile_fields();
                    true
                }
                // Clipboard + selection.
                "c" | "C" => {
                    self.copy_selection();
                    true
                }
                "a" | "A" => {
                    self.select_all();
                    true
                }
                "v" | "V" => {
                    if let Some(text) = self.clipboard_text() {
                        if self.omnibox_open {
                            chrome::edit_field(
                                &mut self.omnibox_input,
                                &mut self.omnibox_selected,
                                chrome::FieldEdit::Insert(&text),
                            );
                            self.rerender();
                        } else if let Some(tab) = self.iso.get_mut(&self.tab_id) {
                            let u = tab.text(&text);
                            self.apply_iso_update(u);
                        } else if self.focused_input.is_some() {
                            self.edit_focused_input(&text, false);
                        }
                    }
                    true
                }
                "x" | "X" => {
                    // Cut applies to editable fields (omnibox / focused input).
                    if self.omnibox_open {
                        self.set_clipboard(&self.omnibox_input.clone());
                        self.omnibox_input.clear();
                        self.rerender();
                    } else if self.focused_input.is_some() {
                        let (text, _) = self.selection_text_and_rects();
                        self.set_clipboard(&text);
                    }
                    true
                }
                "f" | "F" => {
                    self.find_open = true;
                    self.find_query.clear();
                    self.find_session = FindSession::default();
                    self.rerender(); // the bar must APPEAR (it is drawn in draw_overlays)
                    true
                }
                // Standard browser shortcuts (Tick 18 — ERGONOMICS: the bindings a user already
                // knows must work, or the browser feels broken even when the feature exists).
                "d" | "D" => {
                    self.toggle_bookmark();
                    true
                }
                "r" | "R" => {
                    self.reload();
                    true
                }
                "t" | "T" => {
                    self.new_tab();
                    true
                }
                "w" | "W" => {
                    self.close_tab_by_id(self.tab_id);
                    true
                }
                "l" | "L" => {
                    self.focus_omnibox();
                    true
                }
                // Ctrl+'+' arrives as '=' on most layouts.
                "=" | "+" => {
                    self.apply_zoom(chrome::zoom_in(self.zoom));
                    tracing::info!(zoom = self.zoom, "zoom in");
                    true
                }
                "-" => {
                    self.apply_zoom(chrome::zoom_out(self.zoom));
                    tracing::info!(zoom = self.zoom, "zoom out");
                    true
                }
                "0" => {
                    self.apply_zoom(chrome::zoom_reset());
                    tracing::info!("zoom reset");
                    true
                }
                "l" => {
                    self.focus_omnibox();
                    tracing::info!("omnibox: type a URL or a search, Enter to go, Esc to cancel");
                    true
                }
                // §3 — open the in-browser agent panel over the current page.
                "j" | "J" => {
                    self.agent_open = true;
                    self.agent_input.clear();
                    tracing::info!("agent: type a task (reads this page; can also open/close/search tabs), Enter to run, Esc to cancel");
                    true
                }
                // §5 — tab management.
                "t" | "T" => {
                    self.new_tab();
                    true
                }
                "w" | "W" => {
                    self.close_tab(event_loop);
                    true
                }
                "d" => {
                    let title = self
                        .page
                        .as_ref()
                        .map(|p| p.title.clone())
                        .unwrap_or_default();
                    let on = self.bookmarks.toggle(&self.url.clone(), &title);
                    self.persist_bookmarks();
                    tracing::info!(bookmarked = on, url = %self.url, "bookmark toggled");
                    true
                }
                // G-e: instant per-tab resource honesty (task manager).
                "m" | "M" => {
                    let report = self.browser.resource_report();
                    println!("\n{}", report.to_table());
                    true
                }
                "q" => {
                    self.save_session();
                    event_loop.exit();
                    true
                }
                _ => false,
            },
            // §5 — Ctrl+Tab / Ctrl+Shift+Tab cycle tabs (wake on focus).
            Key::Named(NamedKey::F5) => {
                self.reload();
                true
            }
            Key::Named(NamedKey::Tab) if ctrl => {
                self.cycle_tab(if shift { -1 } else { 1 });
                true
            }
            Key::Named(NamedKey::ArrowLeft) if alt => {
                if let Some(u) = self.history.back().map(str::to_string) {
                    self.goto_no_history(&u);
                    tracing::info!(url = %u, "back");
                }
                true
            }
            Key::Named(NamedKey::ArrowRight) if alt => {
                if let Some(u) = self.history.forward().map(str::to_string) {
                    self.goto_no_history(&u);
                    tracing::info!(url = %u, "forward");
                }
                true
            }
            Key::Named(NamedKey::ArrowDown) => {
                self.scroll_y += 48.0;
                self.clamp_scroll();
                self.rerender();
                true
            }
            Key::Named(NamedKey::ArrowUp) => {
                self.scroll_y -= 48.0;
                self.clamp_scroll();
                self.rerender();
                true
            }
            Key::Named(NamedKey::PageDown) => {
                self.scroll_y += self.viewport.height * 0.9;
                self.clamp_scroll();
                self.rerender();
                true
            }
            Key::Named(NamedKey::PageUp) => {
                self.scroll_y -= self.viewport.height * 0.9;
                self.clamp_scroll();
                self.rerender();
                true
            }
            _ => false,
        }
    }

    fn clamp_scroll(&mut self) {
        self.scroll_y = self.scroll_y.clamp(0.0, self.viewport.max_scroll());
    }
}

impl App {
    fn user_event_inner(&mut self, event: NavEvent) {
        match event {
            NavEvent::Access(e) => self.handle_access(e),
            NavEvent::Fetched { gen, result } => {
                if gen != self.nav_gen {
                    return; // superseded/cancelled navigation
                }
                self.loading = false;
                match result {
                    Ok(manuk_page::Loaded::Prefetched(pre)) => self.finish_load_prefetched(*pre),
                    Ok(manuk_page::Loaded::Document {
                        html,
                        final_url,
                        csp,
                    }) => {
                        manuk_page::set_pending_csp(csp);
                        self.finish_load(html, final_url)
                    }
                    Ok(manuk_page::Loaded::Download {
                        filename,
                        path,
                        bytes,
                    }) => self.finish_download(filename, path, bytes),
                    Err(e) => {
                        tracing::error!("load {}: {e}", self.url);
                        self.rerender();
                    }
                }
            }
            NavEvent::Committed { gen, url, title } => {
                if gen == self.nav_gen {
                    self.commit_navigation(url, title);
                }
            }
            NavEvent::IsoReady => {
                if self.drain_iso() {
                    self.rerender();
                }
            }
            NavEvent::Prewarmed { url, result } => self.finish_prewarm(url, result),
            NavEvent::ImagesReady { gen, tab, images } => self.finish_images(gen, tab, images),
            NavEvent::MediaReady {
                gen,
                tab,
                node,
                bytes,
            } => self.finish_media(gen, tab, node, bytes),
            NavEvent::IframeReady {
                gen,
                tab,
                node,
                html,
                url,
            } => self.finish_iframe(gen, tab, node, html, url),
            NavEvent::PageWebSocket { gen, id, event } => {
                if gen != self.nav_gen {
                    return;
                }
                let closed = matches!(event, manuk_page::WsEvent::Close { .. });
                let w = self.viewport.width;
                self.with_scroll_anchor(|app| {
                    if let Some(page) = app.page.as_mut() {
                        page.deliver_ws_event(id, &event, &app.fonts, w);
                    }
                });
                if closed {
                    self.ws_send.remove(&id);
                }
                // A handler may have sent a frame, opened another socket, or issued a fetch.
                self.pump_websockets();
                self.pump_fetches();
                self.drain_page_requests(false);
                self.rerender();
            }
            NavEvent::PageFetchStream { gen, id, event } => {
                // A response for a page the user has navigated away from must not be applied.
                if gen != self.nav_gen {
                    return;
                }
                let w = self.viewport.width;
                let is_end = matches!(event, manuk_page::FetchStreamEvent::End);
                // A fetch that appends the next page of a feed is the canonical scroll-jump: the
                // new posts land above nothing, but a late image or ad inside them grows the
                // document under the reader.
                self.with_scroll_anchor(|app| {
                    if let Some(page) = app.page.as_mut() {
                        page.deliver_fetch_stream(id, &event, &app.fonts, w);
                    }
                });
                if is_end {
                    // The reaction may have issued a follow-on fetch, mutated the DOM, routed, or
                    // posted a message — pump those, then repaint. Only at the END: doing this per
                    // chunk would re-drain the fetch queue and re-save cookies on every token.
                    self.pump_fetches();
                    self.pump_websockets();
                    self.handle_history_ops();
                    self.pump_messages();
                    manuk_net::save_cookies();
                    manuk_net::webstorage::save();
                }
                // `.then` reactions run at the headers as well as at the end.
                self.drain_page_requests(false);
                // Repaint on EVERY step, which is the visible half of streaming — this is what
                // makes the answer type itself out instead of appearing when the body completes.
                self.rerender();
            }
        }
    }
}

impl ApplicationHandler<NavEvent> for App {
    /// R1 — off-thread navigation work landed. Discard stale results (the user navigated
    /// again), else build + swap in the page on this (UI) thread.
    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: NavEvent) {
        guarded(
            self,
            "user event",
            |a| a.user_event_inner(event),
            |a| a.fail_tab("Loading this page hit an internal error."),
        );
        self.sync_title();
        self.push_a11y();
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("manuk")
            // W7.H2: AccessKit must attach before the window is first shown (else the AT misses the
            // initial focus/state events), so it is created hidden and shown below.
            .with_visible(false)
            .with_inner_size(LogicalSize::new(self.width as f64, 768.0));
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                tracing::error!("create_window: {e}");
                event_loop.exit();
                return;
            }
        };
        self.a11y = Some(accesskit_winit::Adapter::with_event_loop_proxy(
            event_loop,
            &window,
            self.proxy.clone(),
        ));
        window.set_visible(true);
        window.set_ime_allowed(true);
        let size = window.inner_size();
        {
            let sf = window.scale_factor() as f32;
            if sf.is_finite() && sf > 0.0 {
                self.dpr = sf;
                manuk_css::values::set_device_pixel_ratio(sf);
            }
        }
        match pollster::block_on(Gpu::new(
            window.clone(),
            size.width.max(1),
            size.height.max(1),
        )) {
            Ok(gpu) => {
                self.window = Some(window);
                self.gpu = Some(gpu);
            }
            Err(e) => {
                tracing::error!("wgpu init: {e:#}");
                event_loop.exit();
                return;
            }
        }
        self.start_fetch();
        self.history.push(self.url.clone());
        // On the home / new-tab page, focus the address bar so the user can type immediately.
        if self.url == "about:blank" {
            self.omnibox_open = true;
            self.omnibox_input.clear();
        }
        self.rerender();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if let (Some(ad), Some(w)) = (self.a11y.as_mut(), self.window.as_ref()) {
            ad.process_event(w, &event);
        }
        guarded(
            self,
            "window event",
            |a| a.window_event_inner(event_loop, id, event),
            |a| a.fail_tab("This page hit an internal error while handling input."),
        );
        self.sync_title();
        self.push_a11y();
        // Consent and activation live exactly as long as the input event's dispatch.
        self.consent = None;
        self.activation = None;
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.flush_hover(false);
        if self
            .agent
            .as_ref()
            .is_some_and(|r| r.phase() == &Phase::Running)
        {
            // One agent step per turn; Poll keeps turns coming while the run is live.
            event_loop.set_control_flow(winit::event_loop::ControlFlow::Poll);
            self.pump_agent();
        } else if !self.iso.is_empty() {
            // W7.S6.a.c.a: a renderer can die while nobody is talking to it (OOM kill, abort in a background
            // tab). Look every half second so that tab shows its crash page without waiting for input.
            let mut changed = false;
            for t in self.iso.values_mut() {
                t.poll_dead();
            }
            changed |= self.drain_iso();
            if changed {
                self.rerender();
            }
            event_loop.set_control_flow(winit::event_loop::ControlFlow::WaitUntil(
                std::time::Instant::now() + std::time::Duration::from_millis(500),
            ));
        } else if self.pump_live_page() {
            // Something on the page moves by itself (a playing video, a timer-driven canvas): wake
            // again in one frame-ish step instead of sleeping until the next input event.
            event_loop.set_control_flow(winit::event_loop::ControlFlow::WaitUntil(
                std::time::Instant::now() + std::time::Duration::from_millis(LIVE_PAGE_STEP_MS),
            ));
        } else {
            event_loop.set_control_flow(winit::event_loop::ControlFlow::Wait);
        }
        self.sync_title();
    }
}

/// Gate-only mutation (`MANUK_NO_TITLE_SYNC=1`): the title and address change only when a load has fully finished,
/// and never after it (the pre-FL.H2.e behaviour).
fn title_sync_off() -> bool {
    std::env::var("MANUK_NO_TITLE_SYNC").is_ok_and(|v| v == "1")
}

/// The vault, opened off the UI thread with a short deadline: a locked or slow OS secret store (an unlock prompt)
/// must not block the window. Fails closed: no store, no prompt.
fn open_vault_briefly() -> Option<manuk_store::PasswordStore> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(crate::vault::open());
    });
    rx.recv_timeout(std::time::Duration::from_millis(300))
        .ok()?
        .ok()
}

/// What a screen reader sees of a tab whose renderer has not sent its tree yet.
fn empty_page_tree() -> manuk_a11y::A11yNode {
    manuk_a11y::A11yNode {
        node: manuk_dom::NodeId(0),
        role: manuk_a11y::Role::Generic,
        name: String::new(),
        bbox: None,
        z: 0,
        hittable: false,
        positioned: false,
        clip: None,
        state: Default::default(),
        children: Vec::new(),
    }
}

/// How often a window with a live page (playing video, armed timers) wakes itself.
const LIVE_PAGE_STEP_MS: u64 = 33;

impl App {
    /// W7.H2 — publish the page's engine a11y tree to the platform AT. A no-op (not even a tree
    /// build) unless an assistive technology is attached AND something it can see has changed.
    fn push_a11y(&mut self) {
        // An isolated tab's page is in its renderer: the tree is the last one its worker fetched.
        // `MANUK_NO_ISO_A11Y=1` is the gate's red control.
        let iso = self
            .iso
            .get(&self.tab_id)
            .filter(|_| self.page.is_none() && std::env::var_os("MANUK_NO_ISO_A11Y").is_none());
        let (generation, seq) = match (self.page.as_ref(), iso) {
            (Some(page), _) => (self.nav_gen, page.dom().mutation_seq()),
            // `page_seq` counts page changes, `a11y_gen` the trees that have arrived.
            (None, Some(t)) => (t.page_seq, t.a11y_gen),
            (None, None) => return,
        };
        let key = (
            self.tab_id.0 as u64,
            generation,
            seq,
            self.focused_input,
            self.scroll_y as i64,
            self.viewport.width as i64,
        );
        let chrome_sig = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            for t in self.browser.tabs() {
                (&t.title, &t.url).hash(&mut h);
            }
            (
                self.tab_id.0,
                self.omnibox_open,
                &self.omnibox_input,
                &self.url,
            )
                .hash(&mut h);
            h.finish()
        };
        let stale_tree = iso.is_some_and(|t| t.a11y_stale());
        if self.a11y_key == Some(key) && self.a11y_chrome_sig == chrome_sig && !stale_tree {
            return;
        }
        let (focus, scroll) = (self.focused_input, self.scroll_y);
        let chrome_top = self.chrome_top();
        let chrome = crate::a11y_bridge::ChromeInfo {
            tabs: self
                .browser
                .tabs()
                .iter()
                .map(|t| {
                    let name = if t.title.is_empty() { &t.url } else { &t.title };
                    (name.clone(), t.id == self.tab_id)
                })
                .collect(),
            omnibox_open: self.omnibox_open,
            omnibox_text: if self.omnibox_open {
                self.omnibox_input.clone()
            } else if self.url == "about:blank" {
                String::new()
            } else {
                self.url.clone()
            },
            omnibox_focused: self.omnibox_open,
            win_w: self.viewport.width as f64,
            dpr: self.dpr as f64,
            tab_x: self
                .tab_layout(self.viewport.width / self.dpr)
                .iter()
                .map(|(_, x, w)| (*x as f64, *w as f64))
                .collect(),
            newtab_x: self.new_tab_button_x(self.viewport.width / self.dpr) as f64,
            field_w: Self::toolbar_geom(self.viewport.width, self.dpr).5 as f64,
        };
        let Some(ad) = self.a11y.as_mut() else {
            return;
        };
        let mut sent = false;
        let page = self.page.as_ref();
        ad.update_if_active(|| {
            sent = true;
            let own;
            let (tree, scroll) = match (page, iso) {
                (Some(p), _) => {
                    own = p.a11y_tree_with_focus(focus);
                    (&own, scroll)
                }
                (None, Some(t)) => match &t.a11y {
                    Some(tree) => (tree, t.scroll_y),
                    None => {
                        own = empty_page_tree();
                        (&own, 0.0)
                    }
                },
                (None, None) => unreachable!("checked above"),
            };
            let up = crate::a11y_bridge::wrap_with_chrome(
                crate::a11y_bridge::tree_for(tree, chrome_top, scroll),
                &chrome,
            );
            crate::a11y_bridge::dump_if_requested(&up);
            up
        });
        if sent {
            self.a11y_chrome_sig = chrome_sig;
            self.a11y_key = Some(key);
            // Only with an assistive technology attached does the renderer get asked for its tree.
            if self.page.is_none() {
                if let Some(t) = self.iso.get_mut(&self.tab_id) {
                    t.request_a11y();
                }
            }
        }
    }

    /// W7.H2.a — an AT action aimed at the browser's own chrome (tabs, back/forward/reload, omnibox).
    /// Routed through the same handlers a pointer click takes. Returns whether `req` named chrome.
    fn handle_chrome_access(&mut self, req: &accesskit::ActionRequest) -> bool {
        use crate::a11y_bridge as b;
        use accesskit::{Action, ActionData};
        let id = req.target_node.0;
        let d = self.dpr;
        if let Some(i) = b::tab_index(id) {
            if req.action == Action::Click {
                let tid = self.browser.tabs().get(i).map(|t| t.id);
                if let Some(tid) = tid {
                    if tid != self.tab_id {
                        self.focus_tab(tid);
                    }
                }
            }
            return true;
        }
        match (id, req.action) {
            (b::BACK_ID, Action::Click) => self.handle_chrome_click(10.0 * d),
            (b::FORWARD_ID, Action::Click) => self.handle_chrome_click(40.0 * d),
            (b::RELOAD_ID, Action::Click) => self.handle_chrome_click(60.0 * d),
            (b::NEWTAB_ID, Action::Click | Action::Focus) => self.new_tab(),
            (b::OMNIBOX_ID, Action::Focus) => {
                if !self.omnibox_open {
                    self.handle_chrome_click(200.0 * d);
                }
            }
            (b::OMNIBOX_ID, Action::SetValue) => {
                if let Some(ActionData::Value(v)) = &req.data {
                    self.omnibox_open = true;
                    self.omnibox_input = v.to_string();
                    self.omnibox_selected = false;
                    self.rerender();
                }
            }
            (b::WINDOW_ID | b::TOOLBAR_ID | b::TABLIST_ID, _) => {}
            _ => return false,
        }
        true
    }

    /// W7.H2 — an AT request. Initial tree: forget the key so the next push sends it. Actions are
    /// routed through the SAME paths a pointer/keyboard takes (hit-tested click, `focus_input`,
    /// `dispatch_input`), so a screen reader can never do something the page would not allow a user.
    fn handle_access(&mut self, e: accesskit_winit::Event) {
        use accesskit::{Action, ActionData};
        match e.window_event {
            accesskit_winit::WindowEvent::InitialTreeRequested
            | accesskit_winit::WindowEvent::AccessibilityDeactivated => self.a11y_key = None,
            accesskit_winit::WindowEvent::ActionRequested(req) => {
                if self.handle_chrome_access(&req) {
                    self.a11y_key = None;
                    return;
                }
                let id = manuk_dom::NodeId(req.target_node.0);
                if self.page.is_none() && self.iso.contains_key(&self.tab_id) {
                    self.handle_iso_access(id, req.action, req.data);
                    self.a11y_key = None;
                    return;
                }
                let tree = self
                    .page
                    .as_ref()
                    .map(|p| p.a11y_tree_with_focus(self.focused_input));
                let Some(tree) = tree else { return };
                match req.action {
                    Action::Click => {
                        if let Some((x, y)) = crate::a11y_bridge::center_of(&tree, id) {
                            self.perform_page_click(x, y);
                        }
                    }
                    Action::Focus => {
                        let is_field = self.page.as_ref().is_some_and(|p| {
                            matches!(p.dom().tag_name(id), Some("input" | "textarea"))
                        });
                        if is_field {
                            self.focus_input(id);
                            self.rerender();
                        }
                    }
                    Action::SetValue => {
                        let val = match req.data {
                            Some(ActionData::Value(v)) => v.to_string(),
                            _ => return,
                        };
                        self.focus_input(id);
                        let (width, zoom) = (self.viewport.width, self.eff_zoom());
                        if let Some(page) = self.page.as_mut() {
                            page.dispatch_input(id, &val, &self.fonts, width);
                            if zoom != 1.0 {
                                page.relayout_zoomed(&self.fonts, width, zoom);
                            }
                        }
                        self.rerender();
                    }
                    _ => {}
                }
            }
        }
        self.a11y_key = None;
    }

    /// [`Self::handle_access`] for an isolated tab: the renderer takes the click, focus or value.
    fn handle_iso_access(
        &mut self,
        id: manuk_dom::NodeId,
        action: accesskit::Action,
        data: Option<accesskit::ActionData>,
    ) {
        use accesskit::{Action, ActionData};
        let Some(tab) = self.iso.get_mut(&self.tab_id) else {
            return;
        };
        let u = match (action, data) {
            (Action::Click, _) => {
                let centre = tab
                    .a11y
                    .as_ref()
                    .and_then(|t| crate::a11y_bridge::center_of(t, id));
                let Some((x, y)) = centre else { return };
                tab.click_nav(x, y - tab.scroll_y)
            }
            (Action::Focus, _) => tab.focus_node(id.0),
            (Action::SetValue, Some(ActionData::Value(v))) => tab.set_value(id.0, v.to_string()),
            _ => return,
        };
        self.apply_iso_update(u);
    }

    fn window_event_inner(
        &mut self,
        event_loop: &ActiveEventLoop,
        _id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => {
                self.save_session();
                event_loop.exit();
            }
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            // W7.H9: IME composition. Preedit is the platform candidate window's business; the commit is
            // what reaches the field, through the same path as a typed character.
            WindowEvent::Ime(ime) => {
                match &ime {
                    winit::event::Ime::Preedit(t, _) => {
                        self.ime_preedit = (!t.is_empty()).then(|| t.clone());
                        self.update_ime_cursor_area();
                        self.rerender();
                    }
                    winit::event::Ime::Disabled => self.ime_preedit = None,
                    _ => {}
                }
                if let Some(text) = ime_commit_text(&ime) {
                    self.ime_preedit = None;
                    self.commit_text(text);
                    self.update_ime_cursor_area();
                }
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } => match event.state {
                ElementState::Pressed => {
                    // W7.S6.a.c.a.a gate: when the UI thread took each key, so a blocked loop shows as a gap.
                    tracing::trace!(target: "manuk::input", "key press");
                    manuk_net::downloads::note_user_gesture();
                    // W3.17: the only place consent and clipboard activation are minted for keys.
                    manuk_js::take_clipboard_writes(); // nothing queued before the gesture counts
                    self.consent = HandoffConsent::from_key(&event, is_synthetic);
                    self.activation = HumanActivation::from_key(&event, is_synthetic);
                    self.handle_key(&event.logical_key, event_loop);
                    self.consent = None;
                    self.activation = None;
                }
                // The release half of the keyboard trio: keydown+input fire on press (above / via
                // edit), `keyup` fires here on release. Search-as-you-type and char-counters bind it.
                ElementState::Released => {
                    self.dispatch_keyup(&event.logical_key);
                }
            },
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.set_scale_factor(scale_factor);
            }
            WindowEvent::Resized(size) => {
                let (w, h) = (size.width.max(1), size.height.max(1));
                if let Some(gpu) = &mut self.gpu {
                    gpu.resize(w, h);
                }
                let eff = self.eff_zoom();
                let chrome_top = self.chrome_top();
                if self.iso.contains_key(&self.tab_id) {
                    self.viewport.width = w as f32;
                    self.viewport.height = (h as f32 - chrome_top).max(1.0);
                    let vh = self.viewport.height as u32;
                    if let Some(tab) = self.iso.get_mut(&self.tab_id) {
                        // Mutation hook for the gate: never ask the renderer to lay out again.
                        let u = if std::env::var("MANUK_ISO_NO_RELAYOUT").is_ok_and(|v| v == "1") {
                            Default::default()
                        } else {
                            tab.relayout(w, vh, eff)
                        };
                        self.apply_iso_update(u);
                    }
                }
                if let Some(page) = &mut self.page {
                    page.relayout_zoomed(&self.fonts, w as f32, eff);
                    self.viewport.width = w as f32;
                    self.viewport.height = (h as f32 - chrome_top).max(1.0);
                    self.viewport.content_height = page.content_height;
                }
                self.clamp_scroll();
                // Reflow moved every rect, so recompute the highlights.
                if self.find_open {
                    self.refresh_find();
                }
                self.rerender();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y * 48.0,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32,
                };
                if let Some(tab) = self.iso.get_mut(&self.tab_id) {
                    // The renderer owns the scroll offset; a dead one just keeps its crash page.
                    let u = tab.scroll_by(-dy);
                    self.apply_iso_update(u);
                    self.rerender();
                    return;
                }
                self.scroll_y -= dy;
                self.clamp_scroll();
                // The page is told it scrolled ONCE PER FRAME, not once per wheel event. A trackpad
                // delivers dozens of events per frame, and notifying the page on each one means
                // re-entering JS dozens of times to report scroll positions nobody will ever paint.
                // Mark it and let the frame flush it.
                self.scroll_dirty = true;
                self.rerender();
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x as f32, position.y as f32);
                // A scrollbar thumb drag takes over cursor movement.
                if self.scrollbar_drag.is_some() {
                    let win_h = self.viewport.height + self.chrome_top();
                    self.scrollbar_drag_to(position.y as f32, win_h);
                    return;
                }
                // A drag-select in progress: extend the selection to the cursor.
                if self.selecting {
                    let doc_y = (position.y as f32 - self.chrome_top() + self.scroll_y).max(0.0);
                    self.sel_end = Some((position.x as f32, doc_y));
                    self.rerender();
                    return;
                }
                // Tell the page: `:hover`, `mouseenter`/`mouseover` (FL.H2.h: hover menus never opened).
                self.hover_pending = true;
                // Show a hand cursor over links / clickable controls, an arrow otherwise.
                let (cx, cy) = self.cursor;
                let action = if cy >= self.chrome_top() {
                    self.classify_page_click(cx, cy - self.chrome_top() + self.scroll_y)
                } else {
                    PageAction::Clear
                };
                let clickable = matches!(
                    action,
                    PageAction::Link(_) | PageAction::Submit(_) | PageAction::Toggle(_)
                );
                if clickable != self.over_link {
                    self.over_link = clickable;
                    // R4: speculatively warm the connection to a newly-hovered link's origin
                    // (same-origin policy + recency/budget enforced by the net Preconnector).
                    // L32: and, if the hovered link is a safe same-origin GET, prewarm the whole
                    // page into the bfcache so the click is instant.
                    if let PageAction::Link(target) = &action {
                        let cur = self.url.clone();
                        let target = target.clone();
                        {
                            let (cur, target) = (cur.clone(), target.clone());
                            self.rt.spawn(async move {
                                manuk_net::preconnect(&cur, &target).await;
                            });
                        }
                        if let Some(url) = prerender::predict_next(&cur, Some(&target), &[]) {
                            self.prewarm(url);
                        }
                    }
                    if let Some(w) = &self.window {
                        w.set_cursor(if clickable {
                            winit::window::CursorIcon::Pointer
                        } else {
                            winit::window::CursorIcon::Default
                        });
                    }
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if state == ElementState::Pressed {
                    self.flush_hover(true);
                    manuk_net::downloads::note_user_gesture();
                    manuk_js::take_clipboard_writes(); // nothing queued before the gesture counts
                    self.consent = HandoffConsent::from_pointer(&event);
                    self.activation = HumanActivation::from_pointer(&event);
                    if self.agent_strip_click() {
                        self.consent = None;
                        self.activation = None;
                        return;
                    }
                }
                if state == ElementState::Released {
                    self.scrollbar_drag = None; // end any scrollbar drag
                    if button == winit::event::MouseButton::Left {
                        // The primary button came up: nothing is pressed, so `:active` releases.
                        let w = self.viewport.width;
                        let cleared = self
                            .page
                            .as_mut()
                            .map(|p| p.set_active(None, &self.fonts, w))
                            .unwrap_or(false);
                        self.finish_page_interaction();
                        if cleared {
                            self.rerender();
                        }
                    }
                }
                if state == ElementState::Pressed {
                    match button {
                        winit::event::MouseButton::Left => self.handle_click(),
                        winit::event::MouseButton::Right => self.spell_context_click(),
                        // Middle-click a tab to duplicate it (a fresh tab at the same URL).
                        winit::event::MouseButton::Middle => {
                            let (cx, cy) = (self.cursor.0 / self.dpr, self.cursor.1 / self.dpr);
                            if cy < TAB_STRIP_H {
                                if let Some((id, _, _)) = self
                                    .tab_layout(self.viewport.width / self.dpr)
                                    .into_iter()
                                    .find(|(_, x, tw)| cx >= *x && cx < *x + *tw)
                                {
                                    self.duplicate_tab(id);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                // Video first: a playing video decides whether this frame owes a paint at all, so
                // it has to publish BEFORE `needs_paint` is read. Publishing after would show every
                // frame exactly one redraw late and drop the last frame of every video entirely.
                self.advance_media();
                // Coalesced paint: input bursts only set `needs_paint`; do the one CPU paint
                // + texture upload here, then present.
                let frame_start = std::time::Instant::now();
                if self.needs_paint {
                    self.paint_and_upload();
                    self.needs_paint = false;
                }
                if let Some(gpu) = &mut self.gpu {
                    self.frame.begin();
                    if let Err(e) = gpu.draw() {
                        tracing::warn!("draw: {e:?}");
                    }
                    self.frame.end();
                    if let Some(l) = self.live.as_mut() {
                        l.sample(frame_start);
                    }
                    // Log frame stats once per window of frames.
                    if self.frame.len() == 120 {
                        if let (Some(avg), Some(fps)) = (self.frame.average(), self.frame.fps()) {
                            tracing::debug!(
                                frame_ms = avg.as_secs_f64() * 1000.0,
                                fps,
                                janky = self.frame.janky(manuk_compositor::FRAME_BUDGET_60FPS),
                                "gpu present frame stats (120-frame window)"
                            );
                        }
                    }
                    // ── THE DEFERRED PAGE FREE, PAID HERE AND NOWHERE ELSE.
                    //
                    // Evicting a tab unlinks its `Page`; freeing it costs 3–6 ms (see
                    // `Browser::reap_pending`), so it happens *after* the present, one page per
                    // frame, with the frame already on screen. `true` means more is owed, and the
                    // redraw request is what keeps the drain moving on an otherwise idle browser
                    // — without it an evicted tab would stay resident until the next input event,
                    // which is hibernation in name only.
                    if self.browser.reap_pending() {
                        if let Some(w) = &self.window {
                            w.request_redraw();
                        }
                    }
                    // §8 metric #4: `browse --frames N` renders N frames back-to-back,
                    // reports GPU-present stats, then exits — a headful measurement.
                    if let Some(n) = self.measure_frames {
                        self.frames_done += 1;
                        if self.frames_done >= n {
                            let avg = self.frame.average().unwrap_or_default();
                            let p95 = self.frame.p95().unwrap_or_default();
                            println!(
                                "gpu-present over {} frames: avg {:.2} ms ({:.0} fps), p95 {:.2} ms, jank {}/{}",
                                self.frame.len(),
                                avg.as_secs_f64() * 1000.0,
                                self.frame.fps().unwrap_or(0.0),
                                p95.as_secs_f64() * 1000.0,
                                self.frame.janky(manuk_compositor::FRAME_BUDGET_60FPS),
                                self.frame.len(),
                            );
                            event_loop.exit();
                        } else if let Some(w) = &self.window {
                            w.request_redraw(); // keep the render loop running
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// What the live-window gate reads off a fixture run: per-redraw cost, the longest gap between
/// redraws while the run was live, and how many steps ran after Esc.
#[derive(Default)]
struct LiveMetrics {
    last: Option<std::time::Instant>,
    costs_ms: Vec<f64>,
    max_gap_ms: f64,
    esc_at_step: Option<usize>,
}

impl LiveMetrics {
    fn sample(&mut self, start: std::time::Instant) {
        let now = std::time::Instant::now();
        self.costs_ms.push((now - start).as_secs_f64() * 1000.0);
        if let Some(prev) = self.last {
            self.max_gap_ms = self.max_gap_ms.max((start - prev).as_secs_f64() * 1000.0);
        }
        self.last = Some(now);
    }

    fn report(&self, steps: usize) -> String {
        let mut c = self.costs_ms.clone();
        c.sort_by(|a, b| a.total_cmp(b));
        let p95 = c
            .get((c.len() * 95 / 100).min(c.len().saturating_sub(1)))
            .copied()
            .unwrap_or(0.0);
        let after = self.esc_at_step.map_or(-1, |e| steps as i64 - e as i64);
        format!(
            "[live-frames] frames={} p95_ms={p95:.2} max_gap_ms={:.1} steps={steps} steps_after_esc={after}",
            c.len(),
            self.max_gap_ms
        )
    }
}

/// Trim `s` to roughly fit `max_w` px (approximate: ~8px/char at the chrome font size),
/// appending an ellipsis when trimmed. Good enough for a toolbar; exact metrics aren't
/// needed to avoid overflow.
fn clip_text(s: &str, max_w: f32) -> String {
    let max_chars = (max_w / 8.0).max(1.0) as usize;
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let head: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{head}\u{2026}")
    }
}

/// The `(first_row, row_count)` band that differs between two equal-size RGBA buffers, or
/// `None` when they are identical. Used to upload only the damaged rows to the GPU (#2).
fn row_damage(prev: &[u8], cur: &[u8], width: u32) -> Option<(u32, u32)> {
    let stride = width as usize * 4;
    if stride == 0 || prev.len() != cur.len() {
        return None;
    }
    let rows = prev.len() / stride;
    let mut first = None;
    let mut last = 0;
    for y in 0..rows {
        let r = y * stride;
        if prev[r..r + stride] != cur[r..r + stride] {
            first.get_or_insert(y);
            last = y;
        }
    }
    first.map(|f| (f as u32, (last - f + 1) as u32))
}

/// Resolve a possibly-relative `href` against the current page URL. Returns `None` for
/// empty or pure-fragment (`#…`) links, and for `javascript:`/`mailto:` schemes the GUI
/// does not navigate to.
fn resolve_href(base: &str, href: &str) -> Option<String> {
    let h = href.trim();
    if h.is_empty() || h.starts_with('#') {
        return None;
    }
    let lower = h.to_ascii_lowercase();
    if lower.starts_with("javascript:") || lower.starts_with("mailto:") || lower.starts_with("tel:")
    {
        return None;
    }
    let resolved = match url::Url::parse(h) {
        Ok(u) => u,
        // Relative (incl. protocol-relative `//host/…`): resolve against the base document URL.
        Err(_) => url::Url::parse(base).ok().and_then(|b| b.join(h).ok())?,
    };
    let out = unwrap_redirect(resolved).to_string();
    // SEC.DID.12.b (P16): an anchor may not steer the tab to data:/file:/blob: from a web page.
    manuk_page::top_nav_allowed(base, &out).then_some(out)
}

/// Unwrap known search-engine redirect wrappers to their real destination. DuckDuckGo
/// result links point at `//duckduckgo.com/l/?uddg=<target>`, whose endpoint serves a
/// JS/meta interstitial our engine can't follow — so we jump straight to the decoded
/// target. A no-op for every other URL.
fn unwrap_redirect(u: url::Url) -> url::Url {
    let is_ddg = u
        .host_str()
        .is_some_and(|h| h == "duckduckgo.com" || h.ends_with(".duckduckgo.com"));
    if is_ddg && u.path() == "/l/" {
        if let Some((_, target)) = u.query_pairs().find(|(k, _)| k == "uddg") {
            if let Ok(dest) = url::Url::parse(&target) {
                return dest;
            }
        }
    }
    u
}

/// The DOM `KeyboardEvent.key` value for a winit key the shell dispatches to the page, or `None` for
/// keys we do not surface (so no synthetic keydown fires for them). Covers the named keys a text
/// field acts on plus arrows/navigation (which a page combobox/listbox may want) and any typed
/// character (its own `key`).
/// Caret geometry `(x, top, height)` of a focused field in canvas coordinates; `dy` is the chrome band
/// minus the scroll. Sits at the end of the value's glyphs, spanning its own line box.
fn caret_rect(
    page: &manuk_page::Page,
    node: manuk_dom::NodeId,
    dy: f32,
) -> Option<(f32, f32, f32)> {
    let rects = page.root_box.node_rects(page.dom());
    let r = rects.get(&node)?;
    Some(match page.root_box.value_run(node) {
        Some((end_x, line_top, line_h)) => {
            let caret_x = end_x.min(r.x + r.width - 3.0);
            let h = (line_h - 2.0).max(10.0);
            (caret_x, line_top + 1.0 + dy, h)
        }
        None => {
            let h = 14.0_f32.min((r.height - 6.0).max(10.0));
            (r.x + 6.0, r.y + (r.height - h) / 2.0 + dy, h)
        }
    })
}

fn preedit_style(h: f32, color: Rgba) -> TextStyle {
    TextStyle {
        rtl: false,
        sideways: false,
        decoration: Default::default(),
        font_key: FontKey {
            family: FontFamily::SansSerif,
            weight: 400,
            italic: false,
            pua_family: None,
        },
        font_size: (h * 0.8).max(8.0),
        color,
        line_height: h,
        line_height_normal: false,
        letter_spacing: 0.0,
        word_spacing: 0.0,
        shadow: None,
    }
}

/// W7.H9.c: the IME cursor area `(x, y, w, h)`: the caret rect, widened over the preedit text.
fn ime_cursor_area(
    fonts: &FontContext,
    caret: (f32, f32, f32),
    preedit: Option<&str>,
) -> (f32, f32, f32, f32) {
    let (x, top, h) = caret;
    let w = preedit
        .filter(|p| !p.is_empty())
        .map(|p| {
            let st = preedit_style(
                h,
                Rgba {
                    r: 0,
                    g: 0,
                    b: 0,
                    a: 255,
                },
            );
            fonts.measure(p, st.font_key, st.font_size)
        })
        .unwrap_or(1.5);
    (x, top, w, h)
}

/// W7.H9.c: paint the composition inline at the caret with an underline beneath it.
fn draw_preedit(
    canvas: &mut Canvas,
    fonts: &FontContext,
    caret: (f32, f32, f32),
    text: &str,
    ink: Rgba,
) {
    let (x, top, h) = caret;
    let (_, _, w, _) = ime_cursor_area(fonts, caret, Some(text));
    let st = preedit_style(h, ink);
    canvas.draw_text(fonts, x, top + h * 0.8, text, &st);
    canvas.fill_rect(x.round(), (top + h - 1.0).round(), w.ceil(), 1.0, ink);
}

/// W7.H6.6: the only IME event that reaches a field is the platform's final commit; a preedit
/// (the in-progress composition) belongs to the candidate window and must not edit the value.
fn ime_commit_text(ime: &winit::event::Ime) -> Option<&str> {
    match ime {
        winit::event::Ime::Commit(t) => Some(t.as_str()),
        _ => None,
    }
}

fn key_name_for_dispatch(key: &Key) -> Option<String> {
    let name = match key {
        Key::Named(NamedKey::Enter) => "Enter",
        Key::Named(NamedKey::Escape) => "Escape",
        Key::Named(NamedKey::Backspace) => "Backspace",
        Key::Named(NamedKey::Tab) => "Tab",
        Key::Named(NamedKey::Space) => " ",
        Key::Named(NamedKey::Delete) => "Delete",
        Key::Named(NamedKey::ArrowLeft) => "ArrowLeft",
        Key::Named(NamedKey::ArrowRight) => "ArrowRight",
        Key::Named(NamedKey::ArrowUp) => "ArrowUp",
        Key::Named(NamedKey::ArrowDown) => "ArrowDown",
        Key::Named(NamedKey::Home) => "Home",
        Key::Named(NamedKey::End) => "End",
        Key::Named(NamedKey::PageUp) => "PageUp",
        Key::Named(NamedKey::PageDown) => "PageDown",
        Key::Character(c) => return Some(c.to_string()),
        _ => return None,
    };
    Some(name.to_string())
}

/// The CONTENT viewport a `win_w` x `win_h` window gives the page: the window minus the browser
/// chrome, floored at 1px so a degenerate window cannot produce a zero or negative `vh` basis.
///
/// A free function so the rule can be gated — `Gui` needs a real window and cannot be constructed in
/// a test, so this is the largest piece of it a test can hold.
pub(crate) fn content_viewport(win_w: f32, win_h: f32) -> (f32, f32) {
    (win_w, (win_h - CHROME_TOP).max(1.0))
}

#[cfg(test)]
mod tests {
    use super::{content_viewport, resolve_href, CHROME_TOP};

    fn prefetched(html: &str, url: &str) -> manuk_page::Prefetched {
        manuk_page::Prefetched {
            dom: manuk_html::parse(html),
            final_url: url.into(),
            csp: manuk_net::csp::Csp::none(),
            csp_authorized_scripts: vec![],
            external_scripts: vec![],
            css: Default::default(),
            images: Default::default(),
            masks: Default::default(),
            module_graph_sources: Default::default(),
            module_node_bases: Default::default(),
            import_map: Default::default(),
        }
    }

    /// W7.H6.5.a: a panic while building a prefetched page (the NORMAL navigation path) is
    /// contained: that tab gets the error page, another tab's page still builds and lays out.
    /// Red control: removing the `contained` wrap in `build_prefetched_guarded` makes the forced
    /// panic unwind out of this test.
    #[test]
    fn a_panic_in_the_prefetched_build_is_contained_and_other_tabs_survive() {
        let fonts = manuk_text::FontContext::new();
        let bad = super::build_prefetched_guarded(
            prefetched("<body><p>doomed</p></body>", "https://a.test/"),
            &fonts,
            800,
            1.0,
            || panic!("forced build panic"),
        );
        assert!(bad.is_none(), "the panic must surface as None, not unwind");
        let err = manuk_page::contained("error page", || {
            manuk_page::Page::load(
                "<h1>This page could not be displayed</h1>",
                "https://a.test/",
                &fonts,
                800.0,
            )
        })
        .expect("error page builds");
        assert!(!err.final_url.is_empty());
        let ok = super::build_prefetched_guarded(
            prefetched(
                "<body style='margin:0'><div style='height:123px'>x</div></body>",
                "https://b.test/",
            ),
            &fonts,
            800,
            1.0,
            || {},
        )
        .expect("the healthy tab builds");
        assert!(
            ok.content_height >= 123.0,
            "content_height {}",
            ok.content_height
        );
    }

    /// W7.H6.5.a.a: a panic in a dispatch / relayout / deferred-script step is contained and the
    /// tab's failure handler runs (production: the error page); the next step still works.
    /// Red control: remove the `contained` wrap in `guarded` and the forced panic unwinds out.
    #[test]
    fn a_panic_in_a_dispatch_step_is_contained_and_the_tab_shows_the_error_page() {
        struct Tab {
            shown: &'static str,
            steps: u32,
        }
        let mut t = Tab {
            shown: "page",
            steps: 0,
        };
        super::guarded(
            &mut t,
            "dispatch",
            |_| panic!("forced dispatch panic"),
            |t| t.shown = "error page",
        );
        assert_eq!(t.shown, "error page");
        super::guarded(&mut t, "relayout", |t| t.steps += 1, |t| t.shown = "bad");
        assert_eq!(
            (t.shown, t.steps),
            ("error page", 1),
            "shell keeps stepping"
        );
    }

    /// **A `100vh` BOX MUST BE AS TALL AS THE WINDOW'S CONTENT AREA, NOT 720.**
    ///
    /// `manuk_css::values::VP_H` is a per-process global with a 720 default, and `set_viewport` —
    /// its only writer — had no caller in the SHELL until t1019. `cascade_styles` calls
    /// `set_viewport_width`, whose own doc says it *"preserves the last-known height"*. So every
    /// `min-height: 100vh` hero in the shipping browser was 720px tall whatever size the window
    /// was: 720 in a 1080-tall window, and 720 in a 600-tall one.
    ///
    /// ⚠ **What this gate can hold, and what it cannot.** `Gui` needs a real window, so the call
    /// site itself is not asserted — named as the residue rather than papered over. What IS
    /// asserted is the rule and its consequence: the chrome arithmetic, and that a page cascaded
    /// against that viewport lays a `100vh` box out to exactly it. **The `!= 720` assertion is
    /// load-bearing** — 720 is the value the defect produced, so a fixture that happened to pick a
    /// 720px content height would pass while measuring nothing.
    #[test]
    fn a_full_height_box_follows_the_window_and_not_the_720_default() {
        let (vw, vh) = content_viewport(1200.0, 900.0);
        assert_eq!(vw, 1200.0);
        assert!(
            (vh - (900.0 - CHROME_TOP)).abs() < 0.01,
            "content height {vh}"
        );
        assert!(
            (vh - 720.0).abs() > 1.0,
            "this fixture is only meaningful while the content height DIFFERS from the 720 \
             default; got {vh}"
        );

        manuk_css::values::set_viewport(vw, vh);
        let fonts = manuk_text::FontContext::new();
        let page = manuk_page::Page::load(
            "<body style='margin:0'><div id=h style='min-height:100vh'>x</div></body>",
            "https://vh.test/",
            &fonts,
            vw,
        );
        let dom = page.dom();
        let n = dom
            .descendants(dom.root())
            .find(|&n| dom.element(n).and_then(|e| e.attr("id")) == Some("h"))
            .expect("no #h");
        let h = page
            .root_box
            .node_rects(dom)
            .get(&n)
            .expect("no rect for #h")
            .height;
        assert!(
            (h - vh).abs() < 1.1,
            "`min-height: 100vh` is {h}px in a {vh}px content viewport. 720 means the cascade is \
             still on the never-updated VP_H default and no height was published."
        );
    }

    /// W7.H6.2.a: the chrome is drawn in physical px — at dpr 2 on the same logical window
    /// every band, button position and the page origin is exactly 2x its dpr-1 value.
    #[test]
    fn chrome_geometry_scales_with_the_device_pixel_ratio() {
        use super::{chrome_top_for, App, Ui};
        assert_eq!(chrome_top_for(1.0), CHROME_TOP);
        assert_eq!(chrome_top_for(2.0), 2.0 * chrome_top_for(1.0));
        let g1 = App::toolbar_geom(800.0, 1.0);
        let g2 = App::toolbar_geom(1600.0, 2.0); // the same 800 CSS-px window on a 2x display
        let (a, b) = (
            [g1.0, g1.1, g1.2, g1.3, g1.4, g1.5],
            [g2.0, g2.1, g2.2, g2.3, g2.4, g2.5],
        );
        for (x1, x2) in a.iter().zip(b.iter()) {
            assert!((x2 - 2.0 * x1).abs() < 1e-3, "{a:?} vs {b:?}");
        }
        // And the painter really paints it 2x: a 10x10 CSS rect covers 20x20 device px.
        let mut c = manuk_paint::Canvas::new(40, 40, manuk_css::Rgba::WHITE);
        let red = manuk_css::Rgba {
            r: 255,
            g: 0,
            b: 0,
            a: 255,
        };
        Ui::new(&mut c, 2.0).fill_rect(0.0, 0.0, 10.0, 10.0, red);
        let px = |x: usize, y: usize| c.rgba_bytes()[(y * 40 + x) * 4 + 1];
        assert_eq!((px(19, 19), px(21, 21)), (0, 255));
    }

    /// W7.H6.6: an `Ime::Commit` lands in a focused text input (CJK text, through the same
    /// `dispatch_input` path as typed characters); a `Preedit` does not touch the value.
    /// Red control: making `ime_commit_text` also return the preedit string fails the assert.
    #[test]
    fn ime_commit_lands_in_a_focused_input_and_preedit_does_not() {
        use winit::event::Ime;
        let fonts = manuk_text::FontContext::new();
        let mut page = manuk_page::Page::load(
            "<body><input id=t value=''></body>",
            "https://ime.test/",
            &fonts,
            800.0,
        );
        let node = {
            let dom = page.dom();
            dom.descendants(dom.root())
                .find(|&n| dom.element(n).and_then(|e| e.attr("id")) == Some("t"))
                .expect("no #t")
        };
        assert_eq!(
            super::ime_commit_text(&Ime::Preedit("にほ".into(), None)),
            None
        );
        assert_eq!(super::ime_commit_text(&Ime::Enabled), None);
        let mut val = String::new();
        for ev in [
            Ime::Preedit("にほん".into(), None),
            Ime::Commit("日本語".into()),
        ] {
            if let Some(t) = super::ime_commit_text(&ev) {
                val.push_str(t);
                page.dispatch_input(node, &val, &fonts, 800.0);
            }
        }
        assert_eq!(
            page.dom().element(node).and_then(|e| e.attr("value")),
            Some("日本語")
        );
    }

    /// W7.H9.c: Preedit shows underlined at the caret, Commit replaces it with the text, and the IME
    /// cursor area is the caret rect. Red control: skip `draw_preedit` -> no underline pixels.
    #[test]
    fn ime_preedit_is_underlined_inline_and_cursor_area_is_the_caret() {
        use super::{Canvas, Rgba};
        use winit::event::Ime;
        let fonts = manuk_text::FontContext::new();
        let mut page = manuk_page::Page::load(
            "<body><input id=t value=''></body>",
            "https://ime.test/",
            &fonts,
            800.0,
        );
        let node = {
            let dom = page.dom();
            dom.descendants(dom.root())
                .find(|&n| dom.element(n).and_then(|e| e.attr("id")) == Some("t"))
                .expect("no #t")
        };
        let caret = super::caret_rect(&page, node, 0.0).expect("caret");
        let mut preedit: Option<String> = None;
        let mut val = String::new();
        let blank = || {
            Canvas::new(
                800,
                200,
                Rgba {
                    r: 255,
                    g: 255,
                    b: 255,
                    a: 255,
                },
            )
        };
        let ink = Rgba {
            r: 30,
            g: 30,
            b: 30,
            a: 255,
        };
        let dark = |c: &Canvas, x: usize, y: usize| c.rgba_bytes()[(y * 800 + x) * 4] < 128;
        let mut seen_underline = false;
        for ev in [
            Ime::Preedit("にほ".into(), None),
            Ime::Commit("日本".into()),
        ] {
            match &ev {
                Ime::Preedit(t, _) => preedit = Some(t.clone()),
                _ => {}
            }
            if let Some(t) = super::ime_commit_text(&ev) {
                preedit = None;
                val.push_str(t);
                page.dispatch_input(node, &val, &fonts, 800.0);
            }
            if let Some(p) = &preedit {
                let mut c = blank();
                super::draw_preedit(&mut c, &fonts, caret, p, ink);
                let (x, y, w, h) = super::ime_cursor_area(&fonts, caret, Some(p));
                assert!(w > 10.0, "area must cover the preedit text: {w}");
                assert_eq!((x, y, h), (caret.0, caret.1, caret.2));
                let uy = (caret.1 + caret.2 - 1.0).round() as usize;
                let mid = (caret.0 + w / 2.0) as usize;
                seen_underline = dark(&c, mid, uy) && dark(&c, caret.0 as usize + 1, uy);
            }
        }
        assert!(seen_underline, "preedit must be underlined at the caret");
        assert!(preedit.is_none());
        assert_eq!(
            page.dom().element(node).and_then(|e| e.attr("value")),
            Some("日本")
        );
        let (_, _, w, _) = super::ime_cursor_area(&fonts, caret, None);
        assert!(w < 3.0, "no composition: area is the bare caret");
    }

    #[test]
    fn resolve_href_handles_relative_absolute_and_skips() {
        // SEC.DID.12.b (P16): data:/file:/blob: anchors from a web page go nowhere; https still goes.
        for h in [
            "data:text/html,x",
            "file:///etc/passwd",
            "blob:https://example.com/1",
            "DATA:text/html,x",
        ] {
            assert_eq!(resolve_href("https://example.com/p", h), None, "{h}");
        }
        assert!(resolve_href("https://example.com/p", "https://o.test/").is_some());
        assert!(resolve_href("file:///tmp/a.html", "b.html").is_some());
        let base = "https://example.com/dir/page.html";
        // Relative resolves against the base's directory.
        assert_eq!(
            resolve_href(base, "next.html").as_deref(),
            Some("https://example.com/dir/next.html")
        );
        assert_eq!(
            resolve_href(base, "/root.html").as_deref(),
            Some("https://example.com/root.html")
        );
        assert_eq!(
            resolve_href(base, "../up.html").as_deref(),
            Some("https://example.com/up.html")
        );
        // Absolute passes through.
        assert_eq!(
            resolve_href(base, "https://other.test/x").as_deref(),
            Some("https://other.test/x")
        );
        // Non-navigational / empty are skipped.
        assert_eq!(resolve_href(base, "#frag"), None);
        assert_eq!(resolve_href(base, ""), None);
        assert_eq!(resolve_href(base, "javascript:void(0)"), None);
        assert_eq!(resolve_href(base, "mailto:a@b.com"), None);
    }

    #[test]
    fn resolve_href_unwraps_ddg_redirect() {
        let base = "https://lite.duckduckgo.com/lite/?q=rust";
        // Protocol-relative DDG redirect resolves to the decoded `uddg` target.
        let got = resolve_href(
            base,
            "//duckduckgo.com/l/?uddg=https%3A%2F%2Frust-lang.org%2F&rut=abc",
        );
        assert_eq!(got.as_deref(), Some("https://rust-lang.org/"));
        // A plain duckduckgo.com link is untouched.
        assert_eq!(
            resolve_href(base, "https://duckduckgo.com/about").as_deref(),
            Some("https://duckduckgo.com/about")
        );
    }
}

/// Truncate a string to `max` chars for a window-title summary, adding an ellipsis.
fn truncate(s: &str, max: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= max {
        s
    } else {
        let mut t: String = s.chars().take(max).collect();
        t.push('…');
        t
    }
}

/// GPU state: surface, device/queue, the present pipeline, and the current frame
/// texture + bind group uploaded from the CPU canvas.
struct Gpu {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    bind_group: Option<wgpu::BindGroup>,
    /// The page texture, kept across frames (#2). Re-created only when the canvas size
    /// changes; otherwise `upload` writes into it in place instead of allocating a fresh
    /// texture + bind group every frame.
    texture: Option<wgpu::Texture>,
}

impl Gpu {
    async fn new(window: Arc<Window>, width: u32, height: u32) -> Result<Gpu> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let surface = instance.create_surface(window).context("create_surface")?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::default(),
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
            })
            .await
            .context("no suitable GPU adapter")?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("manuk device"),
                ..Default::default()
            })
            .await
            .context("request_device")?;

        let config = surface
            .get_default_config(&adapter, width, height)
            .context("surface unsupported by adapter")?;
        surface.configure(&device, &config);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("present shader"),
            source: wgpu::ShaderSource::Wgsl(WGSL.into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("present bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("present pl"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("present pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: config.format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor::default());

        Ok(Gpu {
            surface,
            device,
            queue,
            config,
            pipeline,
            bind_group_layout,
            sampler,
            bind_group: None,
            texture: None,
        })
    }

    fn resize(&mut self, width: u32, height: u32) {
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
    }

    /// Upload a CPU canvas as the texture to present next frame.
    /// Upload the whole `canvas` to the (persistent) page texture. Allocates the texture +
    /// bind group only when the size changes; otherwise reuses them (#2).
    fn upload(&mut self, canvas: &manuk_paint::Canvas) {
        self.ensure_texture(canvas.width(), canvas.height());
        self.write_region(canvas, 0, 0, canvas.width(), canvas.height());
    }

    /// Upload only the rows `[y0, y0+h)` of `canvas` — the damaged band — into the persistent
    /// texture, skipping the untouched rows (#2, partial damage upload). Falls back to a full
    /// upload if the texture must be (re)allocated. Rows (not a sub-rect) so the copy stays a
    /// single contiguous `write_texture` with the canvas' natural row stride.
    fn upload_damage(&mut self, canvas: &manuk_paint::Canvas, y0: u32, h: u32) {
        let full = self.texture.is_none()
            || self
                .texture
                .as_ref()
                .is_some_and(|t| t.width() != canvas.width() || t.height() != canvas.height());
        if full {
            self.upload(canvas);
            return;
        }
        let y0 = y0.min(canvas.height());
        let h = h.min(canvas.height() - y0);
        if h == 0 {
            return;
        }
        self.write_region(canvas, 0, y0, canvas.width(), h);
    }

    /// Create the page texture + bind group at `(w, h)` if absent or a different size.
    fn ensure_texture(&mut self, w: u32, h: u32) {
        if self
            .texture
            .as_ref()
            .is_some_and(|t| t.width() == w && t.height() == h)
        {
            return;
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("page texture"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.bind_group = Some(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("page bind group"),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        }));
        self.texture = Some(texture);
    }

    /// Copy the rows `[y .. y+h)` (full width) of `canvas` into the persistent texture at the
    /// same rows. `x`/`w` span the full width (the shared row stride keeps the copy contiguous).
    fn write_region(&mut self, canvas: &manuk_paint::Canvas, _x: u32, y: u32, w: u32, h: u32) {
        let Some(texture) = &self.texture else { return };
        let cw = canvas.width();
        let start = (y as usize) * (cw as usize) * 4;
        let end = start + (h as usize) * (cw as usize) * 4;
        let bytes = &canvas.rgba_bytes()[start..end];
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x: 0, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * cw),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
    }

    fn draw(&mut self) -> Result<(), wgpu::SurfaceError> {
        let Some(bind_group) = &self.bind_group else {
            return Ok(()); // nothing uploaded yet
        };
        let frame = match self.surface.get_current_texture() {
            Ok(f) => f,
            Err(wgpu::SurfaceError::Outdated | wgpu::SurfaceError::Lost) => {
                self.surface.configure(&self.device, &self.config);
                self.surface.get_current_texture()?
            }
            Err(e) => return Err(e),
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("present encoder"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("present pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit(std::iter::once(encoder.finish()));
        frame.present();
        Ok(())
    }
}

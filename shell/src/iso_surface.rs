//! W7.S6.a.c.a: the GUI shell's side of process-per-tab. By default on Linux (`MANUK_ISOLATE=0` opts out) an http(s) tab is an
//! [`IsoTab`] (its own sandboxed `manuk-renderer`): the renderer ships the page frame, the shell blits it under
//! the chrome and sends wheel/click/keys as `TabReq`s; find and selection run here over the renderer's text runs. A dead renderer turns only that tab into a crash page;
//! Ctrl+R / the reload button respawns it.
//!
//! `manuk iso-probe <urlA> <urlB> --out DIR` drives exactly these helpers headlessly (two tabs, SIGKILL on
//! tab A's renderer from outside, paint both, reload A; then SIGSTOP A's new renderer — a hung tab — paint both,
//! reload A) and prints the states + writes PNGs, which `scripts/w7s6aca-gate.sh` and `scripts/w7h65-gate.sh` read.

use anyhow::{bail, Result};
use manuk_a11y::A11yNode;
use manuk_isolation::proto::{Login, PostForm, TextRun};
use manuk_isolation::{Frame, InputOutcome, IsoTab, NetFetcher, Renderer, TabState};
use manuk_paint::Canvas;

/// Set once `main` has been through [`serve_if_renderer`]: only then can this executable be spawned as a renderer
/// (a test binary that links this module cannot).
static SELF_CAN_RENDER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `manuk --site <site> …` is how the broker starts this same binary as a renderer: serve and never return.
pub fn serve_if_renderer() {
    if std::env::args_os().nth(1).is_some_and(|a| a == "--site") {
        manuk_isolation::renderer::main();
        std::process::exit(0);
    }
    SELF_CAN_RENDER.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// GUI tabs are isolated: the default on Linux (see [`manuk_isolation::isolate_requested`]), if the renderer
/// is there to run. A default that cannot be honoured runs in-process and says so once; an explicit
/// `MANUK_ISOLATE=1` does not fall back.
pub fn enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        let explicit = std::env::var("MANUK_ISOLATE").is_ok_and(|v| v == "1");
        let requested = manuk_isolation::isolate_requested();
        let on = effective(requested, explicit, renderer_exe().exists());
        if requested && !on {
            tracing::warn!(
                "tab isolation is OFF: no renderer binary at {}",
                renderer_exe().display()
            );
        }
        on
    })
}

fn effective(requested: bool, explicit: bool, renderer_present: bool) -> bool {
    requested && (explicit || renderer_present)
}

/// Only network documents are isolated; `about:`/`file:` pages stay in-process.
pub fn isolatable(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

/// The renderer binary: `MANUK_RENDERER`, else `manuk-renderer` beside this executable, else this executable
/// itself (the release download is the one file `manuk`).
pub fn renderer_exe() -> std::path::PathBuf {
    if let Some(p) = std::env::var_os("MANUK_RENDERER") {
        return p.into();
    }
    let me = std::env::current_exe().ok();
    let beside = me
        .as_ref()
        .and_then(|e| e.parent().map(|d| d.join("manuk-renderer")))
        .unwrap_or_else(|| "manuk-renderer".into());
    match me {
        Some(me)
            if !beside.exists() && SELF_CAN_RENDER.load(std::sync::atomic::Ordering::Relaxed) =>
        {
            me
        }
        _ => beside,
    }
}

pub fn new_tab() -> IsoTab {
    let mut t = IsoTab::new(renderer_exe(), Box::new(NetFetcher));
    t.skip_crash_page = std::env::var("MANUK_ISO_SKIP_CRASH_PAGE").is_ok_and(|v| v == "1");
    t
}

/// A `w`×`h` window canvas with `frame` placed `top` px from the top (below the chrome band).
pub fn compose(frame: &Frame, w: u32, h: u32, top: u32) -> Canvas {
    compose_from(frame, 0, w, h, top)
}

/// [`compose`] starting `skip` rows down the frame.
fn compose_from(frame: &Frame, skip: u32, w: u32, h: u32, top: u32) -> Canvas {
    let mut buf = vec![255u8; (w as usize) * (h as usize) * 4];
    let copy_w = (frame.w.min(w) as usize) * 4;
    for row in skip..frame.h {
        let dy = top + (row - skip);
        if dy >= h {
            break;
        }
        let s = (row as usize) * (frame.w as usize) * 4;
        let d = (dy as usize) * (w as usize) * 4;
        buf[d..d + copy_w].copy_from_slice(&frame.rgba[s..s + copy_w]);
    }
    Canvas::from_rgba(w, h, buf).expect("w*h*4 bytes")
}

/// The page region of an isolated tab as a window canvas. A renderer that dies mid-frame shows the crash page.
pub fn paint(tab: &mut IsoTab, w: u32, h: u32, top: u32) -> Canvas {
    let ph = h.saturating_sub(top).max(1);
    match tab.frame(w, ph) {
        Ok(f) => compose(&f, w, h, top),
        Err(e) => {
            tracing::warn!("isolated tab frame failed: {e:?}");
            Canvas::new(w, h, manuk_css::Rgba::WHITE)
        }
    }
}

/// W7.H6.5.b: a GUI tab's handle on its renderer. The [`IsoTab`] lives on a worker thread (one per tab); the UI
/// thread only sends commands and shows the last frame it got, so a renderer that is stopped or slow blocks that
/// tab's worker (until the hang deadline kills it) and nothing else: the window, tab strip and other tabs stay live.
/// `MANUK_ISO_SYNC=1` makes every command wait for its answer on the UI thread (the old behaviour; the gate's
/// red control).
pub struct IsoPane {
    tx: std::sync::mpsc::Sender<Cmd>,
    rx: std::sync::mpsc::Receiver<Ev>,
    pub url: String,
    pub title: String,
    pub state: TabState,
    pub pid: Option<u32>,
    last: Option<Frame>,
    pending: usize,
    frame_inflight: bool,
    hover_inflight: bool,
    hover_next: Option<(f32, f32)>,
    dirty: bool,
    sync: bool,
    /// Gate-only mutation (`MANUK_ISO_DROP_KEYS=1`): typed input goes nowhere.
    drop_keys: bool,
    /// The page's text runs, refreshed after every load and input.
    pub runs: Vec<TextRun>,
    pub content_height: f32,
    /// Scroll offset of the frame currently shown.
    pub scroll_y: f32,
    /// The page's accessibility tree, as last asked for by [`IsoPane::request_a11y`].
    pub a11y: Option<A11yNode>,
    /// Bumped when the page may have changed; `a11y_seen` is the value the tree was asked at.
    pub page_seq: u64,
    /// Bumped when a tree arrives: a newer tree of the same page still has to be published.
    pub a11y_gen: u64,
    a11y_seen: u64,
    /// Loads sent and not yet answered.
    loading: u32,
    /// FL.H2.g: the early paint of a slow load, and how far the user has scrolled it.
    interim: Option<(Frame, f32)>,
    /// Page-region height of the last paint.
    view_h: u32,
    /// The worker's answer to [`IsoPane::lend`].
    lent: Option<Renderer>,
}

enum Cmd {
    Load {
        url: String,
        w: u32,
        h: u32,
        post: Option<PostForm>,
        /// Layout zoom to apply once the page is loaded (1.0 = none).
        zoom: f32,
    },
    /// Window resize / page zoom: lay the page out again.
    Relayout {
        w: u32,
        h: u32,
        zoom: f32,
    },
    Frame {
        w: u32,
        h: u32,
    },
    Click {
        x: f32,
        y: f32,
    },
    Hover {
        x: f32,
        y: f32,
    },
    Key {
        key: String,
        down: bool,
        shift: bool,
        meta: bool,
    },
    Text(String),
    Runs,
    A11y,
    Focus {
        node: u64,
    },
    SetValue {
        node: u64,
        value: String,
    },
    FillLogin(Login),
    Scroll {
        dy: f32,
    },
    ScrollTo {
        y: f32,
    },
    PollDead,
    /// FL.S1.c.a.a: give the renderer to the in-window agent.
    Lend,
    GiveBack(Option<(Renderer, String, String)>),
}

struct Snap {
    url: String,
    title: String,
    state: TabState,
    pid: Option<u32>,
}

enum Ev {
    Loaded(Result<(), String>, Option<String>, Snap),
    /// The load in flight has its document: `(url, title)`. Not the answer to a command.
    Committed(String, String),
    /// The load in flight painted its document before its scripts finished. Not the answer to a command.
    Interim(Frame),
    Frame(Option<Frame>, Snap),
    /// An input's outcome; with a submitted login, the URL it may be saved for.
    Input(InputOutcome, Option<String>, Snap),
    A11y(Option<A11yNode>, Snap),
    /// A fill was refused: the page is not on the site its renderer serves.
    FillRefused(Snap),
    /// A pointer move answered; `None` = same element, nothing to repaint.
    Hover(Option<InputOutcome>, Snap),
    Runs(Option<(Vec<TextRun>, f32)>, Snap),
    Scrolled(Snap),
    /// The page's own event loop moved (timers, fetch/XHR) with no input; not an answer to a command.
    Pumped(InputOutcome, bool, Snap),
    Dead(bool, Snap),
    Lent(Option<Renderer>, Snap),
    GaveBack(Snap),
}

fn input_ev(out: InputOutcome, t: &IsoTab) -> Ev {
    let url = out.login.is_some().then(|| t.login_url()).flatten();
    Ev::Input(out, url, snap(t))
}

fn snap(t: &IsoTab) -> Snap {
    Snap {
        url: t.url.clone(),
        title: t.title.clone(),
        state: t.state.clone(),
        pid: t.pid(),
    }
}

/// What the UI thread learned from draining a pane's replies.
#[derive(Default)]
pub struct PaneUpdate {
    pub changed: bool,
    /// A link or form GET the renderer reported for an input; the shell navigates (history) itself.
    pub navigate: Option<String>,
    /// A form POST the renderer reported.
    pub post: Option<PostForm>,
    /// History API ops the page queued, `(kind, url)`.
    pub history: Vec<(u8, String)>,
    /// `navigate` came from a pump (timer, fetch, load), not from an input.
    pub unprompted: bool,
    /// ...and before any input since the load: a redirect.
    pub redirect: bool,
    /// The text runs changed: find results need recomputing.
    pub runs_changed: bool,
    /// The newest load committed: `(url, title)`.
    pub committed: Option<(String, String)>,
    /// A load finished: the new title.
    pub loaded_title: Option<String>,
    /// A load finished: the URL the page finally came from (after redirects).
    pub loaded_url: Option<String>,
    /// A human input submitted this login at this URL.
    pub login: Option<(String, Login)>,
    pub fill_refused: bool,
    /// A load was an attachment: where the broker saved it.
    pub downloaded: Option<String>,
    pub load_failed: Option<String>,
}

impl IsoPane {
    /// `wake` is called from the worker after each reply so the event loop drains it promptly.
    pub fn new(wake: impl Fn() + Send + 'static) -> IsoPane {
        let (tx, crx) = std::sync::mpsc::channel::<Cmd>();
        let (etx, rx) = std::sync::mpsc::channel::<Ev>();
        std::thread::Builder::new()
            .name("iso-tab".into())
            .spawn(move || {
                let mut t = new_tab();
                let shared = std::sync::Arc::new(std::sync::Mutex::new(wake));
                let wake = {
                    let shared = shared.clone();
                    move || (shared.lock().unwrap_or_else(|e| e.into_inner()))()
                };
                {
                    let (itx, iwake) = (etx.clone(), wake.clone());
                    t.on_interim = Some(Box::new(move |f| {
                        let _ = itx.send(Ev::Interim(f));
                        iwake();
                    }));
                    let (etx, wake) = (etx.clone(), wake.clone());
                    t.on_commit = Some(Box::new(move |url, title| {
                        let _ = etx.send(Ev::Committed(url, title));
                        wake();
                    }));
                }
                let no_pump = std::env::var("MANUK_ISO_NO_PUMP").is_ok_and(|v| v == "1");
                let mut active_until = std::time::Instant::now();
                let mut last_pump = std::time::Instant::now();
                loop {
                    // Idle between inputs: let the page's event loop run (timers, fetch/XHR), for a while after
                    // the last input or change. Checked on every pass, since the shell's periodic `PollDead`
                    // would otherwise keep the receive from ever timing out.
                    let now = std::time::Instant::now();
                    if !no_pump
                        && matches!(t.state, TabState::Live)
                        && now <= active_until
                        && now.duration_since(last_pump) >= std::time::Duration::from_millis(100)
                    {
                        let pr = t.pump();
                        last_pump = std::time::Instant::now();
                        if let Ok(o) = pr {
                            let o_active = o.changed
                                || o.input.navigate.is_some()
                                || o.input.post.is_some()
                                || !o.input.history.is_empty();
                            if o_active {
                                active_until = last_pump + std::time::Duration::from_secs(10);
                                if etx.send(Ev::Pumped(o.input, o.redirect, snap(&t))).is_err() {
                                    break;
                                }
                                wake();
                            }
                        }
                    }
                    let c = match crx.recv_timeout(std::time::Duration::from_millis(100)) {
                        Ok(c) => c,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(_) => break,
                    };
                    active_until = std::time::Instant::now() + std::time::Duration::from_secs(10);
                    let ev = match c {
                        Cmd::Relayout { w, h, zoom } => {
                            let _ = t.relayout(w, h, zoom);
                            Ev::Scrolled(snap(&t))
                        }
                        Cmd::Load {
                            url,
                            w,
                            h,
                            post,
                            zoom,
                        } => {
                            let r = match post {
                                Some(p) => t.load_post(p, w, h),
                                None => t.load(&url, w, h),
                            }
                            .map_err(|e| format!("{e:?}"));
                            if r.is_ok() && (zoom - 1.0).abs() > f32::EPSILON {
                                let _ = t.relayout(w, h, zoom);
                            }
                            Ev::Loaded(r, t.downloaded.take(), snap(&t))
                        }
                        Cmd::Frame { w, h } => Ev::Frame(t.frame(w, h).ok(), snap(&t)),
                        Cmd::Click { x, y } => input_ev(t.click_nav(x, y).unwrap_or_default(), &t),
                        Cmd::Hover { x, y } => {
                            Ev::Hover(t.hover(x, y).unwrap_or_default(), snap(&t))
                        }
                        Cmd::Key {
                            key,
                            down,
                            shift,
                            meta,
                        } => input_ev(t.key(&key, down, shift, meta).unwrap_or_default(), &t),
                        Cmd::Text(s) => input_ev(t.text(&s).unwrap_or_default(), &t),
                        Cmd::A11y => Ev::A11y(t.a11y().ok(), snap(&t)),
                        Cmd::Focus { node } => input_ev(t.focus_node(node).unwrap_or_default(), &t),
                        Cmd::SetValue { node, value } => {
                            input_ev(t.set_value(node, &value).unwrap_or_default(), &t)
                        }
                        Cmd::FillLogin(login) => {
                            if t.login_url().is_some() {
                                input_ev(t.fill_login(login).unwrap_or_default(), &t)
                            } else {
                                Ev::FillRefused(snap(&t))
                            }
                        }
                        Cmd::Runs => Ev::Runs(t.runs().ok(), snap(&t)),
                        Cmd::Scroll { dy } => {
                            let _ = t.scroll_by(dy);
                            Ev::Scrolled(snap(&t))
                        }
                        Cmd::ScrollTo { y } => {
                            let _ = t.scroll_to(y);
                            Ev::Scrolled(snap(&t))
                        }
                        Cmd::PollDead => Ev::Dead(t.poll_dead(), snap(&t)),
                        Cmd::Lend => Ev::Lent(t.lend(), snap(&t)),
                        Cmd::GiveBack(lent) => {
                            t.give_back(lent);
                            Ev::GaveBack(snap(&t))
                        }
                    };
                    if etx.send(ev).is_err() {
                        break;
                    }
                    wake();
                }
            })
            .expect("spawn iso-tab worker");
        IsoPane {
            tx,
            rx,
            url: String::new(),
            title: String::new(),
            state: TabState::Empty,
            pid: None,
            last: None,
            pending: 0,
            frame_inflight: false,
            hover_inflight: false,
            hover_next: None,
            dirty: true,
            sync: std::env::var("MANUK_ISO_SYNC").is_ok_and(|v| v == "1"),
            drop_keys: std::env::var("MANUK_ISO_DROP_KEYS").is_ok_and(|v| v == "1"),
            loading: 0,
            interim: None,
            view_h: 0,
            lent: None,
            runs: Vec::new(),
            content_height: 0.0,
            scroll_y: 0.0,
            a11y: None,
            page_seq: 1,
            a11y_gen: 0,
            a11y_seen: 0,
        }
    }

    fn send(&mut self, c: Cmd) -> PaneUpdate {
        self.pending += 1;
        let _ = self.tx.send(c);
        let mut u = PaneUpdate::default();
        if self.sync {
            while self.pending > 0 {
                match self.rx.recv() {
                    Ok(ev) => self.apply(ev, &mut u),
                    Err(_) => break,
                }
            }
        }
        u
    }

    /// Whether a load has been sent and not answered (`title` still belongs to the outgoing page).
    pub fn is_loading(&self) -> bool {
        self.loading > 0
    }

    pub fn is_live(&self) -> bool {
        matches!(self.state, TabState::Live)
    }

    fn apply(&mut self, ev: Ev, u: &mut PaneUpdate) {
        if let Ev::Committed(url, title) = ev {
            // A superseded load's commit must not repaint the address bar.
            if self.loading == 1 {
                u.committed = Some((url, title));
            }
            return;
        }
        if let Ev::Interim(f) = ev {
            // Only the newest load's early paint is shown.
            if self.loading == 1 {
                self.interim = Some((f, 0.0));
                u.changed = true;
            }
            return;
        }
        if !matches!(ev, Ev::Pumped(..)) {
            self.pending = self.pending.saturating_sub(1);
        }
        // Pointer moves: one in flight, the newest position waits; only a changed hover target repaints.
        let ev = match ev {
            Ev::Hover(out, s) => {
                self.hover_inflight = false;
                if let Some((x, y)) = self.hover_next.take() {
                    self.hover_inflight = true;
                    self.pending += 1;
                    let _ = self.tx.send(Cmd::Hover { x, y });
                }
                match out {
                    Some(out) => Ev::Input(out, None, s),
                    None => return,
                }
            }
            ev => ev,
        };
        u.changed = true;
        let s = match ev {
            // What the OUTGOING page asked for must not override the load that is already queued.
            Ev::Pumped(_, _, s) if self.loading > 0 => s,
            Ev::Pumped(out, redirect, s) => {
                if out.navigate.is_some() {
                    u.navigate = out.navigate;
                    u.redirect = redirect;
                    u.unprompted = true;
                }
                if out.post.is_some() {
                    u.post = out.post;
                }
                if self.loading == 0 {
                    u.history.extend(out.history);
                }
                self.page_seq += 1;
                self.dirty = true;
                self.request_runs();
                s
            }
            Ev::Loaded(r, downloaded, s) => {
                self.loading = self.loading.saturating_sub(1);
                // The early paint stays up until the new page's own frame arrives; with none coming, drop it.
                if r.is_err() || downloaded.is_some() {
                    self.interim = None;
                }
                match r {
                    Ok(()) if downloaded.is_some() => u.downloaded = downloaded,
                    Ok(()) => {
                        u.loaded_title = Some(s.title.clone());
                        u.loaded_url = Some(s.url.clone());
                    }
                    Err(e) => u.load_failed = Some(e),
                }
                self.request_runs();
                self.page_seq += 1;
                self.dirty = true;
                s
            }
            Ev::Frame(f, s) => {
                self.frame_inflight = false;
                if self.loading == 0 {
                    self.interim = None;
                }
                if let Some(f) = f {
                    self.scroll_y = f.scroll_y;
                    self.last = Some(f);
                }
                s
            }
            Ev::Input(mut out, login_url, s) => {
                if let (Some(url), Some(login)) = (login_url, out.login.take()) {
                    u.login = Some((url, login));
                }
                self.page_seq += 1;
                if out.navigate.is_some() {
                    u.navigate = out.navigate;
                }
                if out.post.is_some() {
                    u.post = out.post;
                }
                u.history.extend(out.history);
                self.dirty = true;
                self.request_runs();
                s
            }
            Ev::Runs(r, s) => {
                if let Some((runs, h)) = r {
                    self.runs = runs;
                    self.content_height = h;
                    u.runs_changed = true;
                }
                s
            }
            Ev::A11y(tree, s) => {
                self.a11y = tree;
                self.a11y_gen += 1;
                s
            }
            Ev::FillRefused(s) => {
                u.fill_refused = true;
                s
            }
            Ev::Scrolled(s) => {
                self.dirty = true;
                s
            }
            Ev::Committed(..) | Ev::Interim(_) | Ev::Hover(..) => unreachable!("handled above"),
            Ev::Lent(r, s) => {
                self.lent = r;
                s
            }
            Ev::GaveBack(s) => {
                self.page_seq += 1;
                self.dirty = true;
                self.request_runs();
                s
            }
            Ev::Dead(changed, s) => {
                if changed {
                    self.dirty = true;
                }
                s
            }
        };
        self.url = s.url;
        self.title = s.title;
        self.state = s.state;
        self.pid = s.pid;
    }

    /// Ask for the text runs behind the current page (answered after whatever input is queued before it).
    fn request_runs(&mut self) {
        self.pending += 1;
        let _ = self.tx.send(Cmd::Runs);
    }

    pub fn a11y_stale(&self) -> bool {
        self.a11y_seen != self.page_seq && self.is_live() && self.loading == 0
    }

    /// Ask for a fresh accessibility tree if the page may have changed since the last one.
    pub fn request_a11y(&mut self) {
        if self.a11y_seen != self.page_seq && self.is_live() && self.loading == 0 {
            self.a11y_seen = self.page_seq;
            self.pending += 1;
            let _ = self.tx.send(Cmd::A11y);
        }
    }

    /// A screen reader focused the field `node`.
    pub fn focus_node(&mut self, node: u64) -> PaneUpdate {
        self.send(Cmd::Focus { node })
    }

    /// A screen reader set the value of the field `node`.
    pub fn set_value(&mut self, node: u64, value: String) -> PaneUpdate {
        self.send(Cmd::SetValue { node, value })
    }

    /// Type a saved login into the page. The caller holds the human gesture.
    pub fn fill_login(&mut self, login: Login) -> PaneUpdate {
        self.send(Cmd::FillLogin(login))
    }

    /// The URL a saved login may be looked up for (see [`IsoTab::login_url`]); `None` while loading.
    pub fn login_url(&self) -> Option<&str> {
        (self.loading == 0 && self.is_live()).then_some(self.url.as_str())
    }

    /// Apply every reply that has arrived (never blocks).
    pub fn drain(&mut self) -> PaneUpdate {
        let mut u = PaneUpdate::default();
        while let Ok(ev) = self.rx.try_recv() {
            self.apply(ev, &mut u);
        }
        u
    }

    /// The window or the page zoom changed.
    pub fn relayout(&mut self, w: u32, h: u32, zoom: f32) -> PaneUpdate {
        self.dirty = true;
        self.send(Cmd::Relayout { w, h, zoom })
    }

    pub fn load(
        &mut self,
        url: &str,
        w: u32,
        h: u32,
        post: Option<PostForm>,
        zoom: f32,
    ) -> PaneUpdate {
        self.url = url.to_string();
        self.dirty = true;
        self.loading += 1;
        self.runs.clear();
        self.scroll_y = 0.0;
        self.interim = None;
        self.send(Cmd::Load {
            url: url.into(),
            w,
            h,
            post,
            zoom,
        })
    }
    pub fn key(&mut self, key: &str, down: bool, shift: bool, meta: bool) -> PaneUpdate {
        if self.drop_keys {
            return PaneUpdate::default();
        }
        if down {
            let page = self.view_h as f32 * 0.9;
            match key {
                "PageDown" => self.scroll_interim(page),
                "PageUp" => self.scroll_interim(-page),
                "ArrowDown" => self.scroll_interim(48.0),
                "ArrowUp" => self.scroll_interim(-48.0),
                _ => {}
            }
        }
        self.send(Cmd::Key {
            key: key.into(),
            down,
            shift,
            meta,
        })
    }
    pub fn text(&mut self, text: &str) -> PaneUpdate {
        if self.drop_keys {
            return PaneUpdate::default();
        }
        self.send(Cmd::Text(text.into()))
    }
    /// The pointer moved to page-region (x, y). Coalesced: a slow page sees the newest position, not a backlog.
    pub fn hover(&mut self, x: f32, y: f32) -> PaneUpdate {
        // During a load it queues behind it, like a press: the page learns where the pointer rests.
        if matches!(self.state, TabState::Crashed { .. }) {
            return PaneUpdate::default();
        }
        if self.hover_inflight {
            self.hover_next = Some((x, y));
            return PaneUpdate::default();
        }
        self.hover_inflight = true;
        self.send(Cmd::Hover { x, y })
    }
    pub fn click_nav(&mut self, x: f32, y: f32) -> PaneUpdate {
        // A waiting pointer position goes first: the press lands where the pointer last was.
        if let Some((hx, hy)) = self.hover_next.take() {
            self.pending += 1;
            let _ = self.tx.send(Cmd::Hover { x: hx, y: hy });
        }
        self.send(Cmd::Click { x, y })
    }
    /// FL.H2.g: scroll the early paint while the load goes on. The same input is queued for the renderer, so the
    /// page arrives at the position the user reached.
    fn scroll_interim(&mut self, dy: f32) {
        if let Some((f, y)) = self.interim.as_mut() {
            *y = (*y + dy).clamp(0.0, f.h.saturating_sub(self.view_h) as f32);
        }
    }

    pub fn scroll_by(&mut self, dy: f32) -> PaneUpdate {
        self.scroll_interim(dy);
        self.dirty = true;
        self.send(Cmd::Scroll { dy })
    }
    pub fn scroll_to(&mut self, y: f32) -> PaneUpdate {
        self.dirty = true;
        self.send(Cmd::ScrollTo { y })
    }
    /// FL.S1.c.a.a: take the tab's renderer for the in-window agent. Waits for the worker to reach it (bounded by
    /// the renderer's hang deadline); `None` while the tab is loading, crashed, or already lent. The replies that
    /// came in meanwhile are returned for the shell to apply.
    pub fn lend(&mut self) -> (Option<Renderer>, PaneUpdate) {
        let mut u = PaneUpdate::default();
        if self.loading > 0 {
            return (None, u);
        }
        self.pending += 1;
        let _ = self.tx.send(Cmd::Lend);
        loop {
            let Ok(ev) = self.rx.recv() else {
                break;
            };
            let done = matches!(ev, Ev::Lent(..));
            self.apply(ev, &mut u);
            if done {
                break;
            }
        }
        (self.lent.take(), u)
    }

    /// The agent's (or the human's turn with the) renderer is back.
    pub fn give_back(&mut self, lent: Option<(Renderer, String, String)>) -> PaneUpdate {
        self.dirty = true;
        self.send(Cmd::GiveBack(lent))
    }

    pub fn poll_dead(&mut self) {
        // One probe in flight is enough; a busy (hung) worker answers it after its deadline.
        if self.pending == 0 {
            self.send(Cmd::PollDead);
        }
    }
    pub fn pending(&self) -> bool {
        self.pending > 0
    }

    /// The page region as a window canvas: the newest frame the worker delivered (white before the first one).
    /// Asks the worker for a fresh frame when something changed since the last request.
    pub fn paint(&mut self, w: u32, h: u32, top: u32) -> Canvas {
        let ph = h.saturating_sub(top).max(1);
        self.view_h = ph;
        // FL.H2.g: while a load has an early paint up, show that; a frame asked for now would only be answered
        // after the load, at a scroll position older than the input queued behind it.
        if let Some((f, y)) = &self.interim {
            if self.loading > 0 {
                return compose_from(f, *y as u32, w, h, top);
            }
        }
        let size_changed = self.last.as_ref().is_some_and(|f| f.w != w || f.h != ph);
        if (self.dirty || size_changed || self.last.is_none())
            && !self.frame_inflight
            && !matches!(self.state, TabState::Empty)
        {
            self.dirty = false;
            self.frame_inflight = true;
            let mut u = PaneUpdate::default();
            // In sync mode this blocks right here, which is the point of the control.
            self.pending += 1;
            let _ = self.tx.send(Cmd::Frame { w, h: ph });
            if self.sync {
                while self.pending > 0 {
                    match self.rx.recv() {
                        Ok(ev) => self.apply(ev, &mut u),
                        Err(_) => break,
                    }
                }
            }
        }
        if let Some((f, y)) = &self.interim {
            return compose_from(f, *y as u32, w, h, top);
        }
        match &self.last {
            Some(f) => compose(f, w, h, top),
            None => Canvas::new(w, h, manuk_css::Rgba::WHITE),
        }
    }
}

fn arg_after<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

fn state_word(t: &IsoTab) -> &'static str {
    match t.state {
        TabState::Live => "live",
        TabState::Crashed { .. } => "crashed",
        TabState::Empty => "empty",
    }
}

#[cfg(not(unix))]
pub fn cmd_probe(_args: &[String]) -> Result<()> {
    bail!("iso-probe: renderer isolation is unavailable on this platform")
}

/// `manuk iso-probe <urlA> <urlB> --out DIR [--kill-wait-ms N]`
#[cfg(unix)]
pub fn cmd_probe(args: &[String]) -> Result<()> {
    let urls: Vec<&String> = args
        .iter()
        .filter(|a| a.starts_with("http") || a.starts_with("file"))
        .collect();
    let (Some(ua), Some(ub)) = (urls.first(), urls.get(1)) else {
        bail!("iso-probe: want <urlA> <urlB> --out DIR");
    };
    let out = std::path::PathBuf::from(arg_after(args, "--out").unwrap_or("."));
    std::fs::create_dir_all(&out)?;
    let (w, h, top) = (1024u32, 640u32, 80u32);
    // The probe stands for the window, so it obeys the same decision: no renderer is spawned that a tab would not get.
    if !enabled() {
        bail!("iso-probe: tab isolation is off");
    }
    let mut a = new_tab();
    let mut b = new_tab();
    a.load(ua, w, h - top)
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;
    b.load(ub, w, h - top)
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let save = |name: &str, c: &Canvas| c.save_png(out.join(name));
    save("a0.png", &paint(&mut a, w, h, top))?;
    save("b0.png", &paint(&mut b, w, h, top))?;
    println!("a_pid={}", a.pid().unwrap_or(0));
    println!("b_pid={}", b.pid().unwrap_or(0));
    println!("a_state0={} b_state0={}", state_word(&a), state_word(&b));
    // What the OOM killer does: SIGKILL tab A's renderer from outside the shell.
    let pid = a
        .pid()
        .ok_or_else(|| anyhow::anyhow!("tab A has no renderer"))?;
    // SAFETY: plain kill(2) on a child pid we spawned.
    unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    std::thread::sleep(std::time::Duration::from_millis(300));
    // Scroll input on the dead tab is what the user does next; it must not take the shell down.
    let _ = a.scroll_by(120.0);
    let ca = paint(&mut a, w, h, top);
    save("a1.png", &ca)?;
    save("b1.png", &paint(&mut b, w, h, top))?;
    println!("a_state1={} b_state1={}", state_word(&a), state_word(&b));
    let _ = b.scroll_by(60.0);
    println!("b_scroll_ok={}", b.scroll_by(0.0).is_ok());
    // Ctrl+R on the crashed tab: respawn.
    a.reload(w, h - top).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    save("a2.png", &paint(&mut a, w, h, top))?;
    println!(
        "a_state2={} a_pid2={}",
        state_word(&a),
        a.pid().unwrap_or(0)
    );
    // W7.H6.5: a HUNG tab (SIGSTOP: alive, never answers). The shell's next paint of it must come back within the
    // hang deadline with the crash page; tab B keeps painting; reload respawns A.
    let pid = a
        .pid()
        .ok_or_else(|| anyhow::anyhow!("tab A has no renderer after reload"))?;
    // SAFETY: plain kill(2) on a child pid we spawned.
    unsafe { libc::kill(pid as i32, libc::SIGSTOP) };
    let t0 = std::time::Instant::now();
    let _ = a.scroll_by(120.0);
    save("a3.png", &paint(&mut a, w, h, top))?;
    let hang_ms = t0.elapsed().as_millis();
    save("b3.png", &paint(&mut b, w, h, top))?;
    let gone = !std::path::Path::new(&format!("/proc/{pid}")).exists();
    println!(
        "a_state3={} b_state3={} hang_wait_ms={hang_ms} hung_pid_gone={gone}",
        state_word(&a),
        state_word(&b)
    );
    println!("b_scroll_ok3={}", b.scroll_by(60.0).is_ok());
    a.reload(w, h - top).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    save("a4.png", &paint(&mut a, w, h, top))?;
    println!(
        "a_state4={} a_pid4={}",
        state_word(&a),
        a.pid().unwrap_or(0)
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_default_without_a_renderer_binary_stays_in_process() {
        assert!(super::effective(true, false, true));
        assert!(!super::effective(true, false, false));
        assert!(
            super::effective(true, true, false),
            "explicit =1 never falls back"
        );
        assert!(!super::effective(false, false, true));
    }
}

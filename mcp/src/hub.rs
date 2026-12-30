//! W3.5: the action log and stateless page handles. Every tool call is appended to a per-page log
//! `(seq, handle, effect-diff hash, request ids, storage hash)`; a page handle `<id>:<seq>` *is* a
//! log position. A client that dies loses nothing: any client holding the handle can resume,
//! because the server rebuilds the page by replaying the persisted log (and refuses to continue if
//! a replayed step's hash no longer matches what was recorded). No `Mcp-Session-Id` is involved.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{json, Map, Value};

use crate::session::{Output, Session};
use crate::Backend;

thread_local! {
    /// FL.P1.9.b: the span of the last `Session::call` on this thread, for the server's stage stamps.
    static RUN_SPAN: std::cell::Cell<Option<(std::time::Instant, std::time::Instant)>> =
        const { std::cell::Cell::new(None) };
}

pub(crate) fn take_run_span() -> Option<(std::time::Instant, std::time::Instant)> {
    RUN_SPAN.take()
}

/// Calls that do not touch page state and are never logged.
const UNLOGGED: &[&str] = &["screenshot", "storage_state", "webmcp_list"];

/// W5.L1: the observe header is at most this many chars (~50 tokens at 4 chars/token; gate: <= 60).
const NOTES_HEADER_MAX: usize = 200;
const NOTE_VALUE_MAX: usize = 500;

/// FNV-1a 64: stable across builds and platforms (unlike `DefaultHasher`).
/// Test-only mutant (`MANUK_MUTATE=fork-salt-parent`): forks reseed from the parent, as before W4.C3.b.a.
/// Test-only mutant (`MANUK_MUTATE=resume-salt-zero`): resume replays a fork's suffix at salt 0.
fn mutated_resume_salt() -> bool {
    std::env::var("MANUK_MUTATE").is_ok_and(|v| v == "resume-salt-zero")
}
/// Test-only mutant (`MANUK_MUTATE=commit-no-render`): `commit` releases held requests without showing them.
fn mutated_commit_render() -> bool {
    std::env::var("MANUK_MUTATE").is_ok_and(|v| v == "commit-no-render")
}
fn mutated_fork_salt() -> bool {
    std::env::var("MANUK_MUTATE").is_ok_and(|v| v == "fork-salt-parent")
}

pub fn fnv(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub seq: u64,
    pub tool: String,
    /// FL.A5.a.a: the call's args as compact JSON text (~100 B), not a `Map` (a BTreeMap leaf is ~640 B per entry);
    /// replay parses it back with `args()`.
    args: Box<str>,
    pub ok: bool,
    pub diff_hash: u64,
    /// Wire request ids (`manuk_net::take_request_ids`) issued while the call ran; empty for a call
    /// that touched no network.
    pub req: Vec<u64>,
    pub storage_hash: u64,
}

impl Entry {
    fn args(&self) -> Map<String, Value> {
        serde_json::from_str(&self.args).unwrap_or_default()
    }
    fn to_json(&self, page: &str) -> Value {
        json!({"seq": self.seq, "handle": format!("{page}:{}", self.seq), "tool": self.tool,
               "args": self.args(), "ok": self.ok, "diff_hash": format!("{:016x}", self.diff_hash),
               "req": self.req, "storage_hash": format!("{:016x}", self.storage_hash)})
    }
    fn from_json(v: &Value) -> Option<Arc<Entry>> {
        let hex = |k| u64::from_str_radix(v[k].as_str()?, 16).ok();
        Some(Arc::new(Entry {
            seq: v["seq"].as_u64()?,
            tool: v["tool"].as_str()?.to_string(),
            args: serde_json::to_string(v["args"].as_object()?).ok()?.into(),
            ok: v["ok"].as_bool()?,
            diff_hash: hex("diff_hash")?,
            req: v["req"]
                .as_array()?
                .iter()
                .filter_map(Value::as_u64)
                .collect(),
            storage_hash: hex("storage_hash")?,
        }))
    }
}

/// FL.A5.a: the log is shared by `Arc`: every auto-checkpoint (16 are kept) used to deep-clone every entry's args map, so a long
/// session held 16 copies of its own journal (about 20 KB per logged action, the soak's RSS slope).
/// R3.2: a checkpoint is a log position of one page (v1, replay-based). Restoring replays that log
/// prefix into a fresh page, so it is exact but costs one page load; it is not a memory snapshot.
#[derive(Clone)]
struct Ckpt {
    log: Vec<Arc<Entry>>,
    url: String,
    /// The client side of the world at checkpoint time (cookies, web storage, CacheStorage).
    snap: Value,
    /// `CLIENT`: no non-safe request had left this process, so rewinding the client rewinds
    /// everything the page could have changed. `WORLD`: the server had already been written to.
    tag: &'static str,
    /// Position in this process's non-safe request ledger, and the process it is valid in.
    pos: usize,
    pid: u32,
    /// W5.L1: the session's task notes at checkpoint time.
    notes: BTreeMap<String, String>,
}

struct Page<B: Backend> {
    s: Session<B>,
    log: Vec<Arc<Entry>>,
    /// A forked branch: non-safe sends are held, not sent, until `commit`.
    fenced: bool,
    held: Vec<manuk_net::ledger::Held>,
    /// W4.C3.b.a: non-zero on a `fork` branch under `--deterministic`: its entropy stream is derived
    /// from the fork's own page id, so sibling forks diverge and the same fork id re-rolls the same.
    salt: u64,
}

impl<B: Backend> Page<B> {
    fn new(s: Session<B>, log: Vec<Arc<Entry>>) -> Self {
        Page {
            s,
            log,
            fenced: false,
            held: Vec::new(),
            salt: 0,
        }
    }
}

/// A result the agent should be able to undo: no effect, or the act landed on an error page.
fn is_failure(t: &str) -> bool {
    t.contains("NO EFFECT")
        || t.contains("error page")
        || t.contains(crate::session::ERROR_TEXT_MARK)
}

fn held_line(held: &[manuk_net::ledger::Held]) -> String {
    let v: Vec<String> = held.iter().map(|h| h.what.short()).collect();
    format!("held=[{}]", v.join(", "))
}

/// FL.A7: the page-id salt of a hub that persists nothing (see `Hub::new`).
const IN_MEMORY_SALT: u64 = 0x6d61_6e75_6b5f_6964;

pub struct Hub<B: Backend> {
    make: Box<dyn Fn() -> B>,
    dir: Option<PathBuf>,
    pages: HashMap<String, Page<B>>,
    ckpts: HashMap<String, Ckpt>,
    /// W5.L2: labels of the automatic pre-act checkpoints, oldest first (bounded).
    autos: std::collections::VecDeque<String>,
    auto_n: u64,
    /// W5.L1: the agent's per-session task ledger. Hub-level, so navigation, new pages, restore and
    /// fork cannot drop it; it is not part of any page's replay log.
    notes: BTreeMap<String, String>,
    default: Option<String>,
    next: u64,
    salt: u64,
    grants: crate::policy::Grants,
}

fn strip_page(a: &Map<String, Value>) -> Map<String, Value> {
    let mut a = a.clone();
    a.remove("page");
    a
}

impl<B: Backend> Hub<B> {
    /// `dir`: where logs persist (`None` = in-memory only; nothing touches the disk).
    pub fn new(make: impl Fn() -> B + 'static, dir: Option<PathBuf>) -> Self {
        // W3.11: the salt keeps ids from colliding with logs a previous process persisted in `dir`. With
        // nothing persisted there is nothing to collide with, and `--deterministic` wants the same
        // page ids (they appear in every observation) in every process.
        //
        // FL.A7: the same holds without `--deterministic`. Page ids sit in every observation and in every later
        // tool call the model writes, so a per-process random id makes two agents' prompts diverge at the first
        // observation and a prefix-caching model server (provider cache, vLLM, llama.cpp slots) can share nothing
        // beyond the tool list. An in-memory hub therefore always mints ids as a pure function of its call sequence.
        let salt = if dir.is_none() {
            if manuk_js::determinism::enabled() {
                manuk_js::determinism::seed()
            } else {
                IN_MEMORY_SALT
            }
        } else {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0)
                ^ u64::from(std::process::id()) << 40
        };
        if let Some(d) = &dir {
            let _ = std::fs::create_dir_all(d);
        }
        Hub {
            make: Box::new(make),
            dir,
            pages: HashMap::new(),
            ckpts: HashMap::new(),
            autos: Default::default(),
            auto_n: 0,
            notes: BTreeMap::new(),
            default: None,
            next: 0,
            salt,
            grants: Default::default(),
        }
    }

    /// W6.H1: run `f` on the default page's backend (the page a call without `page` acts on). The GUI
    /// shell uses it between calls to release the live page to its human; `None` before any call.
    pub fn with_default_backend<R>(&mut self, f: impl FnOnce(&mut B) -> R) -> Option<R> {
        let id = self.default.clone()?;
        let p = self.pages.get_mut(&id)?;
        Some(f(p.s.backend_mut()))
    }

    /// W6.H1: the default page's backend, read-only (the shell paints the agent's page from it).
    pub fn default_backend(&self) -> Option<&B> {
        Some(self.pages.get(self.default.as_ref()?)?.s.backend())
    }

    /// W3.9: origin sets and confirm kinds applied to every page this hub makes.
    pub fn with_grants(mut self, g: crate::policy::Grants) -> Self {
        // Before any backend is made: Chrome decides at launch whether to intercept requests.
        manuk_net::scope::set(&g.read, &g.write);
        crate::cdp::set_read_origins(&g.read);
        self.grants = g;
        self
    }

    fn new_session(&self) -> Session<B> {
        let mut s = Session::new((self.make)());
        s.set_grants(self.grants.clone());
        s
    }

    fn fresh_id(&mut self) -> String {
        self.next += 1;
        format!(
            "p{:06x}",
            fnv(format!("{}:{}", self.salt, self.next).as_bytes()) & 0xff_ffff
        )
    }

    fn path(&self, id: &str) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join(format!("{id}.jsonl")))
    }

    fn storage_hash(s: &mut Session<B>) -> u64 {
        s.backend_mut()
            .export_storage_state()
            .ok()
            .map(|v| fnv(v.to_string().as_bytes()))
            .unwrap_or(0)
    }

    fn load(&self, id: &str) -> Result<Vec<Arc<Entry>>, String> {
        let p = self.path(id).ok_or_else(|| {
            format!("unknown page {id:?} (no persisted log: set MANUK_ACTLOG_DIR)")
        })?;
        let text = std::fs::read_to_string(&p)
            .map_err(|_| format!("unknown page {id:?}: no log at {}", p.display()))?;
        text.lines()
            .map(|l| {
                serde_json::from_str::<Value>(l)
                    .ok()
                    .and_then(|v| Entry::from_json(&v))
                    .ok_or_else(|| format!("corrupt log line for {id}"))
            })
            .collect()
    }

    /// Run one entry's call and return `(ok, diff hash)`.
    async fn run(
        s: &mut Session<B>,
        tool: &str,
        args: &Map<String, Value>,
    ) -> (Result<Output, String>, u64) {
        let t0 = std::time::Instant::now();
        let r = s.call(tool, args).await.map_err(|e| format!("{e:#}"));
        RUN_SPAN.set(Some((t0, std::time::Instant::now())));
        let h = match &r {
            Ok(Output::Text(t)) => fnv(t.as_bytes()),
            Ok(Output::Image { png, .. }) => fnv(png),
            Err(e) => fnv(e.as_bytes()),
        };
        (r, h)
    }

    /// Rebuild page `id` at position `seq` by replaying its persisted log, verifying every hash.
    async fn resume(&mut self, id: &str, seq: u64) -> Result<(), String> {
        manuk_js::determinism::set_page_salt(0);
        let mut log = self.load(id)?;
        if (log.len() as u64) < seq {
            return Err(format!(
                "page handle {id}:{seq} is ahead of its log (length {})",
                log.len()
            ));
        }
        log.truncate(seq as usize);
        // W4.C3.b.a.a: a fork's log is a recorded prefix (salt 0) plus a suffix rolled on the fork's own
        // stream; `{id}.fork` holds where the prefix ends.
        let fork_at = self
            .path(id)
            .and_then(|p| std::fs::read_to_string(p.with_extension("fork")).ok())
            .and_then(|t| t.trim().parse::<usize>().ok())
            .filter(|_| manuk_js::determinism::enabled() && !mutated_resume_salt());
        let mut s = self.new_session();
        let mut salt = 0;
        for (i, e) in log.iter().enumerate() {
            if Some(i) == fork_at {
                salt = fnv(id.as_bytes()) | 1;
                manuk_js::determinism::set_page_salt(salt);
                manuk_js::determinism::reset();
                let _ = s
                    .backend_mut()
                    .page_eval(&manuk_js::determinism::rekey_js(salt))
                    .await;
            }
            let (_, h) = Self::run(&mut s, &e.tool, &e.args()).await;
            if h != e.diff_hash || Self::storage_hash(&mut s) != e.storage_hash {
                return Err(format!("REPLAY DIVERGED at {id}:{} ({}): the page no longer reproduces what was recorded; start a new page", e.seq, e.tool));
            }
        }
        if fork_at.is_some_and(|n| n >= log.len()) {
            // Nothing after the fork point was replayed: the page still needs its own stream.
            salt = fnv(id.as_bytes()) | 1;
            manuk_js::determinism::set_page_salt(salt);
            manuk_js::determinism::reset();
            let _ = s
                .backend_mut()
                .page_eval(&manuk_js::determinism::rekey_js(salt))
                .await;
        }
        let mut page = Page::new(s, log);
        page.salt = salt;
        page.fenced = false;
        self.pages.insert(id.to_string(), page);
        Ok(())
    }

    fn ckpt_path(&self, id: &str) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join(format!("{id}.ckpt")))
    }

    fn ckpt_get(&mut self, id: &str) -> Result<Ckpt, String> {
        if let Some(c) = self.ckpts.get(id) {
            return Ok(c.clone());
        }
        let p = self.ckpt_path(id).ok_or_else(|| {
            format!("unknown checkpoint {id:?} (no persisted store: set MANUK_ACTLOG_DIR)")
        })?;
        let text = std::fs::read_to_string(&p)
            .map_err(|_| format!("unknown checkpoint {id:?}: no file at {}", p.display()))?;
        let mut lines = text.lines();
        let head: Value = serde_json::from_str(lines.next().unwrap_or(""))
            .map_err(|_| format!("corrupt checkpoint {id}"))?;
        let url = head["url"].as_str().unwrap_or("").to_string();
        let log = lines
            .map(|l| {
                serde_json::from_str::<Value>(l)
                    .ok()
                    .and_then(|v| Entry::from_json(&v))
                    .ok_or_else(|| format!("corrupt checkpoint {id}"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let c = Ckpt {
            log,
            url,
            snap: head["snap"].clone(),
            tag: match head["tag"].as_str() {
                Some("WORLD") => "WORLD",
                Some("UNKNOWN") => "UNKNOWN",
                _ => "CLIENT",
            },
            pos: head["pos"].as_u64().unwrap_or(0) as usize,
            pid: head["pid"].as_u64().unwrap_or(0) as u32,
            notes: head["notes"]
                .as_object()
                .map(|m| {
                    m.iter()
                        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
                        .collect()
                })
                .unwrap_or_default(),
        };
        self.ckpts.insert(id.to_string(), c.clone());
        Ok(c)
    }

    /// `checkpoint`: remember the current position of page `id`.
    fn snap_ckpt(&self, id: &str) -> Ckpt {
        let page = &self.pages[id];
        let pos = manuk_net::ledger::position();
        let c = Ckpt {
            log: page.log.clone(),
            url: page.s.backend().url(),
            snap: manuk_net::partition::snapshot().unwrap_or(Value::Null),
            tag: if !page.s.backend().sees_network() {
                "UNKNOWN"
            } else if pos == 0 {
                "CLIENT"
            } else {
                "WORLD"
            },
            pos,
            pid: std::process::id(),
            notes: self.notes.clone(),
        };
        c
    }

    /// W5.L2: snapshot the page before a state-changing call; returns the label `restore` takes.
    fn auto_checkpoint(&mut self, id: &str) -> String {
        let c = self.snap_ckpt(id);
        self.auto_n += 1;
        let label = format!("auto{}", self.auto_n);
        self.ckpts.insert(label.clone(), c);
        self.autos.push_back(label.clone());
        while self.autos.len() > 16 {
            if let Some(old) = self.autos.pop_front() {
                self.ckpts.remove(&old);
            }
        }
        label
    }

    fn checkpoint(&mut self, id: &str) -> String {
        let c = self.snap_ckpt(id);
        let cid = format!(
            "c{:06x}",
            fnv(format!("{}:{}:{}", self.salt, self.next, self.ckpts.len()).as_bytes()) & 0xff_ffff
        );
        self.next += 1;
        if let Some(p) = self.ckpt_path(&cid) {
            let head = json!({"url": c.url, "tag": c.tag, "pos": c.pos, "pid": c.pid, "snap": c.snap, "notes": c.notes});
            let mut out = format!("{head}\n");
            for e in &c.log {
                out.push_str(&format!("{}\n", e.to_json(id)));
            }
            let _ = std::fs::write(p, out);
        }
        let n = c.log.len();
        let url = c.url.clone();
        let tag = c.tag;
        let note = if tag == "UNKNOWN" {
            "UNKNOWN: this backend's network traffic is not tracked, so whether the server was written to is not known; restore rewinds the client only."
        } else if tag == "CLIENT" {
            "CLIENT: nothing has been sent to a server yet, so restore is a full rollback."
        } else {
            "WORLD: non-safe requests had already reached a server before this point; restore rewinds the client only."
        };
        self.ckpts.insert(cid.clone(), c);
        format!("checkpoint {cid} [{tag}] at {id}:{n} ({url}); restore/fork replays the log into a fresh page, so it costs one page load. {note}\npage: {id}:{n}")
    }

    /// W6.S1.b: what the human approves. Method, origin, path and body size of each held request.
    fn render_held(held: &[manuk_net::ledger::Held]) -> String {
        held.iter()
            .map(|h| {
                let origin = url::Url::parse(&h.what.url)
                    .map(|u| u.origin().ascii_serialization())
                    .unwrap_or_else(|_| h.what.url.clone());
                let path = h.what.short();
                let path = path.split_once(' ').map_or(path.as_str(), |x| x.1);
                let note = if h.replayable {
                    ""
                } else {
                    " (cannot be replayed; will be dropped)"
                };
                format!(
                    "  {} {origin} {path} body={} bytes{note}",
                    h.what.method,
                    h.body.len()
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// `commit`: lift the branch's write-fence and send what it held, once each. Held requests are
    /// shown first; nothing is sent until the call is repeated with `confirm=true`.
    async fn commit(&mut self, id: &str, confirmed: bool) -> String {
        let page = self.pages.get_mut(id).unwrap();
        if !confirmed && !page.held.is_empty() && !mutated_commit_render() {
            return format!(
                "CONFIRM REQUIRED (commit): this branch holds {} request(s) that have NOT been sent:\n{}\nrepeat commit with confirm=true to send them (once each), or discard the page.\npage: {id}:{}",
                page.held.len(),
                Self::render_held(&page.held),
                page.log.len()
            );
        }
        let held = std::mem::take(&mut page.held);
        page.fenced = false;
        let (mut sent, mut dropped) = (Vec::new(), Vec::new());
        for h in held {
            if !h.replayable {
                dropped.push(h.what.short());
                continue;
            }
            let hs: Vec<(&str, &str)> = h
                .headers
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect();
            let url = h.what.url.clone();
            match manuk_net::request_from(&h.what.method, &url, &hs, h.body.clone(), Some(&url))
                .await
            {
                Ok(_) => sent.push(h.what.short()),
                Err(e) => dropped.push(format!("{} ({e})", h.what.short())),
            }
        }
        let n = page.log.len();
        format!(
            "committed: sent {} [{}]; could not send {} [{}]\npage: {id}:{n}",
            sent.len(),
            sent.join(", "),
            dropped.len(),
            dropped.join(", ")
        )
    }

    /// `restore` / `fork`: replay checkpoint `cid` into a brand-new page (verifying every hash) and
    /// return its handle. `restore` also makes that page the default one.
    async fn from_ckpt(&mut self, cid: &str, make_default: bool) -> Result<Output, String> {
        let c = self.ckpt_get(cid)?;
        // What the server has seen since the checkpoint, computed before the replay adds its own.
        let diverged = if c.tag != "UNKNOWN" && c.pid == std::process::id() {
            Some(manuk_net::ledger::sent_since(c.pos))
        } else {
            None
        };
        // Notes are the agent's own memory: keep every current note, add the checkpoint's missing ones.
        for (k, v) in &c.notes {
            self.notes.entry(k.clone()).or_insert_with(|| v.clone());
        }
        let id = self.fresh_id();
        // The replay runs on the recorded stream (salt 0) so it stays verifiable.
        manuk_js::determinism::set_page_salt(0);
        let mut s = self.new_session();
        s.backend_mut().reset_storage();
        for e in &c.log {
            let (_, h) = Self::run(&mut s, &e.tool, &e.args()).await;
            if h != e.diff_hash || Self::storage_hash(&mut s) != e.storage_hash {
                return Err(format!("REPLAY DIVERGED restoring {cid} at step {} ({}): the page no longer reproduces what was recorded", e.seq, e.tool));
            }
        }
        if let Some(p) = self.path(&id) {
            let text: String = c
                .log
                .iter()
                .map(|e| format!("{}\n", e.to_json(&id)))
                .collect();
            let _ = std::fs::write(&p, text);
            if !make_default && manuk_js::determinism::enabled() && !mutated_fork_salt() {
                let _ = std::fs::write(p.with_extension("fork"), c.log.len().to_string());
            }
        }
        // The replay rebuilt the page; the snapshot is the authority for the rest of the partition.
        manuk_net::partition::restore(&c.snap)
            .map_err(|e| format!("partition restore failed: {e}"))?;
        let n = c.log.len();
        let mut page = Page::new(s, c.log);
        page.fenced = !make_default;
        // A fork (not a restore) leaves the recorded stream here and draws its own from now on.
        if !make_default && manuk_js::determinism::enabled() && !mutated_fork_salt() {
            page.salt = fnv(id.as_bytes()) | 1;
            manuk_js::determinism::set_page_salt(page.salt);
            manuk_js::determinism::reset();
            let _ = page
                .s
                .backend_mut()
                .page_eval(&manuk_js::determinism::rekey_js(page.salt))
                .await;
        }
        self.pages.insert(id.clone(), page);
        if make_default {
            self.default = Some(id.clone());
        }
        let world = match diverged {
            Some(d) if d.is_empty() => "server: not diverged (no non-safe request since the checkpoint)".to_string(),
            Some(d) => format!(
                "SERVER-DIVERGED: {} non-safe request(s) since the checkpoint reached the server and were NOT undone: [{}]",
                d.len(),
                d.iter().map(|x| x.short()).collect::<Vec<_>>().join(", ")
            ),
            None if c.tag == "UNKNOWN" => "server: divergence unknown (this backend does not track network requests)".to_string(),
            None => "server: divergence unknown (the checkpoint was taken by another process)".to_string(),
        };
        let fence = if make_default {
            ""
        } else {
            "\nbranch write-fence ON: non-GET/HEAD/OPTIONS sends are held until `commit`"
        };
        Ok(Output::Text(format!(
            "{} {cid} [{}] into a new page ({})\n{world}{fence}\npage: {id}:{n}",
            if make_default { "restored" } else { "forked" },
            c.tag,
            c.url
        )))
    }

    /// `note`: the session ledger. `note(key, value)` sets (empty value deletes); no key lists all.
    fn notes_tool(&mut self, tool: &str, args: &Map<String, Value>) -> Result<Output, String> {
        if args.get("key").is_none() {
            return Ok(Output::Text(if self.notes.is_empty() {
                "no notes".to_string()
            } else {
                self.notes
                    .iter()
                    .map(|(k, v)| format!("{k}: {v}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            }));
        }
        let key = args
            .get("key")
            .and_then(Value::as_str)
            .filter(|k| !k.is_empty() && k.len() <= 40)
            .ok_or("note `key` must be 1-40 chars")?;
        let val = args.get("value").and_then(Value::as_str).unwrap_or("");
        if val.is_empty() {
            self.notes.remove(key);
            return Ok(Output::Text(format!(
                "note {key} cleared ({} left)",
                self.notes.len()
            )));
        }
        let v: String = val.chars().take(NOTE_VALUE_MAX).collect();
        self.notes.insert(key.to_string(), v);
        Ok(Output::Text(format!(
            "noted {key} ({} total)",
            self.notes.len()
        )))
    }

    /// 1-line summary prepended to observe output; none when there are no notes.
    fn notes_header(&self) -> Option<String> {
        if self.notes.is_empty() {
            return None;
        }
        let body = self
            .notes
            .iter()
            .map(|(k, v)| format!("{k}={}", v.replace('\n', " ")))
            .collect::<Vec<_>>()
            .join("; ");
        let mut line = format!("notes({}): {body}", self.notes.len());
        if line.chars().count() > NOTES_HEADER_MAX {
            line = line.chars().take(NOTES_HEADER_MAX - 1).collect::<String>() + "…";
        }
        Some(line)
    }

    /// `args.page`: absent = the default page; `"new"` = a fresh page; `"<id>:<seq>"` = resume/verify.
    pub async fn call(&mut self, tool: &str, args: &Map<String, Value>) -> Result<Output, String> {
        // W7.S1: the one grant choke point, before any action. (`MANUK_GRANT_MUTATE=hub` is the
        // test-only mutant that skips it; mcp/tests/grant_choke.rs must go red under it.)
        if !(manuk_agent::capabilities::grant_mutant("hub")
            || tool == "upload" && crate::policy::consent_mutant("upload"))
        {
            manuk_agent::capabilities::check_tool(tool, args, &self.grants.caps)
                .map_err(|d| format!("refused: {d}"))?;
        }
        if matches!(tool, "restore" | "fork") {
            let cid = args
                .get("checkpoint")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    format!("{tool} needs `checkpoint` (an id returned by `checkpoint`)")
                })?
                .to_string();
            return self.from_ckpt(&cid, tool == "restore").await;
        }
        if tool == "note" {
            return self.notes_tool(tool, args);
        }
        if tool == "webmcp_list" && self.default.is_none() && args.get("page").is_none() {
            // Listing must not launch a browser: no page yet means no tools.
            return Ok(Output::Text("[]".into()));
        }
        let want = args.get("page").and_then(Value::as_str).map(str::to_string);
        let mut lenient: Option<String> = None;
        let id = match want.as_deref() {
            None => match &self.default {
                Some(d) => d.clone(),
                None => {
                    let id = self.fresh_id();
                    self.default = Some(id.clone());
                    id
                }
            },
            Some("new") => self.fresh_id(),
            Some(h) if !h.contains(':') && self.pages.contains_key(h) => {
                // A bare page id from this process: the live page is unambiguous.
                lenient = Some(format!(
                    "note: page handle {h:?} had no seq; used the live page"
                ));
                h.to_string()
            }
            Some(h) => {
                let (id, seq) = h
                    .rsplit_once(':')
                    .and_then(|(i, s)| Some((i, s.parse::<u64>().ok()?)))
                    .ok_or_else(|| format!("bad page handle {h:?}: expected \"<id>:<seq>\" as returned by the last call"))?;
                match self.pages.get(id).map(|p| p.log.len() as u64) {
                    Some(n) if n == seq => {}
                    // The page is live in this process, so the only reader of an old seq is a
                    // client holding an earlier reply: act on the live page and say so, instead
                    // of spending the agent's step on a refusal (W5.G1: STALE handles).
                    Some(n) if n > seq && std::env::var_os("MANUK_STALE_STRICT").is_none() => {
                        lenient = Some(format!(
                            "note: page handle {h} was behind (page is at seq {n}); used the live page"
                        ));
                    }
                    Some(n) => {
                        return Err(format!(
                            "STALE page handle {h}: that page is at seq {n}; use {id}:{n}"
                        ))
                    }
                    None => self.resume(id, seq).await?,
                }
                id.to_string()
            }
        };
        if !self.pages.contains_key(&id) {
            let s = self.new_session();
            self.pages.insert(id.clone(), Page::new(s, Vec::new()));
        }
        if tool == "checkpoint" {
            return Ok(Output::Text(self.checkpoint(&id)));
        }
        if tool == "commit" {
            return Ok(Output::Text(
                self.commit(
                    &id,
                    args.get("confirm")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                )
                .await,
            ));
        }
        let logged = !UNLOGGED.contains(&tool);
        let a = strip_page(args);
        // W5.L2: take the rollback decision away from the acting model.
        let changing = match tool {
            "act" | "fill_form" | "key" | "upload" | "drag" => true,
            "type" => a.get("submit").and_then(Value::as_bool) == Some(true),
            "navigate" => !self.pages[&id].log.is_empty(),
            _ => false,
        };
        let undo = if changing {
            Some(self.auto_checkpoint(&id))
        } else {
            None
        };
        let page = self.pages.get_mut(&id).unwrap();
        manuk_js::determinism::set_page_salt(page.salt);
        // Take-since around the call: ids issued before it belong to someone else.
        let _ = manuk_net::take_request_ids();
        manuk_net::ledger::set_fence(page.fenced);
        let (r, h) = Self::run(&mut page.s, tool, &a).await;
        manuk_net::ledger::set_fence(false);
        page.held.extend(manuk_net::ledger::take_held());
        let held = if page.held.is_empty() {
            None
        } else {
            Some(held_line(&page.held))
        };
        let req = manuk_net::take_request_ids();
        let mut seq = page.log.len() as u64;
        if logged {
            seq += 1;
            let e = Entry {
                seq,
                tool: tool.to_string(),
                args: serde_json::to_string(&a).unwrap_or_default().into(),
                ok: r.is_ok(),
                diff_hash: h,
                req,
                storage_hash: Self::storage_hash(&mut page.s),
            };
            if let Some(p) = self.path(&id) {
                use std::io::Write;
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(p)
                {
                    let _ = writeln!(f, "{}", e.to_json(&id));
                }
            }
            self.pages.get_mut(&id).unwrap().log.push(Arc::new(e));
        }
        let handle = format!("page: {id}:{seq}");
        let handle = match lenient {
            Some(n) => format!("{n}\n{handle}"),
            None => handle,
        };
        let handle = match held {
            Some(h) => format!("{h}\n{handle}"),
            None => handle,
        };
        let header = if tool == "observe" {
            self.notes_header()
        } else {
            None
        };
        let r = match (r, undo) {
            (Ok(Output::Text(t)), Some(l)) if is_failure(&t) => {
                let loop_w = if t.contains("identical act") {
                    "LOOP: this act already failed identically; do not repeat it.\n"
                } else {
                    ""
                };
                Ok(Output::Text(format!("{t}\n{loop_w}undo: restore(\"{l}\")")))
            }
            (Err(e), Some(l)) => Err(format!("{e}\nundo: restore(\"{l}\")")),
            (r, _) => r,
        };
        match r {
            Ok(Output::Text(t)) => Ok(Output::Text(match header {
                Some(h) => format!("{h}\n{t}\n{handle}"),
                None => format!("{t}\n{handle}"),
            })),
            Ok(Output::Image { png, note }) => Ok(Output::Image {
                png,
                note: format!("{note}\n{handle}"),
            }),
            Err(e) => Err(format!("{e}\n{handle}")),
        }
    }
}

//! **USABLE.1.b.a.a.a.a.a.a — a layout pass reuses the flex/grid work of the previous pass for every
//! subtree that did not change.**
//!
//! Measured on apnews.com (29k nodes): one load runs **42** whole-document layouts of ~400 ms, and
//! taffy is ~92% of each (16.1 s of a 65 s load). Between two passes a script has added ~10 nodes or
//! toggled a few classes, so the whole-layout memo in `engine/page` (`LAST_LAYOUT`) can never hit —
//! its key covers the whole DOM. This memo is narrowed to the subtree instead: a flex/grid solve, a
//! flex/grid item measure, or a flex/grid item's final block layout is reused when
//!
//! * its node's whole subtree (DOM shape, attributes but `class`/`style`, text, flat-tree children,
//!   computed styles, counter values) is unchanged since the previous pass, and so is its parent's
//!   own node (sibling lists, the parent's display — `is_flex_or_grid_item`, `<ol>` numbering);
//! * the pass environment (viewport, ICB, fonts, quirks) is unchanged and no vertical writing mode
//!   is in play;
//! * every input the call takes is bit-identical (`cw`, slot sizes, the fractional part of the
//!   origin, the intrinsic-probe flag, the container's own `pct_container_h` / taffy verdicts).
//!
//! A hit is the stored output translated by an INTEGER origin delta, and the **side outputs** the
//! call wrote (static positions, relative offsets, used end margins, grid tracks, percentage
//! container heights, …) are replayed from a journal: every write site pushes its key, and a store
//! captures the final value of each key it saw. Outputs whose coordinates cannot be translated (a
//! transform's absolute matrix, a pre-transform rect, an inline-block's provisional origin) pin the
//! entry to a zero delta.
//!
//! `MANUK_NO_SOLVE_MEMO=1` turns it off (the gate's mutant); `MANUK_SOLVE_MEMO_VERIFY=1` recomputes
//! every hit, compares (0.01 px tolerance), logs `SOLVE MEMO MISMATCH` and uses the fresh answer.

use super::*;
use std::cell::Cell;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

/// Which call a memo entry stands for.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Site {
    Solve,
    Measure,
    Item,
    /// A block-flow child's whole `layout_block` (USABLE.1.b.a.a.a.b.b.a.a.a.a.a.b).
    Block,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct MemoKey {
    pub site: Site,
    pub node: NodeId,
    pub probe: bool,
    pub a: u32,
    pub b: u32,
    pub c: u32,
    pub d: u32,
    pub e: u64,
    pub f: u64,
}

/// A side-output slot a layout call can write. See the module doc.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum SideKey {
    StaticPos(NodeId),
    StaticRl(NodeId),
    StaticUp(NodeId),
    AtomicOrigin(NodeId),
    PreRect(NodeId),
    Matrix(NodeId),
    RelOff(NodeId),
    EndMargin(NodeId),
    Tracks(NodeId),
    PctH(NodeId),
}

#[derive(Clone, Debug)]
enum SideVal {
    Pt(Option<(f32, f32)>),
    Flag(bool),
    Rect(Option<Rect>),
    Mat(Option<[f32; 6]>),
    F(Option<f32>),
    Tracks(Option<GridTracks>),
}

#[derive(Clone, Debug)]
pub(crate) enum MemoVal {
    Solve(BoxContent, f32),
    Measure(f32, f32, Option<f32>),
    Item(LayoutBox, f32, f32, f32),
    Block(LayoutBox, f32, f32, f32),
}

pub(crate) struct Entry {
    val: MemoVal,
    cx: f32,
    cy: f32,
    side: Vec<(SideKey, SideVal)>,
    static_writes: u64,
    /// Holds a side output with absolute coordinates that a translation cannot carry.
    pinned: bool,
}

/// The per-pass view: which subtrees are clean, last pass's entries, and this pass's.
pub(crate) struct MemoPass {
    /// By node index: 0 = not reached, 1 = subtree clean, 2 = subtree dirty.
    subtree: Vec<u8>,
    /// By node index: the node itself (not its subtree) is unchanged.
    local_clean: Vec<bool>,
    /// By node index: the full `NodeId` this slot belonged to (generation check).
    ids: Vec<u64>,
    prev: HashMap<MemoKey, Rc<Entry>>,
    next: RefCell<HashMap<MemoKey, Rc<Entry>>>,
    pub hits: Cell<u64>,
    pub misses: Cell<u64>,
    pub stored: Cell<u64>,
    pub verify_bad: Cell<u64>,
    /// `MANUK_SOLVE_MEMO_WHY=1` only: why each miss missed.
    why: RefCell<HashMap<String, u64>>,
    prev_index: HashMap<(Site, NodeId), Vec<MemoKey>>,
    /// Nodes whose flex/grid content this pass stored or reused as a `Solve` entry.
    solved: RefCell<HashSet<NodeId>>,
}

struct State {
    env: u64,
    /// By node index: (NodeId.0, local fingerprint).
    local: Vec<(u64, u64)>,
    /// By node index: the node's style, [`stripped`].
    styles: Vec<Option<Box<ComputedStyle>>>,
    /// By node index: the `Arc` the stripped copy above was taken from. The incremental restyle hands
    /// the SAME `Arc` back for a node it did not restyle, so `Arc::ptr_eq` answers "unchanged" without
    /// the 100-field comparison (the per-pass cost on a 31.7k-node page). Holding the `Arc` also keeps
    /// its address from being reused, and makes any `Arc::make_mut` writer copy instead of mutating it.
    arcs: Vec<Option<std::sync::Arc<ComputedStyle>>>,
    entries: HashMap<MemoKey, Rc<Entry>>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

#[cfg(test)]
thread_local! {
    /// Unit tests lift the node-count floor so a small fixture exercises the memo.
    pub(crate) static FORCE: Cell<bool> = const { Cell::new(false) };
}

/// Turns the memo on for a small test fixture, from a clean slate; off (and forgotten) on drop, so a
/// failing test cannot leave it on for the next test that runs on the same thread.
#[cfg(test)]
pub(crate) struct ForceMemo;
#[cfg(test)]
impl ForceMemo {
    pub(crate) fn on() -> Self {
        forget_solve_memo();
        FORCE.with(|f| f.set(true));
        ForceMemo
    }
}
#[cfg(test)]
impl Drop for ForceMemo {
    fn drop(&mut self) {
        FORCE.with(|f| f.set(false));
        forget_solve_memo();
    }
}

/// Smallest document the memo runs on: below it a layout is too cheap to be worth fingerprinting.
const MIN_NODES: usize = 1000;
/// Smallest call (µs) whose output is stored for a box-producing site.
const MIN_STORE_US: u128 = 100;
/// Largest block subtree (in boxes) a `Site::Block` entry stores.
const BLOCK_MAX_BOXES: usize = 400;

fn disabled() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var_os("MANUK_NO_SOLVE_MEMO").is_some())
}

fn why_mode() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var_os("MANUK_SOLVE_MEMO_WHY").is_some())
}

/// `MANUK_SOLVE_MEMO_WHY=1`: which nodes changed since the last pass, and how (the diagnosis for a
/// pass that misses more than it should).
fn log_why(dom: &Dom, p: &State, nodes: &[NodeId], local: &[(u64, u64)], local_clean: &[bool]) {
    let mut dirty: Vec<NodeId> = nodes
        .iter()
        .copied()
        .filter(|n| !local_clean[n.index()])
        .collect();
    dirty.sort_by_key(|n| n.0);
    let (mut new, mut fp, mut st) = (0, 0, 0);
    let mut sample = Vec::new();
    for &n in &dirty {
        let i = n.index();
        let known = p.local.get(i).is_some_and(|&(id, _)| id == n.0);
        let kind = if !known {
            new += 1;
            "new"
        } else if p.local[i].1 != local[i].1 {
            fp += 1;
            "dom"
        } else {
            st += 1;
            "style"
        };
        if sample.len() < 12 {
            let depth = std::iter::successors(dom.parent(n), |&x| dom.parent(x)).count();
            sample.push(format!(
                "{}:{}<{}>d{}",
                n.0 & 0xFFFF_FFFF,
                kind,
                dom.tag_name(n).unwrap_or("#"),
                depth
            ));
        }
    }
    tracing::warn!(
        nodes = nodes.len(),
        dirty = dirty.len(),
        new,
        dom_changed = fp,
        style_changed = st,
        sample = ?sample,
        "SOLVE MEMO WHY"
    );
}

fn verify_mode() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var_os("MANUK_SOLVE_MEMO_VERIFY").is_some())
}

/// Forget everything (a test resets between fixtures).
pub fn forget_solve_memo() {
    STATE.with(|s| s.borrow_mut().take());
}

/// Every attached node, shadow trees included, in no particular order.
fn all_nodes(dom: &Dom) -> Vec<NodeId> {
    let mut out = Vec::with_capacity(dom.len());
    let mut stack = vec![dom.root()];
    while let Some(n) = stack.pop() {
        out.push(n);
        stack.extend(dom.children(n));
        if let Some(sr) = dom.shadow_root(n) {
            stack.push(sr);
        }
    }
    out
}

/// Start a pass. `None` when the memo does not run for this document (then nothing is touched, so
/// an interleaved small document — an iframe — does not wipe the big one's entries).
pub(crate) fn begin(
    dom: &Dom,
    styles: &StyleMap,
    fonts: &FontContext,
    viewport_width: f32,
    vertical: bool,
    counters: &HashMap<NodeId, HashMap<String, i32>>,
) -> Option<MemoPass> {
    #[cfg(test)]
    let forced = FORCE.with(|f| f.get());
    #[cfg(not(test))]
    let forced = false;
    if disabled() || (dom.len() < MIN_NODES && !forced) {
        return None;
    }
    if vertical {
        forget_solve_memo();
        return None;
    }
    let env = {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        viewport_width.to_bits().hash(&mut h);
        let (vw, vh) = manuk_css::values::viewport_size();
        (vw.to_bits(), vh.to_bits()).hash(&mut h);
        let (iw, ih) = manuk_css::values::icb_size();
        (iw.to_bits(), ih.to_bits()).hash(&mut h);
        fonts.fingerprint().hash(&mut h);
        dom.quirks().hash(&mut h);
        // The two process-wide switches layout reads (overlay scrollbars, `<noscript>` rendering).
        SCROLLBARS_HIDDEN
            .load(std::sync::atomic::Ordering::Relaxed)
            .hash(&mut h);
        SCRIPTING_ENABLED
            .load(std::sync::atomic::Ordering::Relaxed)
            .hash(&mut h);
        h.finish()
    };
    let t0 = PhaseClock::now();
    let nodes = all_nodes(dom);
    let cap = nodes.iter().map(|n| n.index() + 1).max().unwrap_or(0);
    // The edges layout can follow below a node: its light children, its shadow root, and — for a
    // `<slot>` only, the one place the flat tree leaves the light tree — the nodes assigned to it.
    // Flat (CSR) so the two walks below allocate nothing per node.
    let mut edge_start = vec![0u32; cap + 1];
    let mut edges: Vec<NodeId> = Vec::new();
    {
        // Counting placement by node index (no sort): count, prefix-sum, fill in `nodes` order, so a
        // node's edges keep their document order.
        let mut per: Vec<(usize, NodeId)> = Vec::with_capacity(nodes.len() + 16);
        for &n in &nodes {
            for k in dom.children(n) {
                per.push((n.index(), k));
            }
            if let Some(sr) = dom.shadow_root(n) {
                per.push((n.index(), sr));
            }
            if dom.tag_name(n) == Some("slot") {
                for k in dom.flat_children(n) {
                    per.push((n.index(), k));
                }
            }
        }
        for &(i, _) in &per {
            edge_start[i + 1] += 1;
        }
        for i in 0..cap {
            edge_start[i + 1] += edge_start[i];
        }
        edges.resize(per.len(), NodeId(0));
        let mut fill: Vec<u32> = edge_start[..cap].to_vec();
        for &(i, k) in &per {
            edges[fill[i] as usize] = k;
            fill[i] += 1;
        }
    }
    let kids = |i: usize| &edges[edge_start[i] as usize..edge_start[i + 1] as usize];
    let t_walk = t0.elapsed_ns();
    let mut local = vec![(u64::MAX, 0u64); cap];
    for &n in &nodes {
        local[n.index()] = (n.0, local_fingerprint(dom, n, kids(n.index()), counters));
    }
    let t_fp = t0.elapsed_ns();
    let mut prev_state = STATE.with(|s| s.borrow_mut().take());
    if prev_state.as_ref().is_some_and(|p| p.env != env) {
        prev_state = None;
    }
    // The remembered styles are updated IN PLACE: a node whose style did not change keeps its box
    // and allocates nothing. Rebuilding 29k boxes per pass (and freeing the last 29k) was measured
    // to cost +0.6 GB peak RSS on apnews — heap fragmentation, not live data (the memo itself held
    // ~70 MB).
    let mut kept: Vec<Option<Box<ComputedStyle>>> = prev_state
        .as_mut()
        .map(|p| std::mem::take(&mut p.styles))
        .unwrap_or_default();
    let mut kept_arcs: Vec<Option<std::sync::Arc<ComputedStyle>>> = prev_state
        .as_mut()
        .map(|p| std::mem::take(&mut p.arcs))
        .unwrap_or_default();
    let ptr_fast = std::env::var_os("MANUK_NO_STYLE_PTR_EQ").is_none();
    let had_prev = prev_state.is_some();
    kept_arcs.resize_with(cap.max(kept_arcs.len()), || None);
    kept.resize_with(cap.max(kept.len()), || None);
    let mut style_same = vec![false; cap];
    for &n in &nodes {
        let i = n.index();
        let id_same = prev_state
            .as_ref()
            .is_some_and(|p| p.local.get(i).is_some_and(|&(id, _)| id == n.0));
        match (kept[i].as_deref_mut(), styles.get(&n)) {
            (None, None) => {
                style_same[i] = had_prev && id_same;
                kept_arcs[i] = None;
            }
            (Some(old), Some(new)) => {
                let ptr_same = ptr_fast
                    && id_same
                    && kept_arcs[i]
                        .as_ref()
                        .is_some_and(|a| std::sync::Arc::ptr_eq(a, new));
                if ptr_same || (id_same && same_but_custom(old, new)) {
                    style_same[i] = true;
                } else {
                    *old = stripped(new);
                }
                if !ptr_same {
                    kept_arcs[i] = Some(new.clone());
                }
            }
            (None, Some(new)) => {
                kept[i] = Some(Box::new(stripped(new)));
                kept_arcs[i] = Some(new.clone());
            }
            (Some(_), None) => {
                kept[i] = None;
                kept_arcs[i] = None;
            }
        }
    }
    kept.truncate(cap);
    kept_arcs.truncate(cap);
    let mut local_clean = vec![false; cap];
    let mut deep = 0usize;
    if let Some(p) = &prev_state {
        for &n in &nodes {
            let i = n.index();
            let same_node = p
                .local
                .get(i)
                .is_some_and(|&(id, fp)| id == n.0 && fp == local[i].1);
            local_clean[i] = same_node && {
                deep += 1;
                style_same[i]
            };
        }
        if why_mode() {
            log_why(dom, p, &nodes, &local, &local_clean);
        }
    } else if why_mode() {
        tracing::warn!(
            nodes = nodes.len(),
            "SOLVE MEMO WHY: no previous pass (or the environment changed)"
        );
    }
    let t_cmp = t0.elapsed_ns();
    // Post-order: a subtree is clean when its node and everything layout can reach below it is.
    // 0 = unseen, 3 = on the stack, 1 = clean, 2 = dirty.
    let mut subtree = vec![0u8; cap];
    let mut stack: Vec<(usize, bool)> = vec![(dom.root().index(), false)];
    while let Some((i, expanded)) = stack.pop() {
        if !expanded {
            if subtree[i] != 0 {
                continue;
            }
            subtree[i] = 3;
            stack.push((i, true));
            for k in kids(i) {
                if k.index() < cap && subtree[k.index()] == 0 {
                    stack.push((k.index(), false));
                }
            }
        } else {
            let clean = local_clean[i] && kids(i).iter().all(|k| subtree[k.index()] == 1);
            subtree[i] = if clean { 1 } else { 2 };
        }
    }
    let prev: HashMap<MemoKey, Rc<Entry>> = prev_state.map(|p| p.entries).unwrap_or_default();
    let prev_index = if why_mode() {
        let mut ix: HashMap<(Site, NodeId), Vec<MemoKey>> = HashMap::new();
        for k in prev.keys() {
            ix.entry((k.site, k.node)).or_default().push(*k);
        }
        ix
    } else {
        HashMap::new()
    };
    let t_post = t0.elapsed_ns();
    let ids = local.iter().map(|&(id, _)| id).collect();
    STATE.with(|s| {
        *s.borrow_mut() = Some(State {
            env,
            local,
            styles: kept,
            arcs: kept_arcs,
            entries: HashMap::new(),
        })
    });
    if why_mode() {
        let ms = |ns: u128| ns as f64 / 1e6;
        tracing::warn!(
            walk_ms = ms(t_walk),
            fingerprint_ms = ms(t_fp - t_walk),
            compare_ms = ms(t_cmp - t_fp),
            deep_compares = deep,
            postorder_ms = ms(t_post - t_cmp),
            store_ms = ms(t0.elapsed_ns() - t_post),
            "SOLVE MEMO PREP"
        );
    }
    Some(MemoPass {
        subtree,
        local_clean,
        ids,
        prev,
        next: RefCell::new(HashMap::new()),
        hits: Cell::new(0),
        misses: Cell::new(0),
        stored: Cell::new(0),
        verify_bad: Cell::new(0),
        why: RefCell::new(HashMap::new()),
        prev_index,
        solved: RefCell::new(HashSet::new()),
    })
}

/// End a pass: this pass's entries become the next pass's `prev`.
pub(crate) fn end(dom: &Dom, pass: MemoPass) {
    // **Carry forward what this pass did not touch.** A hit high in the tree skips every call below
    // it, so their entries would otherwise vanish — and the pass after a toggle (an ad slot that
    // flips `display` every other pass, apnews) found nothing to reuse under the toggled ancestor.
    // An entry is still valid for the next pass when its node's subtree was clean in this one.
    let mut next = pass.next.take();
    for (k, e) in &pass.prev {
        if !next.contains_key(k) && pass.reusable(dom, k.node) {
            next.insert(*k, e.clone());
        }
    }
    if why_mode() {
        let mut v: Vec<_> = pass
            .why
            .borrow()
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect();
        v.sort_by(|a, b| b.1.cmp(&a.1));
        let mut size: HashMap<Site, (usize, usize, usize)> = HashMap::new();
        for (k, e) in next.iter() {
            let s = size.entry(k.site).or_default();
            s.0 += 1;
            s.1 += boxes_in(&e.val);
            s.2 += e.side.len();
        }
        tracing::warn!(
            hits = pass.hits.get(),
            misses = pass.misses.get(),
            side_item_bytes = std::mem::size_of::<(SideKey, SideVal)>(),
            stored = ?size,
            reasons = ?v,
            "SOLVE MEMO MISSES"
        );
    }
    if why_mode() {
        fn bytes(b: &LayoutBox) -> usize {
            std::mem::size_of::<LayoutBox>()
                + match &b.content {
                    BoxContent::Block(k) => k.iter().map(bytes).sum::<usize>(),
                    BoxContent::Inline(f) => f
                        .iter()
                        .map(|f| std::mem::size_of::<TextFragment>() + f.text.capacity())
                        .sum::<usize>(),
                }
        }
        let entry_bytes: usize = next
            .values()
            .map(|e| match &e.val {
                MemoVal::Solve(BoxContent::Block(k), _) => k.iter().map(bytes).sum::<usize>(),
                MemoVal::Solve(BoxContent::Inline(f), _) => {
                    f.len() * std::mem::size_of::<TextFragment>()
                }
                MemoVal::Item(b, ..) | MemoVal::Block(b, ..) => bytes(b),
                MemoVal::Measure(..) => 0,
            })
            .sum();
        let style_bytes = STATE.with(|s| {
            s.borrow().as_ref().map_or(0, |st| {
                st.styles.iter().flatten().count() * std::mem::size_of::<ComputedStyle>()
            })
        });
        tracing::warn!(
            entries = next.len(),
            entry_mb = entry_bytes / 1_000_000,
            style_mb = style_bytes / 1_000_000,
            "SOLVE MEMO SIZE"
        );
    }
    STATE.with(|s| {
        if let Some(st) = s.borrow_mut().as_mut() {
            st.entries = next;
        }
    });
}

/// A multiply-rotate hasher (the rustc `FxHasher` recipe) for the per-node fingerprints: they live one
/// process and are only compared with each other, and SipHash over 31.7k nodes cost ~5 ms a pass.
#[derive(Default)]
struct FxLite(u64);

impl std::hash::Hasher for FxLite {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for c in bytes.chunks(8) {
            let mut b = [0u8; 8];
            b[..c.len()].copy_from_slice(c);
            self.write_u64(u64::from_le_bytes(b) ^ ((c.len() as u64) << 56));
        }
    }
    fn write_u8(&mut self, i: u8) {
        self.write_u64(i as u64);
    }
    fn write_u32(&mut self, i: u32) {
        self.write_u64(i as u64);
    }
    fn write_usize(&mut self, i: usize) {
        self.write_u64(i as u64);
    }
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

fn local_fingerprint(
    dom: &Dom,
    n: NodeId,
    edges: &[NodeId],
    counters: &HashMap<NodeId, HashMap<String, i32>>,
) -> u64 {
    let mut h = FxLite::default();
    n.hash(&mut h);
    dom.parent(n).hash(&mut h);
    // Children, shadow root and slot assignment, in order.
    edges.hash(&mut h);
    match dom.data(n) {
        NodeData::Element(e) => {
            e.name.hash(&mut h);
            e.namespace.hash(&mut h);
            // `class` / `style` act through the cascade, whose output is compared separately.
            for a in e
                .attrs
                .iter()
                .filter(|a| a.name != "class" && a.name != "style")
            {
                a.name.hash(&mut h);
                a.value.hash(&mut h);
            }
        }
        NodeData::Text(t) => t.hash(&mut h),
        other => std::mem::discriminant(other).hash(&mut h),
    }
    if let Some(c) = counters.get(&n) {
        let mut v: Vec<_> = c.iter().collect();
        v.sort();
        v.hash(&mut h);
    }
    h.finish()
}

impl MemoPass {
    fn known(&self, n: NodeId) -> bool {
        self.ids.get(n.index()) == Some(&n.0)
    }

    /// `n`'s whole subtree and its parent's own node are unchanged since the last pass.
    pub(crate) fn reusable(&self, dom: &Dom, n: NodeId) -> bool {
        if !self.known(n) || self.subtree.get(n.index()) != Some(&1) {
            return false;
        }
        match dom.parent(n) {
            Some(p) => self.known(p) && self.local_clean[p.index()],
            None => true,
        }
    }
}

/// `(dx, dy)` an entry stored at `(ox, oy)` must move to land at `(cx, cy)`, if it can: the
/// fractional parts must match (the key carries them) so the delta is a whole number of px.
fn delta(e: &Entry, cx: f32, cy: f32) -> Option<(f32, f32)> {
    let (dx, dy) = (cx - e.cx, cy - e.cy);
    if e.pinned && (dx != 0.0 || dy != 0.0) {
        return None;
    }
    Some((dx, dy))
}

fn translate_val(v: &MemoVal, dx: f32, dy: f32) -> MemoVal {
    let mut v = v.clone();
    if dx != 0.0 || dy != 0.0 {
        match &mut v {
            MemoVal::Solve(BoxContent::Block(kids), _) => {
                for k in kids {
                    k.translate(dx, dy);
                }
            }
            MemoVal::Solve(BoxContent::Inline(frags), _) => {
                for f in frags {
                    f.x += dx;
                    f.line_top += dy;
                    f.baseline += dy;
                }
            }
            MemoVal::Measure(..) => {}
            MemoVal::Item(b, _, _, flow_bottom) | MemoVal::Block(b, _, _, flow_bottom) => {
                b.translate(dx, dy);
                *flow_bottom += dy;
            }
        }
    }
    v
}

impl<'a> Ctx<'a> {
    /// Note a side-output write (see the module doc). Free when the memo is off.
    #[inline]
    pub(crate) fn journal(&self, k: SideKey) {
        if self.memo.is_some() {
            self.side_journal.borrow_mut().push(k);
        }
    }

    fn side_value(&self, k: SideKey) -> SideVal {
        match k {
            SideKey::StaticPos(n) => SideVal::Pt(self.static_pos.borrow().get(&n).copied()),
            SideKey::StaticRl(n) => SideVal::Flag(self.static_pos_rl.borrow().contains(&n)),
            SideKey::StaticUp(n) => SideVal::Flag(self.static_pos_up.borrow().contains(&n)),
            SideKey::AtomicOrigin(n) => {
                SideVal::Pt(self.atomic_static_origin.borrow().get(&n).copied())
            }
            SideKey::PreRect(n) => SideVal::Rect(self.pre_transform_rect.borrow().get(&n).copied()),
            SideKey::Matrix(n) => SideVal::Mat(self.transform_matrix.borrow().get(&n).copied()),
            SideKey::RelOff(n) => SideVal::Pt(self.relative_offsets.borrow().get(&n).copied()),
            SideKey::EndMargin(n) => SideVal::F(self.used_end_margins.borrow().get(&n).copied()),
            SideKey::Tracks(n) => SideVal::Tracks(self.grid_tracks.borrow().get(&n).cloned()),
            SideKey::PctH(n) => SideVal::F(self.pct_container_h.borrow().get(&n).copied()),
        }
    }

    fn apply_side(&self, k: SideKey, v: &SideVal, dx: f32, dy: f32) {
        fn put<V>(m: &RefCell<HashMap<NodeId, V>>, n: NodeId, v: Option<V>) {
            match v {
                Some(v) => {
                    m.borrow_mut().insert(n, v);
                }
                None => {
                    m.borrow_mut().remove(&n);
                }
            }
        }
        fn flag(m: &RefCell<HashSet<NodeId>>, n: NodeId, on: bool) {
            if on {
                m.borrow_mut().insert(n);
            } else {
                m.borrow_mut().remove(&n);
            }
        }
        match (k, v) {
            (SideKey::StaticPos(n), SideVal::Pt(p)) => {
                put(&self.static_pos, n, p.map(|(x, y)| (x + dx, y + dy)))
            }
            (SideKey::StaticRl(n), SideVal::Flag(f)) => flag(&self.static_pos_rl, n, *f),
            (SideKey::StaticUp(n), SideVal::Flag(f)) => flag(&self.static_pos_up, n, *f),
            (SideKey::AtomicOrigin(n), SideVal::Pt(p)) => put(&self.atomic_static_origin, n, *p),
            (SideKey::PreRect(n), SideVal::Rect(r)) => put(&self.pre_transform_rect, n, *r),
            (SideKey::Matrix(n), SideVal::Mat(m)) => put(&self.transform_matrix, n, *m),
            (SideKey::RelOff(n), SideVal::Pt(p)) => put(&self.relative_offsets, n, *p),
            (SideKey::EndMargin(n), SideVal::F(f)) => put(&self.used_end_margins, n, *f),
            (SideKey::Tracks(n), SideVal::Tracks(t)) => put(&self.grid_tracks, n, t.clone()),
            (SideKey::PctH(n), SideVal::F(f)) => put(&self.pct_container_h, n, *f),
            _ => unreachable!("side key/value kinds always match"),
        }
        self.side_journal.borrow_mut().push(k);
    }

    /// Run `compute` through the memo: reuse last pass's answer for `key` when `node`'s subtree is
    /// unchanged, otherwise compute (journaling its side outputs) and store it for the next pass.
    pub(crate) fn memoized(
        &self,
        key: MemoKey,
        cx: f32,
        cy: f32,
        compute: impl FnOnce() -> MemoVal,
    ) -> MemoVal {
        self.memoized_tainted(key, cx, cy, &Cell::new(false), compute)
    }

    /// [`Self::memoized`] where `compute` may set `taint` to say its answer must not be stored (a
    /// block-flow child that placed a float into its parent's context depends on that context).
    pub(crate) fn memoized_tainted(
        &self,
        key: MemoKey,
        cx: f32,
        cy: f32,
        taint: &Cell<bool>,
        compute: impl FnOnce() -> MemoVal,
    ) -> MemoVal {
        let Some(m) = self.memo.as_ref() else {
            return compute();
        };
        let hit = m
            .reusable(self.dom, key.node)
            .then(|| m.prev.get(&key).cloned())
            .flatten()
            .and_then(|e| delta(&e, cx, cy).map(|d| (e, d)));
        if let Some((e, (dx, dy))) = hit {
            if verify_mode() {
                let (fresh, entry) = self.compute_and_capture(cx, cy, compute);
                if let Some(why) =
                    mismatch(&translate_val(&e.val, dx, dy), &fresh, &e, &entry, dx, dy)
                {
                    m.verify_bad.set(m.verify_bad.get() + 1);
                    tracing::warn!(site = ?key.site, node = key.node.0, dx, dy, why, "SOLVE MEMO MISMATCH");
                } else {
                    m.hits.set(m.hits.get() + 1);
                }
                m.next.borrow_mut().insert(key, Rc::new(entry));
                return fresh;
            }
            for (k, v) in &e.side {
                self.apply_side(*k, v, dx, dy);
            }
            self.static_pos_writes
                .set(self.static_pos_writes.get() + e.static_writes);
            m.hits.set(m.hits.get() + 1);
            if key.site == Site::Solve {
                m.solved.borrow_mut().insert(key.node);
            }
            let out = translate_val(&e.val, dx, dy);
            m.next.borrow_mut().insert(key, e);
            return out;
        }
        m.misses.set(m.misses.get() + 1);
        if why_mode() {
            let reason = if !m.reusable(self.dom, key.node) {
                if m.known(key.node) && m.subtree.get(key.node.index()) == Some(&1) {
                    "parent-dirty".to_string()
                } else {
                    "dirty".to_string()
                }
            } else if let Some(e) = m.prev.get(&key) {
                let _ = e;
                "pinned".to_string()
            } else {
                match m.prev_index.get(&(key.site, key.node)) {
                    None => "no-entry".to_string(),
                    Some(ks) => {
                        let k0 = ks[0];
                        let mut f = Vec::new();
                        if k0.probe != key.probe {
                            f.push("probe");
                        }
                        if k0.a != key.a {
                            f.push("a");
                        }
                        if k0.b != key.b {
                            f.push("b");
                        }
                        if k0.c != key.c {
                            f.push("c");
                        }
                        if k0.d != key.d {
                            f.push("d");
                        }
                        if k0.e != key.e {
                            f.push("e");
                        }
                        format!("key[{}]", f.join(","))
                    }
                }
            };
            *m.why
                .borrow_mut()
                .entry(format!("{:?}:{reason}", key.site))
                .or_default() += 1;
        }
        let t = PhaseClock::now();
        let (j0, w0) = (
            self.side_journal.borrow().len(),
            self.static_pos_writes.get(),
        );
        let out = compute();
        let worth = match &out {
            MemoVal::Measure(..) => true,
            // A flex/grid item that is itself a container stored its content as a `Solve` entry a
            // moment ago; an `Item` entry would be a second copy of the same subtree (measured: the
            // two together were most of the memo's +0.5 GB on apnews). On the next pass the item's
            // own `layout_block` re-runs — cheap — and its content comes from the `Solve` hit.
            MemoVal::Item(..) if m.solved.borrow().contains(&key.node) => false,
            _ if taint.get() => false,
            // A block child's entry is a copy of its whole subtree's boxes, and so is every
            // enclosing block's: only small subtrees are kept, which bounds the copies by the
            // nesting depth inside the cap rather than by the document's depth.
            MemoVal::Block(..) => {
                t.elapsed_ns() >= MIN_STORE_US * 1000 && boxes_in(&out) <= BLOCK_MAX_BOXES
            }
            _ => t.elapsed_ns() >= MIN_STORE_US * 1000,
        };
        if let MemoVal::Solve(..) = out {
            m.solved.borrow_mut().insert(key.node);
        }
        // The entry (a clone of the output) is made only when it is kept: cloning every call's output
        // to throw most of them away was measured as part of the memo's memory cost.
        if worth {
            m.stored.set(m.stored.get() + 1);
            let entry = self.capture(j0, w0, cx, cy, &out);
            m.next.borrow_mut().insert(key, Rc::new(entry));
        }
        out
    }

    /// Run `compute` and snapshot the entry it would make: its value, and the final value of every
    /// side output it wrote (the journal from `j0` on).
    fn compute_and_capture(
        &self,
        cx: f32,
        cy: f32,
        compute: impl FnOnce() -> MemoVal,
    ) -> (MemoVal, Entry) {
        let (j0, w0) = (
            self.side_journal.borrow().len(),
            self.static_pos_writes.get(),
        );
        let out = compute();
        let entry = self.capture(j0, w0, cx, cy, &out);
        (out, entry)
    }

    fn capture(&self, j0: usize, w0: u64, cx: f32, cy: f32, out: &MemoVal) -> Entry {
        let mut seen = HashSet::new();
        let keys: Vec<SideKey> = self.side_journal.borrow()[j0..]
            .iter()
            .copied()
            .filter(|k| seen.insert(*k))
            .collect();
        let side: Vec<(SideKey, SideVal)> =
            keys.into_iter().map(|k| (k, self.side_value(k))).collect();
        let pinned = side
            .iter()
            .any(|(_, v)| matches!(v, SideVal::Rect(Some(_)) | SideVal::Mat(Some(_))))
            || side
                .iter()
                .any(|(k, v)| matches!((k, v), (SideKey::AtomicOrigin(_), SideVal::Pt(Some(_)))));
        Entry {
            val: out.clone(),
            cx,
            cy,
            side,
            static_writes: self.static_pos_writes.get() - w0,
            pinned,
        }
    }
}

/// `None` when `a` (the translated memo answer) and `b` (a fresh compute) agree to 0.01 px, and the
/// side outputs do too; otherwise a short reason.
fn mismatch(a: &MemoVal, b: &MemoVal, ea: &Entry, eb: &Entry, dx: f32, dy: f32) -> Option<String> {
    if let Some(w) = close(&format!("{a:?}"), &format!("{b:?}")) {
        return Some(format!("value: {w}"));
    }
    let sa: HashMap<_, _> = ea.side.iter().map(|(k, v)| (*k, v.clone())).collect();
    let sb: HashMap<_, _> = eb.side.iter().map(|(k, v)| (*k, v.clone())).collect();
    if sa.len() != sb.len() {
        return Some(format!("side count {} vs {}", sa.len(), sb.len()));
    }
    for (k, va) in &sa {
        let Some(vb) = sb.get(k) else {
            return Some(format!("side {k:?} missing"));
        };
        let va = match (k, va) {
            (SideKey::StaticPos(_), SideVal::Pt(p)) => {
                SideVal::Pt(p.map(|(x, y)| (x + dx, y + dy)))
            }
            _ => va.clone(),
        };
        if let Some(w) = close(&format!("{va:?}"), &format!("{vb:?}")) {
            return Some(format!("side {k:?}: {w}"));
        }
    }
    // Only zero vs non-zero is ever read (`static_pos_writes` guards are `!=` checks around a call);
    // the count itself depends on which per-pass caches were warm.
    if (ea.static_writes > 0) != (eb.static_writes > 0) {
        return Some(format!(
            "static writes {} vs {}",
            ea.static_writes, eb.static_writes
        ));
    }
    None
}

/// Token-wise comparison of two `Debug` renderings: numbers within 0.01, everything else equal.
fn close(a: &str, b: &str) -> Option<String> {
    if a == b {
        return None;
    }
    fn toks(s: &str) -> Vec<&str> {
        let mut out = Vec::new();
        let mut start = 0;
        let mut num = None;
        for (i, ch) in s.char_indices() {
            let is_num = ch.is_ascii_digit() || ch == '.' || ch == '-' || ch == 'e';
            if num != Some(is_num) {
                if i > start {
                    out.push(&s[start..i]);
                }
                start = i;
                num = Some(is_num);
            }
        }
        out.push(&s[start..]);
        out
    }
    let (ta, tb) = (toks(a), toks(b));
    if ta.len() != tb.len() {
        return Some(format!("shape {} vs {} tokens", ta.len(), tb.len()));
    }
    for (x, y) in ta.iter().zip(&tb) {
        if x == y {
            continue;
        }
        match (x.parse::<f64>(), y.parse::<f64>()) {
            (Ok(p), Ok(q)) if (p - q).abs() <= 0.01 => {}
            _ => return Some(format!("{x} vs {y}")),
        }
    }
    None
}

/// Whether a pass over `dom` runs the memo (before the counters it needs are computed).
pub(crate) fn active_for(dom: &Dom) -> bool {
    #[cfg(test)]
    let forced = FORCE.with(|f| f.get());
    #[cfg(not(test))]
    let forced = false;
    !disabled() && (dom.len() >= MIN_NODES || forced)
}

/// How many `LayoutBox`es a stored value holds (the memo's memory, for `MANUK_SOLVE_MEMO_WHY`).
fn boxes_in(v: &MemoVal) -> usize {
    fn count(b: &LayoutBox) -> usize {
        1 + match &b.content {
            BoxContent::Block(k) => k.iter().map(count).sum::<usize>(),
            BoxContent::Inline(_) => 0,
        }
    }
    match v {
        MemoVal::Solve(BoxContent::Block(k), _) => k.iter().map(count).sum::<usize>(),
        MemoVal::Solve(BoxContent::Inline(_), _) | MemoVal::Measure(..) => 0,
        MemoVal::Item(b, ..) | MemoVal::Block(b, ..) => count(b),
    }
}

/// **What the memo remembers of a style: everything but `custom_properties`.**
///
/// Measured on apnews (USABLE.1.b.a.a.a.a.a.a): keeping the previous pass's `StyleMap` alive cost
/// **+0.5 GB** peak RSS, nearly all of it the per-node `custom_properties` vector (hundreds of CSS
/// variables, copied onto every element). Layout never reads them — every `var()` is already
/// substituted into the typed fields — so two styles that differ only there lay out the same.
/// An exhaustive struct literal on purpose: a new `ComputedStyle` field is a compile error here,
/// not a property the memo silently stops comparing.
pub(crate) fn stripped(s: &ComputedStyle) -> ComputedStyle {
    ComputedStyle {
        display: s.display.clone(),
        color: s.color.clone(),
        color_css: s.color_css.clone(),
        background_color: s.background_color.clone(),
        background_images: s.background_images.clone(),
        background_size: s.background_size.clone(),
        background_position: s.background_position.clone(),
        object_fit: s.object_fit.clone(),
        object_position: s.object_position.clone(),
        aspect_ratio: s.aspect_ratio.clone(),
        width_is_natural: s.width_is_natural.clone(),
        natural_width: s.natural_width.clone(),
        height_is_natural: s.height_is_natural.clone(),
        background_repeat: s.background_repeat.clone(),
        text_decoration: s.text_decoration.clone(),
        list_style_type: s.list_style_type.clone(),
        list_style_inside: s.list_style_inside.clone(),
        content: s.content.clone(),
        content_alt: s.content_alt.clone(),
        counter_reset: s.counter_reset.clone(),
        counter_increment: s.counter_increment.clone(),
        counter_set: s.counter_set.clone(),
        before: s.before.as_deref().map(|p| Box::new(stripped(p))),
        after: s.after.as_deref().map(|p| Box::new(stripped(p))),
        first_letter: s.first_letter.as_deref().map(|p| Box::new(stripped(p))),
        outline_width: s.outline_width.clone(),
        outline_color: s.outline_color.clone(),
        font_size: s.font_size.clone(),
        font_weight: s.font_weight.clone(),
        font_family: s.font_family.clone(),
        italic: s.italic.clone(),
        line_height: s.line_height.clone(),
        text_align: s.text_align.clone(),
        text_indent: s.text_indent.clone(),
        white_space: s.white_space.clone(),
        text_overflow: s.text_overflow.clone(),
        line_clamp: s.line_clamp.clone(),
        legacy_webkit_box: s.legacy_webkit_box.clone(),
        list_item: s.list_item.clone(),
        scroll_snap_type: s.scroll_snap_type.clone(),
        scroll_snap_align: s.scroll_snap_align.clone(),
        text_transform: s.text_transform.clone(),
        overflow_wrap: s.overflow_wrap.clone(),
        word_break: s.word_break.clone(),
        line_break: s.line_break.clone(),
        direction: s.direction.clone(),
        writing_mode: s.writing_mode.clone(),
        letter_spacing: s.letter_spacing.clone(),
        word_spacing: s.word_spacing.clone(),
        tab_size: s.tab_size.clone(),
        transform_origin: s.transform_origin.clone(),
        margin: s.margin.clone(),
        padding: s.padding.clone(),
        border_width: s.border_width.clone(),
        border_color: s.border_color.clone(),
        border_style: s.border_style.clone(),
        border_radius: s.border_radius.clone(),
        border_radius_pct: s.border_radius_pct.clone(),
        visibility: s.visibility.clone(),
        pointer_events: s.pointer_events.clone(),
        cursor_pointer: s.cursor_pointer.clone(),
        user_select: s.user_select.clone(),
        color_scheme: s.color_scheme.clone(),
        scrollbar_width: s.scrollbar_width.clone(),
        scrollbar_color: s.scrollbar_color.clone(),
        scrollbar_gutter: s.scrollbar_gutter.clone(),
        field_sizing_content: s.field_sizing_content.clone(),
        appearance: s.appearance.clone(),
        display_in_flow: s.display_in_flow.clone(),
        order: s.order.clone(),
        line_height_normal: s.line_height_normal.clone(),
        line_height_num: s.line_height_num.clone(),
        mask_image: s.mask_image.clone(),
        mask_image_var: s.mask_image_var.clone(),
        opacity: s.opacity.clone(),
        has_animation: s.has_animation.clone(),
        box_shadows: s.box_shadows.clone(),
        text_shadow: s.text_shadow.clone(),
        filter: s.filter.clone(),
        clip_path: s.clip_path.clone(),
        clip_rect_empty: s.clip_rect_empty.clone(),
        mix_blend_mode: s.mix_blend_mode.clone(),
        backdrop_filter: s.backdrop_filter.clone(),
        width: s.width.clone(),
        width_keyword: s.width_keyword.clone(),
        width_stretch: s.width_stretch.clone(),
        height: s.height.clone(),
        height_intrinsic: s.height_intrinsic.clone(),
        height_stretch: s.height_stretch.clone(),
        min_width: s.min_width.clone(),
        max_width: s.max_width.clone(),
        min_height: s.min_height.clone(),
        max_height: s.max_height.clone(),
        min_width_keyword: s.min_width_keyword.clone(),
        max_width_keyword: s.max_width_keyword.clone(),
        min_height_keyword: s.min_height_keyword.clone(),
        max_height_keyword: s.max_height_keyword.clone(),
        min_height_stretch: s.min_height_stretch.clone(),
        max_height_stretch: s.max_height_stretch.clone(),
        min_width_stretch: s.min_width_stretch.clone(),
        max_width_stretch: s.max_width_stretch.clone(),
        float: s.float.clone(),
        clear: s.clear.clone(),
        position: s.position.clone(),
        inset: s.inset.clone(),
        z_index: s.z_index.clone(),
        overflow: s.overflow.clone(),
        overflow_x: s.overflow_x.clone(),
        overflow_y: s.overflow_y.clone(),
        table_layout: s.table_layout.clone(),
        border_spacing: s.border_spacing.clone(),
        border_spacing_v: s.border_spacing_v.clone(),
        border_collapse: s.border_collapse.clone(),
        box_sizing: s.box_sizing.clone(),
        justify_content: s.justify_content.clone(),
        align_content: s.align_content.clone(),
        align_items: s.align_items.clone(),
        justify_items: s.justify_items.clone(),
        flex_direction: s.flex_direction.clone(),
        flex_wrap: s.flex_wrap.clone(),
        row_gap: s.row_gap.clone(),
        column_gap: s.column_gap.clone(),
        column_gap_normal: s.column_gap_normal.clone(),
        column_count: s.column_count.clone(),
        column_width: s.column_width.clone(),
        flex_grow: s.flex_grow.clone(),
        flex_shrink: s.flex_shrink.clone(),
        flex_basis: s.flex_basis.clone(),
        align_self: s.align_self.clone(),
        justify_self: s.justify_self.clone(),
        align_self_logical: s.align_self_logical.clone(),
        justify_self_logical: s.justify_self_logical.clone(),
        transform: s.transform.clone(),
        translate: s.translate.clone(),
        rotate: s.rotate.clone(),
        scale: s.scale.clone(),
        vertical_align: s.vertical_align.clone(),
        grid_template_columns: s.grid_template_columns.clone(),
        grid_template_rows: s.grid_template_rows.clone(),
        grid_template_columns_line_names: s.grid_template_columns_line_names.clone(),
        grid_template_rows_line_names: s.grid_template_rows_line_names.clone(),
        grid_auto_rows: s.grid_auto_rows.clone(),
        grid_auto_columns: s.grid_auto_columns.clone(),
        establishes_containing_block: s.establishes_containing_block.clone(),
        isolates_stacking: s.isolates_stacking.clone(),
        grid_auto_flow: s.grid_auto_flow.clone(),
        grid_column: s.grid_column.clone(),
        grid_column_idents: s.grid_column_idents.clone(),
        grid_row_idents: s.grid_row_idents.clone(),
        grid_row: s.grid_row.clone(),
        grid_template_areas: s.grid_template_areas.clone(),
        grid_area: s.grid_area.clone(),
        custom_properties: manuk_css::CustomProps::from(Vec::new()),
    }
}

/// `a == b` but for `custom_properties` (see [`stripped`]) — allocation-free, so the per-pass
/// comparison of every node's style does not churn the heap. Exhaustive destructuring on purpose:
/// a new `ComputedStyle` field is a compile error here.
pub(crate) fn same_but_custom(a: &ComputedStyle, b: &ComputedStyle) -> bool {
    let ComputedStyle {
        display: a_display,
        color: a_color,
        color_css: a_color_css,
        background_color: a_background_color,
        background_images: a_background_images,
        background_size: a_background_size,
        background_position: a_background_position,
        object_fit: a_object_fit,
        object_position: a_object_position,
        aspect_ratio: a_aspect_ratio,
        width_is_natural: a_width_is_natural,
        natural_width: a_natural_width,
        height_is_natural: a_height_is_natural,
        background_repeat: a_background_repeat,
        text_decoration: a_text_decoration,
        list_style_type: a_list_style_type,
        list_style_inside: a_list_style_inside,
        content: a_content,
        content_alt: a_content_alt,
        counter_reset: a_counter_reset,
        counter_increment: a_counter_increment,
        counter_set: a_counter_set,
        before: a_before,
        after: a_after,
        first_letter: a_first_letter,
        outline_width: a_outline_width,
        outline_color: a_outline_color,
        font_size: a_font_size,
        font_weight: a_font_weight,
        font_family: a_font_family,
        italic: a_italic,
        line_height: a_line_height,
        text_align: a_text_align,
        text_indent: a_text_indent,
        white_space: a_white_space,
        text_overflow: a_text_overflow,
        line_clamp: a_line_clamp,
        legacy_webkit_box: a_legacy_webkit_box,
        list_item: a_list_item,
        scroll_snap_type: a_scroll_snap_type,
        scroll_snap_align: a_scroll_snap_align,
        text_transform: a_text_transform,
        overflow_wrap: a_overflow_wrap,
        word_break: a_word_break,
        line_break: a_line_break,
        direction: a_direction,
        writing_mode: a_writing_mode,
        letter_spacing: a_letter_spacing,
        word_spacing: a_word_spacing,
        tab_size: a_tab_size,
        transform_origin: a_transform_origin,
        margin: a_margin,
        padding: a_padding,
        border_width: a_border_width,
        border_color: a_border_color,
        border_style: a_border_style,
        border_radius: a_border_radius,
        border_radius_pct: a_border_radius_pct,
        visibility: a_visibility,
        pointer_events: a_pointer_events,
        cursor_pointer: a_cursor_pointer,
        user_select: a_user_select,
        color_scheme: a_color_scheme,
        scrollbar_width: a_scrollbar_width,
        scrollbar_color: a_scrollbar_color,
        scrollbar_gutter: a_scrollbar_gutter,
        field_sizing_content: a_field_sizing_content,
        appearance: a_appearance,
        display_in_flow: a_display_in_flow,
        order: a_order,
        line_height_normal: a_line_height_normal,
        line_height_num: a_line_height_num,
        mask_image: a_mask_image,
        mask_image_var: a_mask_image_var,
        opacity: a_opacity,
        has_animation: a_has_animation,
        box_shadows: a_box_shadows,
        text_shadow: a_text_shadow,
        filter: a_filter,
        clip_path: a_clip_path,
        clip_rect_empty: a_clip_rect_empty,
        mix_blend_mode: a_mix_blend_mode,
        backdrop_filter: a_backdrop_filter,
        width: a_width,
        width_keyword: a_width_keyword,
        width_stretch: a_width_stretch,
        height: a_height,
        height_intrinsic: a_height_intrinsic,
        height_stretch: a_height_stretch,
        min_width: a_min_width,
        max_width: a_max_width,
        min_height: a_min_height,
        max_height: a_max_height,
        min_width_keyword: a_min_width_keyword,
        max_width_keyword: a_max_width_keyword,
        min_height_keyword: a_min_height_keyword,
        max_height_keyword: a_max_height_keyword,
        min_height_stretch: a_min_height_stretch,
        max_height_stretch: a_max_height_stretch,
        min_width_stretch: a_min_width_stretch,
        max_width_stretch: a_max_width_stretch,
        float: a_float,
        clear: a_clear,
        position: a_position,
        inset: a_inset,
        z_index: a_z_index,
        overflow: a_overflow,
        overflow_x: a_overflow_x,
        overflow_y: a_overflow_y,
        table_layout: a_table_layout,
        border_spacing: a_border_spacing,
        border_spacing_v: a_border_spacing_v,
        border_collapse: a_border_collapse,
        box_sizing: a_box_sizing,
        justify_content: a_justify_content,
        align_content: a_align_content,
        align_items: a_align_items,
        justify_items: a_justify_items,
        flex_direction: a_flex_direction,
        flex_wrap: a_flex_wrap,
        row_gap: a_row_gap,
        column_gap: a_column_gap,
        column_gap_normal: a_column_gap_normal,
        column_count: a_column_count,
        column_width: a_column_width,
        flex_grow: a_flex_grow,
        flex_shrink: a_flex_shrink,
        flex_basis: a_flex_basis,
        align_self: a_align_self,
        justify_self: a_justify_self,
        align_self_logical: a_align_self_logical,
        justify_self_logical: a_justify_self_logical,
        transform: a_transform,
        translate: a_translate,
        rotate: a_rotate,
        scale: a_scale,
        vertical_align: a_vertical_align,
        grid_template_columns: a_grid_template_columns,
        grid_template_rows: a_grid_template_rows,
        grid_template_columns_line_names: a_grid_template_columns_line_names,
        grid_template_rows_line_names: a_grid_template_rows_line_names,
        grid_auto_rows: a_grid_auto_rows,
        grid_auto_columns: a_grid_auto_columns,
        establishes_containing_block: a_establishes_containing_block,
        isolates_stacking: a_isolates_stacking,
        grid_auto_flow: a_grid_auto_flow,
        grid_column: a_grid_column,
        grid_column_idents: a_grid_column_idents,
        grid_row_idents: a_grid_row_idents,
        grid_row: a_grid_row,
        grid_template_areas: a_grid_template_areas,
        grid_area: a_grid_area,
        custom_properties: _,
    } = a;
    let ComputedStyle {
        display: b_display,
        color: b_color,
        color_css: b_color_css,
        background_color: b_background_color,
        background_images: b_background_images,
        background_size: b_background_size,
        background_position: b_background_position,
        object_fit: b_object_fit,
        object_position: b_object_position,
        aspect_ratio: b_aspect_ratio,
        width_is_natural: b_width_is_natural,
        natural_width: b_natural_width,
        height_is_natural: b_height_is_natural,
        background_repeat: b_background_repeat,
        text_decoration: b_text_decoration,
        list_style_type: b_list_style_type,
        list_style_inside: b_list_style_inside,
        content: b_content,
        content_alt: b_content_alt,
        counter_reset: b_counter_reset,
        counter_increment: b_counter_increment,
        counter_set: b_counter_set,
        before: b_before,
        after: b_after,
        first_letter: b_first_letter,
        outline_width: b_outline_width,
        outline_color: b_outline_color,
        font_size: b_font_size,
        font_weight: b_font_weight,
        font_family: b_font_family,
        italic: b_italic,
        line_height: b_line_height,
        text_align: b_text_align,
        text_indent: b_text_indent,
        white_space: b_white_space,
        text_overflow: b_text_overflow,
        line_clamp: b_line_clamp,
        legacy_webkit_box: b_legacy_webkit_box,
        list_item: b_list_item,
        scroll_snap_type: b_scroll_snap_type,
        scroll_snap_align: b_scroll_snap_align,
        text_transform: b_text_transform,
        overflow_wrap: b_overflow_wrap,
        word_break: b_word_break,
        line_break: b_line_break,
        direction: b_direction,
        writing_mode: b_writing_mode,
        letter_spacing: b_letter_spacing,
        word_spacing: b_word_spacing,
        tab_size: b_tab_size,
        transform_origin: b_transform_origin,
        margin: b_margin,
        padding: b_padding,
        border_width: b_border_width,
        border_color: b_border_color,
        border_style: b_border_style,
        border_radius: b_border_radius,
        border_radius_pct: b_border_radius_pct,
        visibility: b_visibility,
        pointer_events: b_pointer_events,
        cursor_pointer: b_cursor_pointer,
        user_select: b_user_select,
        color_scheme: b_color_scheme,
        scrollbar_width: b_scrollbar_width,
        scrollbar_color: b_scrollbar_color,
        scrollbar_gutter: b_scrollbar_gutter,
        field_sizing_content: b_field_sizing_content,
        appearance: b_appearance,
        display_in_flow: b_display_in_flow,
        order: b_order,
        line_height_normal: b_line_height_normal,
        line_height_num: b_line_height_num,
        mask_image: b_mask_image,
        mask_image_var: b_mask_image_var,
        opacity: b_opacity,
        has_animation: b_has_animation,
        box_shadows: b_box_shadows,
        text_shadow: b_text_shadow,
        filter: b_filter,
        clip_path: b_clip_path,
        clip_rect_empty: b_clip_rect_empty,
        mix_blend_mode: b_mix_blend_mode,
        backdrop_filter: b_backdrop_filter,
        width: b_width,
        width_keyword: b_width_keyword,
        width_stretch: b_width_stretch,
        height: b_height,
        height_intrinsic: b_height_intrinsic,
        height_stretch: b_height_stretch,
        min_width: b_min_width,
        max_width: b_max_width,
        min_height: b_min_height,
        max_height: b_max_height,
        min_width_keyword: b_min_width_keyword,
        max_width_keyword: b_max_width_keyword,
        min_height_keyword: b_min_height_keyword,
        max_height_keyword: b_max_height_keyword,
        min_height_stretch: b_min_height_stretch,
        max_height_stretch: b_max_height_stretch,
        min_width_stretch: b_min_width_stretch,
        max_width_stretch: b_max_width_stretch,
        float: b_float,
        clear: b_clear,
        position: b_position,
        inset: b_inset,
        z_index: b_z_index,
        overflow: b_overflow,
        overflow_x: b_overflow_x,
        overflow_y: b_overflow_y,
        table_layout: b_table_layout,
        border_spacing: b_border_spacing,
        border_spacing_v: b_border_spacing_v,
        border_collapse: b_border_collapse,
        box_sizing: b_box_sizing,
        justify_content: b_justify_content,
        align_content: b_align_content,
        align_items: b_align_items,
        justify_items: b_justify_items,
        flex_direction: b_flex_direction,
        flex_wrap: b_flex_wrap,
        row_gap: b_row_gap,
        column_gap: b_column_gap,
        column_gap_normal: b_column_gap_normal,
        column_count: b_column_count,
        column_width: b_column_width,
        flex_grow: b_flex_grow,
        flex_shrink: b_flex_shrink,
        flex_basis: b_flex_basis,
        align_self: b_align_self,
        justify_self: b_justify_self,
        align_self_logical: b_align_self_logical,
        justify_self_logical: b_justify_self_logical,
        transform: b_transform,
        translate: b_translate,
        rotate: b_rotate,
        scale: b_scale,
        vertical_align: b_vertical_align,
        grid_template_columns: b_grid_template_columns,
        grid_template_rows: b_grid_template_rows,
        grid_template_columns_line_names: b_grid_template_columns_line_names,
        grid_template_rows_line_names: b_grid_template_rows_line_names,
        grid_auto_rows: b_grid_auto_rows,
        grid_auto_columns: b_grid_auto_columns,
        establishes_containing_block: b_establishes_containing_block,
        isolates_stacking: b_isolates_stacking,
        grid_auto_flow: b_grid_auto_flow,
        grid_column: b_grid_column,
        grid_column_idents: b_grid_column_idents,
        grid_row_idents: b_grid_row_idents,
        grid_row: b_grid_row,
        grid_template_areas: b_grid_template_areas,
        grid_area: b_grid_area,
        custom_properties: _,
    } = b;
    a_display == b_display
        && a_color == b_color
        && a_color_css == b_color_css
        && a_background_color == b_background_color
        && a_background_images == b_background_images
        && a_background_size == b_background_size
        && a_background_position == b_background_position
        && a_object_fit == b_object_fit
        && a_object_position == b_object_position
        && a_aspect_ratio == b_aspect_ratio
        && a_width_is_natural == b_width_is_natural
        && a_natural_width == b_natural_width
        && a_height_is_natural == b_height_is_natural
        && a_background_repeat == b_background_repeat
        && a_text_decoration == b_text_decoration
        && a_list_style_type == b_list_style_type
        && a_list_style_inside == b_list_style_inside
        && a_content == b_content
        && a_content_alt == b_content_alt
        && a_counter_reset == b_counter_reset
        && a_counter_increment == b_counter_increment
        && a_counter_set == b_counter_set
        && match (a_before, b_before) {
            (None, None) => true,
            (Some(x), Some(y)) => same_but_custom(x, y),
            _ => false,
        }
        && match (a_after, b_after) {
            (None, None) => true,
            (Some(x), Some(y)) => same_but_custom(x, y),
            _ => false,
        }
        && match (a_first_letter, b_first_letter) {
            (None, None) => true,
            (Some(x), Some(y)) => same_but_custom(x, y),
            _ => false,
        }
        && a_outline_width == b_outline_width
        && a_outline_color == b_outline_color
        && a_font_size == b_font_size
        && a_font_weight == b_font_weight
        && a_font_family == b_font_family
        && a_italic == b_italic
        && a_line_height == b_line_height
        && a_text_align == b_text_align
        && a_text_indent == b_text_indent
        && a_white_space == b_white_space
        && a_text_overflow == b_text_overflow
        && a_line_clamp == b_line_clamp
        && a_legacy_webkit_box == b_legacy_webkit_box
        && a_list_item == b_list_item
        && a_scroll_snap_type == b_scroll_snap_type
        && a_scroll_snap_align == b_scroll_snap_align
        && a_text_transform == b_text_transform
        && a_overflow_wrap == b_overflow_wrap
        && a_word_break == b_word_break
        && a_line_break == b_line_break
        && a_direction == b_direction
        && a_writing_mode == b_writing_mode
        && a_letter_spacing == b_letter_spacing
        && a_word_spacing == b_word_spacing
        && a_tab_size == b_tab_size
        && a_transform_origin == b_transform_origin
        && a_margin == b_margin
        && a_padding == b_padding
        && a_border_width == b_border_width
        && a_border_color == b_border_color
        && a_border_style == b_border_style
        && a_border_radius == b_border_radius
        && a_border_radius_pct == b_border_radius_pct
        && a_visibility == b_visibility
        && a_pointer_events == b_pointer_events
        && a_cursor_pointer == b_cursor_pointer
        && a_user_select == b_user_select
        && a_color_scheme == b_color_scheme
        && a_scrollbar_width == b_scrollbar_width
        && a_scrollbar_color == b_scrollbar_color
        && a_scrollbar_gutter == b_scrollbar_gutter
        && a_field_sizing_content == b_field_sizing_content
        && a_appearance == b_appearance
        && a_display_in_flow == b_display_in_flow
        && a_order == b_order
        && a_line_height_normal == b_line_height_normal
        && a_line_height_num == b_line_height_num
        && a_mask_image == b_mask_image
        && a_mask_image_var == b_mask_image_var
        && a_opacity == b_opacity
        && a_has_animation == b_has_animation
        && a_box_shadows == b_box_shadows
        && a_text_shadow == b_text_shadow
        && a_filter == b_filter
        && a_clip_path == b_clip_path
        && a_clip_rect_empty == b_clip_rect_empty
        && a_mix_blend_mode == b_mix_blend_mode
        && a_backdrop_filter == b_backdrop_filter
        && a_width == b_width
        && a_width_keyword == b_width_keyword
        && a_width_stretch == b_width_stretch
        && a_height == b_height
        && a_height_intrinsic == b_height_intrinsic
        && a_height_stretch == b_height_stretch
        && a_min_width == b_min_width
        && a_max_width == b_max_width
        && a_min_height == b_min_height
        && a_max_height == b_max_height
        && a_min_width_keyword == b_min_width_keyword
        && a_max_width_keyword == b_max_width_keyword
        && a_min_height_keyword == b_min_height_keyword
        && a_max_height_keyword == b_max_height_keyword
        && a_min_height_stretch == b_min_height_stretch
        && a_max_height_stretch == b_max_height_stretch
        && a_min_width_stretch == b_min_width_stretch
        && a_max_width_stretch == b_max_width_stretch
        && a_float == b_float
        && a_clear == b_clear
        && a_position == b_position
        && a_inset == b_inset
        && a_z_index == b_z_index
        && a_overflow == b_overflow
        && a_overflow_x == b_overflow_x
        && a_overflow_y == b_overflow_y
        && a_table_layout == b_table_layout
        && a_border_spacing == b_border_spacing
        && a_border_spacing_v == b_border_spacing_v
        && a_border_collapse == b_border_collapse
        && a_box_sizing == b_box_sizing
        && a_justify_content == b_justify_content
        && a_align_content == b_align_content
        && a_align_items == b_align_items
        && a_justify_items == b_justify_items
        && a_flex_direction == b_flex_direction
        && a_flex_wrap == b_flex_wrap
        && a_row_gap == b_row_gap
        && a_column_gap == b_column_gap
        && a_column_gap_normal == b_column_gap_normal
        && a_column_count == b_column_count
        && a_column_width == b_column_width
        && a_flex_grow == b_flex_grow
        && a_flex_shrink == b_flex_shrink
        && a_flex_basis == b_flex_basis
        && a_align_self == b_align_self
        && a_justify_self == b_justify_self
        && a_align_self_logical == b_align_self_logical
        && a_justify_self_logical == b_justify_self_logical
        && a_transform == b_transform
        && a_translate == b_translate
        && a_rotate == b_rotate
        && a_scale == b_scale
        && a_vertical_align == b_vertical_align
        && a_grid_template_columns == b_grid_template_columns
        && a_grid_template_rows == b_grid_template_rows
        && a_grid_template_columns_line_names == b_grid_template_columns_line_names
        && a_grid_template_rows_line_names == b_grid_template_rows_line_names
        && a_grid_auto_rows == b_grid_auto_rows
        && a_grid_auto_columns == b_grid_auto_columns
        && a_establishes_containing_block == b_establishes_containing_block
        && a_isolates_stacking == b_isolates_stacking
        && a_grid_auto_flow == b_grid_auto_flow
        && a_grid_column == b_grid_column
        && a_grid_column_idents == b_grid_column_idents
        && a_grid_row_idents == b_grid_row_idents
        && a_grid_row == b_grid_row
        && a_grid_template_areas == b_grid_template_areas
        && a_grid_area == b_grid_area
}

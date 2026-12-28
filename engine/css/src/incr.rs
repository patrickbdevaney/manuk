//! PERF.1.2.b — the dirty-set planning shared by the incremental restyle of both cascades
//! (`MinimalCascade::cascade_incremental` and the Stylo one in `stylo_engine`). See the long note in
//! `stylo_engine.rs` for why the plan is computed from a fingerprint of the `Dom` and not from the
//! dirty bits.

use crate::Stylesheet;
use manuk_dom::{Dom, NodeData, NodeId};

pub(crate) fn env_on(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| !v.is_empty() && v != "0")
}

#[inline]
/// Same own content, different neighbours (see [`incr_fingerprints`]).
pub(crate) fn sib_moved_only(old: u64, new: u64) -> bool {
    old != new && old >> 32 == new >> 32
}

fn fnv(h: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *h ^= b as u64;
        *h = h.wrapping_mul(0x100_0000_01b3);
    }
    // a separator so ("ab","c") and ("a","bc") differ
    *h ^= 0xff;
    *h = h.wrapping_mul(0x100_0000_01b3);
}

/// What the cache is keyed on besides the sheet list: viewport and quirks mode.
pub(crate) fn incr_base_key(dom: &Dom, vw: f32, vh: f32) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    fnv(&mut h, &vw.to_bits().to_le_bytes());
    fnv(&mut h, &vh.to_bits().to_le_bytes());
    fnv(&mut h, &[dom.quirks() as u8]);
    h
}

/// Sibling-dependence of the author CSS, as a bit set (see [`incr_sheet_flags`]).
pub(crate) const SIB_STRUCT: u8 = 1; // :first-child :last-child :only-child — a neighbour appearing/vanishing
pub(crate) const SIB_LATER: u8 = 2; // `+` `~` — an element's later siblings
pub(crate) const SIB_HAS: u8 = 8; // `:has(` — an element's style reads its descendants / following siblings
pub(crate) const SIB_EARLIER: u8 = 4; // :nth-last-* :last-of-type — an element's earlier siblings

/// The cache facts [`incr_prepare`] needs from the previous pass.
pub(crate) struct CacheMeta<'a> {
    pub html: &'a [(String, String)],
    pub base: u64,
    pub sheets: &'a [Stylesheet],
    pub sib: u8,
    pub empty: bool,
}

pub(crate) struct Prep {
    /// `<html>`'s attributes this pass (the next pass's `CacheMeta::html`).
    pub html: Vec<(String, String)>,
    /// `<html>`'s class list changed, no rule that looks at the changed classes matches it, and the
    /// elements such rules do match are in `extra`: `<html>` itself keeps its style.
    pub ignore_html: bool,
    /// `<html>`'s non-class attributes are as they were: if its own style is unchanged too, it counts as clean
    /// (see [`incr_prepare`]); the caller checks that with `MinimalCascade::style_of_root_alone`.
    pub html_recheck: bool,
    /// The sheets that appeared or vanished since the previous pass (when `defer`red: the caller matches them).
    pub moved: Vec<Stylesheet>,
    pub base: u64,
    /// The sheet list this pass runs with (the next pass's `CacheMeta::sheets`).
    pub sheets: Vec<Stylesheet>,
    /// May the previous pass's per-node results be reused at all?
    pub usable: bool,
    pub sib: u8,
    pub empty: bool,
    /// Elements the sheets that appeared or vanished since the previous pass can match: they must be
    /// re-walked.
    pub extra: Vec<NodeId>,
}

/// At-rules whose effect is not "the elements the rules' selectors match": a sheet using one is never
/// layered onto the previous pass's styles. `@keyframes` is deliberately NOT here: a keyframes block only
/// changes the style of an element that names it with `animation-name`, and a pass with such an element
/// is never cached (it is `dynamic`), while a newly matched rule that names one is in `extra` and aborts
/// the incremental pass when walked. `@counter-style` only defines a name that computed `list-style-type` and
/// `counter()` carry as an identifier.
fn appended_unsafe(src: &str) -> bool {
    appended_unsafe_why(src).is_some()
}

fn appended_unsafe_why(src: &str) -> Option<&'static str> {
    let l = src.to_ascii_lowercase();
    [
        "@import",
        "@layer",
        "@scope",
        "@container",
        "@property",
        "@starting-style",
        "@namespace",
        "@position-try",
        "@view-transition",
        "@font-palette-values",
    ]
    .into_iter()
    .find(|t| l.contains(t))
}

/// Pair up the sheets two lists share, in order (longest common subsequence on the source hash; a sheet
/// with no hash never pairs). Returns (old indices not paired, new indices not paired).
fn sheet_diff(old: &[Stylesheet], new: &[Stylesheet]) -> (Vec<usize>, Vec<usize>) {
    let h = |s: &Stylesheet| s.source_hash();
    let (n, m) = (old.len(), new.len());
    let mut dp = vec![vec![0u16; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i][j] = if h(&old[i]).is_some() && h(&old[i]) == h(&new[j]) {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let (mut gone, mut came) = (Vec::new(), Vec::new());
    while i < n && j < m {
        if h(&old[i]).is_some() && h(&old[i]) == h(&new[j]) {
            i += 1;
            j += 1;
        } else if dp[i + 1][j] >= dp[i][j + 1] {
            gone.push(i);
            i += 1;
        } else {
            came.push(j);
            j += 1;
        }
    }
    gone.extend(i..n);
    came.extend(j..m);
    (gone, came)
}

fn html_node(dom: &Dom) -> Option<NodeId> {
    dom.children(dom.root()).find(|&c| dom.is_element(c))
}

fn html_attrs(dom: &Dom) -> Vec<(String, String)> {
    let Some(h) = dom.children(dom.root()).find(|&c| dom.is_element(c)) else {
        return Vec::new();
    };
    let mut v: Vec<(String, String)> = dom
        .element(h)
        .map(|e| {
            e.attrs
                .iter()
                .map(|a| (a.name.to_string(), a.value.to_string()))
                .collect()
        })
        .unwrap_or_default();
    // the pointer/focus state is part of what a selector on `<html>` can see
    let st = (dom.is_hovered(h) as u8)
        | (dom.is_focused(h) as u8) << 1
        | (dom.is_focus_within(h) as u8) << 2
        | (dom.is_focus_visible(h) as u8) << 3
        | (dom.is_active(h) as u8) << 4;
    v.push(("\0state".to_string(), st.to_string()));
    v
}

/// Attributes whose changes are tracked apart from the fingerprint (see `MinimalCascade::cascade_incremental`):
/// they are what scripts flip on `<html>`/`<body>` (`class`, `data-theme`, `aria-*`, inline `style`), and a
/// selector can see them only through a class/attribute test, which [`MinimalCascade::matches_mentioning`] finds.
pub(crate) fn is_tracked_attr(name: &str) -> bool {
    name == "class" || name == "style" || name.starts_with("data-") || name.starts_with("aria-")
}

/// Textual count of `[name` (attribute selector) in the sheets' source.
fn attr_text_count(sheets: &[Stylesheet], names: &[String]) -> usize {
    let mut n = 0;
    for sh in sheets {
        for t in names {
            n += memo_count(sh, 1, t, || {
                sh.source()
                    .to_ascii_lowercase()
                    .matches(&format!("[{}", t.to_ascii_lowercase()))
                    .count()
            });
        }
    }
    n
}

thread_local! {
    /// (sheet source hash, kind, name) -> textual count. Sheets are stable across passes; lower-casing and
    /// scanning a megabyte of CSS per pass for a few names was most of the planning cost.
    static TEXT_COUNTS: std::cell::RefCell<std::collections::HashMap<(u64, u8, String), usize>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

fn memo_count(sh: &Stylesheet, kind: u8, name: &str, f: impl FnOnce() -> usize) -> usize {
    let Some(h) = sh.source_hash() else {
        return f();
    };
    let key = (h, kind, name.to_string());
    if let Some(v) = TEXT_COUNTS.with(|m| m.borrow().get(&key).copied()) {
        return v;
    }
    let v = f();
    TEXT_COUNTS.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() > 20_000 {
            m.clear();
        }
        m.insert(key, v);
    });
    v
}

/// Does `src` open a `{` block inside a style rule's block (CSS nesting)? The MinimalCascade parser drops
/// those inner rules, so a class named by the outer selector reaches elements it cannot enumerate.
fn has_nested_rules(src: &str) -> bool {
    let b = src.as_bytes();
    // one entry per open block: true = style rule (prelude not starting with '@')
    let mut stack: Vec<bool> = Vec::new();
    let mut prelude_start = 0usize;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i = src[i + 2..].find("*/").map_or(b.len(), |e| i + 2 + e + 1);
            }
            b'\\' => i += 1, // escaped byte outside a string (`\"` in a selector) is not a quote
            q @ (b'"' | b'\'') => {
                i += 1;
                while i < b.len() && b[i] != q {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'{' => {
                if stack.last() == Some(&true) {
                    return true;
                }
                let pre = src[prelude_start..i].trim_start();
                stack.push(!pre.starts_with('@'));
                prelude_start = i + 1;
            }
            b'}' => {
                stack.pop();
                prelude_start = i + 1;
            }
            b';' => prelude_start = i + 1,
            _ => {}
        }
        i += 1;
    }
    false
}

/// Textual count of `.token` (class selector, whole identifier) in the sheets' source.
fn class_text_count(sheets: &[Stylesheet], tokens: &[String]) -> usize {
    let mut n = 0;
    for sh in sheets {
        let src = sh.source().to_ascii_lowercase();
        let b = src.as_bytes();
        for t in tokens {
            let needle = format!(".{}", t.to_ascii_lowercase());
            let mut from = 0;
            while let Some(i) = src[from..].find(&needle) {
                let end = from + i + needle.len();
                let ident = |c: u8| {
                    c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'\\') || c >= 0x80
                };
                if !b.get(end).is_some_and(|&c| ident(c)) {
                    n += 1;
                }
                from = end;
            }
        }
    }
    n
}

/// Decide whether (and how) the previous pass can be reused: same viewport/quirks and a sheet list that
/// differs from the cached one only by sheets that appeared or vanished (a script adding a `<style>` /
/// `<link>`, a stylesheet swapped out). Only the elements those sheets' rules can match can change their
/// style, so they become `extra`. Sibling flags only ever grow; if the new sheets need more than the
/// cache has, the fingerprints' shape changed and the previous pass is not reusable.
fn incr_prepare_sheets(
    prev: Option<&CacheMeta>,
    old_class: Option<&str>,
    defer: bool,
    dom: &Dom,
    sheets: &[Stylesheet],
    vw: f32,
    vh: f32,
) -> Prep {
    let base = incr_base_key(dom, vw, vh);
    let mut extra = Vec::new();
    let html = html_attrs(dom);
    if let Some(p) = prev {
        let (gone, came) = sheet_diff(p.sheets, sheets);
        if env_on("MANUK_INCR_TRACE") {
            eprintln!(
                "INCR prep: cached sheets={} now={} gone={} came={} base_ok={}",
                p.sheets.len(),
                sheets.len(),
                gone.len(),
                came.len(),
                p.base == base
            );
        }
        if p.base == base {
            let moved: Vec<Stylesheet> = gone
                .iter()
                .map(|&i| p.sheets[i].clone())
                .chain(came.iter().map(|&j| sheets[j].clone()))
                .collect();
            if moved.is_empty() {
                return Prep {
                    html: html.clone(),
                    ignore_html: false,
                    html_recheck: false,
                    moved: Vec::new(),
                    base,
                    sheets: sheets.to_vec(),
                    usable: true,
                    sib: p.sib,
                    empty: p.empty,
                    extra,
                };
            }
            if env_on("MANUK_INCR_TRACE") {
                for s in &moved {
                    let (fs, fe) = incr_sheet_flags(std::slice::from_ref(s));
                    eprintln!(
                        "INCR prep: moved sheet len={} unsafe={:?} flags=({fs},{fe}) cache=({},{})",
                        s.source().len(),
                        appended_unsafe_why(s.source()),
                        p.sib,
                        p.empty
                    );
                }
            }
            if !moved.iter().any(|s| appended_unsafe(s.source())) {
                let (fs, fe) = incr_sheet_flags(&moved);
                if fs | p.sib == p.sib && (!fe || p.empty) {
                    if !defer {
                        extra = crate::matches_before_and_after(html_node(dom), old_class, || {
                            crate::MinimalCascade.appended_matches(dom, &moved)
                        });
                    }
                    return Prep {
                        html: html.clone(),
                        ignore_html: false,
                        html_recheck: false,
                        moved,
                        base,
                        sheets: sheets.to_vec(),
                        usable: true,
                        sib: p.sib,
                        empty: p.empty,
                        extra,
                    };
                }
            }
        }
    }
    let (sib, empty) = incr_sheet_flags(sheets);
    Prep {
        html,
        ignore_html: false,
        html_recheck: false,
        moved: Vec::new(),
        base,
        sheets: sheets.to_vec(),
        usable: false,
        sib,
        empty,
        extra,
    }
}

/// The previous passes are kept in [`INCR_SLOTS`] slots because the page's own callers disagree about the
/// sheet list (some rebuild it from inline `<style>` only), so consecutive passes can alternate between two
/// lists. Pick the slot whose list is closest to this pass's (None = nothing reusable).
pub(crate) const INCR_SLOTS: usize = 2;

pub(crate) fn incr_pick(
    slots: &[CacheMeta],
    dom: &Dom,
    sheets: &[Stylesheet],
    vw: f32,
    vh: f32,
) -> Option<usize> {
    let base = incr_base_key(dom, vw, vh);
    if env_on("MANUK_INCR_TRACE") {
        eprintln!(
            "INCR pick: vw={vw} vh={vh} quirks={} slots={:?}",
            dom.quirks() as u8,
            slots.iter().map(|m| m.base == base).collect::<Vec<_>>()
        );
    }
    slots
        .iter()
        .enumerate()
        .filter(|(_, m)| m.base == base)
        .min_by_key(|(_, m)| {
            let (g, c) = sheet_diff(m.sheets, sheets);
            g.len() + c.len()
        })
        .map(|(i, _)| i)
}

/// Did the parser see every rule of `sheets` that names one of `tokens` as a class? (parsed mentions vs a
/// textual count: a rule this parser dropped would otherwise be invisible to the matcher.)
pub(crate) fn incr_class_rules_parsed(
    sheets: &[Stylesheet],
    tokens: &[String],
    attrs: &[String],
) -> bool {
    let none: &[String] = &[];
    // `[class]` selectors are counted by `class_mentions` whatever the tokens; compare like with like
    let parsed_classes = crate::MinimalCascade::class_mentions(sheets, tokens, none);
    let parsed_attrs = crate::MinimalCascade::class_mentions(sheets, none, attrs)
        - crate::MinimalCascade::class_mentions(sheets, none, none);
    let ok = parsed_classes >= class_text_count(sheets, tokens)
        && (attrs.is_empty() || parsed_attrs >= attr_text_count(sheets, attrs));
    if env_on("MANUK_INCR_TRACE") && !ok {
        eprintln!("INCR class/attr rules: parsed fewer than the text names ({tokens:?} {attrs:?})");
    }
    ok
}

/// [`incr_prepare_sheets`] plus the `<html>` class-list case: a script flipping classes on `<html>`
/// (`client-nojs` -> `client-js`, feature flags) moves `<html>`'s fingerprint, which used to force the full
/// cascade (the root font size feeds every `rem`). When ONLY the class list changed and no rule that looks at
/// a changed class matches `<html>` itself, its style is what it was, and the elements those rules do match
/// are the only ones that can have moved. The textual/parsed class-count check bails if the parser dropped a
/// rule that names such a class.
pub(crate) fn incr_prepare(
    prev: Option<CacheMeta>,
    defer: bool,
    dom: &Dom,
    sheets: &[Stylesheet],
    vw: f32,
    vh: f32,
) -> Prep {
    // `<html>`'s class list before this pass, when it differs from now: the rules the moved sheets and the
    // class tokens reach must be looked up under both.
    let old_class: Option<String> = prev.as_ref().and_then(|p| {
        let class_of = |attrs: &[(String, String)]| {
            attrs
                .iter()
                .find(|(n, _)| n == "class")
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        };
        let now = class_of(&html_attrs(dom));
        let was = class_of(p.html);
        (now != was).then_some(was)
    });
    let mut prep = incr_prepare_sheets(
        prev.as_ref(),
        old_class.as_deref(),
        defer,
        dom,
        sheets,
        vw,
        vh,
    );
    if defer {
        // the caller handles class changes and the moved sheets itself (the generalised path)
        return prep;
    }
    let Some(p) = prev else { return prep };
    if !prep.usable {
        return prep;
    }
    if p.html == prep.html.as_slice() {
        prep.html_recheck = true; // only the moved sheets can have touched `<html>`
        return prep;
    }
    let class_of = |attrs: &[(String, String)]| {
        attrs
            .iter()
            .find(|(n, _)| n == "class")
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    };
    let rest = |attrs: &[(String, String)]| -> Vec<(String, String)> {
        attrs
            .iter()
            .filter(|(n, _)| n != "class")
            .cloned()
            .collect()
    };
    if rest(p.html) != rest(&prep.html) {
        return prep;
    }
    prep.html_recheck = true;
    let toks = |c: &str| -> std::collections::HashSet<String> {
        c.split_ascii_whitespace().map(str::to_string).collect()
    };
    let (old, new) = (toks(&class_of(p.html)), toks(&class_of(&prep.html)));
    let mut tokens: Vec<String> = old.symmetric_difference(&new).cloned().collect();
    tokens.sort();
    if tokens.is_empty() {
        // same set, different spelling/order: nothing any selector can tell apart
        prep.ignore_html = true;
        return prep;
    }
    let parsed = crate::MinimalCascade::class_mentions(sheets, &tokens, &[]);
    if parsed < class_text_count(sheets, &tokens) {
        return prep;
    }
    if sheets.iter().any(|sh| has_nested_rules(sh.source())) {
        return prep;
    }
    let hits = crate::matches_before_and_after(html_node(dom), old_class.as_deref(), || {
        crate::MinimalCascade.matches_mentioning(dom, sheets, &tokens, &[], usize::MAX)
    });
    if env_on("MANUK_INCR_TRACE") {
        eprintln!(
            "INCR prep: <html> class tokens {:?} -> {} elements to re-walk",
            tokens.len(),
            hits.len()
        );
    }
    let de = dom.children(dom.root()).find(|&c| dom.is_element(c));
    // `<html>` matching one of those rules is not fatal: the caller re-styles it alone and keeps the
    // incremental pass if its style did not move (`html_recheck`).
    let mut hits = hits;
    if let Some(d) = de.filter(|d| hits.contains(d)) {
        // The rules reached `<html>`, but if its own style is what it was (a `client-js` flag that only
        // styles descendants) the root font size did not move: re-walk only the other elements.
        if crate::html_style_unmoved(dom, sheets, d, old_class.as_deref()) {
            hits.retain(|&n| n != d);
            if env_on("MANUK_INCR_TRACE") {
                eprintln!("INCR prep: <html> style unmoved by the class flip -> incremental");
            }
        }
    }
    prep.ignore_html = !de.is_some_and(|d| hits.contains(&d));
    prep.extra.extend(hits);
    prep
}

/// Does the author CSS contain selectors whose match depends on a node's SIBLINGS (combinators `+` `~`
/// or structural pseudo-classes), and ones that depend on whether it has children (`:empty`)?
/// Textual and deliberately conservative: only the prelude of a rule (text that ends in `{`) is
/// searched for `+`/`~`, so `calc(1px + 2px)` in a declaration does not count.
pub(crate) fn incr_sheet_flags(sheets: &[Stylesheet]) -> (u8, bool) {
    let (mut sib, mut empty) = (0u8, false);
    for sh in sheets {
        let src = sh.source().to_ascii_lowercase();
        // `:nth-child`/`:nth-of-type`/`:first-of-type` count the siblings BEFORE the subject (so a change moves
        // the later ones); `:nth-last-*`/`:last-of-type` count the ones after it; `:only-of-type` both.
        if src.replace(":nth-last-", "").contains(":nth-") || src.contains(":first-of-type") {
            sib |= SIB_LATER;
        }
        if src.contains(":nth-last-") || src.contains(":last-of-type") {
            sib |= SIB_EARLIER;
        }
        if src.contains(":only-of-type") {
            sib |= SIB_LATER | SIB_EARLIER;
        }
        if src.contains(":first-child")
            || src.contains(":last-child")
            || src.contains(":only-child")
        {
            sib |= SIB_STRUCT;
        }
        if src.contains(":empty") {
            empty = true;
        }
        if src.contains(":has(") {
            sib |= SIB_HAS;
        }
        if sib & SIB_LATER == 0 {
            let b = src.as_bytes();
            let mut seg_start = 0usize;
            let mut in_comment = false;
            let mut k = 0usize;
            while k < b.len() {
                if in_comment {
                    if b[k] == b'*' && b.get(k + 1) == Some(&b'/') {
                        in_comment = false;
                        k += 1;
                        seg_start = k + 1;
                    }
                } else if b[k] == b'/' && b.get(k + 1) == Some(&b'*') {
                    in_comment = true;
                    k += 1;
                } else if matches!(b[k], b';' | b'}') {
                    seg_start = k + 1;
                } else if b[k] == b'{' {
                    let prelude = &b[seg_start..k];
                    let at = prelude.iter().find(|c| !c.is_ascii_whitespace()) == Some(&b'@');
                    if !at {
                        for (q, &c) in prelude.iter().enumerate() {
                            if (c == b'+' || c == b'~') && prelude.get(q + 1) != Some(&b'=') {
                                sib |= SIB_LATER;
                            }
                        }
                    }
                    seg_start = k + 1;
                }
                k += 1;
            }
        }
    }
    (sib, empty)
}

/// Every element's tracked attributes, in attribute order (the fingerprints of a pass that tracks them
/// separately omit them).
pub(crate) type Tracked = std::collections::HashMap<NodeId, Vec<(String, String)>>;

pub(crate) fn incr_tracked(dom: &Dom) -> Tracked {
    let mut out = Tracked::new();
    for n in dom.flat_descendants(dom.root()) {
        if let Some(el) = dom.element(n) {
            let v: Vec<(String, String)> = el
                .attrs
                .iter()
                .filter(|a| is_tracked_attr(&a.name))
                .map(|a| (a.name.to_string(), a.value.to_string()))
                .collect();
            if !v.is_empty() {
                out.insert(n, v);
            }
        }
    }
    out
}

pub(crate) fn incr_fingerprints(
    dom: &Dom,
    sib: u8,
    empty: bool,
    with_tracked: bool,
) -> Vec<(NodeId, u64)> {
    let nodes = dom.flat_descendants(dom.root());
    let mut out = Vec::with_capacity(nodes.len());
    for n in nodes {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        fnv(&mut h, &dom.parent(n).map_or(0, |p| p.0).to_le_bytes());
        match dom.data(n) {
            NodeData::Element(el) => {
                fnv(&mut h, b"E");
                fnv(&mut h, el.name.as_bytes());
                if let Some(ns) = &el.namespace {
                    fnv(&mut h, ns.as_bytes());
                }
                for a in &el.attrs {
                    if !with_tracked && is_tracked_attr(&a.name) {
                        continue;
                    }
                    fnv(&mut h, a.name.as_bytes());
                    fnv(&mut h, a.value.as_bytes());
                }
                let st = (dom.is_hovered(n) as u8)
                    | (dom.is_focused(n) as u8) << 1
                    | (dom.is_focus_within(n) as u8) << 2
                    | (dom.is_focus_visible(n) as u8) << 3
                    | (dom.is_active(n) as u8) << 4;
                fnv(&mut h, &[st]);
                if empty || sib & SIB_HAS != 0 {
                    fnv(&mut h, &[dom.first_child(n).is_some() as u8]);
                }
            }
            NodeData::Text(t) => {
                fnv(&mut h, b"T");
                if empty {
                    fnv(&mut h, &[!t.trim().is_empty() as u8]);
                }
            }
            _ => fnv(&mut h, b"O"),
        }
        // The document element's siblings are the doctype and comments: no selector can see them.
        // The fingerprint is two 32-bit halves: the node's OWN content (high) and its neighbours' ids
        // (low), so a plan can tell "this node changed" from "only a neighbour moved" ([`sib_moved_only`]).
        let mut hs = 0xcbf2_9ce4_8422_2325u64;
        if sib != 0 && dom.parent(n) != Some(dom.root()) {
            fnv(
                &mut hs,
                &dom.prev_sibling(n).map_or(0, |p| p.0).to_le_bytes(),
            );
            fnv(
                &mut hs,
                &dom.next_sibling(n).map_or(0, |p| p.0).to_le_bytes(),
            );
        }
        out.push((n, (h & 0xFFFF_FFFF_0000_0000) | (hs >> 32)));
    }
    out
}

/// The elements whose style can depend on their position among their siblings: those a "position-sensitive"
/// compound of some selector can match, loosely (tag / id / classes only, ignoring its pseudos and the rest
/// of the selector — a superset). A compound is position-sensitive when it is the right side of `+`/`~`, or
/// carries `:nth-*`/`:first/last/only-*` (possibly inside `:not()`/`:is()`). `all` = a bare compound
/// (`*`, `:nth-child(odd)`) is position-sensitive, so every element is a candidate.
type Key = (Option<String>, Option<String>, Vec<String>);

/// The per-node fingerprint table kept between passes. A multiply-shift hash instead of SipHash: it is
/// rebuilt for all ~32k elements every pass, which was ~1 ms of the post-walk stage.
#[derive(Default, Clone, Copy)]
pub(crate) struct FastId(u64);
impl std::hash::Hasher for FastId {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ b as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        }
    }
    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
    fn write_u32(&mut self, v: u32) {
        self.write_u64(v as u64);
    }
    fn write_usize(&mut self, v: usize) {
        self.write_u64(v as u64);
    }
}
pub(crate) type FpMap =
    std::collections::HashMap<NodeId, u64, std::hash::BuildHasherDefault<FastId>>;

pub(crate) type FastSet = std::collections::HashSet<NodeId, std::hash::BuildHasherDefault<FastId>>;

pub(crate) fn fp_map(v: Vec<(NodeId, u64)>) -> FpMap {
    let mut m = FpMap::with_capacity_and_hasher(v.len(), Default::default());
    m.extend(v);
    m
}

/// USABLE.1.b…c.c.b: what the planner asks of last pass's fingerprints. `i` is the index of `n` in this
/// pass's (preorder) fingerprint list, so a table kept in the same order can answer by position.
pub(crate) trait FpLookup {
    fn get_at(&self, i: usize, n: &NodeId) -> Option<&u64>;
    fn contains_node(&self, n: &NodeId) -> bool;
    /// The nodes listed last pass that are not in `new_fp`.
    fn removed_from(&self, new_fp: &[(NodeId, u64)]) -> Vec<NodeId>;
}

impl FpLookup for FpMap {
    fn get_at(&self, _i: usize, n: &NodeId) -> Option<&u64> {
        self.get(n)
    }
    fn contains_node(&self, n: &NodeId) -> bool {
        self.contains_key(n)
    }
    fn removed_from(&self, new_fp: &[(NodeId, u64)]) -> Vec<NodeId> {
        let live: std::collections::HashSet<NodeId> = new_fp.iter().map(|(n, _)| *n).collect();
        self.keys().copied().filter(|n| !live.contains(n)).collect()
    }
}

/// USABLE.1.b…c.c.b: last pass's fingerprints kept as the preorder list [`incr_fingerprints`] made, not as
/// a hash table. Hashing all ~32k entries into an [`FpMap`] was ~0.6 ms of every warm pass, and a pass
/// that moved no node finds every node at the same index (a positional hit is exact: node ids are unique
/// in the list). The table is built only when a lookup misses its position — the DOM's shape changed.
pub(crate) struct FpTable {
    v: Vec<(NodeId, u64)>,
    map: std::cell::OnceCell<FpMap>,
}

impl FpTable {
    /// `eager`: build the hash table now (`MANUK_NO_POST_LEAN=1`, the red mutant: the old per-pass cost).
    pub(crate) fn new(v: Vec<(NodeId, u64)>, eager: bool) -> Self {
        let t = FpTable {
            v,
            map: std::cell::OnceCell::new(),
        };
        if eager {
            t.map();
        }
        t
    }
    pub(crate) fn len(&self) -> usize {
        self.v.len()
    }
    pub(crate) fn map(&self) -> &FpMap {
        self.map.get_or_init(|| {
            let mut m = FpMap::with_capacity_and_hasher(self.v.len(), Default::default());
            m.extend(self.v.iter().copied());
            m
        })
    }
    /// Same nodes in the same order as `new_fp` (the hashes may differ).
    fn same_nodes(&self, new_fp: &[(NodeId, u64)]) -> bool {
        self.v.len() == new_fp.len() && self.v.iter().zip(new_fp).all(|(a, b)| a.0 == b.0)
    }
}

impl FpLookup for FpTable {
    fn get_at(&self, i: usize, n: &NodeId) -> Option<&u64> {
        match self.v.get(i) {
            Some((m, h)) if m == n => Some(h),
            _ => self.map().get(n),
        }
    }
    fn contains_node(&self, n: &NodeId) -> bool {
        self.map().contains_key(n)
    }
    fn removed_from(&self, new_fp: &[(NodeId, u64)]) -> Vec<NodeId> {
        if self.same_nodes(new_fp) {
            return Vec::new();
        }
        self.map().removed_from(new_fp)
    }
}

#[derive(Default)]
pub(crate) struct SibKeys {
    all: bool,
    loose: Vec<(Option<String>, Option<String>, Vec<String>)>,
    /// The sensitive compounds that are NOT the subject of their selector (`a + b c`: `b`). A node
    /// they match can change what its DESCENDANTS match, so it is re-walked whole; every other
    /// sensitive match (the subject) only changes its own style and can be settled alone.
    ///
    /// Each entry carries the loose key of its selector's SUBJECT too (`Key`, second): the descendants
    /// can only move if the subtree holds an element the subject could match, so a candidate whose
    /// subtree holds none is settled alone like a subject match. (apnews: `.a .b * ~ * .c` made every
    /// later sibling of every inserted ad — two subtrees of 11-13k nodes — re-walk whole, ~2.5 s each.)
    ///
    /// The fourth field (USABLE.1.b.a.a.a): the keys of the compounds that must be ANCESTORS of the
    /// sensitive one (`.a .b * ~ * .c`: `.a`, `.b`). The planner never re-walks a node whose ancestors'
    /// attributes moved as a sibling root (such an ancestor is a `changed` root above it, and an
    /// `<html>` class flip lists what it reaches), so a node with no ancestor matching one of them
    /// cannot match the compound before or after the mutation. (apnews: the `* ~ *` entries reached
    /// `.Page-header-stickyWrap`, which is not under `.Page-main`.)
    ///
    /// The fifth: the compounds from the sensitive one down to the subject, each with "joined to the
    /// one above by `>`" (`None` when a sibling combinator sits in between): a subject below the node
    /// can only move if the chain can be laid between them (apnews:
    /// `div:nth-of-type(10) > div.TwoColumnContainer7030-container > div:nth-of-type(1) > div.X`).
    deep: Vec<(Key, Key, Option<Key>, Vec<Key>, Option<Vec<(Key, bool)>>)>,
    /// compounds carrying a `:has(...)`: the elements whose style reads what is below/after them
    has_all: bool,
    has_loose: Vec<(Option<String>, Option<String>, Vec<String>)>,
    /// USABLE.1.b…b.a.a: every sibling-sensitive compound of the sheets is the right side of a `+`/`~`
    /// whose left compound is plain (tag/id/classes), and no `:nth-*`/`-of-type` appears: then a later
    /// sibling's match can only move when the set of LEFT compounds an earlier sibling matches moved
    /// (or a sibling appeared/vanished/moved), so a node whose own content changed without changing
    /// that set needs no sibling expansion. `left` are those left compounds.
    rel_ok: bool,
    left: Vec<Key>,
    /// `left` indexed by the first class of each key (the rest: `left_plain`, checked on every element)
    left_by_class: std::collections::HashMap<String, Vec<usize>>,
    left_plain: Vec<usize>,
}

impl SibKeys {
    /// Memoised on the sheets' source hashes (rebuilt only when the list changes).
    pub(crate) fn of(sheets: &[Stylesheet]) -> std::rc::Rc<SibKeys> {
        thread_local! {
            static MEMO: std::cell::RefCell<Option<(Vec<u64>, std::rc::Rc<SibKeys>)>> =
                const { std::cell::RefCell::new(None) };
        }
        let hashes: Option<Vec<u64>> = sheets.iter().map(|s| s.source_hash()).collect();
        if let Some(h) = &hashes {
            if let Some(hit) = MEMO.with(|m| {
                m.borrow()
                    .as_ref()
                    .filter(|(k, _)| k == h)
                    .map(|(_, v)| v.clone())
            }) {
                return hit;
            }
        }
        let keys = std::rc::Rc::new(Self::compute(sheets));
        if let Some(h) = hashes {
            MEMO.with(|m| *m.borrow_mut() = Some((h, keys.clone())));
        }
        keys
    }

    fn compute(sheets: &[Stylesheet]) -> SibKeys {
        use crate::{Combinator, Pseudo, Selector};
        fn position_pseudo(p: &Pseudo) -> bool {
            match p {
                Pseudo::FirstChild
                | Pseudo::LastChild
                | Pseudo::OnlyChild
                | Pseudo::NthChild(..)
                | Pseudo::NthLastChild(..)
                | Pseudo::FirstOfType
                | Pseudo::LastOfType
                | Pseudo::OnlyOfType
                | Pseudo::NthOfType(..)
                | Pseudo::NthLastOfType(..) => true,
                Pseudo::Not(v) | Pseudo::Is(v) => v.iter().any(nested_sensitive),
                _ => false,
            }
        }
        fn nested_sensitive(sel: &Selector) -> bool {
            sel.parts.iter().enumerate().any(|(i, part)| {
                (i > 0
                    && matches!(
                        sel.combinators.get(i - 1),
                        Some(Combinator::NextSibling | Combinator::SubsequentSibling)
                    ))
                    || part.pseudos.iter().any(position_pseudo)
            })
        }
        fn has_pseudo(p: &Pseudo) -> bool {
            match p {
                Pseudo::Has(_) => true,
                Pseudo::Not(v) | Pseudo::Is(v) => v
                    .iter()
                    .any(|s| s.parts.iter().any(|c| c.pseudos.iter().any(has_pseudo))),
                _ => false,
            }
        }
        let mut k = SibKeys {
            rel_ok: true,
            ..SibKeys::default()
        };
        let mut seen = std::collections::HashSet::new();
        for sh in sheets {
            if std::env::var_os("MANUK_NO_LEFT_REL").is_some() || {
                let src = sh.source().to_ascii_lowercase();
                src.contains(":nth-") || src.contains("-of-type")
            } {
                k.rel_ok = false;
            }
            for sel in sh.rules().iter().flat_map(|r| r.selectors.iter()) {
                for part in &sel.parts {
                    if part.pseudos.iter().any(has_pseudo) {
                        if part.tag.is_none() && part.id.is_none() && part.classes.is_empty() {
                            k.has_all = true;
                        } else {
                            k.has_loose.push((
                                part.tag.as_ref().map(|t| t.to_ascii_lowercase()),
                                part.id.clone(),
                                part.classes.clone(),
                            ));
                        }
                    }
                }
                for (i, part) in sel.parts.iter().enumerate() {
                    if i > 0
                        && matches!(
                            sel.combinators.get(i - 1),
                            Some(Combinator::NextSibling | Combinator::SubsequentSibling)
                        )
                    {
                        let l = &sel.parts[i - 1];
                        if l.pseudos.is_empty() && l.attrs.is_empty() {
                            let lk = (
                                l.tag.as_ref().map(|t| t.to_ascii_lowercase()),
                                l.id.clone(),
                                l.classes.clone(),
                            );
                            if !k.left.contains(&lk) {
                                k.left.push(lk);
                            }
                        } else {
                            k.rel_ok = false;
                        }
                    }
                    if part.pseudos.iter().any(|p| {
                        !matches!(
                            p,
                            Pseudo::FirstChild | Pseudo::LastChild | Pseudo::OnlyChild
                        ) && position_pseudo(p)
                    }) {
                        k.rel_ok = false;
                    }
                    let sensitive = (i > 0
                        && matches!(
                            sel.combinators.get(i - 1),
                            Some(Combinator::NextSibling | Combinator::SubsequentSibling)
                        ))
                        || part.pseudos.iter().any(|p| {
                            // `:first/:last/:only-child` read only the NEIGHBOURS, whose fingerprints
                            // (they hold prev/next ids) already moved: no sibling expansion needed.
                            !matches!(
                                p,
                                Pseudo::FirstChild | Pseudo::LastChild | Pseudo::OnlyChild
                            ) && position_pseudo(p)
                        });
                    if !sensitive {
                        continue;
                    }
                    let deep = i + 1 < sel.parts.len();
                    if part.tag.is_none() && part.id.is_none() && part.classes.is_empty() {
                        k.all = true;
                        if deep {
                            let e = (
                                Key::default(),
                                Self::subject_key(sel),
                                Self::left_key(sel, i),
                                Self::ancestor_keys(sel, i),
                                Self::down_chain(sel, i),
                            );
                            if !k.deep.contains(&e) {
                                k.deep.push(e);
                            }
                        }
                        continue;
                    }
                    let key = (
                        part.tag.as_ref().map(|t| t.to_ascii_lowercase()),
                        part.id.clone(),
                        part.classes.clone(),
                    );
                    if deep {
                        let e = (
                            key.clone(),
                            Self::subject_key(sel),
                            Self::left_key(sel, i),
                            Self::ancestor_keys(sel, i),
                            Self::down_chain(sel, i),
                        );
                        if !k.deep.contains(&e) {
                            k.deep.push(e);
                        }
                    }
                    if seen.insert(key.clone()) {
                        k.loose.push(key);
                    }
                }
            }
        }
        for (i, (_, _, classes)) in k.left.iter().enumerate() {
            match classes.first() {
                Some(c) => k.left_by_class.entry(c.clone()).or_default().push(i),
                None => k.left_plain.push(i),
            }
        }
        k
    }

    /// The left-compound relevance of every element: a hash of the `left` keys it matches (absent =
    /// 0), with a signature of the key list. `None` = the shortcut does not apply to these sheets.
    pub(crate) fn left_relevance(&self, dom: &Dom) -> Option<(u64, FpMap)> {
        if !self.rel_ok || self.left.is_empty() {
            if env_on("MANUK_INCR_TRACE") {
                eprintln!(
                    "INCR left_rel: off rel_ok={} left={}",
                    self.rel_ok,
                    self.left.len()
                );
            }
            return None;
        }
        let mut sig = 0xcbf2_9ce4_8422_2325u64;
        for (t, i, c) in &self.left {
            fnv(&mut sig, t.as_deref().unwrap_or("*").as_bytes());
            fnv(&mut sig, i.as_deref().unwrap_or("*").as_bytes());
            for x in c {
                fnv(&mut sig, x.as_bytes());
            }
            fnv(&mut sig, b"|");
        }
        let mut m = FpMap::default();
        let mut hit: Vec<usize> = Vec::new();
        for n in dom.flat_descendants(dom.root()) {
            let Some(el) = dom.element(n) else { continue };
            hit.clear();
            for &i in &self.left_plain {
                if Self::key_matches(&self.left[i], el) {
                    hit.push(i);
                }
            }
            for c in el.classes() {
                if let Some(v) = self.left_by_class.get(c) {
                    for &i in v {
                        if Self::key_matches(&self.left[i], el) {
                            hit.push(i);
                        }
                    }
                }
            }
            if !hit.is_empty() {
                hit.sort_unstable();
                hit.dedup();
                let mut h = 0xcbf2_9ce4_8422_2325u64;
                for &i in &hit {
                    fnv(&mut h, &(i as u32).to_le_bytes());
                }
                m.insert(n, h | 1);
            }
        }
        Some((sig, m))
    }

    fn has_candidate(&self, dom: &Dom, n: NodeId) -> bool {
        let Some(el) = dom.element(n) else {
            return false;
        };
        self.has_all
            || self.has_loose.iter().any(|(tag, id, classes)| {
                tag.as_ref().is_none_or(|t| el.name.eq_ignore_ascii_case(t))
                    && id.as_ref().is_none_or(|i| el.id() == Some(i.as_str()))
                    && classes.iter().all(|c| el.has_class(c))
            })
    }

    /// Like [`candidate`](Self::candidate) but only for the compounds whose match can move a descendant.
    /// `L ~ n` with plain compounds: `n` matches exactly when SOME earlier sibling matches `L`. Then an
    /// earlier sibling that matches `L` and did not move proves `n`'s match did not change (it matched
    /// before and still does), so the subtree below `n` cannot have moved. `None`: no such shortcut.
    fn left_key(sel: &crate::Selector, i: usize) -> Option<Key> {
        let (me, l) = (sel.parts.get(i)?, sel.parts.get(i.checked_sub(1)?)?);
        let plain = |p: &crate::Compound| p.pseudos.is_empty() && p.attrs.is_empty();
        (matches!(
            sel.combinators.get(i - 1),
            Some(crate::Combinator::SubsequentSibling)
        ) && plain(me)
            && plain(l))
        .then(|| {
            (
                l.tag.as_ref().map(|t| t.to_ascii_lowercase()),
                l.id.clone(),
                l.classes.clone(),
            )
        })
    }

    /// The keys of the compounds left of the sensitive compound `i`'s sibling chain that are joined to
    /// it by descendant/child combinators only: each must match some ancestor of the node `i` matches.
    fn ancestor_keys(sel: &crate::Selector, i: usize) -> Vec<Key> {
        use crate::Combinator as C;
        let mut j = i;
        while j > 0
            && matches!(
                sel.combinators.get(j - 1),
                Some(C::NextSibling | C::SubsequentSibling)
            )
        {
            j -= 1;
        }
        let mut out = Vec::new();
        while j > 0 && matches!(sel.combinators.get(j - 1), Some(C::Descendant | C::Child)) {
            j -= 1;
            if let Some(p) = sel.parts.get(j) {
                let k = (
                    p.tag.as_ref().map(|t| t.to_ascii_lowercase()),
                    p.id.clone(),
                    p.classes.clone(),
                );
                if k != Key::default() {
                    out.push(k);
                }
            }
        }
        out
    }

    /// The parts below the sensitive compound `i`, each `(key, joined by '>' to the part above)`; `None`
    /// if a sibling combinator joins any of them (then only the subject key is checked).
    fn down_chain(sel: &crate::Selector, i: usize) -> Option<Vec<(Key, bool)>> {
        use crate::Combinator as C;
        let mut out = Vec::new();
        for j in i + 1..sel.parts.len() {
            let child = match sel.combinators.get(j - 1)? {
                C::Child => true,
                C::Descendant => false,
                C::NextSibling | C::SubsequentSibling => return None,
            };
            let p = &sel.parts[j];
            out.push((
                (
                    p.tag.as_ref().map(|t| t.to_ascii_lowercase()),
                    p.id.clone(),
                    p.classes.clone(),
                ),
                child,
            ));
        }
        (!out.is_empty()).then_some(out)
    }

    /// Can `d` (strictly below `r`) be the subject of a selector whose sensitive compound is `r` and
    /// whose parts below it are `down`? Loose keys, full backtracking: a necessary condition only.
    fn down_fits(
        dom: &Dom,
        r: NodeId,
        d: NodeId,
        down: &Option<Vec<(Key, bool)>>,
        subj: &Key,
    ) -> bool {
        fn up(dom: &Dom, r: NodeId, x: NodeId, down: &[(Key, bool)], j: usize) -> bool {
            let child = down[j].1;
            if j == 0 {
                return !child || dom.parent(x) == Some(r);
            }
            let fits = |a: NodeId| {
                dom.element(a)
                    .is_some_and(|e| SibKeys::key_matches(&down[j - 1].0, e))
                    && up(dom, r, a, down, j - 1)
            };
            if child {
                return dom.parent(x).is_some_and(|p| p != r && fits(p));
            }
            let mut cur = dom.parent(x);
            while let Some(a) = cur {
                if a == r {
                    return false;
                }
                if fits(a) {
                    return true;
                }
                cur = dom.parent(a);
            }
            false
        }
        if !dom.element(d).is_some_and(|e| Self::key_matches(subj, e)) {
            return false;
        }
        match down {
            Some(dn) => up(dom, r, d, dn, dn.len() - 1),
            None => true,
        }
    }

    /// Does every key in `anc` match some ancestor of `n`?
    fn ancestors_match(dom: &Dom, n: NodeId, anc: &[Key]) -> bool {
        anc.iter().all(|k| {
            let mut cur = dom.parent(n);
            while let Some(a) = cur {
                if dom.element(a).is_some_and(|e| Self::key_matches(k, e)) {
                    return true;
                }
                cur = dom.parent(a);
            }
            false
        })
    }

    fn subject_key(sel: &crate::Selector) -> Key {
        sel.parts.last().map_or_else(Key::default, |p| {
            (
                p.tag.as_ref().map(|t| t.to_ascii_lowercase()),
                p.id.clone(),
                p.classes.clone(),
            )
        })
    }

    fn key_matches(key: &Key, el: &manuk_dom::ElementData) -> bool {
        let (tag, id, classes) = key;
        tag.as_ref().is_none_or(|t| el.name.eq_ignore_ascii_case(t))
            && id.as_ref().is_none_or(|i| el.id() == Some(i.as_str()))
            && classes.iter().all(|c| el.has_class(c))
    }

    /// Like [`candidate`](Self::candidate) but only for the compounds whose match can move a descendant:
    /// the node matches a non-subject sensitive compound AND its subtree holds an element the selector's
    /// subject could match.
    fn deep_candidate(&self, dom: &Dom, n: NodeId) -> bool {
        self.deep_candidate_given(dom, n, &[])
    }

    /// [`deep_candidate`](Self::deep_candidate) knowing `stable`: earlier siblings of `n` that were
    /// there before the mutation, unmoved, in order.
    fn deep_candidate_given(&self, dom: &Dom, n: NodeId, stable: &[NodeId]) -> bool {
        let Some(el) = dom.element(n) else {
            return false;
        };
        self.deep.iter().any(|(key, subj, left, anc, down)| {
            Self::key_matches(key, el)
                && Self::ancestors_match(dom, n, anc)
                && !left.as_ref().is_some_and(|l| {
                    stable
                        .iter()
                        .any(|&s| dom.element(s).is_some_and(|e| Self::key_matches(l, e)))
                })
                && dom
                    .descendants(n)
                    .any(|d| d != n && Self::down_fits(dom, n, d, down, subj))
        })
    }

    fn candidate(&self, dom: &Dom, n: NodeId) -> bool {
        let Some(el) = dom.element(n) else {
            return false;
        };
        self.all
            || self.loose.iter().any(|(tag, id, classes)| {
                tag.as_ref().is_none_or(|t| el.name.eq_ignore_ascii_case(t))
                    && id.as_ref().is_none_or(|i| el.id() == Some(i.as_str()))
                    && classes.iter().all(|c| el.has_class(c))
            })
    }
}

/// `:has()`: a moved node changes what an ancestor (or an earlier sibling, for `:has(+ x)` / `:has(~ x)`)
/// that carries a `:has` compound matches. Those elements are not re-walked as subtrees: the caller derives
/// their style alone and re-walks them only if it moved. (The Stylo path re-runs `:has` over the whole map.)
pub(crate) fn incr_has_checks(
    dom: &Dom,
    cache_fp: &(impl FpLookup + ?Sized),
    new_fp: &[(NodeId, u64)],
    sib: u8,
    sheets: &[Stylesheet],
) -> Vec<NodeId> {
    if sib & SIB_HAS == 0 {
        return Vec::new();
    }
    let keys = SibKeys::of(sheets);
    let mut out: std::collections::HashSet<NodeId> = std::collections::HashSet::new();
    for (i, (c, h)) in new_fp.iter().enumerate() {
        if cache_fp.get_at(i, c) == Some(h) {
            continue;
        }
        let mut x = Some(*c);
        while let Some(n) = x {
            let mut sib_cur = dom.prev_sibling(n);
            while let Some(sb) = sib_cur {
                if keys.has_candidate(dom, sb) {
                    out.insert(sb);
                }
                sib_cur = dom.prev_sibling(sb);
            }
            x = dom.parent(n);
            if let Some(a) = x {
                if keys.has_candidate(dom, a) {
                    out.insert(a);
                }
            }
        }
    }
    out.into_iter().collect()
}

/// USABLE.1.b.a.a.a: what a selective walk of the deep sibling root `r` must restyle even where the
/// parent's style did not move: the elements below `r` that a deep compound matching `r` has as its
/// subject (by loose key) and the `changed` nodes below `r`, plus every ancestor between them and `r`
/// (the walk reaches them through it). The second set: the `changed` nodes below `r`, whose whole
/// subtree is walked (their own attributes may have moved, so may every descendant selector).
pub(crate) fn selective_need(
    keys: &SibKeys,
    dom: &Dom,
    r: NodeId,
    changed: &FastSet,
) -> (FastSet, FastSet) {
    let mut need = FastSet::default();
    let mut full = FastSet::default();
    let Some(rel) = dom.element(r) else {
        return (need, full);
    };
    let subjects: Vec<(&Key, &Option<Vec<(Key, bool)>>)> = keys
        .deep
        .iter()
        .filter(|(k, _, _, anc, _)| {
            SibKeys::key_matches(k, rel) && SibKeys::ancestors_match(dom, r, anc)
        })
        .map(|(_, subj, _, _, down)| (subj, down))
        .fold(Vec::new(), |mut v, s| {
            // the same (subject, down) from two deep compounds asks the same question of every node
            if !v.contains(&s) {
                v.push(s);
            }
            v
        });
    let is_subject = |d: NodeId| {
        !subjects.is_empty()
            && dom.element(d).is_some()
            && subjects
                .iter()
                .any(|(subj, down)| SibKeys::down_fits(dom, r, d, down, subj))
    };
    // Preorder over the flat tree below `r`, carrying the path from `r` instead of a parent map
    // (USABLE.1.b…c.c: a 31k-node page paid ~5 ms in per-node HashMap inserts and child Vecs). A hit
    // marks the nodes on the path between it and `r`; a node already marked has its ancestors marked.
    let mut path: Vec<NodeId> = Vec::new();
    let mut stack: Vec<(NodeId, usize)> = Vec::new();
    // a document that never had a shadow root has no slot assignment either: flat tree == node tree
    let flat = dom.shadow_attaches() != 0;
    let push_kids = |n: NodeId, depth: usize, stack: &mut Vec<(NodeId, usize)>| {
        if flat && (dom.shadow_root(n).is_some() || dom.tag_name(n) == Some("slot")) {
            for k in dom.flat_children(n) {
                stack.push((k, depth));
            }
        } else {
            for k in dom.children(n) {
                stack.push((k, depth));
            }
        }
    };
    push_kids(r, 0, &mut stack);
    while let Some((d, depth)) = stack.pop() {
        path.truncate(depth);
        let is_changed = !changed.is_empty() && changed.contains(&d);
        if is_changed || is_subject(d) {
            if is_changed {
                full.insert(d);
            }
            if need.insert(d) {
                for &x in path.iter().rev() {
                    if !need.insert(x) {
                        break;
                    }
                }
            }
        }
        path.push(d);
        push_kids(d, depth + 1, &mut stack);
    }
    if env_on("MANUK_INCR_TRACE") && need.len() > 200 {
        let subj_hits = need.iter().filter(|&&d| is_subject(d)).count();
        eprintln!(
            "INCR selective: need={} full={} subject_hits={} subjects={:?}",
            need.len(),
            full.len(),
            subj_hits,
            subjects
        );
    }
    (need, full)
}

fn keys_deep_for(sheets: &[Stylesheet], dom: &Dom, n: NodeId) -> bool {
    SibKeys::of(sheets).deep_candidate(dom, n)
}

/// The subtree roots to re-walk and the nodes that left the document, or `None` = do the full cascade.
pub(crate) fn incr_plan(
    cache_fp: &(impl FpLookup + ?Sized),
    cache_sib: u8,
    dom: &Dom,
    new_fp: &[(NodeId, u64)],
    extra: &[NodeId],
    ignore_html: bool,
    sheets: &[Stylesheet],
    settle: Option<&mut Vec<NodeId>>,
) -> Option<(Vec<NodeId>, Vec<NodeId>, std::collections::HashSet<NodeId>)> {
    incr_plan_ex(
        cache_fp,
        cache_sib,
        dom,
        new_fp,
        extra,
        ignore_html,
        sheets,
        settle,
        &[],
        None,
        None,
        None,
    )
}

/// [`incr_plan`] plus `prunable`: the roots that are only here because a structural selector MIGHT have
/// moved them (an unchanged sibling of a moved node, no deep compound reaching its subtree). Their own
/// style is all that can have moved: the walk restyles such a root and leaves its subtree alone when
/// that style came out unchanged. A root that is `changed` for any other reason is never listed.
#[allow(clippy::too_many_arguments)]
pub(crate) fn incr_plan_ex(
    cache_fp: &(impl FpLookup + ?Sized),
    cache_sib: u8,
    dom: &Dom,
    new_fp: &[(NodeId, u64)],
    extra: &[NodeId],
    ignore_html: bool,
    sheets: &[Stylesheet],
    // `Some`: a sibling the structural selectors might have moved, whose own style is the only thing
    // that can have moved (see `SibKeys::deep`), is pushed here for the caller to settle alone
    // instead of being re-walked whole. `None`: every such sibling is a root.
    mut settle: Option<&mut Vec<NodeId>>,
    // The part of `extra` that names elements one by one (sheet-rule hits); the rest of `extra` (a
    // resized container, a running animation) can move descendants it does not name.
    selfish_extra: &[NodeId],
    prunable: Option<&mut std::collections::HashSet<NodeId>>,
    // USABLE.1.b.a.a.a: `Some`: the roots that are here only because a deep structural compound
    // (`L ~ n d`) MIGHT have changed what `n` matches. Below such a root only the selector's subjects,
    // the `changed` nodes and the children of an element whose style moved can move (see
    // [`selective_need`]); the caller walks it selectively instead of whole.
    selective: Option<&mut std::collections::HashSet<NodeId>>,
    // USABLE.1.b…b.a.a: (old, new) [`SibKeys::left_relevance`] of the same key list. A changed node
    // whose own content moved, whose neighbours did not, and whose left-compound mask is unchanged
    // cannot move any later sibling's match: it is left out of the sibling expansion.
    left_rel: Option<(&FpMap, &FpMap)>,
) -> Option<(Vec<NodeId>, Vec<NodeId>, std::collections::HashSet<NodeId>)> {
    let mut sib_only: std::collections::HashSet<NodeId> = std::collections::HashSet::new();
    // Nodes in `changed` only through a sibling move that a deep compound might see.
    let mut deep_sib: std::collections::HashSet<NodeId> = std::collections::HashSet::new();
    let mut changed: std::collections::HashSet<NodeId> = std::collections::HashSet::new();
    let mut fp_changed: std::collections::HashSet<NodeId> = std::collections::HashSet::new();
    // own content moved, neighbours did not (the candidates of the `left_rel` shortcut)
    let mut own_only: std::collections::HashSet<NodeId> = std::collections::HashSet::new();
    for (i, (n, h)) in new_fp.iter().enumerate() {
        match cache_fp.get_at(i, n) {
            Some(o) if o == h => {}
            // only a neighbour moved: its own style may have (a structural selector), its subtree
            // only if the sheets say so — the same case as a sibling the expansion below adds
            Some(&o) if sib_moved_only(o, *h) && !keys_deep_for(sheets, dom, *n) => {
                changed.insert(*n);
                sib_only.insert(*n);
            }
            // only a neighbour moved, and a deep compound may reach its subtree
            Some(&o) if sib_moved_only(o, *h) => {
                changed.insert(*n);
                fp_changed.insert(*n);
                deep_sib.insert(*n);
            }
            Some(&o) => {
                changed.insert(*n);
                fp_changed.insert(*n);
                if (o as u32) == (*h as u32) {
                    own_only.insert(*n);
                }
            }
            _ => {
                changed.insert(*n);
                fp_changed.insert(*n);
            }
        }
    }
    let removed: Vec<NodeId> = cache_fp.removed_from(new_fp);
    // A moved node can change what a sibling matches — but only on the side the sheets' structural
    // selectors look at: `+`/`~`/`:nth-child` read the siblings BEFORE the subject (so the LATER ones
    // move), `:nth-last-*` the ones after it (EARLIER ones move). `:first/:last/:only-child` need nothing
    // beyond the neighbours, whose fingerprints (which hold their prev/next ids) already moved.
    if cache_sib & (SIB_LATER | SIB_EARLIER) != 0 {
        let keys = SibKeys::of(sheets);
        let snapshot = changed.clone();
        // nodes that need no expansion on their own account (see `left_rel`); only when no earlier
        // sibling matters (`:nth-last-*` etc. would have cleared `rel_ok`, but the flag says so too)
        let quiet: std::collections::HashSet<NodeId> = match left_rel {
            Some((old, new)) if cache_sib & SIB_EARLIER == 0 && keys.rel_ok => snapshot
                .iter()
                .copied()
                .filter(|n| own_only.contains(n) && old.get(n) == new.get(n))
                .collect(),
            _ => std::collections::HashSet::new(),
        };
        let parents: std::collections::HashSet<NodeId> = snapshot
            .iter()
            .filter(|c| !quiet.contains(c))
            .filter_map(|&c| dom.parent(c))
            .collect();
        for p in parents {
            let kids: Vec<NodeId> = dom.children(p).collect();
            let first = kids
                .iter()
                .position(|k| snapshot.contains(k) && !quiet.contains(k));
            let last = kids
                .iter()
                .rposition(|k| snapshot.contains(k) && !quiet.contains(k));
            let (Some(first), Some(last)) = (first, last) else {
                continue;
            };
            let from = if cache_sib & SIB_EARLIER != 0 {
                0
            } else {
                first
            };
            let to = if cache_sib & SIB_LATER != 0 {
                kids.len()
            } else {
                last + 1
            };
            let mut stable: Vec<NodeId> = Vec::new();
            for &k in &kids[..from] {
                if !snapshot.contains(&k) && cache_fp.contains_node(&k) {
                    stable.push(k);
                }
            }
            for &k in &kids[from..to] {
                let deep = !snapshot.contains(&k) && keys.deep_candidate_given(dom, k, &stable);
                if !snapshot.contains(&k) && cache_fp.contains_node(&k) {
                    stable.push(k);
                }
                if snapshot.contains(&k) {
                    changed.insert(k);
                } else if keys.candidate(dom, k) {
                    if deep {
                        deep_sib.insert(k);
                    }
                    match settle.as_deref_mut() {
                        Some(v) if !deep => v.push(k),
                        _ => {
                            if !deep {
                                sib_only.insert(k);
                            }
                            changed.insert(k);
                        }
                    }
                }
            }
        }
    }
    changed.extend(extra.iter().copied());
    // A node named only by a sheet-rule hit (a rule that newly matches it) is listed per ELEMENT: its descendants are listed too when they are affected, so it
    // only needs its subtree walked if its own style moves, exactly like a sibling.
    sib_only.extend(
        selfish_extra
            .iter()
            .copied()
            .filter(|n| !fp_changed.contains(n)),
    );
    if ignore_html {
        if let Some(de) = dom.children(dom.root()).find(|&c| dom.is_element(c)) {
            if !extra.contains(&de) {
                changed.remove(&de);
            }
        }
    }
    if changed.len() * 3 > new_fp.len().max(3) {
        if env_on("MANUK_INCR_TRACE") {
            eprintln!(
                "INCR plan: full, {} nodes after expansion of {}",
                changed.len(),
                new_fp.len()
            );
        }
        return None;
    }
    // `<html>` itself moved -> the root font size (every `rem`) may have moved with it.
    if let Some(de) = dom.children(dom.root()).find(|&c| dom.is_element(c)) {
        if changed.contains(&de) {
            if env_on("MANUK_INCR_TRACE") {
                eprintln!(
                    "INCR plan: full, <html> changed: attrs={:?}",
                    dom.element(de).map(|e| e
                        .attrs
                        .iter()
                        .map(|a| format!(
                            "{}={}",
                            a.name,
                            a.value.chars().take(24).collect::<String>()
                        ))
                        .collect::<Vec<_>>())
                );
            }
            return None;
        }
    }
    let mut roots = Vec::new();
    for &c in &changed {
        let mut cur = dom.parent(c);
        let mut covered = false;
        while let Some(p) = cur {
            if changed.contains(&p) && !sib_only.contains(&p) {
                covered = true;
                break;
            }
            cur = dom.parent(p);
        }
        if !covered {
            roots.push(c);
        }
    }
    if env_on("MANUK_INCR_TRACE") {
        for &r in &roots {
            let sz = dom.flat_descendants(r).len();
            if sz > 1000 {
                if let Some(el) = dom.element(r) {
                    for (k, subj, l, anc, _) in &SibKeys::of(sheets).deep {
                        if SibKeys::key_matches(k, el) && SibKeys::ancestors_match(dom, r, anc) {
                            eprintln!("INCR rootdeep key={k:?} subj={subj:?} left={l:?}");
                        }
                    }
                }
                eprintln!(
                    "INCR rootwhy size={sz} fp_changed={} sib_only={} extra={} selfish={} parent_in_changed={}",
                    fp_changed.contains(&r),
                    sib_only.contains(&r),
                    extra.contains(&r),
                    selfish_extra.contains(&r),
                    dom.parent(r).is_some_and(|p| changed.contains(&p))
                );
            }
        }
    }
    if let Some(out) = selective {
        out.extend(
            roots
                .iter()
                .copied()
                .filter(|r| deep_sib.contains(r) && !extra.contains(r)),
        );
    }
    if let Some(out) = prunable {
        out.extend(
            roots
                .iter()
                .copied()
                .filter(|r| sib_only.contains(r) && !fp_changed.contains(r)),
        );
    }
    Some((roots, removed, changed))
}

/// The counters are process-global, so the tests that diff them take turns.
#[cfg(test)]
pub(crate) static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// A process-global counter; in test builds it counts per thread, so a test that diffs it is not
/// disturbed by another test running a pass in parallel (the cascade bumps it on the calling thread).
pub(crate) struct Ctr {
    #[cfg(not(test))]
    v: std::sync::atomic::AtomicU64,
    #[cfg(test)]
    idx: usize,
}

#[cfg(test)]
thread_local! {
    static TL_CTRS: [std::cell::Cell<u64>; 4] = const { [const { std::cell::Cell::new(0) }; 4] };
}

impl Ctr {
    #[cfg(not(test))]
    const fn new(_idx: usize) -> Ctr {
        Ctr {
            v: std::sync::atomic::AtomicU64::new(0),
        }
    }
    #[cfg(test)]
    const fn new(idx: usize) -> Ctr {
        Ctr { idx }
    }
    #[cfg(not(test))]
    pub(crate) fn fetch_add(&self, n: u64, o: std::sync::atomic::Ordering) -> u64 {
        self.v.fetch_add(n, o)
    }
    #[cfg(not(test))]
    pub(crate) fn load(&self, o: std::sync::atomic::Ordering) -> u64 {
        self.v.load(o)
    }
    #[cfg(test)]
    pub(crate) fn fetch_add(&self, n: u64, _o: std::sync::atomic::Ordering) -> u64 {
        TL_CTRS.with(|c| {
            let old = c[self.idx].get();
            c[self.idx].set(old + n);
            old
        })
    }
    #[cfg(test)]
    pub(crate) fn load(&self, _o: std::sync::atomic::Ordering) -> u64 {
        TL_CTRS.with(|c| c[self.idx].get())
    }
}

pub(crate) static INCR_PASSES: Ctr = Ctr::new(0);
pub(crate) static INCR_FULL: Ctr = Ctr::new(1);
pub(crate) static INCR_RESTYLED: Ctr = Ctr::new(2);
pub(crate) static INCR_MISMATCH: Ctr = Ctr::new(3);

/// `(incremental passes, full passes, nodes restyled by incremental passes, verify mismatches)`.
pub fn incr_stats() -> (u64, u64, u64, u64) {
    use std::sync::atomic::Ordering::Relaxed;
    (
        INCR_PASSES.load(Relaxed),
        INCR_FULL.load(Relaxed),
        INCR_RESTYLED.load(Relaxed),
        INCR_MISMATCH.load(Relaxed),
    )
}

/// The incremental MinimalCascade (the agent's cascade) must give, after every kind of script mutation,
/// exactly the style map the full cascade gives; the full arm is a fresh thread (the cache is
/// thread-local, so an empty cache can only do the full walk).
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MinimalCascade, StyleMap};

    /// USABLE.1.b…c.c.b: the positional table answers every planner question exactly as the hash map
    /// does — same shape (all positional hits), a node inserted, one removed, a reordering.
    #[test]
    fn fp_table_answers_like_fp_map() {
        let old: Vec<(NodeId, u64)> = (1..=50u64).map(|i| (NodeId(i), i * 7)).collect();
        let mut news: Vec<Vec<(NodeId, u64)>> = vec![old.clone()];
        let mut ins = old.clone();
        ins.insert(10, (NodeId(99), 1));
        ins[30].1 = 0;
        news.push(ins);
        let mut rm = old.clone();
        rm.remove(3);
        news.push(rm);
        let mut rev = old.clone();
        rev.reverse();
        news.push(rev);
        let map = fp_map(old.clone());
        for (k, new) in news.iter().enumerate() {
            let t = FpTable::new(old.clone(), false);
            for (i, (n, _)) in new.iter().enumerate() {
                assert_eq!(t.get_at(i, n), map.get_at(i, n), "case {k} node {n:?}");
                assert_eq!(t.contains_node(n), map.contains_node(n));
            }
            let (mut a, mut b) = (t.removed_from(new), map.removed_from(new));
            a.sort_by_key(|n| n.0);
            b.sort_by_key(|n| n.0);
            assert_eq!(a, b, "case {k}");
            assert_eq!(t.len(), map.len());
        }
        // the unchanged shape never builds the table
        let t = FpTable::new(old.clone(), false);
        for (i, (n, _)) in old.iter().enumerate() {
            t.get_at(i, n);
        }
        assert!(t.removed_from(&old).is_empty());
        assert!(t.map.get().is_none());
    }

    const HTML: &str = "<html><head><style>\
        .a .b { color: red } .open > p { margin-left: 7px } li + li { padding-top: 3px }\
        li:nth-child(odd) { font-weight: 700 } li:last-child { color: blue } p:empty { display: none }\
        div { opacity: .5 }\
        </style></head><body>\
        <div id=m class=a><span class=b>x</span><span id=s>y</span></div>\
        <ul id=l><li>1</li><li>2</li><li>3</li></ul>\
        <div id=o><p>t</p><p></p></div></body></html>";

    fn by_id(dom: &Dom, id: &str) -> NodeId {
        dom.descendants(dom.root())
            .find(|&n| dom.element(n).and_then(|e| e.id()) == Some(id))
            .unwrap()
    }

    fn full_fresh(dom: &Dom, sheets: &[Stylesheet]) -> StyleMap {
        std::thread::scope(|s| {
            s.spawn(|| MinimalCascade.cascade_incremental(dom, sheets, 800.0, 600.0))
                .join()
                .unwrap()
        })
    }

    /// Returns the number of nodes the incremental pass restyled.
    fn check(dom: &Dom, sheets: &[Stylesheet], what: &str) -> u64 {
        let before = incr_stats();
        let inc = MinimalCascade.cascade_incremental(dom, sheets, 800.0, 600.0);
        let after = incr_stats();
        let full = full_fresh(dom, sheets);
        assert_eq!(inc.len(), full.len(), "{what}: node count");
        for (n, cs) in &full {
            assert!(
                inc.get(n) == Some(cs),
                "{what}: node {:?} <{}> differs from the full cascade",
                n,
                dom.tag_name(*n).unwrap_or("#text")
            );
        }
        assert_eq!(after.0, before.0 + 1, "{what}: pass was not incremental");
        after.2 - before.2
    }

    /// PERF.1.2.b.b.b.a: a node whose OWN style moved carries its children along only while the style
    /// keeps moving (a non-inherited property stops at the node; an inherited one reaches the leaves),
    /// and a sibling of a moved node settles alone unless a compound that can move its descendants
    /// names it. Every pass must still equal the full cascade.
    #[test]
    fn pruned_restyle_stops_where_the_style_stops_and_equals_full() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let kids: String = (0..40).map(|i| format!("<p><b>{i}</b></p>")).collect();
        let html = format!(
            "<html><head><style>.pad {{ padding: 3px }} .hot {{ color: red }} \
             .k + .k {{ margin-top: 2px }} .k:first-child {{ margin-bottom: 1px }}</style></head><body>\
             <div id=w><div id=b>{kids}</div><div class=k id=k1>a</div><div class=k id=k2>b</div></div></body></html>"
        );
        let mut dom = manuk_html::parse(&html);
        let sheets = MinimalCascade::collect_style_elements(&dom);
        let _ = MinimalCascade.cascade_incremental(&dom, &sheets, 800.0, 600.0);
        let subtree = dom.flat_descendants(by_id(&dom, "b")).len() as u64;
        let b = by_id(&dom, "b");
        dom.set_attr(b, "class", "pad");
        let walked = check(
            &dom,
            &sheets,
            "non-inherited property on a big subtree root",
        );
        assert!(
            walked * 2 < subtree, // #b + its 40 children; the 80 grandchildren are skipped
            "padding moved on #b only, but {walked} nodes were re-derived (subtree {subtree})"
        );
        dom.set_attr(b, "class", "hot");
        let walked = check(&dom, &sheets, "inherited property reaches every descendant");
        assert!(
            walked >= subtree,
            "color is inherited: expected >= {subtree}, got {walked}"
        );
        let k1 = by_id(&dom, "k1");
        dom.set_attr(k1, "class", "k hot");
        check(&dom, &sheets, "sibling-sensitive neighbour");
        let w = by_id(&dom, "w");
        let nk = dom.create_element("div");
        dom.set_attr(nk, "class", "k");
        let k1n = by_id(&dom, "k1");
        dom.insert_before(w, nk, k1n);
        check(&dom, &sheets, "sibling inserted before .k + .k");
    }

    #[test]
    fn incremental_minimal_cascade_equals_full_after_mutations() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut dom = manuk_html::parse(HTML);
        let sheets = MinimalCascade::collect_style_elements(&dom);
        let _ = MinimalCascade.cascade_incremental(&dom, &sheets, 800.0, 600.0); // full, primes
        let total = dom.flat_descendants(dom.root()).len() as u64;

        let m = by_id(&dom, "m");
        dom.set_attr(m, "class", "");
        check(&dom, &sheets, "class removed (descendant selector)");
        dom.set_attr(m, "class", "a");
        check(&dom, &sheets, "class restored");
        let o = by_id(&dom, "o");
        dom.set_attr(o, "class", "open");
        check(&dom, &sheets, "class added (child combinator)");
        let l = by_id(&dom, "l");
        let li = dom.create_element("li");
        let t = dom.create_text("4");
        dom.append_child(li, t);
        dom.append_child(l, li);
        check(&dom, &sheets, "li appended (sibling + nth + last-child)");
        let first = dom.first_child(l).unwrap();
        dom.detach(first);
        check(&dom, &sheets, "first li removed (nth-child parity flips)");
        let p2 = dom.children(o).nth(1).unwrap();
        let tx = dom.create_text("now not empty");
        dom.append_child(p2, tx);
        check(&dom, &sheets, "text added to an empty p (:empty)");
        let s = by_id(&dom, "s");
        dom.set_attr(s, "style", "color: green; opacity: .25");
        let walked = check(&dom, &sheets, "inline style on a leaf");
        assert!(
            walked * 2 < total,
            "a one-leaf change restyled {walked} of {total} nodes"
        );
    }

    const HTML2: &str = "<html><head><style>.x ~ i { color: red } b { margin-top: 2px }</style></head><body>\
        <div id=c><u>1</u><u id=x>2</u><i>3</i><i>4</i><i>5</i></div><p id=q class=k>z</p></body></html>";

    #[test]
    fn later_sibling_expansion_and_appended_sheet_equal_full() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut dom = manuk_html::parse(HTML2);
        let mut sheets = MinimalCascade::collect_style_elements(&dom);
        let _ = MinimalCascade.cascade_incremental(&dom, &sheets, 800.0, 600.0);
        // `~`: an earlier sibling gaining the class restyles every later one
        let x = by_id(&dom, "x");
        dom.set_attr(x, "class", "x");
        check(&dom, &sheets, "class on an earlier sibling (~)");
        let u1 = dom.first_child(by_id(&dom, "c")).unwrap();
        dom.set_attr(u1, "class", "x");
        check(&dom, &sheets, "class on the first sibling (~)");
        // a sheet appended after the cached ones: only what its rules match is re-walked
        let extra = Stylesheet::parse(".k { color: green } i { opacity: .3 }");
        sheets.push(extra);
        let before = incr_stats();
        let inc = MinimalCascade.cascade_incremental(&dom, &sheets, 800.0, 600.0);
        let after = incr_stats();
        let full = full_fresh(&dom, &sheets);
        assert!(inc == full, "appended sheet: differs from the full cascade");
        assert_eq!(
            after.0,
            before.0 + 1,
            "appended sheet: pass was not incremental"
        );
        // a sheet inserted in the middle of the list, then the first one removed
        sheets.insert(1, Stylesheet::parse("u { opacity: .5 } #q { color: blue }"));
        check(&dom, &sheets, "sheet inserted mid-list");
        sheets.remove(0);
        check(&dom, &sheets, "first sheet removed");
    }

    /// USABLE.1.b.a: a bare non-subject sensitive compound (`i ~ * .tgt`) used to make EVERY later
    /// sibling of a changed node re-walk whole (apnews: two 11-13k-node subtrees, ~2.5 s per pass).
    /// A later sibling whose subtree holds nothing the subject (`.tgt`) could match settles alone; one
    /// that does hold it is still re-walked, and both equal the full cascade.
    #[test]
    fn bare_deep_sibling_compound_does_not_rewalk_subtrees_without_a_subject() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let spans = "<span>x</span>".repeat(60);
        let html = format!(
            "<html><head><style>i ~ * .tgt {{ color: red }}</style></head><body>\
             <i id=f></i><i id=g></i><div id=big>{spans}</div><div id=hit><b class=tgt>t</b></div></body></html>"
        );
        let mut dom = manuk_html::parse(&html);
        let sheets = MinimalCascade::collect_style_elements(&dom);
        let _ = MinimalCascade.cascade_incremental(&dom, &sheets, 800.0, 600.0);
        let (body, f) = (dom.parent(by_id(&dom, "g")).unwrap(), by_id(&dom, "f"));
        dom.remove_child(body, f);
        let walked = check(&dom, &sheets, "first sibling removed");
        // #big (61 nodes) must not be re-walked; #hit (3) holds a `.tgt` and may be
        assert!(
            walked < 30,
            "re-walked {walked} nodes: #big was walked whole"
        );
    }

    /// USABLE.1.b.a.a: `* ~ *  .tgt` — inserting a sibling AFTER an existing earlier one cannot move any
    /// later sibling's match (it still has an earlier sibling), so the later subtree (which DOES hold a
    /// `.tgt`) is not re-walked; inserting at the front can (the old first child gains an earlier one).
    #[test]
    fn exact_sibling_status_spares_subtrees_when_an_earlier_sibling_stays() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let spans = "<span><b class=tgt>t</b></span>".repeat(40);
        let html = format!(
            "<html><head><style>.w * ~ * .tgt {{ color: red }}</style></head><body><div class=w>\
             <i id=a></i><i id=c></i><i id=b></i><div id=big>{spans}</div></div></body></html>"
        );
        let mut dom = manuk_html::parse(&html);
        let sheets = MinimalCascade::collect_style_elements(&dom);
        let _ = MinimalCascade.cascade_incremental(&dom, &sheets, 800.0, 600.0);
        let w = dom.parent(by_id(&dom, "a")).unwrap();
        let x = dom.create_element("u");
        dom.insert_before(w, x, by_id(&dom, "b"));
        let walked = check(&dom, &sheets, "inserted between c and b");
        assert!(
            walked < 30,
            "re-walked {walked} nodes: #big was walked whole"
        );
        // at the front the old first child gains an earlier sibling: still equal to the full cascade
        let x2 = dom.create_element("u");
        dom.insert_before(w, x2, by_id(&dom, "a"));
        check(&dom, &sheets, "inserted at the front");
    }

    #[test]
    fn html_class_flip_restyles_only_what_the_classes_reach() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut dom = manuk_html::parse(
            "<html class=nojs><head><style>.js .k { color: red } .nojs .k { color: blue } \
             .z:not(.js) { opacity: .4 } .nojs .q { color: green } p { margin-top: 1px }</style></head><body>\
             <p class=k>a</p><p id=w class=z>b</p><p class=q>c</p><p>d</p><p>e</p><p>f</p><p>g</p>\
             <p>h</p><p>i</p><p>j</p></body></html>",
        );
        let sheets = MinimalCascade::collect_style_elements(&dom);
        let _ = MinimalCascade.cascade_incremental(&dom, &sheets, 800.0, 600.0);
        let html = dom
            .children(dom.root())
            .find(|&c| dom.is_element(c))
            .unwrap();
        dom.set_attr(html, "class", "js");
        let walked = check(&dom, &sheets, "html class nojs -> js");
        assert!(walked <= 10, "html class flip re-walked {walked} nodes");
        dom.set_attr(html, "class", "js other");
        check(&dom, &sheets, "html gains a class no rule names");
    }

    #[test]
    fn html_class_flip_that_changes_html_style_is_still_exact() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut dom = manuk_html::parse(
            "<html class=nojs><head><style>.js { color: red; font-size: 20px } .nojs { color: blue } \
             .js .k { opacity: .5 }</style></head><body><p class=k>a</p><p>b</p><p>c</p><p>d</p>\
             <p>e</p><p>f</p><p>g</p><p>h</p></body></html>",
        );
        let sheets = MinimalCascade::collect_style_elements(&dom);
        let _ = MinimalCascade.cascade_incremental(&dom, &sheets, 800.0, 600.0);
        let html = dom
            .children(dom.root())
            .find(|&c| dom.is_element(c))
            .unwrap();
        dom.set_attr(html, "class", "js");
        let inc = MinimalCascade.cascade_incremental(&dom, &sheets, 800.0, 600.0);
        let full = full_fresh(&dom, &sheets);
        assert!(
            inc == full,
            "html style changed: the pass must not reuse the children"
        );
    }

    #[test]
    fn has_selector_follows_a_descendant_change() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut dom = manuk_html::parse(
            "<html><head><style>.w:has(.x) { color: red } .w:has(> i) { opacity: .5 }</style></head><body>\
             <div class=w id=w><span id=s>a</span></div><p>1</p><p>2</p><p>3</p><p>4</p><p>5</p><p>6</p><p>7</p></body></html>",
        );
        let sheets = MinimalCascade::collect_style_elements(&dom);
        let _ = MinimalCascade.cascade_incremental(&dom, &sheets, 800.0, 600.0);
        let s = by_id(&dom, "s");
        dom.set_attr(s, "class", "x");
        let inc = MinimalCascade.cascade_incremental(&dom, &sheets, 800.0, 600.0);
        assert!(
            inc == full_fresh(&dom, &sheets),
            ":has(.x) after a class flip"
        );
        let w = by_id(&dom, "w");
        let i = dom.create_element("i");
        dom.append_child(w, i);
        let inc = MinimalCascade.cascade_incremental(&dom, &sheets, 800.0, 600.0);
        assert!(
            inc == full_fresh(&dom, &sheets),
            ":has(> i) after an insert"
        );
    }

    #[test]
    fn data_attribute_and_style_flips_on_html_are_exact_and_cheap() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut dom = manuk_html::parse(
            "<html data-theme=light><head><style>[data-theme=dark] .k { color: white } \
             [data-theme=light] .k { color: black } [data-theme=light] .m { opacity: .8 } p { margin-top: 1px }</style></head><body>\
             <p class=k>a</p><p class=m>b</p><p>c</p><p>d</p><p>e</p><p>f</p><p>g</p><p>h</p><p>i</p><p>j</p></body></html>",
        );
        let sheets = MinimalCascade::collect_style_elements(&dom);
        let _ = MinimalCascade.cascade_incremental(&dom, &sheets, 800.0, 600.0);
        let html = dom
            .children(dom.root())
            .find(|&c| dom.is_element(c))
            .unwrap();
        dom.set_attr(html, "data-theme", "dark");
        let walked = check(&dom, &sheets, "data-theme light -> dark");
        assert!(walked <= 10, "data-theme flip re-walked {walked} nodes");
        // the style attribute on <html> moves its own style and what inherits it: still exact
        dom.set_attr(html, "style", "color: red");
        let inc = MinimalCascade.cascade_incremental(&dom, &sheets, 800.0, 600.0);
        assert!(inc == full_fresh(&dom, &sheets), "inline style on <html>");
    }
}

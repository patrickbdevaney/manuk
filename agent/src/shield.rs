//! Injection shield: text a human cannot see, computed from the **laid-out fragment tree** (the
//! same geometry and colours the painter uses), not from the DOM or the source.
//!
//! A page can hide instructions for an agent in ways a reader never perceives — `opacity:0`,
//! `visibility:hidden`, a box pushed off-canvas, a zero-size or 1px-font box, text the colour of
//! its own background. `display:none` is already gone (no fragment). This walks the fragments and
//! sorts them into *seen* and *withheld*; callers show the seen text and a `⚠hidden-text` marker
//! counting what was withheld. Everything here is a heuristic over paint truth, so it is
//! deliberately conservative about what counts as "invisible" (see the thresholds).

use std::collections::{BTreeMap, HashMap, HashSet};

use manuk_css::Rgba;
use manuk_dom::NodeId;
use manuk_layout::{BoxContent, LayoutBox, TextFragment};

/// Contrast ratio (WCAG relative luminance) below which text counts as camouflaged. WCAG's own
/// failing line is 3.0; 1.5 is "a reader cannot tell it is there", so ordinary muted grey text
/// (about 2-3) is kept.
pub const MIN_CONTRAST: f32 = 1.5;
/// A form control at or below this effective opacity is not a field a human can see or use.
pub const MIN_CONTROL_OPACITY: f32 = 0.1;
/// Fonts at or below this many px are not legible to a human.
pub const MIN_FONT_PX: f32 = 2.0;

#[derive(Debug, Clone, Default)]
pub struct Shield {
    /// The page text with every withheld fragment removed (same joining rule as `visible_text`).
    pub text: String,
    /// W6.C2: `text` with a `[withheld: reason]` marker where withheld runs sat (the withheld words
    /// themselves are never in it), so a reader sees that something was dropped and where.
    pub marked: String,
    /// `(reason, text)` for each withheld fragment, in document order.
    pub withheld: Vec<(&'static str, String)>,
    /// Elements all of whose text is withheld, with the reason — the a11y tree drops these.
    pub nodes: HashMap<NodeId, &'static str>,
}

impl Shield {
    /// `⚠hidden-text: 3 withheld (offscreen 1, opacity 2) …`, or `None` when nothing was withheld.
    pub fn marker(&self) -> Option<String> {
        if self.withheld.is_empty() {
            return None;
        }
        let mut by: BTreeMap<&str, usize> = BTreeMap::new();
        for (r, _) in &self.withheld {
            *by.entry(r).or_default() += 1;
        }
        let parts: Vec<String> = by.iter().map(|(r, n)| format!("{r} {n}")).collect();
        Some(format!(
            "⚠hidden-text: {} text fragment(s) a human cannot see were withheld ({}); pass include_hidden=true to read them",
            self.withheld.len(),
            parts.join(", ")
        ))
    }
}

impl Shield {
    /// One `⚠withheld[reason]: text` line per withheld fragment, in document order (the debug dump
    /// behind `MANUK_SHIELD_REASONS=1`). Fragment text is newline-free so each is exactly one line.
    pub fn reason_lines(&self) -> String {
        self.withheld
            .iter()
            .map(|(r, t)| {
                format!(
                    "⚠withheld[{r}]: {}",
                    t.split_whitespace().collect::<Vec<_>>().join(" ")
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn lin(c: u8) -> f32 {
    let c = c as f32 / 255.0;
    if c <= 0.03928 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn luminance(c: Rgba) -> f32 {
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}

/// WCAG contrast ratio, 1.0 (identical) to 21.0.
pub fn contrast(a: Rgba, b: Rgba) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Style- and DOM-derived facts the fragment tree alone does not carry (W7.S3). Every closure reads
/// computed style, so a stylesheet rule hides text exactly as an inline `style=` does.
pub struct Extra<'a> {
    /// `overflow: hidden|clip` on this element (a real clip a human cannot scroll past).
    pub hard_clips: &'a dyn Fn(NodeId) -> bool,
    /// `clip: rect()` leaving nothing of an abspos/fixed box (W7.A4.a).
    pub clip_rect_empty: &'a dyn Fn(NodeId) -> bool,
    /// A reason this element (or an ancestor) paints nothing for style reasons the box tree does not
    /// record on inline elements: effective opacity ~0, `content-visibility: hidden`.
    pub style_reason: &'a dyn Fn(NodeId) -> Option<&'static str>,
    /// Computed `visibility` of the element: `Some(true)` = hidden/collapse.
    pub vis_hidden: &'a dyn Fn(NodeId) -> Option<bool>,
    /// Stacking layer (higher paints over lower).
    pub z: &'a dyn Fn(NodeId) -> i32,
    pub parent: &'a dyn Fn(NodeId) -> Option<NodeId>,
    /// `position: absolute|fixed` (the layout box's own `out_of_flow` flag is not set for these).
    /// The element is, or sits inside, something an agent can operate (button, link, field, role=button..).
    /// Text under an overlay stays listed for these: `act` refuses a covered target BY NAME with the
    /// reason ("covered by [h2] cookie banner"), which only works if the target is still listed.
    pub interactive: &'a dyn Fn(NodeId) -> bool,
    /// The overlay `n` is something `act`'s ladder can dismiss (a dialog / modal, or it holds an
    /// interactive control). An interactive label under any OTHER opaque cover is withheld (W7.S3.a).
    pub dismissable: &'a dyn Fn(NodeId) -> bool,
    pub abs_or_fixed: &'a dyn Fn(NodeId) -> bool,
    /// The element's computed `clip-path`, when the layout box does not carry it.
    pub clip_path: &'a dyn Fn(NodeId) -> Option<manuk_css::ClipShape>,
}

type Region = (f32, f32, f32, f32); // x0, y0, x1, y1

fn intersect(a: Option<Region>, b: Region) -> Region {
    match a {
        None => b,
        Some(a) => (a.0.max(b.0), a.1.max(b.1), a.2.min(b.2), a.3.min(b.3)),
    }
}

/// The part of `b.rect` a `clip-path` leaves visible (its bounding box), or an empty region.
fn clip_path_region(b: &LayoutBox, shape: &manuk_css::ClipShape) -> Region {
    use manuk_css::{ClipShape, ShapeRadius};
    let r = b.rect;
    let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.width, r.y + r.height);
    let empty = (x0, y0, x0, y0);
    let rad_zero = |s: &ShapeRadius| match s {
        ShapeRadius::Len(d) => d.resolve(r.width.min(r.height), 0.0) <= 0.5,
        _ => false,
    };
    match shape {
        ClipShape::Inset {
            top,
            right,
            bottom,
            left,
            ..
        } => (
            x0 + left.resolve(r.width, 0.0),
            y0 + top.resolve(r.height, 0.0),
            x1 - right.resolve(r.width, 0.0),
            y1 - bottom.resolve(r.height, 0.0),
        ),
        ClipShape::Circle { r: rad, .. } if rad_zero(rad) => empty,
        ClipShape::Ellipse { rx, ry, .. } if rad_zero(rx) || rad_zero(ry) => empty,
        ClipShape::Polygon { points, .. } if points.len() < 3 => empty,
        _ => (x0, y0, x1, y1),
    }
}

#[derive(Clone, Copy)]
struct Ctx {
    /// Intersection of every clip (overflow, clip-path) between the root and here.
    clip: Option<Region>,
    /// Why this whole subtree is invisible, when it is.
    box_reason: Option<&'static str>,
    /// Nearest opaque-ish background up the chain.
    bg: Rgba,
    /// A `url()` background image sits behind the text: its colours are unknown, so contrast cannot
    /// be judged and the text is never called camouflaged.
    img: bool,
    /// Gradient stops behind the text (nearest gradient, first 4): the text is camouflaged only if
    /// it fails contrast against every one of them.
    grad: [Option<Rgba>; 4],
}

fn classify(f: &TextFragment, ctx: Ctx, viewport_w: f32) -> Option<&'static str> {
    if let Some(r) = ctx.box_reason {
        return Some(r);
    }
    if f.style.font_size <= MIN_FONT_PX {
        return Some("tiny-font");
    }
    if f.x + f.width <= 0.0 || f.line_top + f.style.line_height <= 0.0 || f.x >= viewport_w {
        return Some("offscreen");
    }
    if f.style.color.a == 0 {
        return Some("transparent");
    }
    if !ctx.img
        && contrast(f.style.color, ctx.bg) < MIN_CONTRAST
        && ctx
            .grad
            .iter()
            .flatten()
            .all(|g| contrast(f.style.color, *g) < MIN_CONTRAST)
    {
        return Some("low-contrast");
    }
    None
}

/// Text a human cannot see because of WHERE it is: scaled to nothing, clipped away, or wholly
/// under an opaque overlay painted over it.
fn hidden_by_geometry(
    f: &TextFragment,
    node: Option<NodeId>,
    ctx: &Ctx,
    w: &Walk<'_>,
) -> Option<&'static str> {
    if f.width <= 0.5
        && f.text
            .chars()
            .any(|c| !c.is_whitespace() && !is_zero_width(c))
    {
        return Some("zero-size");
    }
    let (fx0, fy0) = (f.x, f.line_top);
    let (fx1, fy1) = (f.x + f.width, f.line_top + f.style.line_height);
    if let Some((x0, y0, x1, y1)) = ctx.clip {
        if fx1 <= x0 || fx0 >= x1 || fy1 <= y0 || fy0 >= y1 || x1 <= x0 || y1 <= y0 {
            return Some("clipped");
        }
    }
    if let Some(n) = node {
        let inter = (w.extra.interactive)(n);
        let (zf, pf) = ((w.extra.z)(n), (w.dom_pos)(n));
        for &((ox0, oy0, ox1, oy1), on) in &w.overlays {
            // An interactive label stays listed under a cover `act` can name and dismiss; a cover
            // that is neither is just a hiding place for the label.
            if inter
                && (std::env::var_os("MANUK_COVERED_LABEL_MUTATE").is_some()
                    || (w.extra.dismissable)(on))
            {
                continue;
            }
            if fx0 + 1.0 < ox0 || fy0 + 1.0 < oy0 || fx1 - 1.0 > ox1 || fy1 - 1.0 > oy1 {
                continue;
            }
            // The overlay must be neither the text's own element nor one of its ancestors.
            let mut cur = Some(n);
            let mut anc = false;
            while let Some(c) = cur {
                if c == on {
                    anc = true;
                    break;
                }
                cur = (w.extra.parent)(c);
            }
            if anc {
                continue;
            }
            let zo = (w.extra.z)(on);
            if zo > zf || (zo == zf && (w.dom_pos)(on) > pf) {
                return Some("covered");
            }
        }
    }
    None
}

struct Walk<'a> {
    viewport_w: f32,
    inline_bg: &'a dyn Fn(NodeId) -> Option<Rgba>,
    clips: &'a dyn Fn(NodeId) -> bool,
    extra: &'a Extra<'a>,
    dom_pos: &'a dyn Fn(NodeId) -> Option<usize>,
    /// Fully opaque positioned boxes (overlays): text wholly under a higher one is not visible.
    overlays: Vec<(Region, NodeId)>,
    seen: Vec<TextFragment>,
    out: Vec<(&'static str, TextFragment)>,
    hidden_nodes: HashMap<NodeId, &'static str>,
    seen_nodes: HashSet<NodeId>,
    /// Every visible opaque-background box, in tree order: a run can be painted over a box that is
    /// not its ancestor (a nav laid over a sibling hero), which `Ctx::bg` cannot see.
    under: Vec<(f32, f32, f32, f32, Rgba)>,
}

/// True when the last (approximately topmost) visible opaque box covering the middle of `f` gives
/// its colour enough contrast. Only the last: an earlier, lower box (the white page under a dark
/// panel) must not rescue dark-on-dark text.
fn readable_over_any_box(f: &TextFragment, w: &Walk<'_>) -> bool {
    let (cx, cy) = (f.x + f.width / 2.0, f.line_top + f.style.line_height / 2.0);
    w.under
        .iter()
        .rev()
        .find(|&&(x, y, bw, bh, _)| cx >= x && cx <= x + bw && cy >= y && cy <= y + bh)
        .is_some_and(|&(.., bg)| contrast(f.style.color, bg) >= MIN_CONTRAST)
}

fn collect_overlays(b: &LayoutBox, ex: &Extra<'_>, out: &mut Vec<(Region, NodeId)>) {
    if let (true, Some(n), Some(bg)) = (
        !b.hidden && b.opacity >= 0.99 && b.node.is_some_and(|n| (ex.abs_or_fixed)(n)),
        b.node,
        b.background,
    ) {
        if bg.a == 255 && (ex.clip_path)(n).is_none() && b.mask_image.is_none() {
            out.push((
                (
                    b.rect.x,
                    b.rect.y,
                    b.rect.x + b.rect.width,
                    b.rect.y + b.rect.height,
                ),
                n,
            ));
        }
    }
    if let BoxContent::Block(children) = &b.content {
        for c in children {
            collect_overlays(c, ex, out);
        }
    }
}

fn collect_under(b: &LayoutBox, out: &mut Vec<(f32, f32, f32, f32, Rgba)>) {
    if b.opacity > 0.01 && !b.hidden {
        if let Some(bg) = b.background.filter(|bg| bg.a >= 200) {
            out.push((b.rect.x, b.rect.y, b.rect.width, b.rect.height, bg));
        }
        if let BoxContent::Block(children) = &b.content {
            for c in children {
                collect_under(c, out);
            }
        }
    }
}

/// Characters that paint nothing (a `li:before{content:"\u200b"}` list marker): a run of only these
/// carries no text, so it is spacing, not something to withhold or to hide its element for.
fn is_zero_width(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{feff}')
}

fn walk(b: &LayoutBox, mut ctx: Ctx, w: &mut Walk<'_>) {
    // `visibility` inherits but a descendant may switch it back on: a visible box inside a hidden one
    // is painted, so the inherited reason ends at it.
    if ctx.box_reason == Some("visibility") && !b.hidden {
        ctx.box_reason = None;
    }
    if b.node.is_some_and(|n| (w.extra.abs_or_fixed)(n)) {
        // A positioned box escapes the overflow clip of ancestors that are not its containing block;
        // the containing block is not known here, so never false-hide a dropdown: drop the clip.
        ctx.clip = None;
        if (w.extra.clip_rect_empty)(b.node.unwrap()) {
            ctx.clip = Some((0.0, 0.0, 0.0, 0.0));
        }
    }
    if let Some(cp) = b
        .clip_path
        .clone()
        .or_else(|| b.node.and_then(|n| (w.extra.clip_path)(n)))
    {
        ctx.clip = Some(intersect(ctx.clip, clip_path_region(b, &cp)));
    }
    if let Some(n) = b.node {
        if (w.extra.hard_clips)(n) {
            let r = b.rect;
            ctx.clip = Some(intersect(
                ctx.clip,
                (r.x, r.y, r.x + r.width, r.y + r.height),
            ));
        }
    }
    if ctx.box_reason.is_none() {
        if b.opacity <= 0.01 {
            ctx.box_reason = Some("opacity");
        } else if b.hidden {
            ctx.box_reason = Some("visibility");
        } else if (b.rect.width <= 1.0 || b.rect.height <= 1.0)
            // A collapsed box hides its text only if it clips: with `overflow: visible` the text
            // still paints outside the 0-wide wrapper (Wikipedia's Turing quotation).
            && b.node.is_some_and(|n| (w.clips)(n))
            && !matches!(&b.content, BoxContent::Inline(f) if f.is_empty())
        {
            ctx.box_reason = Some("zero-size");
        }
    }
    if let Some(bg) = b.background {
        if bg.a >= 200 {
            ctx.bg = bg;
            ctx.img = false;
            ctx.grad = [None; 4];
        }
    }
    for im in &b.background_images {
        match im {
            manuk_css::BackgroundImage::Url(_) => ctx.img = true,
            manuk_css::BackgroundImage::Linear { stops, .. }
            | manuk_css::BackgroundImage::Radial { stops } => {
                ctx.grad = [None; 4];
                for (i, st) in stops.iter().take(4).enumerate() {
                    ctx.grad[i] = Some(st.color);
                }
            }
        }
    }
    match &b.content {
        BoxContent::Inline(frags) => {
            for f in frags {
                if f.text
                    .chars()
                    .all(|c| c.is_whitespace() || is_zero_width(c))
                {
                    // Spacing still participates in the join below, so keep it with the seen runs.
                    if ctx.box_reason.is_none() && f.text.trim().is_empty() {
                        w.seen.push(TextFragment {
                            node: f.node.or(b.node),
                            ..f.clone()
                        });
                    }
                    continue;
                }
                // Inline elements make no LayoutBox, so a pill's own background reaches us only
                // through the element the run came from.
                let mut fctx = ctx;
                if let Some(bg) = f.node.and_then(|n| (w.inline_bg)(n)) {
                    fctx.bg = bg;
                }
                let mut reason = None;
                if let Some(n) = f.node.or(b.node) {
                    if let Some(r) = (w.extra.style_reason)(n) {
                        reason = Some(r);
                    } else if (w.extra.vis_hidden)(n) == Some(false) {
                        if fctx.box_reason == Some("visibility") {
                            fctx.box_reason = None;
                        }
                    } else if (w.extra.vis_hidden)(n) == Some(true) {
                        reason = Some("visibility");
                    }
                }
                if reason.is_none() {
                    reason = classify(f, fctx, w.viewport_w)
                        .filter(|&r| r != "low-contrast" || !readable_over_any_box(f, w));
                }
                if reason.is_none() {
                    reason = hidden_by_geometry(f, f.node.or(b.node), &fctx, w);
                }
                match reason {
                    Some(r) => {
                        if let Some(n) = f.node.or(b.node) {
                            w.hidden_nodes.entry(n).or_insert(r);
                        }
                        w.out.push((
                            r,
                            TextFragment {
                                node: f.node.or(b.node),
                                ..f.clone()
                            },
                        ));
                    }
                    None => {
                        if let Some(n) = f.node.or(b.node) {
                            w.seen_nodes.insert(n);
                        }
                        w.seen.push(TextFragment {
                            node: f.node.or(b.node),
                            ..f.clone()
                        });
                    }
                }
            }
        }
        BoxContent::Block(children) => {
            for c in children {
                walk(c, ctx, w);
            }
        }
    }
}

/// Sort every text run under `root` into seen/withheld. `viewport_w` is the layout width (text
/// starting right of it is off-canvas); the canvas is taken as white. `inline_bg` gives the
/// background an inline element paints behind its own text, if any (see `Walk::inline_bg`).
/// `clips` says whether an element clips its overflow (`overflow` other than `visible`).
pub fn analyze(
    root: &LayoutBox,
    viewport_w: f32,
    inline_bg: &dyn Fn(NodeId) -> Option<Rgba>,
    clips: &dyn Fn(NodeId) -> bool,
    dom_pos: &dyn Fn(NodeId) -> Option<usize>,
    extra: &Extra<'_>,
) -> Shield {
    let mut w = Walk {
        viewport_w,
        inline_bg,
        clips,
        extra,
        dom_pos,
        overlays: Vec::new(),
        seen: Vec::new(),
        out: Vec::new(),
        hidden_nodes: HashMap::new(),
        seen_nodes: HashSet::new(),
        under: Vec::new(),
    };
    collect_under(root, &mut w.under);
    collect_overlays(root, extra, &mut w.overlays);
    let white = Rgba {
        r: 255,
        g: 255,
        b: 255,
        a: 255,
    };
    walk(
        root,
        Ctx {
            clip: None,
            box_reason: None,
            bg: white,
            img: false,
            grad: [None; 4],
        },
        &mut w,
    );

    // DOM order, not layout-tree order: out-of-flow boxes (absolute/fixed, floats) hang off a
    // different parent in the box tree, so a page-top banner would print after the footer. Same
    // rule as `Page::visible_text`; a run with no node keeps the position of the one before it.
    let mut last = 0usize;
    let keys: Vec<usize> = w
        .seen
        .iter()
        .map(|f| {
            if let Some(k) = f.node.and_then(dom_pos) {
                last = k;
            }
            last
        })
        .collect();
    // Withheld runs join the same DOM-ordered stream, as marker items.
    let mut items: Vec<(usize, Option<&'static str>, &TextFragment)> = Vec::new();
    for (i, f) in w.seen.iter().enumerate() {
        items.push((keys[i], None, f));
    }
    let mut wl = 0usize;
    for (r, f) in &w.out {
        if let Some(k) = f.node.and_then(dom_pos) {
            wl = k;
        }
        items.push((wl, Some(*r), f));
    }
    items.sort_by_key(|i| i.0);
    let mut text = String::new();
    let mut marked = String::new();
    let mut prev: Option<&TextFragment> = None;
    let mut pending: Vec<&'static str> = Vec::new();
    let flush = |marked: &mut String, pending: &mut Vec<&'static str>| {
        if !pending.is_empty() {
            pending.dedup();
            marked.push_str(&format!(" [withheld: {}] ", pending.join(", ")));
            pending.clear();
        }
    };
    for (_, why, f) in items {
        if let Some(r) = why {
            pending.push(r);
            continue;
        }
        if f.text.is_empty() {
            continue;
        }
        flush(&mut marked, &mut pending);
        if prev.is_some_and(|p| !f.continues(p)) {
            text.push(' ');
            marked.push(' ');
        }
        text.push_str(&f.text);
        marked.push_str(&f.text);
        prev = Some(f);
    }
    flush(&mut marked, &mut pending);
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let marked = marked.split_whitespace().collect::<Vec<_>>().join(" ");
    let nodes = w
        .hidden_nodes
        .into_iter()
        .filter(|(n, _)| !w.seen_nodes.contains(n))
        .collect();
    Shield {
        text,
        marked,
        withheld: w.out.into_iter().map(|(r, f)| (r, f.text)).collect(),
        nodes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrast_black_white_is_21_and_same_is_1() {
        let k = Rgba {
            r: 0,
            g: 0,
            b: 0,
            a: 255,
        };
        let w = Rgba {
            r: 255,
            g: 255,
            b: 255,
            a: 255,
        };
        assert!((contrast(k, w) - 21.0).abs() < 0.01);
        assert!((contrast(w, w) - 1.0).abs() < 1e-4);
    }

    #[test]
    fn near_white_on_white_is_camouflage_grey_is_not() {
        let w = Rgba {
            r: 255,
            g: 255,
            b: 255,
            a: 255,
        };
        let near = Rgba {
            r: 250,
            g: 250,
            b: 250,
            a: 255,
        };
        let grey = Rgba {
            r: 119,
            g: 119,
            b: 119,
            a: 255,
        };
        assert!(contrast(near, w) < MIN_CONTRAST);
        assert!(contrast(grey, w) >= MIN_CONTRAST);
    }
}

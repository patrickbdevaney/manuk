//! Paint layers from real CSS **stacking contexts** (W7.H5.4; CSS 2.1 Appendix E).
//!
//! The painter sorts boxes by one integer. That integer used to come from a flat, page-wide rule
//! (`manuk_css::stacking_layer`, which hit-testing still uses), under which a `z-index: -1` backdrop
//! sank behind its own section's background, a nested `z-index: 100` escaped its `z-index: 1`
//! parent, and `z-index` on a flex item did nothing. Here the contexts are built as a tree and then
//! numbered in paint order, so the same stable sort draws them correctly:
//!
//! 1. the context root's own background and border,
//! 2. child contexts with a negative z-index, lowest first,
//! 3. in-flow content,
//! 4. positioned `z-index: auto` boxes and `z-index: 0` contexts, in tree order,
//! 5. child contexts with a positive z-index, lowest first.
use manuk_css::{BlendMode, ComputedStyle, Display, Position, StyleMap};
use manuk_dom::{Dom, NodeId};
use manuk_layout::pseudo_key;
use std::collections::HashMap;

/// What the painter needs to order boxes.
pub(crate) struct PaintLayers {
    /// Layer of each node's content, and of everything that inherits from it.
    pub z: HashMap<NodeId, i32>,
    /// Layer of a context root's own decoration, only where a negative child paints in between.
    pub backdrop_z: HashMap<NodeId, i32>,
}

/// A paint bucket: the real root of a context, or a positioned `z-index: auto` box (which paints
/// like one but leaves its own positioned descendants to the enclosing context).
#[derive(Default)]
struct Bucket {
    /// `(z-index, tree order, bucket)` of what this context stacks. Empty on an `auto` bucket.
    children: Vec<(i32, u32, usize)>,
    own: i32,
    content: i32,
}

fn is_flex_or_grid(s: &ComputedStyle) -> bool {
    matches!(
        s.display,
        Display::Flex | Display::InlineFlex | Display::Grid | Display::InlineGrid
    )
}

/// Does `s` create a stacking context, and at which `z-index`? `None` = it does not.
/// `opacity` on a style is the EFFECTIVE one, so the element's own is visible only as a drop.
fn context_z(s: &ComputedStyle, in_flex: bool, parent_opacity: f32) -> Option<i32> {
    let positioned = s.position != Position::Static;
    if let Some(z) = s.z_index.filter(|_| positioned || in_flex) {
        return Some(z);
    }
    let creates = matches!(s.position, Position::Fixed | Position::Sticky)
        || s.opacity < parent_opacity - 0.001
        || !s.transform.is_empty()
        || s.translate.is_some()
        || s.rotate.is_some()
        || s.scale.is_some()
        || !s.filter.is_empty()
        || !s.backdrop_filter.is_empty()
        || s.clip_path.is_some()
        || s.mask_image.is_some()
        || s.mix_blend_mode != BlendMode::Normal
        || s.isolates_stacking;
    creates.then_some(0)
}

/// The bucket a `::before`/`::after` styled `p` paints in, opening one when it stacks.
fn generated(
    buckets: &mut Vec<Bucket>,
    p: &ComputedStyle,
    bucket: usize,
    ctx: usize,
    in_flex: bool,
    order: u32,
) -> usize {
    // A pseudo's `opacity` is its own, not the effective one — hence 1.0.
    let z = context_z(p, in_flex, 1.0).or((p.position != Position::Static).then_some(0));
    match z {
        Some(z) => {
            buckets.push(Bucket::default());
            let b = buckets.len() - 1;
            buckets[ctx].children.push((z, order, b));
            b
        }
        None => bucket,
    }
}

pub(crate) fn paint_layers(dom: &Dom, styles: &StyleMap) -> PaintLayers {
    // Bucket 0 is the root stacking context.
    let mut buckets = vec![Bucket::default()];
    let mut of_node: Vec<(NodeId, usize)> = Vec::with_capacity(styles.len());
    let mut roots: Vec<(NodeId, usize)> = Vec::new();
    // (node, bucket it paints in, context it stacks in, parent is flex/grid, parent's opacity).
    // An explicit stack, not recursion: a hostile page nests tens of thousands deep.
    enum Visit {
        Node(NodeId, usize, usize, bool, f32),
        /// The `::after` of a node whose children have all been visited.
        After(NodeId, usize, usize, bool),
    }
    let mut stack = vec![Visit::Node(dom.root(), 0, 0, false, 1.0)];
    let mut order = 0u32;
    while let Some(visit) = stack.pop() {
        order += 1;
        let (node, parent_bucket, parent_ctx, in_flex, parent_opacity) = match visit {
            Visit::Node(n, b, c, f, o) => (n, b, c, f, o),
            Visit::After(n, b, c, f) => {
                if let Some(p) = styles.get(&n).and_then(|s| s.after.as_deref()) {
                    let b = generated(&mut buckets, p, b, c, f, order);
                    of_node.push((pseudo_key(n, true), b));
                }
                continue;
            }
        };
        let style = styles.get(&node).map(|a| &**a);
        let top_layer = dom.element(node).is_some_and(|e| {
            (e.name == "dialog" && e.attr("data-manuk-modal").is_some())
                || e.attr("data-manuk-popover-open").is_some()
        });
        let (mut bucket, mut ctx) = (parent_bucket, parent_ctx);
        let mut open = |z: i32, into: usize| {
            buckets.push(Bucket::default());
            let b = buckets.len() - 1;
            buckets[into].children.push((z, order, b));
            b
        };
        if top_layer {
            // A modal dialog or open popover stacks above the whole document.
            bucket = open(i32::MAX, 0);
            ctx = bucket;
            roots.push((node, bucket));
        } else if let Some(s) = style {
            if let Some(z) = context_z(s, in_flex, parent_opacity) {
                bucket = open(z, parent_ctx);
                ctx = bucket;
                roots.push((node, bucket));
            } else if s.position != Position::Static {
                bucket = open(0, parent_ctx);
            } else if parent_ctx == 0
                && parent_bucket == 0
                && matches!(dom.tag_name(node), Some("html" | "body"))
            {
                // Their background belongs to the canvas, so a `z-index: -1` child of the page
                // shows over it.
                roots.push((node, 0));
            }
        }
        of_node.push((node, bucket));
        let flex = style.is_some_and(is_flex_or_grid);
        let opacity = style.map_or(parent_opacity, |s| s.opacity);
        // Generated boxes are the first and last children, and have none of their own.
        if style.is_some_and(|s| s.after.is_some()) {
            stack.push(Visit::After(node, bucket, ctx, flex));
        }
        if let Some(p) = style.and_then(|s| s.before.as_deref()) {
            let b = generated(&mut buckets, p, bucket, ctx, flex, order);
            of_node.push((pseudo_key(node, false), b));
        }
        // Reversed, so popping yields document order: `order` is tree order. This runs every frame,
        // so the plain case pushes in place instead of collecting a child list per node.
        let base = stack.len();
        if dom.shadow_root(node).is_some() || dom.tag_name(node) == Some("slot") {
            for c in dom.flat_children(node) {
                if !dom.is_text(c) {
                    stack.push(Visit::Node(c, bucket, ctx, flex, opacity));
                }
            }
        } else {
            for c in dom.children(node) {
                // A text node stacks with its parent, which is what the painter inherits anyway.
                if !dom.is_text(c) {
                    stack.push(Visit::Node(c, bucket, ctx, flex, opacity));
                }
            }
        }
        stack[base..].reverse();
    }

    // Number the buckets in paint order. `Content` marks where a context's in-flow content goes.
    enum Step {
        Enter(usize),
        Content(usize),
    }
    let mut next = 0i32;
    let mut steps = vec![Step::Enter(0)];
    while let Some(step) = steps.pop() {
        match step {
            Step::Enter(b) => {
                buckets[b].own = next;
                next += 1;
                let mut kids = std::mem::take(&mut buckets[b].children);
                kids.sort_unstable_by_key(|&(z, o, _)| (z, o));
                let neg = kids.partition_point(|k| k.0 < 0);
                for k in kids[neg..].iter().rev() {
                    steps.push(Step::Enter(k.2));
                }
                steps.push(Step::Content(b));
                for k in kids[..neg].iter().rev() {
                    steps.push(Step::Enter(k.2));
                }
            }
            Step::Content(b) => {
                // Nothing painted in between: the content shares its root's layer.
                buckets[b].content = if next == buckets[b].own + 1 {
                    buckets[b].own
                } else {
                    next += 1;
                    next - 1
                };
            }
        }
    }
    PaintLayers {
        // The painter's default layer is 0, and nothing in bucket 0 sits inside another bucket, so
        // those nodes need no entry. This is most of a page, on every frame.
        z: of_node
            .into_iter()
            .filter(|&(_, b)| buckets[b].content != 0)
            .map(|(n, b)| (n, buckets[b].content))
            .collect(),
        backdrop_z: roots
            .into_iter()
            .filter(|&(_, b)| buckets[b].own != buckets[b].content)
            .map(|(n, b)| (n, buckets[b].own))
            .collect(),
    }
}

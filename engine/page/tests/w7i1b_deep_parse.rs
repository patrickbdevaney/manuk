//! **W7.I1.b — a pathologically DEEP parsed document must not overflow the stack.**
//!
//! creaturecock.com frames `intro/cc.mp4`; the frame loader handed the MP4 bytes to the HTML
//! parser, every stray `<` opened an element that never closed, and the ~1,700-level tree overflowed
//! the recursive cascade (`MinimalCascade::cascade_node`) on the main thread: SIGABRT, CRASH row in
//! every W7.I1 sweep run. Blink caps the parser at 512 levels (`kMaximumHTMLParserDOMTreeDepth`):
//! past that, a node attaches to its parent's parent, so the tree comes out wide instead of deep.
//!
//! RED before the fix: the parsed depth is 5,000 (assertion below), and loading it dies with
//! `has overflowed its stack`, aborting the whole test binary.
//!
//! ⚠ The load runs on a 64 MiB thread, not 8 MiB, and that is about the BUILD, not the cap: an
//! unoptimised test build spends ~16 KB of stack per block level in layout (measured: 512 levels
//! overflow 8 MiB in debug), the shipped release build a fraction of that. 5,000 uncapped levels
//! still overflow 64 MiB in debug, so the gate stays red without the cap; the release binary on the
//! real 8 MiB main thread is checked by re-running the crash URLs (W7.I1.b journal line).

use manuk_text::FontContext;

const NEST: usize = 5000;

fn max_depth(dom: &manuk_dom::Dom) -> usize {
    let mut best = 0;
    for n in dom.descendants(dom.root()) {
        let mut d = 0;
        let mut cur = n;
        while let Some(p) = dom.parent(cur) {
            d += 1;
            cur = p;
        }
        best = best.max(d);
    }
    best
}

#[test]
fn the_parser_caps_tree_depth_at_512() {
    let html = format!(
        "<!doctype html><html><body>{}</body></html>",
        "<div>x".repeat(NEST)
    );
    let dom = manuk_html::parse(&html);
    let depth = max_depth(&dom);
    println!("W7I1B-PARSE depth={depth}");
    assert!(
        depth <= manuk_html::MAX_PARSER_TREE_DEPTH,
        "parsed depth {depth} exceeds the cap"
    );
}

#[test]
fn five_thousand_unclosed_elements_load_without_a_stack_overflow() {
    let html = format!(
        "<!doctype html><html><body>{}<p id=end>end</p></body></html>",
        "<div>x".repeat(NEST)
    );
    let (depth, divs, end) = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let fonts = FontContext::new();
            let page = manuk_page::Page::load(&html, "https://deep.test/", &fonts, 800.0);
            let dom = page.dom();
            let divs = manuk_css::query_selector_all(dom, dom.root(), "div").len();
            let end = manuk_css::query_selector_all(dom, dom.root(), "#end").len();
            (max_depth(dom), divs, end)
        })
        .unwrap()
        .join()
        .expect("loading a deep document must not panic");
    println!("W7I1B-DEEP depth={depth} divs={divs} end={end}");
    // Nothing is dropped: the cap re-parents, it does not discard.
    assert_eq!(divs, NEST, "every <div> must still be in the tree");
    assert_eq!(end, 1, "content after the deep run must still parse");
    assert!(
        depth <= manuk_html::MAX_PARSER_TREE_DEPTH + 1,
        "the parsed tree must be capped at Blink's 512 levels, got {depth}"
    );
}

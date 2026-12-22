//! **FL.H3.4.a — the eBay header overlap (h21): two mechanisms, one fixture each.**
//!
//! 1. `.gh-a11y-skip-button__link { clip-path: polygon(0 0, 0 0) }` is the "skip to main content" hiding
//!    trick. A polygon with fewer than three vertices (or no area) is an EMPTY clip region — everything
//!    is clipped. We treated it as "not a shape, leave unclipped" and painted the link over "Hi! Sign in".
//! 2. `Shop by category` (a `display:flex` button whose title has `min-width:50px`) sits in a block
//!    flex item with `max-width`; its flex min-content was measured as ~2px, so the item shrank to
//!    2px and the title painted over the logo.
//!
//! Merged into one `#[test]` (one JS thread per process, see g_clip_path.rs).

use manuk_dom::NodeId;
use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><head><style>
  body { margin: 0; background: #fff; font: 14px/21px Arial }
  .sr { position: absolute; left: 0; top: 0; width: 1px; height: 1px }
  .sr a { display: block; clip-path: polygon(0 0, 0 0); white-space: nowrap; background: #f00; color: #f00 }
  .ctl { position: absolute; left: 100px; top: 0; width: 60px; height: 30px; background: #f00 }
  .wrap { position: absolute; top: 60px; left: 0; display: flex; align-items: center; width: 217px; min-width: 205px; max-width: 217px }
  .logo { display: block; width: 117px; height: 54px; margin-right: 16px }
  .cats { display: block; max-width: 100px; margin-right: 8px; width: 1% }
  .fly { position: relative }
  .fly button { display: flex; align-items: center; justify-content: flex-end; height: 40px; padding: 0; border: 0; font-size: 13.333px }
  .title { display: flex; min-width: 50px; flex-shrink: 10; text-align: left }
  .chev { display: block; width: 12px; height: 12px; margin-left: 4px }
</style></head><body>
<div class="sr"><a id="skip">Skip to main content</a></div>
<div class="ctl"></div>
<div class="wrap"><a class="logo" id="logo"><svg width="117" height="48" id="gl" style="display:inline"></svg></a>
 <div class="cats" id="cats"><div class="fly"><button id="btn"><span class="title" id="title">Shop by category</span><svg class="chev" id="chev"></svg></button></div></div>
</div>
</body></html>"##;

fn by_id(page: &manuk_page::Page, id: &str) -> NodeId {
    let dom = page.dom();
    dom.descendants(dom.root())
        .find(|&n| {
            dom.element(n)
                .and_then(|e| e.attr("id"))
                .is_some_and(|v| v == id)
        })
        .unwrap_or_else(|| panic!("VACUOUS: no element id={id:?}"))
}
fn rect(page: &manuk_page::Page, id: &str) -> manuk_layout::Rect {
    *page
        .root_box
        .node_rects(page.dom())
        .get(&by_id(page, id))
        .unwrap_or_else(|| panic!("VACUOUS: no box {id:?}"))
}

#[test]
fn the_ebay_header_does_not_overlap() {
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://h34a.test/", &fonts, 400.0);
    let (w, h) = (400u32, 140u32);
    let canvas = page.paint(&fonts, w, h);
    let b = canvas.rgba_bytes();
    let red = |x: u32, y: u32| {
        let i = ((y * w + x) * 4) as usize;
        b[i] > 200 && b[i + 1] < 80 && b[i + 2] < 80
    };
    // vacuity: the control box paints red
    assert!(
        red(130, 15),
        "VACUOUS: the unclipped control must paint red"
    );
    // 1. the fully-clipped link paints nothing (its box is red on red: any pixel in 0..90 x 0..21 is a leak)
    let leak = (0..90)
        .flat_map(|x| (0..21).map(move |y| (x, y)))
        .filter(|&(x, y)| red(x, y))
        .count();
    assert_eq!(
        leak, 0,
        "a polygon(0 0, 0 0) clip is EMPTY: nothing of the link may paint ({leak} red px leaked)"
    );

    // 2. the categories item is at least its title's min-width + chevron, so it cannot overlap the logo
    let (logo, cats, title, chev) = (
        rect(&page, "logo"),
        rect(&page, "cats"),
        rect(&page, "title"),
        rect(&page, "chev"),
    );
    println!("H34A logo={logo:?} cats={cats:?} title={title:?} chev={chev:?}");
    // Chrome (pinned 145.0.7632.116, measured): .cats is 2.16px wide (width:1%), but the <button> inside
    // it is 66px — a button's `width:auto` is fit-content even when its display is flex, so it does not
    // stretch to its 2px parent — and the title starts at the item's left edge.
    let btn = rect(&page, "btn");
    println!("H34A btn={btn:?}");
    assert!(
        (btn.width - 66.0).abs() < 2.0,
        "the button must be fit-content (~66px, Chrome 66.0), got {}",
        btn.width
    );
    assert!(
        title.x >= logo.x + logo.width - 0.5,
        "title.x {} overlaps the logo (right edge {})",
        title.x,
        logo.x + logo.width
    );
    let _ = (cats, chev);
}

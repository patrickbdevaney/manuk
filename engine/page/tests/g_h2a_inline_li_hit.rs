//! **G_H2A_INLINE_LI_HIT — a link inside a `display:inline` `<li>` could not be clicked.**
//!
//! FL.H2.a gap census (docs/sprint/fl/H2-GAPS.md): on pypi.org (and the same nav pattern elsewhere) the
//! located link's centre resolved to the `<li>`, not the `<a>`, so the click landed on nothing and "link 1
//! did not navigate". `elementFromPoint` chose within a layer by SMALLEST AREA, but a padded `inline-block`
//! `<a>` is larger than the `display:inline` `<li>` that holds it, so the ancestor won. A descendant paints
//! over its ancestor whatever the areas; area is only the tie-break between unrelated boxes.
//!
//! Chrome answer for the three points is `A#ib`, `A#bl` (an `inline-block` and a `block` link).
//!
//! Mutations that must turn this red:
//!   1. restore "smallest area wins" in `pick_topmost` (drop the `is_desc` arms) → ib reads LI
//!   2. make the plural sort without `pick_topmost` → head disagrees with the singular

use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><head><meta charset=utf-8><style>
body{margin:0} nav{display:flex;margin-top:40px} ul{display:block;margin:0;padding:0} li{display:inline}
a{display:inline-block;padding:20px 10px;background:#cde} a.b{display:block}
</style></head><body>
<nav><ul><li><a id=ib href="/x">inline-block</a></li><li><a id=bl class=b href="/y">block</a></li></ul></nav>
<div id="out">-</div>
<script>
function hit(k){var r=document.getElementById(k).getBoundingClientRect();
 var x=r.left+r.width/2,y=r.top+r.height/2;
 var e=document.elementFromPoint(x,y), all=document.elementsFromPoint(x,y);
 var first=all&&all.length?(all[0].id||all[0].tagName.toLowerCase()):'-';
 return k+'='+(e?(e.id||e.tagName.toLowerCase()):'null')+'/'+first;}
window.addEventListener('load',function(){var o=document.getElementById('out');try{o.textContent=['ib','bl'].map(hit).join(' ');}catch(e){o.textContent='ERR '+e;}});
</script></body></html>"##;

#[test]
fn a_padded_inline_block_link_in_an_inline_li_is_the_hit() {
    let fonts = FontContext::new();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let page = rt.block_on(manuk_page::Page::load_async(
        HTML,
        "https://inlineli.test/",
        &fonts,
        800.0,
    ));
    let root = page.dom().root();
    let out = manuk_css::query_selector_all(page.dom(), root, "#out")[0];
    let got = page.dom().text_content(out);
    println!("INLINE LI HIT: {got}");
    assert!(
        got.contains("bl=bl/bl"),
        "VACUOUS: the block control link does not resolve to itself — {got:?}"
    );
    assert_eq!(
        got, "ib=ib/ib bl=bl/bl",
        "the padded inline-block link must be the hit, singular and plural head"
    );
}

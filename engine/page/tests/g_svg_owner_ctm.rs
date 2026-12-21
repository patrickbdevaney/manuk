//! G_SVG_OWNER_CTM — `ownerSVGElement`, `createSVGPoint`, `getScreenCTM` on an offset SVG child.
//! Expected values are what Chrome (pin 145.0.7632.116) prints for the same fixture: a 200x100 svg at
//! (30,40) with viewBox 0 0 100 50 (uniform 2x); CTM = [2 0 0 2 30 40]; client (50,60) -> user (10,10).
use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><body style="margin:0">
  <div style="height:40px"></div>
  <svg id="s" width="200" height="100" viewBox="0 0 100 50" style="display:block;margin-left:30px">
    <g id="g"><rect id="r" x="10" y="10" width="20" height="10"/></g>
  </svg>
  <div id="d">x</div><div id="out">-</div>
  <script>
    var R = []; var d = document.getElementById('d');
    R.push('html:' + [typeof d.createSVGPoint, typeof d.getScreenCTM, typeof d.ownerSVGElement].join(','));
    try{var r = document.getElementById('r'), s = document.getElementById('s');
    var b = r.getBoundingClientRect();
    R.push('rect:' + b.x + ',' + b.y + ',' + b.width + 'x' + b.height);
    R.push('owner:' + (r.ownerSVGElement && r.ownerSVGElement.id) + '/' + (document.getElementById('g').ownerSVGElement.id)
      + '/' + s.ownerSVGElement + '/' + document.body.ownerSVGElement);
    var m = r.getScreenCTM();
    R.push('ctm:' + [m.a, m.b, m.c, m.d, m.e, m.f].join(','));
    var pt = s.createSVGPoint(); pt.x = 50; pt.y = 60;
    var u = pt.matrixTransform(r.getScreenCTM().inverse());
    R.push('user:' + u.x + ',' + u.y);
    }catch(e){R.push('ERR '+e)}
    document.getElementById('out').textContent = R.join(' ');
  </script>
</body></html>"##;

#[test]
fn svg_child_geometry_matches_chrome() {
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://svgctm.test/", &fonts, 800.0);
    let root = page.dom().root();
    let out = manuk_css::query_selector_all(page.dom(), root, "#out")[0];
    let got = page.dom().text_content(out);
    println!("SVG OWNER CTM: {got}");
    for want in [
        "rect:50,60,40x20",
        "owner:s/s/null/undefined",
        "ctm:2,0,0,2,30,40",
        "user:10,10",
        // d3.pointer does `(node.ownerSVGElement || node).createSVGPoint`: on an HTML node it must be
        // falsy, else it takes the SVG path and throws on `getScreenCTM()` — the joins may not leak.
        "html:undefined,undefined,undefined",
    ] {
        assert!(got.contains(want), "expected `{want}`\n got: {got}");
    }
}

//! **FL.P1.11** — the rect map behind an input dispatch is built on the first geometry read, and every
//! way a handler can ask still gets the boxes: `getBoundingClientRect`, `offsetWidth`,
//! `elementFromPoint` / `elementsFromPoint`, from hover, press, click and change listeners.
//!
//! RED: `MANUK_LAZY_RECTS_MUTATE=empty` never builds the map; the geometry asserts then fail.

use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><head><style>
  body { margin: 0 } div, input { display: block; margin: 0; padding: 0; border: 0 }
</style></head><body>
<div id="over" style="width:111px;height:20px">o</div>
<div id="down" style="width:122px;height:20px">d</div>
<div id="hit" style="width:133px;height:20px">h</div>
<div id="btn" style="width:144px;height:20px">c</div>
<input id="box" type="checkbox" style="width:13px;height:13px">
<div id="grow" style="width:155px;height:20px">g</div>
<div id="log"></div>
<script>
  var $ = function (i) { return document.getElementById(i); };
  var seen = {};
  function note(k, v) { seen[k] = v; $('log').setAttribute('data-' + k, String(v)); }
  $('over').addEventListener('mouseover', function () { note('over', this.getBoundingClientRect().width); });
  $('down').addEventListener('mousedown', function () { note('down', this.offsetWidth); });
  $('hit').addEventListener('mouseup', function () {
    note('point', document.elementFromPoint(5, 45).id);
    note('points', document.elementsFromPoint(5, 45)[0].id);
  });
  $('btn').addEventListener('click', function () { note('click', this.getBoundingClientRect().width); });
  $('box').addEventListener('change', function () { note('change', this.getBoundingClientRect().width); });
  $('grow').addEventListener('click', function () {
    this.style.width = '166px';
    note('reflow', this.getBoundingClientRect().width);
  });
</script></body></html>"##;

#[test]
fn every_geometry_reader_sees_the_boxes_through_the_lazy_map() {
    let fonts = FontContext::new();
    let mut p = manuk_page::Page::load(HTML, "https://lazy.test/", &fonts, 800.0);
    let node = |p: &manuk_page::Page, s: &str| {
        manuk_css::query_selector_all(p.dom(), p.dom().root(), s)[0]
    };
    for sel in ["#over", "#down", "#hit", "#btn", "#box", "#grow"] {
        let n = node(&p, sel);
        p.dispatch_click(n, &fonts, 800.0);
    }
    let log = node(&p, "#log");
    let got = |k: &str| {
        p.dom()
            .element(log)
            .unwrap()
            .attr(&format!("data-{k}"))
            .unwrap_or("<unheard>")
            .to_string()
    };
    for (k, want) in [
        ("over", "111"),
        ("down", "122"),
        ("point", "hit"),
        ("points", "hit"),
        ("click", "144"),
        ("change", "13"),
        ("reflow", "166"),
    ] {
        assert_eq!(got(k), want, "heard: {k}");
    }
}

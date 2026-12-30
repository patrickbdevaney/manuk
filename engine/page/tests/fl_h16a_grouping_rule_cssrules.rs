//! FL.H1.6.a — a grouping rule has its own `cssRules`, and a rule keeps its identity when the list
//! moves under it.
//!
//! disneyplus.com (Stitches) does `sheet.insertRule('@media{}')`, keeps `sheet.cssRules[i]`, and
//! reads `group.cssRules.length` at start-up. With no inner list that threw
//! `t.cssRules is undefined` and Next.js replaced the page with a blank error screen.

use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><head><style id="s">@media screen { .pre { width: 5px } }</style></head>
<body style="margin:0">
<div class="pre">x</div><div class="a">x</div><div class="b">x</div><div class="c">x</div><div class="k">x</div>
<pre id="out"></pre>
<script>
  var out = [];
  function step(name, f) { try { out.push(name + '=' + f()); } catch (e) { out.push(name + '!' + e); } }
  var sheet = document.getElementById('s').sheet;
  // Stitches' start-up, in its own order: two groups, each held, each inserted at the front.
  var held = {};
  step('boot', function () {
    ['themed', 'styled'].forEach(function (name) {
      sheet.insertRule('@media{}', 0);
      sheet.insertRule('--sxs{--sxs:0}', 0);
      held[name] = sheet.cssRules[1];
    });
    return held.themed.cssRules.length + ',' + held.styled.cssRules.length;
  });
  step('identity', function () {
    return (held.themed === sheet.cssRules[3]) + ',' + (held.styled === sheet.cssRules[1]);
  });
  step('insert', function () {
    var inner = held.themed.cssRules;
    held.themed.insertRule('.a { width: 11px }', inner.length);
    held.themed.insertRule('.b { width: 12px }', inner.length);
    held.styled.insertRule('.c { width: 13px }', 0);
    return inner.length + ',' + inner[0].selectorText + ',' + (inner[0].parentRule === held.themed);
  });
  step('write', function () {
    held.themed.cssRules[1].style.width = '22px';
    held.themed.deleteRule(0);
    return held.themed.cssRules.length + ',' + held.themed.cssRules[0].selectorText;
  });
  step('server', function () { return sheet.cssRules[4].cssRules[0].selectorText; });
  step('constructed', function () {
    var cs = new CSSStyleSheet();
    cs.replaceSync('@media screen { .k { width: 1px } }');
    cs.cssRules[0].insertRule('.k { width: 14px }', 1);
    document.adoptedStyleSheets = [cs];
    return cs.cssRules[0].cssRules.length;
  });
  step('lists', function () {
    var first = document.createElement('style');
    first.textContent = '@media screen {}';
    document.head.appendChild(first);
    var rules = first.sheet.cssRules;
    return (rules instanceof CSSRuleList) + ',' + (rules instanceof StyleSheetList) + ','
      + (document.styleSheets instanceof StyleSheetList);
  });
  document.getElementById('out').textContent = out.join('|');
</script></body></html>"##;

#[test]
fn a_grouping_rule_has_css_rules_that_reach_the_cascade() {
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://fl-h16a.test/", &fonts, 800.0);
    let dom = page.dom();
    let pick = |sel: &str| manuk_css::query_selector_all(dom, dom.root(), sel)[0];
    assert_eq!(
        dom.text_content(pick("#out")),
        "boot=0,0|identity=true,true|insert=2,.a,true|write=1,.b|server=.pre|constructed=2\
         |lists=true,false,true"
    );
    let rects = page.node_rects();
    let width = |sel: &str| rects[&pick(sel)].width;
    assert_eq!(width(".pre"), 5.0, "the server-rendered group was lost");
    assert_eq!(width(".a"), 800.0, "a deleted inner rule still applies");
    assert_eq!(
        width(".b"),
        22.0,
        "a nested style write never reached the cascade"
    );
    assert_eq!(
        width(".c"),
        13.0,
        "a nested insertRule never reached the cascade"
    );
    assert_eq!(
        width(".k"),
        14.0,
        "a constructed sheet's nested insert was lost"
    );
}

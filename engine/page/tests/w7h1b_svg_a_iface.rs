//! W7.H1.b: `SVGAElement` (and the rest of the SVG tag family) must be defined and answer truthfully.
//! crates.io's SvelteKit bundle references `SVGAElement` during hydration; the bare ReferenceError
//! left the page blank with no visible boot error. Both directions are asserted (an HTML `<a>` is not
//! an SVGAElement) so an always-true predicate is red.

use manuk_text::FontContext;

const HTML: &str = r#"<!doctype html><html><body>
<svg width="40" height="40"><a id="sa"><circle id="c" r="3"/></a><ellipse id="el"/><defs id="df"></defs><linearGradient id="lg"><stop id="st"/></linearGradient></svg>
<a id="ha" href="/x">x</a><div id="out"></div>
<script>
var R=[];
function t(n,f){ try { R.push(n+':'+f()); } catch(e){ R.push(n+':ERR '+e.message); } }
var $=function(i){return document.getElementById(i)};
t('svgA', function(){return $('sa') instanceof SVGAElement});
t('htmlNotSvgA', function(){return $('ha') instanceof SVGAElement});
t('circNotA', function(){return $('c') instanceof SVGAElement});
t('ellipse', function(){return $('el') instanceof SVGEllipseElement});
t('defs', function(){return $('df') instanceof SVGDefsElement});
t('lg', function(){return $('lg') instanceof SVGLinearGradientElement});
t('stop', function(){return $('st') instanceof SVGStopElement});
t('htmlNotEllipse', function(){return $('ha') instanceof SVGEllipseElement});
$('out').textContent=R.join(' ');
</script></body></html>"#;

#[test]
fn svg_a_and_family_answer_truthfully() {
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://svga.test/", &fonts, 800.0);
    let root = page.dom().root();
    let out = manuk_css::query_selector_all(page.dom(), root, "#out")[0];
    let got = page.dom().text_content(out);
    assert_eq!(
        got.trim(),
        "svgA:true htmlNotSvgA:false circNotA:false ellipse:true defs:true lg:true stop:true htmlNotEllipse:false"
    );
}

//! G_LAZY_INLINE_HANDLER — FL.P1.14: an inline `on*` attribute compiles on first read or dispatch, not
//! at wiring time, and behaves like the event handler IDL attribute afterwards.
//!
//! The probe is a handler that does not parse: its SyntaxError is reported when it is compiled, so
//! "nobody has been told yet" means "not compiled yet". The first wiring runs before any page script
//! can listen, so the probe button is inserted afterwards and wiring is run again by hand.

use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html>
<html><head><script>
  window.errs = 0; window.addEventListener('error', function () { window.errs++; });
  window.log = [];
</script></head>
<body>
  <div onclick="log.push('outer')"><button id="b" onclick="log.push('inner:' + this.id + ':' + event.type)">b</button></div>
  <button id="c" onclick="log.push('attr')">c</button>
  <svg id="s" width="10" height="10" onclick="log.push('svg')"></svg>
</body></html>"##;

fn run(page: &mut manuk_page::Page, js: &str) -> String {
    page.eval_for_test(&format!(
        "document.body.setAttribute('data-r', String((function(){{ {js} }})()))"
    ));
    let body = manuk_css::query_selector_all(page.dom(), page.dom().root(), "body")[0];
    page.dom()
        .element(body)
        .and_then(|e| e.attr("data-r").map(String::from))
        .unwrap_or_default()
}

#[test]
fn inline_handlers_compile_on_first_use_and_behave() {
    let fonts = FontContext::new();
    let mut page = manuk_page::Page::load(HTML, "https://lazy.test/", &fonts, 800.0);
    let wired = run(
        &mut page,
        "document.body.insertAdjacentHTML('beforeend', '<button id=bad onclick=\\'syntax error(\\'>x</button>');
         __wireInlineHandlers(); return errs",
    );
    assert_eq!(wired, "0", "wiring compiled a handler nobody has used");
    assert_eq!(run(&mut page, "return typeof bad.onclick"), "function");
    assert_eq!(
        run(&mut page, "return errs"),
        "1",
        "the read compiles (once)"
    );
    assert_eq!(run(&mut page, "bad.onclick; return errs"), "1");

    let b = manuk_css::query_selector_all(page.dom(), page.dom().root(), "#b")[0];
    page.dispatch_click(b, &fonts, 800.0);
    assert_eq!(run(&mut page, "return log.join()"), "inner:b:click,outer");

    // svg is wired eagerly; identity, override, setAttribute, removeAttribute.
    let r = run(
        &mut page,
        "log.length = 0; var c = document.getElementById('c'), out = [];
         out.push(c.onclick === c.onclick);
         c.onclick = function () { log.push('prop'); }; c.click();
         c.setAttribute('onclick', \"log.push('again')\"); c.click();
         c.removeAttribute('onclick'); c.click(); out.push(c.onclick);
         c.onclick = 5; out.push(c.onclick);
         document.getElementById('s').dispatchEvent(new Event('click'));
         var d = document.createElement('div'); d.setAttribute('onclick', \"log.push('new')\");
         document.body.appendChild(d); d.click();
         var other = new DOMParser().parseFromString('<div id=p onclick=\"log.push(1)\"></div>', 'text/html');
         out.push(other.getElementById('p').onclick);
         out.push(typeof document.body.onload, typeof document.body.cloneNode(true).querySelector);
         return out.join() + '|' + log.join()",
    );
    assert_eq!(r, "true,,,,object,function|prop,again,svg,new", "{r}");
}

//! **G_MEDIA_PROTOTYPE — the media methods exist on `HTMLMediaElement.prototype`.**
//!
//! Our media surface was per-element own properties only, so `HTMLMediaElement.prototype.play` was
//! `undefined`. tiktok.com's request-signing VM reads it and calls `.toString()` on it; the throw
//! took the signing task with it (FL.H1.5.a).

use manuk_text::FontContext;

const HTML: &str = r#"<!doctype html><html><body><video id="v"></video><div id="out">-</div><script>
  var r = [], M = HTMLMediaElement.prototype;
  ['play', 'pause', 'load', 'canPlayType'].forEach(function (n) {
    r.push(n + ':' + (typeof M[n] === 'function' && typeof M[n].toString() === 'string'));
  });
  r.push('video:' + (HTMLVideoElement.prototype.play === M.play));
  r.push('audio:' + (HTMLAudioElement.prototype.pause === M.pause));
  var v = document.getElementById('v');
  r.push('delegates:' + (M.canPlayType.call(v, 'video/x-flv') === '' && M.canPlayType.call(v, 'video/mp4') === v.canPlayType('video/mp4')));
  M.play.call(v);
  r.push('plays:' + (v.paused === false));
  var threw = false;
  try { M.play.call(document.body); } catch (e) { threw = e instanceof TypeError; }
  r.push('illegal:' + threw);
  document.getElementById('out').textContent = r.join(' ');
</script></body></html>"#;

/// One test in the binary — two SpiderMonkey contexts tear down messily (see `g_globals`).
#[test]
fn media_methods_are_on_the_prototype() {
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://media.test/", &fonts, 800.0);
    let root = page.dom().root();
    let out = manuk_css::query_selector_all(page.dom(), root, "#out")[0];
    let got = page.dom().text_content(out);
    for claim in [
        "play:true",
        "pause:true",
        "load:true",
        "canPlayType:true",
        "video:true",
        "audio:true",
        "delegates:true",
        "plays:true",
        "illegal:true",
    ] {
        assert!(
            got.contains(claim),
            "G_MEDIA_PROTOTYPE: expected {claim} in {got:?}"
        );
    }
}

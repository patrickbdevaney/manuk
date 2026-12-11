//! **G_FRAME_WINDOW_NO_SELF_TREE — a frame's window is a LEAF of the frame tree, not a mirror of the top.**
//!
//! bbc.com/news never finished `manuk render --gui-path` (~38 s) because an ad script walks the frame tree
//! recursively (`function t(w){ for (i<w.length) t(w.frames[i]) }`). The frame's window Proxy falls through to
//! the parent's global for unknown keys, so `frameWin.length` was the TOP's frame count and
//! `frameWin.frames[0]` was the top's first frame, i.e. the same frame again: the walk never reaches a leaf and
//! only the 30 s drain budget cut it. A child window of this engine has no frames of its own (one level, see
//! iframe_js module docs), so `length` is 0, `frames` is itself and indexed reads are undefined.
//!
//! Red without the fix: `childLen` is 1 and `walk` hits its depth cap (visits = DEPTH+1).

use manuk_text::FontContext;

const PARENT: &str = r#"<!doctype html><html><body>
  <iframe src="https://parent.test/c" id="f"></iframe>
  <div id="out">-</div>
  <script>window.__parentRan = 1;</script>
</body></html>"#;
const CHILD: &str = "<!doctype html><html><body><p>x</p></body></html>";

const PROBE: &str = r#"
  var sc = document.createElement('script'); sc.id = '__nst__'; sc.type = 'application/json';
  document.documentElement.appendChild(sc);
  try {
  var visits = 0;
  function walk(w, depth) {
    visits++;
    if (depth > 20) return;
    for (var i = 0; i < w.length; i++) { walk(w.frames[i], depth + 1); }
  }
  var err = '';
  try { walk(window, 0); } catch (e) { err = String(e); }
  var cw = document.getElementById('f').contentWindow;
  sc.textContent = 'visits:' + visits + ' childLen:' + cw.length + ' childFramesSelf:' + (cw.frames === cw) +
                  ' child0:' + (typeof cw[0]) + ' topLen:' + window.length + err;
  } catch (e) { sc.textContent = 'THREW ' + e; }
"#;

#[test]
fn a_frame_window_has_no_frames_of_its_own() {
    let fonts = FontContext::new();
    let mut page = manuk_page::Page::load(PARENT, "https://parent.test/", &fonts, 900.0);
    let root = page.dom().root();
    let fnode = manuk_css::query_selector_all(page.dom(), root, "#f")[0];
    page.render_iframe(fnode, CHILD, "https://parent.test/c", &fonts, 0);
    page.eval_for_test(PROBE);
    let dom = page.dom();
    let out = manuk_css::query_selector_all(dom, dom.root(), "#__nst__");
    let got = out
        .first()
        .map(|&n| dom.text_content(n))
        .unwrap_or_default();
    println!("NO-SELF-TREE: {got}");
    assert_eq!(
        got, "visits:2 childLen:0 childFramesSelf:true child0:undefined topLen:1",
        "a frame window must be a leaf of the frame tree"
    );
}

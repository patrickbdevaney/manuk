//! **G_TRANSITION_GETCOMPUTEDSTYLE_LIVE — with no DOM mutation between two `getComputedStyle`
//! reads, the value moves from one task to the next while a transition runs, stands still inside a
//! task, and is stable once it ends.** Chrome 145.0.7632.116 on this fixture: start, start, start
//! (after a 100 ms busy-wait), ~half-way, end, end.
//!
//! RED, run: drop the `any_running_realtime()` term from `forced_reflow`'s early return — the
//! later tasks read the first value. Make `freeze_clock` a no-op — the busy-wait read moves.
use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><head><style>
 #a { background-color: rgb(0,0,0); transition: background-color 600ms linear; }
 #a.on { background-color: rgb(200,100,50); }
</style></head><body><div id="a"></div><div id="out"></div>
<script>
  var a = document.getElementById('a'), R = [];
  function read(){ R.push(getComputedStyle(a).backgroundColor); }
  function wait(ms){ var t=Date.now(); while(Date.now()-t<ms){} }
  read();
  a.className = 'on';
  read();                    // change seen: start
  wait(100);
  document.body.appendChild(document.createElement('i'));   // forces a real restyle
  read();                    // same task: the timeline has not moved
  setTimeout(function(){ read();                      // ~300ms, no mutation: mid
    setTimeout(function(){ read(); read();            // ~800ms: done, stable
      document.getElementById('out').textContent = R.join('|');
    }, 500);
  }, 300);
</script></body></html>"##;

#[test]
fn computed_style_moves_while_a_transition_runs() {
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://t.test/", &fonts, 800.0);
    let root = page.dom().root();
    let out = manuk_css::query_selector_all(page.dom(), root, "#out")[0];
    let got = page.dom().text_content(out);
    println!("TRANSITION-LIVE {got}");
    let v: Vec<&str> = got.split('|').collect();
    assert_eq!(v.len(), 6, "{got}");
    let red = |s: &str| {
        s.trim_start_matches("rgb(")
            .split(',')
            .next()
            .unwrap()
            .parse::<i32>()
            .unwrap()
    };
    assert!(red(v[1]) <= 30, "start is near the from value: {got}");
    assert_eq!(v[2], v[1], "the clock does not move inside a task: {got}");
    assert!((red(v[3]) - 100).abs() <= 45, "mid is about halfway: {got}");
    assert_ne!(v[3], v[1], "a later task must see it moved: {got}");
    assert_ne!(v[3], "rgb(200, 100, 50)", "mid is strictly between: {got}");
    assert_eq!(v[4], "rgb(200, 100, 50)", "{got}");
    assert_eq!(v[5], v[4], "stable after end: {got}");
}

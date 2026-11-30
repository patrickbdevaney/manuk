//! **W7.A1 — a labelled `aria-hidden` icon is a control the agent can see and click.** gocalendar-6
//! (colour the Personal/Work calendars) failed 3/3 on manuk and passed 2/3 under Playwright: the row's
//! only control is `<svg aria-hidden="true" aria-label="More options for Personal">` (opacity 0 until the
//! row is hovered), the tree honoured `aria-hidden`, and the agent saw an unclickable wrapper.
//!
//! Reduced case: that markup with one delegated click listener on `document` (React-style). The gate:
//! with the agent flag on the icon is in the tree and a click on it reaches the handler; with the flag
//! off (the screen-reader default) it is absent; an unlabelled `aria-hidden` icon and an `aria-hidden`
//! container stay pruned either way.

use manuk_agent::AgentBrowser;

const PAGE: &str = r##"<!doctype html><html><head><meta charset=utf-8><title>Cal</title><style>
body { margin: 0 } .row { display: flex; width: 300px; height: 30px } .ico { margin-left: auto; opacity: 0 }
.row:hover .ico { opacity: 1 } svg { width: 20px; height: 20px }
</style></head><body>
<div class="row" aria-label="Calendar options for Personal"><label>Personal</label>
 <div class="ico"><svg id="more" aria-hidden="true" aria-label="More options for Personal" viewBox="0 0 24 24"><path d="M12 8c1 0 2-1 2-2z"></path></svg></div></div>
<div><svg id="deco" aria-hidden="true" viewBox="0 0 24 24"><path d="M1 1h2z"></path></svg></div>
<div aria-hidden="true" aria-label="backdrop container"><button>Behind</button></div>
<pre id="log">idle</pre>
<script>
document.addEventListener('click', function (e) {
  var t = e.target.closest ? e.target.closest('svg') : null;
  if (t && t.id === 'more') document.title = 'menu-open';
});
</script></body></html>"##;

fn names(on: bool) -> (Vec<String>, String) {
    manuk_a11y::set_expose_labelled_hidden_icons(on);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let path = std::env::temp_dir().join(format!("g_a1_icon_{on}.html"));
    std::fs::write(&path, PAGE).unwrap();
    let mut b = AgentBrowser::new(1024, 768);
    rt.block_on(async {
        b.navigate(&format!("file://{}", path.display()))
            .await
            .expect("navigate");
        let tree = b.a11y_tree().expect("tree");
        let names: Vec<String> = tree.iter().map(|n| n.name.clone()).collect();
        let mut log = String::new();
        if on {
            assert!(
                b.clickable_nodes().iter().any(|(n, _)| tree
                    .iter()
                    .any(|t| t.node == *n && t.name == "More options for Personal")),
                "the exposed icon must be promoted to a clickable handle"
            );
        }
        if let Some(n) = tree.iter().find(|n| n.name == "More options for Personal") {
            b.activate(n.node).await.expect("click");
            log = b.eval_value("document.title").await.unwrap_or_default();
        }
        (names, log)
    })
}

// One #[test]: SpiderMonkey is one runtime per process thread.
#[test]
fn a_labelled_aria_hidden_icon_is_exposed_to_the_agent_and_clickable() {
    let (names_on, log) = names(true);
    assert!(
        names_on.iter().any(|n| n == "More options for Personal"),
        "flag on: the labelled hidden icon must be in the tree; names={names_on:?}"
    );
    assert!(
        log.contains("menu-open"),
        "the click must reach the page's handler; title: {log:?}"
    );
    assert!(
        !names_on.iter().any(|n| n == "Behind"),
        "an aria-hidden container stays pruned: {names_on:?}"
    );
    assert!(
        !names_on.iter().any(|n| n == "backdrop container"),
        "{names_on:?}"
    );

    // MUTANT / default: flag off => the screen-reader rule holds and the icon is gone.
    let (names_off, _) = names(false);
    assert!(
        !names_off.iter().any(|n| n == "More options for Personal"),
        "flag off: aria-hidden is honoured; names={names_off:?}"
    );
}

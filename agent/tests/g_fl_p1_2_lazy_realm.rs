//! **G_FL_P1_2_LAZY_REALM — a document that runs no script gets no JS realm until a host asks.**
//!
//! The MCP bridge is an init script on every page, which used to force the realm build on pages with
//! no script at all. Now load declines it; `eval_value` (the WebMCP bridge's path) builds it on demand
//! with the init script run; a page with `onclick` still gets its realm at load and the click fires.
//! Red cases: `MANUK_LAZY_REALM_MUTATE=never` (no realm at load or on demand) fails the onclick click
//! (read from the a11y tree, no JS); `MANUK_LAZY_REALM=0` fails "no realm at load" (eager).

use manuk_agent::AgentBrowser;
use std::io::{Read, Write};
use std::net::TcpListener;

fn serve(page: &'static str) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut tmp = [0u8; 4096];
            let _ = s.read(&mut tmp);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
                page.len()
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });
    format!("http://{addr}")
}

const PLAIN: &str = "<!doctype html><title>t</title><body><form><input name=q><button>Go</button></form><p>on the road once upon a time</p>";
const CLICK: &str = "<!doctype html><body><button id=b onclick=\"document.getElementById('o').textContent='clicked'\">Open</button><p id=o>idle</p>";

fn browser() -> AgentBrowser {
    let mut b = AgentBrowser::new(800, 600);
    b.set_init_script("window.__bridge = 7;".into());
    b
}

// ONE test fn: SpiderMonkey allows one runtime per process, and cargo runs test fns on parallel threads.
#[test]
fn lazy_realm() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let base = serve(CLICK);
    rt.block_on(async {
        let mut b = browser();
        b.navigate(&base).await.unwrap();
        // The click's effect is read from the accessibility tree (no JS), BEFORE anything asks for a
        // realm, so the "never build" mutant fails here, on the click.
        b.click_by_name(&manuk_a11y::Role::Button, "Open")
            .await
            .expect("click");
        let tree = format!("{:?}", b.a11y_tree_with_text().unwrap());
        assert!(
            tree.contains("clicked"),
            "the onclick handler did not fire: {tree}"
        );
        assert!(
            b.has_script_context(),
            "an onclick page needs its realm at load"
        );
        assert_eq!(b.eval_value("1+1").await.unwrap(), "2");
        // The init script ran before the page's handler wiring (eager path for scripted pages).
        assert_eq!(b.eval_value("window.__bridge").await.unwrap(), "7");
    });
    let base = serve(PLAIN);
    rt.block_on(async {
        let mut b = browser();
        b.navigate(&base).await.unwrap();
        assert!(
            !b.has_script_context(),
            "a script-less page must not build a realm at load"
        );
        // Typing keystrokes into a realm-less page must still land in the field (it used to be masked
        // because the WebMCP poll built the realm after every navigate).
        let node = b
            .resolve_handle(&manuk_a11y::Role::TextBox, "q")
            .expect("textbox q");
        b.type_into_handle(node, "ada").expect("type");
        assert!(!b.has_script_context(), "typing must not build a realm");
        let tree = format!("{:?}", b.a11y_tree_with_text().unwrap());
        assert!(tree.contains("ada"), "typed text did not land: {tree}");
        // A host that asks for script gets it, with the init script already run.
        let v = b
            .eval_value("window.__bridge + 1")
            .await
            .expect("eval builds the realm");
        assert_eq!(v, "8");
        assert!(b.has_script_context());
    });
}

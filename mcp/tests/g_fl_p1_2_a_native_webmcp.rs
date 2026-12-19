//! **G_FL_P1_2_A_NATIVE_WEBMCP — a script-less page's WebMCP tool list is computed natively, equal to the bridge's.**
//!
//! For each fixture (no `<script>`, no `on*`), `webmcp_native_list()` (no JS realm) must equal, byte for
//! byte, `JSON.stringify(__manukWebmcp.list())` run by the real `webmcp.js` after the realm is built on
//! demand. A page whose text could match a synthesized description (hidden-text taint) returns `None`
//! natively, so it keeps the realm path. Red: `MANUK_WEBMCP_NATIVE_MUTATE=no-placeholder` fails the
//! placeholder fixture.

use manuk_agent::AgentBrowser;
use std::io::{Read, Write};
use std::net::TcpListener;

fn serve(pages: Vec<String>) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let i: usize = req
                .split_whitespace()
                .nth(1)
                .and_then(|p| p.trim_start_matches('/').parse().ok())
                .unwrap_or(0);
            let page = pages.get(i).cloned().unwrap_or_default();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
                page.len()
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });
    format!("http://{addr}")
}

const FIXTURES: &[(&str, &str, bool)] = &[
    ("label-for", "<form id=f><label for=a>Your name</label><input id=a name=n><button>Go</button></form>", true),
    ("closest-label", "<form><label>Email address <input name=email type=email></label></form>", true),
    ("placeholder", "<form action=/search><input name=q placeholder='Search the site'></form>", true),
    ("select-enum", "<form name=s><select name=c aria-label=Country><option value=us>US<option>Canada <option value=''></select></form>", true),
    ("radio-enum", "<form><input type=radio name=sz value=s><input type=radio name=sz value=m><input type=radio name=sz></form>", true),
    ("checkbox", "<form><label><input type=checkbox name=agree> I agree</label><input type=checkbox id=nl></form>", true),
    ("number", "<form><input type=number name=qty><input type=range name=vol><input type=bogus name=odd></form>", true),
    ("required", "<form><input name=a required><input name=b><textarea name=c required>x</textarea></form>", true),
    ("disabled", "<form><input name=a disabled><input name=b><input type=hidden name=h><input type=submit name=s></form>", true),
    ("form-attr", "<form id=outer></form><input name=x form=outer><form id=other><input name=y></form>", true),
    ("two-forms-quote", "<form><input name='q\"1'></form><form id=\"b\"><input name=z placeholder='a\\b'></form>", true),
    ("empty-form", "<form></form><form><input name=k></form><p>nothing else here</p>", true),
    ("plain-visible-text", "<form id=login><input name=u></form><p>Please sign in to continue with your account</p>", true),
    ("hidden-text-taint", "<form><input name=u></form><div style='display:none'>the form #1</div>", false),
];

#[test]
fn native_equals_bridge() {
    let pages: Vec<String> = FIXTURES
        .iter()
        .map(|f| format!("<!doctype html><title>t</title><body>{}", f.1))
        .collect();
    let base = serve(pages);
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let mut b = AgentBrowser::new(800, 600);
        b.set_init_script(include_str!("../src/webmcp.js").to_string());
        let mut bad = vec![];
        for (i, (name, _, native)) in FIXTURES.iter().enumerate() {
            b.navigate(&format!("{base}/{i}")).await.unwrap();
            assert!(!b.has_script_context(), "{name}: realm built at load");
            let nat = b.webmcp_native_list();
            let bridge = b
                .eval_value("JSON.stringify(window.__manukWebmcp?window.__manukWebmcp.list():[])")
                .await
                .unwrap();
            assert!(b.has_script_context());
            match (native, nat) {
                (true, Some(n)) if n == bridge => {}
                (true, n) => bad.push(format!("{name}: native {n:?} != bridge {bridge}")),
                (false, None) => {
                    assert!(
                        bridge.contains("withheld"),
                        "{name}: bridge did not withhold: {bridge}"
                    )
                }
                (false, Some(n)) => bad.push(format!("{name}: tainted page listed natively: {n}")),
            }
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    });
}

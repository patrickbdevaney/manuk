//! W7.H9.d HUMAN-UX text-edit and clipboard behaviour probe, read by `scripts/human-ux.py`.
//!
//! `manuk textedit-probe` loads `tests/fixtures/human/textedit.html`, runs one fixed keystroke script
//! through the engine's own key path (`press_key` / `type_text` / `dispatch_key_mods`) and prints one
//! JSON line:
//!
//! ```text
//! {"edit_value":"…","edit_sel":[s,e],"paste_value":"…","copy_writes":["…"]}
//! ```
//!
//! * edit: select-all + type "hello world again" on `#i`, then Backspace x3 -> "hello world ag", caret 14.
//! * paste: on `#c` ("XY"), End, ArrowLeft (caret 1), Ctrl+V with the OS clipboard seeded "PASTED" -> "XPASTEDY".
//! * copy: on `#ce`, select "Hello", Ctrl+C -> the clipboard write is "Hello".
//!
//! The Chrome arm (`scripts/ux-probe-textedit-chrome.mjs`) runs the same script in Playwright and
//! prints the same shape; the orchestrator compares both to the frozen expectation in human-ux.py.

use anyhow::{anyhow, Result};
use manuk_page::{KeyModifiers, Page};
use manuk_text::FontContext;

pub const TEXTEDIT_FIXTURE: &str = "tests/fixtures/human/textedit.html";
const W: f32 = 1280.0;
const CTRL: KeyModifiers = KeyModifiers {
    ctrl: true,
    shift: false,
    alt: false,
    meta: false,
};

fn node(p: &Page, sel: &str) -> Result<manuk_dom::NodeId> {
    let root = p.dom().root();
    manuk_css::query_selector_all(p.dom(), root, sel)
        .first()
        .copied()
        .ok_or_else(|| anyhow!("fixture has no {sel}"))
}

/// Writes `{v, s, e}` for `#i` (or `#c`) into `#out`, then returns the text of `#out`.
fn state(p: &mut Page, id: &str) -> Result<String> {
    p.eval_for_test(&format!(
        "(function(){{var f=document.getElementById('{id}');document.getElementById('out').textContent=JSON.stringify({{v:f.value,s:f.selectionStart,e:f.selectionEnd}});}})()"
    ));
    let out = node(p, "#out")?;
    Ok(p.dom().text_content(out))
}

pub fn cmd(_args: &[String]) -> Result<()> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join(TEXTEDIT_FIXTURE);
    let html = std::fs::read_to_string(&path)?;
    let url = format!(
        "file://{}",
        path.canonicalize().unwrap_or(path.clone()).display()
    );
    let fonts = FontContext::new();
    let mut p = Page::load(&html, &url, &fonts, W);

    // --- text edit on #i ---
    let i = node(&p, "#i")?;
    // type_text on a non-empty field is select-all then type (Ctrl+A, then the characters), as a person does it.
    p.type_text(i, "hello world again", 0.0, &fonts, W);
    for _ in 0..3 {
        p.press_key(i, "Backspace", &fonts, W);
    }
    let edit: serde_json::Value = serde_json::from_str(&state(&mut p, "i")?)?;

    // --- paste on #c: caret after "X" ---
    let c = node(&p, "#c")?;
    manuk_js::set_host_clipboard("PASTED".to_string());
    let _ = manuk_js::take_clipboard_writes();
    p.press_key(c, "End", &fonts, W);
    p.press_key(c, "ArrowLeft", &fonts, W);
    p.dispatch_key_mods(c, "keydown", "v", CTRL, &fonts, W);
    let paste: serde_json::Value = serde_json::from_str(&state(&mut p, "c")?)?;

    // --- copy on #ce: select "Hello", Ctrl+C ---
    let ce = node(&p, "#ce")?;
    p.eval_for_test("(function(){var t=document.getElementById('ce').firstChild;window.getSelection().setBaseAndExtent(t,0,t,5);})()");
    p.dispatch_key_mods(ce, "keydown", "c", CTRL, &fonts, W);
    let copies = manuk_js::take_clipboard_writes();

    let sel = [
        edit["s"].as_u64().unwrap_or(u64::MAX),
        edit["e"].as_u64().unwrap_or(u64::MAX),
    ];
    let out = serde_json::json!({
        "edit_value": edit["v"],
        "edit_sel": sel,
        "paste_value": paste["v"],
        "copy_writes": copies,
    });
    println!("{out}");
    Ok(())
}

//! W7.S5.t: a stylesheet that once aborted the engine must parse. Every file under
//! `docs/sprint/w7/fuzz-repros/css_parse/` is replayed here; `docs/sprint/w7/SECURITY-SCORECARD.md`
//! names the site behind each.

use manuk_css::Stylesheet;

#[test]
fn every_fuzz_repro_is_survived() {
    let dir = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/sprint/w7/fuzz-repros/css_parse"
    );
    let mut seen = 0;
    for entry in std::fs::read_dir(dir).expect("repro directory") {
        let path = entry.expect("repro entry").path();
        let bytes = std::fs::read(&path).expect("repro");
        let text = std::str::from_utf8(&bytes).expect("the css_parse target only parses UTF-8");
        std::hint::black_box(Stylesheet::parse(text));
        seen += 1;
    }
    assert!(seen >= 2, "no repros replayed from {dir}");
}

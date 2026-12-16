//! G_WASM_NO_RAW_CLOCK (W7.DEMO.1). `std::time::Instant::now()` PANICS on wasm32-unknown-unknown, and a
//! single unguarded call in `layout_document` blanked the public demo for four months. Every clock read in
//! this crate must go through `PhaseClock`.
//! RED, run: add `let _t = std::time::Instant::now();` to engine/layout/src/lib.rs outside `PhaseClock`.
#[test]
fn layout_has_no_raw_instant_now() {
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/lib.rs")).unwrap();
    let mut bad = vec![];
    for (i, l) in src.lines().enumerate() {
        let t = l.trim_start();
        if t.starts_with("//") {
            continue;
        }
        if (l.contains("Instant::now") || l.contains("SystemTime::now"))
            && !l.contains("PhaseClock(")
        {
            bad.push(format!("lib.rs:{}: {}", i + 1, l.trim()));
        }
    }
    assert!(bad.is_empty(), "raw clock read panics on wasm: {bad:#?}");
}

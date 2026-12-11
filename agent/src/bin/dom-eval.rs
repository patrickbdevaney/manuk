//! `dom-eval <url> <wait_secs> <js-file>` — load `url` under the engine, wait, evaluate the JS expression in the
//! file in the page, print its string value. The manuk-side half of `bench/agent-tasks/rg3ba_close_dom.py`.

use anyhow::{bail, Result};
use manuk_agent::AgentBrowser;

#[tokio::main]
async fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.len() != 3 {
        bail!("usage: dom-eval <url> <wait_secs> <js-file>");
    }
    let js = std::fs::read_to_string(&a[2])?;
    let mut b = AgentBrowser::new(1024, 768);
    b.navigate(&a[0]).await?;
    // W6.R1.a.a.a: the wait is PAGE time, the same thing Chrome's harness gives a page by sleeping.
    // Each `settle()` opens the virtual clock a further 1.8 s (`Page::settle_async`, 3 x 600 ms), so
    // the old loop (settle every 100 ms for `wait` real seconds) advanced ~18x real time, by a count
    // that depended on host speed: at wait 1 a 10 s timer had already fired (now=9997). Settle a fixed
    // ceil(wait / 1.8 s) times instead, so `wait` maps to page time deterministically.
    let wait: f64 = a[1].parse()?;
    let settles = (wait / 1.8).ceil().max(0.0) as u32;
    for _ in 0..settles {
        b.settle().await;
    }
    // A file may hold `//--WAIT--` lines: each part before the last is evaluated, then the page
    // settles again (so a probe can start a promise and read its outcome in the next part).
    let parts: Vec<&str> = js.split("//--WAIT--").collect();
    for part in &parts[..parts.len() - 1] {
        b.eval_value(part).await?;
        for _ in 0..settles.max(1) {
            b.settle().await;
        }
    }
    println!("{}", b.eval_value(parts[parts.len() - 1]).await?);
    // W7.H1.b.a: DOM_EVAL_ERRORS=1 also lists the page's uncaught boot errors on stderr — the first
    // missing capability of an engine-blank site is usually the first line here.
    if std::env::var_os("DOM_EVAL_ERRORS").is_some() {
        for e in b.probe_eval("").1 {
            eprintln!("boot-error: {}", e.chars().take(400).collect::<String>());
        }
    }
    Ok(())
}

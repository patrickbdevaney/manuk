# USABLE.1.b — apnews (h10) 60 s harness timeout (2026-12-15, chrome_ver=145.0.7632.116)

Gate (scripts/human-scorecard.py h10 not engine:timeout in 3/3) NOT met; node BLOCKED. WIP on branch `wip/USABLE.1.b`.

## Finding: the page is not stuck, it is slow — a finished document at 67-89 s
`manuk render https://apnews.com/ --gui-path` returns (content height 25468 px, 20k chars of text) in 67-89 s wall,
rss 2.1-2.8 GB, 8 runs. The scorecard's 60 s cap converts that into `engine:timeout`. 28k nodes, 29-32 sheets.
Time (RUST_LOG=info, one run): whole-document cascade ~37 s + layout ~7 s over ~28 restyles (3-5 s cascade each when
the sheet set or DOM changed, 0.3 s otherwise); the rest is JS and network.
Where the restyles come from (caller lines): 30 forced reflows from geometry reads in 4 script rounds (35 s in the
first baseline run); `fetch_and_apply_stylesheets` repeated 5x back to back (~5 s each) from the dynamic-script rounds
inside `settle_async`->`pump_page_fetches` (load_deadline is None there, so the between-rounds bound never applied);
post-load stylesheet + image-load restyles (~5 s each) in shell/src/main.rs.

## Attempts (all on wip/USABLE.1.b, NOT landed: no measurable gain beyond noise of +-10 s)
1. Per-document cumulative forced-reflow budget (10 s, `MANUK_REFLOW_PAGE_BUDGET_MS`), gate
   g_forced_reflow_page_budget.rs (red under mutation, green restored). Forced reflows 30 -> 7; run time 86/69/89 s.
2. `fetch_and_run_dynamic_scripts` breaks between rounds past `load_deadline` (unit test red under mutation).
3. `pump_page_fetches` lends its own deadline to those rounds. Settle phase 30 s -> ~28 s; 3 runs 79/67/71 s.
Each cut was real, but the next whole-document restyle took its place: the cost is the 3-5 s whole-document cascade itself.

## Hypothesis for the follow-up (not verified)
`stylo_engine.rs` disables the incremental cascade when `dom.all_shadow_roots()` is non-empty (`incr_on`); apnews uses
custom elements (console shows connectedCallback of a Leaderboard element). If it has shadow roots every restyle is a
full 28k-node cascade. Verify first (log `all_shadow_roots().len()`), then either support incremental restyle with
shadow roots or cache the per-sheet stylist rebuild (cascade is 2.4-5 s when n_sheets changes, 0.3 s otherwise).

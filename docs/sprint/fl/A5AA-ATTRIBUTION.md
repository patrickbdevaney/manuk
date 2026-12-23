# FL.A5.a.a — the soak slope on today's tree, and the cut

chrome_ver=145.0.7632.116 (`MANUK_CHROME_PIN`). Raw: `docs/sprint/fl/a5aa/` (flows-*.tsv, summary-*.json). Release build, 3 parallel 1,000-flow soaks per arm.

## Finding
The FL.A5.a band (0.53-0.56 MB/100) no longer holds on HEAD: the control arm (HEAD build) measures **6.84-6.90 MB/100 flows** (RSS 28 -> 108 MB). Between FL.A5.a and now FL.A1.a-e added iframes, downloads, uploads and tabs. Per-flow RSS deltas in the soak pointed at E02/E03 (popup flows); `soak_ops.py --flow E03 --mix steps:99` alone: **+230 MB per 100 repeats** (2.3 MB per run). Cause: `window.open` parks a full page as a new tab (`AgentBrowser::open_tab`) and nothing ever closes it, so the tab strip grows by one page per popup flow.

## Decisions
1. **Journal (`Page.log`) is NOT bounded.** Replay/restore/fork need the whole prefix, and without `MANUK_ACTLOG_DIR` there is no disk copy to fall back to. Instead each entry's args are held as compact JSON text (`Box<str>`, parsed on replay) rather than a `BTreeMap<String, Value>` (a 640 B leaf per entry). Measured effect on its own: 6.88 -> 6.66 MB/100 (the journal is not the dominant term now).
2. **Tabs are capped at 6** (`MAX_TABS`, `evict_old_tabs`): after a popup opens, the oldest popup that is not the active tab is closed (tab 1 is never evicted) and a note says so. `MANUK_TABS_MUTATE=nocap` disables the cap (the gate's red case).

## Result (3 x 1,000 flows per arm)
| arm | RSS slope MB/100 flows | RSS flow 1 -> 1000 MB | crashes / hangs | functional pass |
|---|---|---|---|---|
| control (HEAD, before) | 6.881, 6.900, 6.835 | 28 -> 108 | 0 / 0 | 94.5 % |
| args compacted only | 6.634, 6.658, 6.699 | 27 -> 105 | 0 / 0 | 94.5 % |
| + tab cap (final) | 0.645, 0.703, 0.661 | 27-29 -> 50-51 | 0 / 0 | 94.5 % |
| final binary, `MANUK_TABS_MUTATE=nocap` (red) | 6.845 | 28 -> 108 | 0 / 0 | 94.5 % |

Bands disjoint (0.65-0.70 vs 6.84-6.90): about 10x lower. Gate test: `mcp/tests/tab_cap.rs` (10 popups -> <= 6 tabs; nocap control keeps >= 8).
The slope is not zero because it includes the rise to the cap in the first ~200 flows and the remaining 0.015 MB per navigation (W7.P1.a.a).

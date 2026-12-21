# W7.H4 Speedometer 3.1 + scroll smoothness (chrome_ver=145.0.7632.116)

Suite: WebKit/Speedometer `release/3.1` @1386415 (prebuilt `dist/`, served by `python3 -m http.server` from the checkout, port 8731).
Page: `index.html?startAutomatically&iterationCount=3`. Rows: `docs/sprint/w7/SPEEDOMETER.tsv`.
Re-run: `node scripts/speedometer-bench.mjs 3 --iters=3` (Chrome pin) and `python3 -I scripts/speedometer-manuk.py --secs 40 --runs 3` (engine, via manuk-mcp).

## Speedometer 3.1 (3 runs each)
| arm | score (runs/min) | band | note |
|---|---|---|---|
| Chrome pin, headless, this box | 20.2 / 20.5 / 21.0 | 20.2-21.0 | |
| manuk engine (shipped `manuk-mcp`, SpiderMonkey) | **no score** | steps reached 1/58 in all 3 runs, 40 s each | runner never advances past step 1 |

Result: **LOST outright (no score), not a ratio.** Ladybird's "~1/7 of Chrome" is not reachable as a comparison until the runner can run at all.

## Top cause of the gap, named by measurement
Speedometer runs every workload inside a script-created `<iframe src=...dist/index.html>`; the workload's JS and CSS are
external. The engine fetches the iframe's HTML (http log: `GET .../dist/index.html`) and fires `onload`, but **never fetches
the child document's `<script src>` or `<link rel=stylesheet>`** (http log shows zero requests for `app.js`, `base.css`, ...).
Isolated in `tests/fixtures/iframe-ext/` (static `<iframe src>`, same result for a script-created one):
- child with inline `<script>` -> runs (`x=child-script-ran`);
- child with external `c.js` (sets the same node) -> never requested, `x=child` stays.
Without the workload scripts the runner's step 1 (TodoMVC-JavaScript-ES5) cannot complete. This is a correctness gap in
iframe child documents, not a JS-speed gap, so no JS profile can name a cause until it is fixed (follow-up W7.H4.a).
Secondary suspect, unproven until .a lands: `iframe.contentWindow.<global>` reads return undefined (cross-global property reads).

## Scroll smoothness (from W7.H7 `scripts/scroll-bench.mjs`, re-run at this HEAD: 3/12 rows OVER, same rows)
light 3.5-4.2 ms p95, fixedhdr 3.6, busy 3.5 (Chrome busy p95 33.4 ms, 19.4-19.7% dropped); heavy 90.9-92.0 ms p95, 100% dropped vs
Chrome 16.7. Top cause of the scroll gap = CPU raster of the heavy shadow/gradient page; attacked by W7.H7.a/b (already in graph).
Caveat (from H7): manuk arm is paint cost of one scrolled viewport with no page script; Chrome arm is vsync-capped rAF interval.

## Gate can go red
`speedometer-manuk.py` exits 1 with `score=none` on the real page; the same script against a fixture publishing `#result-number`
returns the score and exit 0 (checked), so the parser can see a score when one exists.

## W7.H4.b: correction. The 58/58 engine rows were Chrome
- The `target/release/manuk-mcp` built 07:23 printed `manuk-mcp: chrome backend: Chrome/145.0.7632.116` on navigate and
  had a `chrome.real` child process; `profile=full`. HEAD's `mcp/src/main.rs` runs the engine by default (`run_stdio`), so
  that binary did not match HEAD. Every manuk `58/58` row (W7.H4.a.a and this node's first run) was a Chrome number.
- Rebuilt `manuk-mcp` from the tree (07:42, `profile=lean`, no Chrome child). Its page stays at `1 / 174`
  (TodoMVC-JavaScript-ES5) for the whole 600 s of run1 (`0/58`, `score=none`), and it still sits there at 10 s, 30 s and 60 s
  probes. The engine reaches no score.
- Chrome arm, re-run today on the same box: 20.0 / 19.5 / 19.8 (chrome_ver pinned; earlier 20.2 / 20.5 / 21.0).
- Ratio vs Chrome: **not computable** (no engine score). Lever priced first: the stall is a runner-correctness gap, not a
  JS-speed gap, and it moves the Speedometer row only; no human-corpus site was counted as moved (not measured). Hence no
  speed work here.
- Harness defect: `speedometer-manuk.py` calls `wait_for ms=1000`, which is not a valid argument (`wait_for` needs `text` or
  `handle`), so every "wait" is an error and the loop is a tight observe loop. Fixed by follow-up W7.H4.b.b.
- Follow-ups: W7.H4.b.a (name the stall and fix it), W7.H4.b.b (harness refuses a Chrome-backed run), W7.H4.b.c (re-verify
  the W7.H4.a and W7.H4.a.a claims on a clean build).

## W7.H4.b.a.a.a: same-session band and profile (2026-12-21, chrome_ver=145.0.7632.116)
Back to back on one box: Chrome pin 20.8 / 20.9 / 20.9 (iterationCount=3), then manuk engine (`manuk-mcp --backend engine`, build of
2026-12-19 23:23, jit default) 3.05 / 3.02 / 3.07, 174/174 steps, ~151 s each. Load: before 0.86 3.96 7.11, after 3.63 4.20 5.92,
memory PSI some avg60 ~2%. Two earlier engine runs cut by `--secs 150` (148/174, 132/174) are annotated INCOMPLETE; a first pass
under an external job's 33% memory PSI was discarded (render timings are invalid under memory pressure).
**Ratio manuk/Chrome = 3.05 / 20.9 = 0.146 (Chrome about 6.9x faster).** (W7.H4.b.a.a's 4.2 was taken at lower box load/other build; do not diff.)

Profile (gdb sampling of an unstripped `manuk-mcp`, 191 stops at ~0.4 s, run slowed by gdb so shares are relative; raw stacks in
`SPEEDOMETER-samples-H4baaa.txt.gz`; the idle stdin-reader thread and parked threads removed, 139 busy thread-samples):
| inclusive bucket | samples | share |
|---|---|---|
| style cascade (`manuk_page::cascade_styles` -> `cascade_via_stylo_sized`) | 97 (82 under `cascade_styles`) | **69.8%** |
| SpiderMonkey / JS glue | 22 | 15.8% |
| layout (manuk_layout / taffy) | 12 | 8.6% |
| html parse | 4 | 2.9% |
| other (svg convert, charset sniff) | 4 | 2.9% |
Of the cascade samples 64 sit under `Page::fetch_and_load_iframes -> render_iframe_inner -> load_dom_with_modules -> from_dom`: the
per-workload iframe's full-document cascade. Hot leaves: `style::custom_properties_map::Iter`, SipHash (`RandomState`) HashMap
lookups in a thread-local RefCell, `Vec` growth. **Top cause: stylo cascade of each workload iframe (custom-property map walks,
SipHash maps), not JS execution.** Earlier jit rows (none 2.17 / baseline 4.2 / full 4.78) show JS tier matters too but the
sampled wall is 15.8% JS. Follow-up: W7.H4.b.a.a.a.a.

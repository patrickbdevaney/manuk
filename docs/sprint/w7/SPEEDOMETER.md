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

# FL.P1.4 — fold settled + finish_loading + fetch_join_total: null result (nothing left to fold)

chrome_ver = 145.0.7632.116. Command: `python3 -I bench/conc/w7_p1ba_attrib.py 1 100` (release manuk-mcp, `--backend engine`, tiny script-less page, 100 timed navigates, sum-check PASS).

| stage | FL.P1 plan (pre FL.P1.2) p50 ms | now p50 ms |
|---|---|---|
| fetch_join_total (loopback fetch itself) | 0.50-0.54 | 0.564 |
| finish_loading | 0.28-0.29 | 0.015 |
| settled | 0.67-0.69 | 0.001 |
| load_async | | 0.352 |
| client wall | | 1.422 |

The 0.67 + 0.28 ms of `settled` + `finish_loading` was the JS realm build on the first poll/settle. FL.P1.2 (lazy realm) removed it: both stages now sum to 0.016 ms on a page with no pending work. The gate asks for a fall of >= 0.3 ms from folding them; the most a fold can save is 0.016 ms, so the gate cannot be met. `fetch_join_total` is the HTTP fetch itself (nothing to fold: it is the work, not a wrapper), 0.56 ms.

No code was changed. Follow-up FL.P1.4.a targets the remaining fetch (0.56 ms) and load_async (0.35 ms).

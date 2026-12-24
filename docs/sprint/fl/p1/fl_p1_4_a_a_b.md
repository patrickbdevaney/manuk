# FL.P1.4.a.a.b — keep-alive (HTTP/1.1) arm beside the HTTP/1.0 arm (chrome_ver = 145.0.7632.116)

Change: `bench/conc/w7_p1ba_attrib.py` gains `--keepalive` (and a red-case flag `--mutate-close`). The default
arm is unchanged: same HTTP/1.0 close-per-response handler, same N=200, R=3. The keep-alive arm serves HTTP/1.1
(`disable_nagle_algorithm` on, see below), its rows carry run labels `ka-1..ka-R`, and it adds one gate row,
`keepalive_pooled_p50_us:fetch_connect(resolve+tcp)`.

Node gate: new arm `keepalive`: fetch_connect p50 = 0 us on navigates after the first (pooled), sum check PASS on
both arms; the HTTP/1.0 arm keeps its server, N and R unchanged.
`fetch_connect` is the pair `fetch_resolve + fetch_tcp` since FL.P1.4.a.a.a split it.

## Commands and results

| run | command | rows | exit |
|---|---|---|---|
| keep-alive arm | `MANUK_CHROME_PIN=145.0.7632.116 python3 -I bench/conc/w7_p1ba_attrib.py --keepalive 3 200` | `fl_p1_4_a_a_b_keepalive.tsv` | 0 |
| red case | `... --keepalive --mutate-close 1 200` (keep-alive label, HTTP/1.0 server) | `fl_p1_4_a_a_b_keepalive_mutant_close.tsv` | 1 |
| HTTP/1.0 arm, unchanged | `... 3 200` | `fl_p1_4_a_a_b_close_arm.tsv` | 0 |

Keep-alive arm, p50 µs per run (ka-1 / ka-2 / ka-3):

| stage | ka-1 | ka-2 | ka-3 |
|---|---:|---:|---:|
| fetch_resolve | 0.0 | 0.0 | 0.0 |
| fetch_tcp | 0.0 | 0.0 | 0.0 |
| fetch_ttfb | 321.0 | 297.0 | 292.0 |
| fetch_body | 29.0 | 24.0 | 23.0 |
| fetch_join_total | 371.5 | 344.0 | 335.0 |
| attr sum_gap (<= 50) | PASS | PASS | PASS |
| wall sum check | PASS | PASS | PASS |
| keepalive_pooled (resolve+tcp = 0) | PASS | PASS | PASS |

HTTP/1.0 arm, unchanged (run 1 / 2 / 3): fetch_tcp 165 / 162 / 203 µs, fetch_resolve 0 (IP literal),
fetch_ttfb 168 / 167 / 168 µs, fetch_join_total 394.0 / 384.5 / 425.5 µs; attr sum_gap 10.0 / 5.5 / 4.5 µs PASS;
wall sum check PASS x3.

## Gate evidence

- **Pooled**: on the keep-alive arm the new-connection stages are 0 on every run (p50). The trace (`--net-trace`,
  run before the Nagle fix below, same connection behaviour) shows `connect` = 1 line per run against 205 `req` and
  205 `body` lines: one connection serves every measured navigate. That 1 connect is the first warm-up's.
- **Sum check on both arms**: PASS in all runs above.
- **Red**: `--mutate-close` labels the arm keep-alive but serves HTTP/1.0 (close per response). Then
  `fetch_tcp` p50 = 170.0 µs, `keepalive_pooled ... FAIL`, exit 1 (`fl_p1_4_a_a_b_keepalive_mutant_close.tsv`).

## Two things found while building the arm (not hidden)

1. **Nagle stall in the first version of the keep-alive server.** With HTTP/1.1 the server sent headers and body in
   two small writes; Nagle held the body for the client's delayed ACK. `fetch_body` read 40.5 ms p50, and
   `fetch_join_total` 41 ms. Fixed by `disable_nagle_algorithm = True` on the keep-alive handler only. The HTTP/1.0
   arm does not set it (its close flushes the response), so that arm is unchanged.
2. **Pooled ttfb is higher, not lower.** On the pooled arm `fetch_ttfb` is ~290-320 µs against ~165-170 µs on the
   fresh-connect arm. The total is lower on the pooled arm (335-371 µs vs 384-425 µs p50), but the gap is only the
   ~130 µs connect minus the ~130 µs ttfb rise, and this run does not attribute the ttfb rise. The cause is not
   established here; a follow-up row (FL.P1.4.a.a.b.a) is filed to find it. **No speed claim is made:** no SCOREBOARD
   row, no "faster" wording. These are attribution numbers on a loaded box.

Notes: the load average was 4-6 during these runs. All runs were in a `systemd-run --user --scope` with
`MemoryHigh=12G`. Attribution, not a benchmark.

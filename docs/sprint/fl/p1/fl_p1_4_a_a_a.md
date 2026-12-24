# FL.P1.4.a.a.a — fetch_connect split into resolve vs tcp (chrome_ver = 145.0.7632.116)

`fetch_connect` is now two disjoint stages: `fetch_resolve` (the `GuardResolver` lookup + egress filter, timed by a task-local
`RESOLVE_CLOCK` the resolver stores into) and `fetch_tcp` = connect − resolve (TCP connect + hyper connection setup; also the TLS
handshake for https, which this layer cannot separate — the bench is plain http). Command:
`MANUK_CHROME_PIN=145.0.7632.116 python3 -I bench/conc/w7_p1ba_attrib.py 3 200 [--host=localhost]`. Raw: `fl_p1_4_a_a_a_ip.tsv`, `fl_p1_4_a_a_a_localhost.tsv`.

| p50 µs | URL host | run 1 | run 2 | run 3 |
|---|---|---:|---:|---:|
| fetch_resolve | 127.0.0.1 (IP literal) | 0.0 | 0.0 | 0.0 |
| fetch_tcp | 127.0.0.1 | 204.0 | 166.0 | 163.0 |
| fetch_resolve | localhost | 113.5 | 132.0 | 150.5 |
| fetch_tcp | localhost | 56.0 | 56.0 | 55.0 |
| sum gap (limit 50) | 127.0.0.1 | 0.5 PASS | 2.0 PASS | 3.0 PASS |
| sum gap (limit 50) | localhost | 2.5 PASS | 11.0 PASS | 4.0 PASS |

- **Stage owning >= 50% of connect**: on the default bench (IP literal, hyper skips DNS) `fetch_tcp` owns ~100% (p50 163-204 µs, resolve 0).
  With a hostname (`localhost`) `fetch_resolve` owns ~67% (p50 113-150 µs of ~170-205 µs connect). So the "~240 µs connect" of the parent
  node was TCP + hyper connection setup, not DNS; a hostname URL adds a ~110-150 µs resolve (the system `getaddrinfo` via `lookup_host`).
- **Red case**: `--host=localhost --mutate=fetch_resolve` gap 124.5 µs, FAIL, exit 1. (With an IP literal the resolve stage is 0, so the
  mutant is only detectable on a hostname URL.)
- Loaded box; absolute values are attribution, not a benchmark or speed claim (no SCOREBOARD row).

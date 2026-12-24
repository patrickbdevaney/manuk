# FL.A7.b.a.a.a.a — pw-proc HTTP 400 mitigation: retry with the tool list reordered (reasoning_effort=low)

chrome_ver=145.0.7632.116, model openai/gpt-oss-20b, reasoning_effort=low, temperature 0, Groq keys 1,3-5,9-16 (capture)
and 17,18 (replays). 2026-12-24.

Capture (`cap/`, `bad/`): `a7baaa_capture.py seq --arms pw-proc --reps 12 --seed 1` (36 runs) saved 7 distinct failing
request bodies (sha1 of each body differs): 5 "Parsing failed", 2 "Tool call validation failed". 7 of 36 runs ended infra
on a 400 (the earlier FL.A7.b.a.a.a capture saw 1 of 9). Run with `MANUK_ALLOW_STYLO_MCP=1` (pw-proc does not use manuk-mcp)
through a runpy wrapper because `bench/conc/bisect.py` shadows the stdlib module when bench/conc is sys.path[0].

Pre-registered before any replay: gate set = the first 3 histories in capture order; a history is cleared when all 3
reordered replays (`a7baaa_shuffle.py BAD OUT 3 N`, seeded permutation) return ok; green = >=2 of 3 cleared.
Control (added after the first replays showed the 400 is not deterministic): the same requests retried 3x in the
original order (`A7_SHUF_OFF=1`, `ctrl-N.tsv`). `verdict.py DIR shuffle|retry` applies the same rule to either.

Results (verdict-shuffle.txt, verdict-retry.txt):
- Gate (shuffle): GREEN, 2 of 3 cleared (bad-1 1/3 ok, bad-2 3/3, bad-3 3/3).
- Same rule on plain retries: RED, 1 of 3 cleared (bad-1 0/3, bad-2 3/3, bad-3 1/3). bad-2's clearance is therefore not
  attributable to the reorder.
- All 7 histories: reordered requests 400 on 4 of 21; requests in the original order 400 on 24 of 35
  (one-sided Fisher p=0.00036).
- The 400 is stochastic, not deterministic: the original-order replay of a captured failure returned ok in 11 of 35 tries
  (the n=1 history in FL.A7.b.a.a.a happened to repeat 3/3).

Reading: a single retry with a reordered tool list turns about 81% of these 400s into a valid response (17/21), against
about 31% for a plain retry (11/35). This was measured on replayed single requests, not end-to-end task pass rate, and
nothing in the harness applies it yet.
replay-6-partial.tsv is a run cut off by a TLS handshake timeout (baseline 400, shuffle1 ok); replay-6.tsv re-ran it with
the same seed and is the one counted.
Not investigated here: 11 of 36 runs failed (not infra) at 2 turns, mostly `form`.

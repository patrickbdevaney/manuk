# FL.A2.b — token anatomy on the external slice (X01-X14, 3 runs, Haiku, chrome_ver=145.0.7632.116)
Source: tr-ext-manuk/, tr-ext-playwright/ (42 stream-json transcripts per arm), ext-*.tsv; table in anatomy-ext.md (fl_a2_anatomy.py).

| arm | pass (runs) | billed/task | obs_est | obs share of billed | turns | total incl cache_read |
|---|---|---|---|---|---|---|
| manuk | 39/42 | 7,654 | 2,089 | 27% | 3.0 | 100,591 |
| playwright | 32/42 | 10,993 | 3,739 | 34% | 5.9 | 152,187 |

* manuk billed 30% below Playwright, total 34% below, at higher pass (39 vs 32 of 42 runs).
* Observation share (27% / 34%) is within the own-suite band (25-37%): the external pages do not make observation dominate. The
  prompt/tool-schema fixed part (~64%) is still the biggest share for both arms; no further observation cut is indicated by this slice.
* obs_est is chars/3.5 (estimate); billed and turns are exact.
* **FL.A1 60 flows: not measurable here.** They are scripted and model-free (full-browser/README.md), so no token transcripts exist.
  Follow-up row FL.A2.b.a drives a flow subset through Haiku.

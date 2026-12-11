# W7.T2.a — reader-corpus a11y/shape parity, Boa 0.22 vs SpiderMonkey

Harness: `bench/own-engine-reader` (Boa 0.22 + a 67-line JS prelude over 14 natives; `#![forbid(unsafe_code)]`; parses with manuk-html, builds the tree with manuk-a11y `build_tree`) vs SM arm `target/release/a11y-dump --deterministic` (full page pipeline, tree built at repo HEAD c6c3d998e + dirty tree). Driver: `python3 -I scripts/reader-parity.py` (needs `MANUK_CHROME_PIN`). Corpus: `reader-corpus.txt`, 22 offline pages, pre-registered before the first run. Rows: `reader-parity.tsv` (chrome_ver=145.0.7632.116).

Compared per page: the (role,name,state) sequence in document order; geometry dropped (Boa arm has no layout). `shape` = role/state sequence differs; `name_only` = shape equal, names differ.

## Result (one run, deterministic arms except Boa's clock/RNG)
22 pages: **14 identical, 8 differ, 0 shape diffs, 0 arm errors.** All 8 are name-only:
- p01, p02, p03, p08, p09 (5): clock/RNG text. SM `--deterministic` pins Date/Math.random; the Boa arm does not. Harness artefact, not a binding defect. Not fixed here.
- p06: SM shows `pending` (script did not run to completion on a file:// page; localStorage). SM-side behaviour, not investigated.
- p10: Boa has no `Intl` in this build (`ReferenceError: Intl is not defined`), so the script dies and the heading stays `pending`. Genuine Boa gap for scripts using Intl.
- p12: task order `sqmt` (SM) vs `smqt` (Boa). Spec order for `Promise.resolve().then(m); queueMicrotask(q)` is m before q, i.e. Boa's `smqt`; SM-side ordering looks non-spec. Not investigated further.

## Gate falsification
`--break-binding` (getElementById always misses): diff pages 8 -> 11, shape diffs 0 -> 2. The count rises when the binding breaks.

## Not claimed
No speed/memory claim. Corpus is 22 small fixtures, not the 200-site corpus; N=1 (outputs deterministic apart from the clock/RNG pages). Parity on real sites needs fetch+CSS+layout in the Boa arm (not built).

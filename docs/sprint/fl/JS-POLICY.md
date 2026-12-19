# FL.J2 — JS execution policy seam: which engine and tier per context

Finish-line rows touched: **A1/H3** (agent turnaround, daily-driver feel) against the security axis. chrome_ver=145.0.7632.116 (MANUK_CHROME_PIN).
Raw rows: `docs/sprint/fl/JS-POLICY.tsv` (kernels, call, realm; 3 runs) and `docs/sprint/fl/JS-POLICY-settle.tsv` (200 live sites x 3 tiers x 3 runs = 1800 rows; FL.J2.c).
Reproduce: `cargo build --release --bin a11y-dump && python3 -I bench/js-policy/run.py --runs 3 --out X.tsv` (settle: `--only settle --sites 200 --timeout 30`; ~7 h at this network speed, run it in its own `systemd-run --user --unit=... --slice=backseat.slice` service).
Arms: SpiderMonkey (mozjs_sys 153.9) through `a11y-dump` with `MANUK_JIT_MODE=full|baseline|none`; "full" = every tier, "baseline" = baseline interpreter+compiler only (Ion, native regexp, wasm JIT off), "none" = no JIT tier (jitless).

## Policy table (the code is `tier_for` in `engine/js/src/sm/hardening.rs`; one function, tested)
| context | tier | why (numbers below) | measured cost vs the alternative |
|---|---|---|---|
| agent on an untrusted page (default) | SpiderMonkey **baseline** | Ion and wasm-JIT off removes the tier all 12 recent SpiderMonkey CVEs in our evidence base sat in (JIT or wasm); page settle costs little (see below) | CPU-bound kernels 1.1x-8x slower than full (fib27 9.0 vs 2.6 ms); settle over 200 sites: +5% sum of per-site medians vs full (2097 vs 1998 s), but 26 of 190 sites are disjoint-band slower under baseline and 5 faster |
| agent, operator `--jitless` | SpiderMonkey **none** | no generated machine code at all | 1.9x-9.6x slower than baseline on kernels (fib27 86 vs 9.0 ms); settle over 200 sites: +12.5% vs baseline (2360 vs 2097 s), 44 sites disjoint-slower vs 10 faster |
| human browsing (address bar, any site) | SpiderMonkey **baseline** | any URL is untrusted; same exposure argument as the agent | same as row 1; a heavy web app that is CPU-bound pays the kernel ratios (Speedometer is unscoreable, see below) |
| local page (loopback/file/about, operator-controlled) | SpiderMonkey **full** | no untrusted code; fastest tier | none (this is the fastest) |
| reader / extraction | **no script** | page script is not needed to read; I6 | zero script cost; pages that render only via JS read as empty |

Engines not selectable today (stated, not hidden): **own engine (`engine/ownjs`)** — an interpreter spike with no closures, `new`, try/catch, regexp (`docs/sprint/fl/OWN-JS.md`); 2.9-4.0x faster than SM's *interpreter* on 3 kernels but 1.9x-2.5x slower than SM baseline, so even complete it would not beat the baseline tier on speed; its case is the unsafe surface (0 `unsafe`, `forbid(unsafe_code)`). **Boa 0.22** — test262 95.09% (meets the reader bar by 0.09 pt) but 13-140x slower than SM on first-call kernels, no DOM bindings, 566 `unsafe` mentions (JS-SCORECARD W7.T2). Both stay behind the `JsEngine` trait; the table gets a row when one clears its bar. Own-engine JIT: the Pareto above says the prize is the gap between baseline (9.0 ms) and full (2.6 ms) on fib27, a 3.5x ceiling for a JIT, bought with exactly the JIT-page exposure the untrusted rows exist to avoid; a JIT for our engine pays only for the local/trusted row, which is the smallest use. Not worth starting before the interpreter passes test262.

## Measured cost per tier (3 runs, min-max (median); in-page ms from `bench/own-js/page.html` kernels; SM through a11y-dump)
| metric | full | baseline | none (jitless) |
|---|---|---|---|
| fib(27) ms | 2.5-2.9 (2.6) | 7.9-9.9 (9.0) | 84.7-89.6 (86.0) |
| prop loop 1M ms | 2.9-2.9 (2.9) | 23.1-26.6 (23.7) | 176.8-180.0 (178.1) |
| string build 20k ms | 3.2-3.5 (3.2) | 3.4-3.8 (3.5) | 6.4-6.6 (6.5) |
| array push+sum 200k ms | 2.4-2.9 (2.4) | 6.1-6.2 (6.1) | 37.5-39.5 (38.2) |
| agent call, empty page, wall ms (one-shot process) | 52.5-55.8 (53.5) | 52.3-56.0 (54.0) | 55.1-59.9 (55.6) |
| agent call RSS MB | 34.5-35.6 (35.2) | 34.9-35.0 (35.0) | 34.3-35.4 (34.6) |
| MB per realm (50 iframes) | 0.338-0.348 (0.342) | 0.330-0.364 (0.350) | 0.320-0.325 (0.325) |

Reading: the tier does not change memory per realm or per-call fixed cost (bands overlap; ~0.33 MB/realm, ~35 MB RSS, ~54 ms one-shot call) — the entire cost of a tier is JS throughput on hot loops. Matches the earlier JIT.BASE microbench (full 30 / baseline 394 / jitless 3620 ms on a 10M loop; ratios 13x and 9.2x).

### Settle time, live web (FL.J2.c: a11y-dump wall ms per page, 200 sites = `docs/bench/corpus-crux-trend.txt`, 3 runs per tier, 1800 rows, chrome_ver=145.0.7632.116)
Per site, the 3-run median is taken; the paired comparison uses the 190 sites that returned a number in all 9 rows (10 sites had at least one 120 s TIMEOUT: 7 full / 16 baseline / 21 none rows in total, kept as TIMEOUT in the TSV and excluded here).

| tier | sum of per-site medians (190 sites) | median per-site ratio vs full | sites disjoint-band slower / faster than full |
|---|---|---|---|
| full | 1998 s | 1.00 | - |
| baseline | 2097 s (+5.0%) | 1.013 | 26 / 5 |
| none | 2360 s (+18.1% vs full, +12.5% vs baseline) | 1.043 | 44 / 10 (vs baseline) |

Paired median ratios: baseline/full 1.013, none/baseline 1.047, none/full 1.043.
Reading: the baseline tier's settle cost is small in aggregate (+5%) but is not zero: on the sites whose 3-run bands do not overlap, baseline is slower on 26 and faster on 5, so "indistinguishable from full" is withdrawn and replaced by these numbers. Jitless is the costly arm (+12.5% vs baseline in the sum; bands disjoint and slower on 44 sites). Per-site single examples (3-run median, ms): ebay full 14708 / baseline 17009 / none 26421; fdown.net 771 / 858 / 1551; bill.pitc.com.pk 3437 / 4948 / 3581; agoda full 21110 / baseline 31680 / none 18929 (agoda's bands span 12-33 s on every tier: network noise, read as no tier effect). Sites are network-bound; one box, one time window; the rows are not a controlled network. The policy decision (baseline for untrusted pages) was taken on the security axis; this table is the price, now measured, and it is a follow-up candidate for a re-measure on the 26 disjoint-slower sites (FL.J2.c.a).

## Security exposure per tier (from the repo's evidence; not re-derived)
| tier | JIT code pages | SpiderMonkey CVE exposure | unsafe surface |
|---|---|---|---|
| full | RWX-transition JIT pages, Ion + baseline + wasm JIT | all 12 CVEs fixed since ESR 140.12 (MFSA 2026-70 .. 2026-99, incl. critical CVE-2026-15718, wasm) were wasm/JIT bugs; 0 of 12 in the frontend (SYNTHESIS.md, LEDGER W1B03) | C++ engine + our embedding (616 `unsafe` sites, JS-SCORECARD) |
| baseline | baseline-compiler pages only; Ion and wasm JIT off | removes the Ion and wasm classes; **how many of the 12 touched the baseline tier is not established here** (follow-up FL.J2.a) | same |
| none | no generated code | removes the JIT class entirely; logic / GC / binding bugs remain (Microsoft 2021: ~45% of V8 CVEs were JIT, the rest are not removed by jitless) | same |
| own engine / Boa | none (interpreters) | n/a; both re-import their own bug classes | 0 (ownjs, forbid) / ~566 mentions (Boa) |
CVE history **by tier since 2020** is NOT measured: only the 12-CVE sample above exists in the repo.

## Not measured (no number invented)
- **Speedometer 3.1 per tier** (FL.J2.b; `scripts/speedometer-manuk.py` via `manuk-mcp --jit-tier full|baseline|none`, 3 interleaved runs each, engine backend, iterationCount=3, rows in `docs/sprint/w7/SPEEDOMETER.tsv`, chrome_ver=145.0.7632.116):

  | tier | runs/min (3 runs) | band | wall s |
  |---|---|---|---|
  | full | 4.78 / 4.74 / 4.76 | 4.74-4.78 | 68 |
  | baseline (agent/human default) | 4.20 / 4.21 / 4.19 | 4.19-4.21 | 70-71 |
  | none (`--jitless`) | 2.171 / 2.171 / 2.17 | 2.17 | 95-96 |

  Baseline costs 12% against full; jitless costs 55% against full (48% against baseline). Chrome pin on the same box: 20.0-21.0, so even full is ~4.2x slower; the tier choice moves a heavy web app by at most 2.2x, the engine gap is mostly not the JIT. Gate: a mutant server answering 404 for the workload `.js`/`.css` scores `none` (0), steps 1/174. Earlier rows in that file without a `jit=` column ran before `--jit-tier` existed (the `MANUK_JIT_MODE` env is ignored by shipping binaries) and are all baseline.
- 200-site settle: measured above (FL.J2.c). Settle on a non-network-bound page set is still not measured.
- Agent ms/call under a multi-step task (only the one-shot empty-page call and the settle wall).

## Wiring and the gate
`ExecContext` -> `tier_for` -> `JsTier::{SpiderMonkey(JitMode) | NoScript}` in `engine/js/src/sm/hardening.rs`; `apply_context` sets the process tier; `shell_mode` (shell), `confine::set_jit_mode` (agent) and `manuk-renderer` (broker `--jitless`) now all route through it. Process-wide today (a per-realm tier needs `JS::DisableJitBackend`-style per-runtime control, not bound by mozjs). Test: `cargo test -p manuk-js --features spidermonkey --lib policy_tests` (3 tests). Red proof: changing the agent/human tier to `Full` in `tier_for` failed all 3 tests; restored.

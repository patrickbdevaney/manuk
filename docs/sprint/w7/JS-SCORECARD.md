# W7.T1 JS-SCORECARD — where an own JS engine can beat SpiderMonkey AND V8 (Track F)

chrome_ver=145.0.7632.116 (MANUK_CHROME_PIN; no browser is run by this card, the pin is carried for the repo-wide diff rule).
Raw rows: `docs/sprint/w7/JS-SCORECARD.tsv` (3 runs each). Harness: `python3 -I bench/js-scorecard/run.py --runs 3`.
Owner ambition (W7-NORTH-STAR): "better, faster and more secure than SpiderMonkey or Blink(V8)". This card decides where that is winnable.

## Arms and honest caveats (read before comparing)
- **SpiderMonkey arm** = the shipped `target/release/manuk-mcp` (mozjs 0.27, JIT on, full profile), loading `bench/js-scorecard/*.html` over loopback. Numbers include the manuk session (HTTP fetch, DOM, layout, a11y observe), not bare SM.
- **V8 arm** = system `node` v20.16.0 (V8 as shipped by Node), NOT a pinned `d8` and not Chromium's V8 build; node's process bootstrap is in its wall/RSS. `d8` is absent on this box (follow-up W7.T1.a pins one).
- `performance.now()` inside the manuk page is **1 ms quantised** (determinism clock), so SM "first call" rows below ~10 ms carry +-1 ms; V8 rows are sub-ms resolved. Bands below are min-max of 3 runs.
- Same `kernel.js` source in both arms (`fib`, string build/split, JSON round-trip), run at top level of the main realm (a first V8 draft ran it inside `vm.createContext` and was 30x slower from sandbox interceptors; that arm was discarded as unfair).
- Single box, single kernel set. These are micro-kernels, NOT Speedometer/JetStream; they say nothing about real-page JIT behaviour.

## Measured baselines (3 runs, min-max, median)
| row | unit | SpiderMonkey | V8 (node 20.16) | read |
|---|---|---|---|---|
| empty page/process wall (floor for per-session cold start) | ms | 65.9-66.6 (med 66.1; manuk session + page) | 81.0-83.6 (med 81.7; `node -e 0`) | different floors, not engine-only |
| empty page/process peak RSS | MB | 34.0-34.2 | 48.7-49.2 | |
| 50 realms created + touched, wall | ms | 4 (quantised, 4-4) | 29.3-37.1 (50 `vm.createContext`) | SM realm is ~0.08 ms; V8 context ~0.6 ms |
| 50 realms, peak RSS of whole process | MB | 44.8-45.5 (+10.8 MB over empty page = ~0.22 MB/realm) | 57.5-58.7 (+8.9 MB over empty process = ~0.18 MB/context) | roughly equal per realm |
| first-call fib(27), no warmup | ms | 9-10 | 3.06-3.08 | V8 faster cold (baseline tier) |
| first-call strings 20k | ms | 4-5 | 7.0-7.5 | SM faster |
| first-call JSON/objects 10k | ms | 10-11 | 16.2-17.2 | SM faster |
| warm throughput fib(34) | ms | 285-338 | 56.0-56.5 | V8 ~5x faster: the row we lose |
| warm throughput strings 1M | ms | 293-399 | 351-409 | tie inside band |
| process-fork child spawn (mean of 3 children per run) | us | 823-1024 (`fork-probe quiesced`, ~4.1 MB private dirty per child) | no equivalent (V8 has no fork-after-load; nearest is isolate-from-startup-snapshot, UNMEASURED) | SM-side only |
| kernel session peak RSS (whole process incl. 1M-string work) | MB | 109.8-111.0 | 215.3-222.3 | not engine-only: node holds the 1M-element arrays differently; reported, not claimed |
| unsafe surface of our embedding (`unsafe` lines in engine/js/src, counted by `grep -c`) | lines | 616 (TRACK-R: 615 in the table, comments excluded) | n/a (SM and V8 are themselves C++) | |

Not yet measured on either arm (no number is invented): test262 % for SM and V8 as run by *our* harness; settle time on the 200-site corpus; heap snapshot ms; fuzz findings per CPU-hour. Follow-ups W7.T1.a/b/c.

## Pre-registered win bars (written 2026-11-30 BEFORE any own-engine number exists; do not edit after W7.T2 produces one)
Rule for every row: the own-engine 3-run band must lie entirely outside BOTH baseline bands on the better side, by at least the stated margin, on the same box and same kernel source, measured by the same harness. "Within band" = tie, not a win. A row that wins in one arm only is reported as a win over that arm only.

| row | win = own engine ... | why this row can be won | expected |
|---|---|---|---|
| cold start per realm (new realm to first eval) | <= 0.5x the lower of SM/V8 baseline medians (SM ~0.08 ms/realm) | no JIT/ICU/self-hosted-builtin init; lazy builtins | winnable but SM is already cheap: genuinely uncertain |
| MB per realm (marginal, 50-realm delta) | <= 0.5x the lower baseline (~0.18 MB) | compact object model, shared immutable builtins | uncertain |
| fork/snapshot ms per child | <= 0.5x SM baseline (~0.9 ms) with <= SM private-dirty MB | heap in one arena, no JIT code/threads to quiesce | winnable (design-level) |
| first-call (cold, no warmup) kernel ms | <= 1.0x the faster of SM/V8 on >= 2 of 3 first-call kernels | interpreter-only tier | partially winnable: V8 3 ms fib27 is a high bar |
| settle time on the 200-site corpus | <= 0.9x the lower baseline median, and zero page-behaviour regressions vs oracle | short-lived pages never warm a JIT | the headline hypothesis; baseline not yet measured |
| test262 % | switch bar stands unchanged: >= 97% (TRACK-R §0); the narrower reader context uses the number W7.T2 pre-registers | | |
| memory-safety | 0 `unsafe` outside one named arena/FFI module; >= 1 fuzz target running with 0 open crashers; own engine's unsafe LOC reported beside SM/V8 (C++, unmeasurable by this metric: report the *class*, not a ratio) | memory-safe Rust, no JIT | winnable outright |
| warm throughput (fib34, strings 1M; Speedometer, JetStream when runnable) | NOT a win bar. Loss bar: stay within 2x of SM (TRACK-R switch criterion). Expected to LOSE to V8 (~5x on fib34) and to exceed 2x of SM on fib34 for any interpreter. Reported as lost, never hidden | decades of JIT work | LOSE |

## Verdict from the baselines alone
- **Security** is the clearly winnable row. **Fork/snapshot** and **settle time on short pages** are the performance rows with a design reason to win. **Per-realm cold start and MB** are close to SM already (0.08 ms, 0.2 MB): beating them by 2x is a real hurdle, not a given.
- **Peak throughput is lost** to V8 by ~5x on a pure-CPU kernel; SM is ~5x slower than V8 here too, so "faster than SpiderMonkey" on throughput is a smaller gap than "faster than V8" but still needs a JIT-class engine. Keep SpiderMonkey for heavy human pages, per the North Star.
- V8's cold first call (fib27 3 ms vs SM 9-10 ms) shows V8's baseline tier is not slow cold, so "interpreter beats JIT cold" is not assumed for V8.

## Follow-ups
W7.T1.a pin d8 (or Chromium's V8) and re-run V8 arm; W7.T1.b measure SM/V8 settle time on the 200-site corpus; W7.T1.c measure SM/V8 test262 via the repo's harness and node/SM snapshot ms.

## W7.T2 pre-registration (written 2026-11-30 BEFORE the first own-engine test262 run)
- Own-engine arm = Boa 0.22.0 (crates.io, unmodified, TRACK-R §4 option A), interpreter-only, embedded from `bench/own-engine` (`#![forbid(unsafe_code)]`). Option B (Nova) and C stay unmeasured.
- test262 corpus: tc39/test262 HEAD 380d42b7, files under `test/built-ins` + `test/language`, excluding `Temporal`, `intl402`, `*_FIXTURE*`, and `flags: [module]` (SKIP, not counted). Harness = `own-engine-bench t262` (strict + sloppy per flags; a minimal `$262` with no createRealm/agent/detachArrayBuffer, so tests needing them count as FAIL, not skipped). 10 s per-test wall.
- **Reader-context enable bar (pre-registered): >= 95.0% of in-scope tests pass.** The 97% GUI switch bar (TRACK-R §0) is unchanged and not claimed.
- Reader-corpus a11y/shape parity vs SM needs the JsEngine seam (W7.T0.a, not landed); it is NOT measured by this node and stays an open follow-up. No parity claim is made.

## W7.T2 result: Boa 0.22.0 (own-engine arm A), measured 2026-11-30
Raw rows: engine `boa-0.22` in `JS-SCORECARD.tsv` (3 runs, `bench/own-engine/run.sh`). test262 per-file results: `docs/sprint/w7/t262-boa-0.22.txt` (single run, deterministic, 8 shards).
| row | Boa 0.22 (3 runs) | SM baseline | V8 baseline | verdict vs pre-registered bar |
|---|---|---|---|---|
| 50 realms wall | 26.3-27.0 ms (~0.54 ms/realm) | 4 ms | 29.3-37.1 ms | **LOSS to SM** (bar <=0.5x SM); within/just under V8 |
| 50 realms RSS delta | 14.8-15.1 MB (~0.30 MB/realm) | +10.8 MB | +8.9 MB | **LOSS** |
| first-call fib27 / strs20k / objs10k | 135-144 / 575-616 / 152-168 ms | 9-10 / 4-5 / 10-11 | 3.1 / 7-7.5 / 16-17 | **LOSS on 3 of 3** (13-140x slower than SM) |
| warm fib34 | 4006-4138 ms | 285-338 | 56 | LOSS (~13x SM; far past the 2x loss bar) |
| strings 1M | >90 s timeout x3 | 293-399 | 351-409 | LOSS (did not finish) |
| bare empty context wall / RSS | 4.8-4.9 ms / 10.8-11.3 MB | 66 ms / 34 MB (whole manuk session) | 82 ms / 49 MB (`node -e 0`) | NOT a claim: Boa number is a bare embedding, SM/V8 floors include their hosts |
| fork/snapshot ms | not measured (Boa has no snapshot; process fork needs `unsafe`, banned in the harness crate) | 0.8-1.0 ms | n/a | open (W7.T2.b) |
| test262 (built-ins+language, excl. Temporal/intl402/module) | **40195 pass / 2077 fail / 830 skip = 95.09%** | not yet measured by this harness | not yet measured | meets the pre-registered reader bar (>=95.0%) by 0.09 pt, with a minimal `$262` (no createRealm/agent/detach); 97% GUI bar NOT met |
| unsafe in the dependency | boa_engine 391 + boa_gc 175 + boa_parser 2 lines mention `unsafe` (grep, comments excluded; not a rigorous count); harness crate: `#![forbid(unsafe_code)]` | 616 (our embedding) + C++ engine | C++ | memory-safety bar needs "0 unsafe outside one arena module": **NOT met** by unmodified Boa; no fuzz target yet |
| reader-corpus a11y/shape parity vs SM | **not measured** (needs the JsEngine seam W7.T0.a + DOM bindings; Boa here has no DOM) | | | open (W7.T2.a) |

**Verdict.** The expectation that an interpreter-only Boa would win cold start/MB per realm is REFUTED at 0.22.0: it loses every pre-registered performance row to SpiderMonkey, usually by more than an order of magnitude, and does not meet the memory-safety bar. What survives: it clears the reader-context test262 bar (95.09%), so correctness is not the blocker; speed and per-realm cost are. Per TRACK-R §4 the next cheapest evidence is option B (Nova, data-oriented, claims fast startup) measured by this same harness, and a Boa-vs-bytecode-interpreter design question for C.
Honest caveats: Boa runs with default features (ICU/Intl data compiled in, `Context::default()` builds all intrinsics eagerly); the harness's test262 negative-test match requires the error string to contain the expected type name; three of 2077 failures are timeouts at 10 s.

## W7.T2.b result: Nova 1.0.0 (own-engine arm B), and fork cost of both arms, measured 2026-12-09
Raw rows: engine `nova-1.0.0` and the `fork_*` rows of `boa-0.22` in `JS-SCORECARD.tsv` (3 runs, `bench/own-engine-nova/run.sh`). test262 per-file results: `docs/sprint/w7/t262-nova-1.0.0.txt` (same 43102-file list, skip rules, `$262`, strict/sloppy rule and 10 s cap as the Boa run). Win bars are the pre-registered ones above, unchanged.
| row | Nova 1.0.0 (3 runs) | Boa 0.22 | SM baseline | V8 baseline | verdict vs pre-registered bar |
|---|---|---|---|---|---|
| 50 realms wall | 9.0-9.7 ms (~0.18 ms/realm) | 26.3-27.0 | 4 | 29.3-37.1 | **LOSS to SM** (bar <=0.5x SM); faster than V8 and Boa |
| 50 realms RSS delta | 6.2-6.4 MB (~0.13 MB/realm) | 14.8-15.1 | +10.8 | +8.9 | **bar not met** (needs <=0.09 MB/realm); below all three, but Nova's realm has no DOM and SM's is a manuk page realm |
| first-call fib27 / strs20k / objs10k | 570-584 / 30-31 / 266-267 ms | 135-144 / 575-616 / 152-168 | 9-10 / 4-5 / 10-11 | 3.1 / 7-7.5 / 16-17 | **LOSS on 3 of 3** (about 6x to 60x slower than SM) |
| warm fib34 | 16.7-17.2 s | 4.0-4.1 s | 285-338 ms | 56 ms | LOSS (~50x SM) |
| strings 1M | 3.9 s x3 | >90 s x3 | 293-399 ms | 351-409 ms | LOSS (~10x SM), but finishes where Boa does not |
| bare empty process wall / RSS | 3.6-4.0 ms / 7.6-7.8 MB | 4.8-4.9 (context only) / 10.8-11.3 | 66 ms / 34 MB (whole manuk session) | 82 ms / 49 MB | NOT a claim: bare embedding vs hosts |
| process fork, per child | 364-474 us, ~0.4 MB private dirty | 1068-1096 us, ~1.8 MB | 823-1024 us, ~4.1 MB (whole loaded manuk page) | n/a | **bar not met**: Nova's slowest run is 0.54x the SM median, outside the 0.5x bar; Boa is slower than SM. Not like for like: the own-engine process holds only JS state (15 / 50 MB RSS parent), no DOM or layout |
| test262 | **37761 pass / 4511 fail / 830 skip = 89.33%** (3 runs, identical file by file) | 95.09% | not measured | not measured | **reader bar (>=95.0%) NOT met**, by 5.67 pts |
| panics on test262 | 118 files | 14 files | | | a Nova panic is a page-reachable crash |
| `unsafe` lines in the engine crate (grep, `//` lines excluded) | nova_vm 1117 | boa_engine 277 (this grep; W7.T2 counted 391 with a looser one) | C++ | C++ | memory-safety bar (0 outside one module) NOT met by either |

**Where Nova loses to Boa on test262:** 2542 files pass on Boa and fail on Nova; 108 the other way. 611 are RegExp property escapes and 179 more are regexp literals (Nova's RegExp is the linear-time `regex` crate: no lookaround or backreferences); Iterator helpers 175, Set methods 151, `with` 107.

**Verdict: Nova (B) is out as the reader engine.** It misses the test262 bar and loses the cold-kernel rows, so its cheap realms do not buy a win. **Track R stays on A (Boa) for correctness only**: it clears the reader bar but has no speed row to show. Neither A nor B beats SpiderMonkey and V8 on any pre-registered row, so no measured row justifies a switch today. C (agent-built interpreter) is still unmeasured; what A and B leave open for it is the memory-safety row and the fork row, not throughput.

Caveats: (1) nova_vm 1.0.0 does not build from a fresh resolve (temporal_rs 0.1.2 vs icu_calendar >= 2.2), so the bench crate pins icu_calendar/icu_locale 2.1.1, with no source patch. (2) Nova's default `load_imported_module` host hook panics; the harness rejects every `import()` instead, and a 60-file sample fails identically on both arms; 72 dynamic-import files still pass only on Boa. (3) Boa's harness sets a loop limit and a recursion limit and the Nova harness sets neither; the 10 Nova timeouts were re-run alone and still time out. (4) `fork` runs on a single-threaded process with a warmed context, 3 children per run; it is not a snapshot API, and neither engine has one.

## W7.T1.a result: pinned d8 (V8 14.5.201) re-run of the V8 arm

Node 20.16 above is kept as-is. The pinned V8 arm is `engine = v8-d8-14.5.201` in `JS-SCORECARD.tsv` (3 runs, `chrome_ver=145.0.7632.116`).
- **Binary:** prebuilt `d8` from `storage.googleapis.com/chromium-v8/official/canary/v8-linux64-rel-14.5.201.zip`, md5 verified against the bucket listing (`i2PADgvkWyMs1QvqgohrKg==`). Installed at `~/.cache/manuk-d8/14.5.201/d8`, not in the repo. `version()` in `v8-d8.js` reports `14.5.201`; `run-d8.py` aborts on any other version (mutation: `--version-expect 14.5.999` exits 1).
- **Caveat:** the V8 version is the one published as the Chrome-145 V8 branch. I did not check that the pinned Chrome 145 build embeds exactly this V8 revision, so this is "V8 14.5.201 standalone", not "Chromium 145's V8 build".
- **Harness:** `python3 -I bench/js-scorecard/run-d8.py --runs 3` (driver `bench/js-scorecard/v8-d8.js`). The SM arm and node arm are not re-run.

| row | unit | V8 d8 14.5.201 (3 runs, min-max) | V8 node 20.16 (above) | SpiderMonkey (above) |
|---|---|---|---|---|
| empty process wall | ms | 16.1-17.0 | 81.0-83.6 | 65.9-66.6 (manuk session + page; different floor) |
| empty process RSS | MB | 27.0-27.3 | 48.7-49.2 | 34.0-34.2 |
| 50 realms wall | ms | 24.8-25.2 (`Realm.create`) | 29.3-37.1 (`vm.createContext`) | 4 (quantised) |
| 50 realms process RSS | MB | 36.4-37.3 | 57.5-58.7 | 44.8-45.5 |
| first-call fib(27) | ms | 2.60-5.81 (run 2 outlier; 2.60, 3.11, 5.81) | 3.06-3.08 | 9-10 |
| first-call strings 20k | ms | 4.46-5.05 | 7.0-7.5 | 4-5 |
| first-call JSON/objects 10k | ms | 11.60-12.01 | 16.2-17.2 | 10-11 |
| warm fib(34) | ms | 52.47-52.65 | 56.0-56.5 | 285-338 |
| warm strings 1M | ms | 224.96-243.11 | 351-409 | 293-399 |
| kernel process RSS | MB | 159.3-160.6 | 215.3-222.3 | 109.8-111.0 |

**Read.** The node-based V8 floor overstated V8's per-process cost: node bootstrap added about 65 ms and about 22 MB to every V8 process row, and d8 has neither. Warm throughput stays a loss for SM by about 5.5-6.5x on fib(34), so the "expected to LOSE on throughput" row stands. The pre-registered bars are unchanged; only the V8 baseline values moved. Under the pinned V8 the per-realm cost is still about 0.5 ms against SM's 0.08 ms, so the realm-cold-start bar is still not a given. The first-call fib27 V8 band is wide (2.6-5.8 ms), so no "V8 cold is 3 ms" claim is made from this row alone.

## W7.T1.b settle time on the 200-site corpus (measured 2026-12-11, chrome_ver 145.0.7632.116)
Harness `bench/js-scorecard/settle.py`, corpus `docs/bench/corpus-crux-trend.txt` (200 live sites), 3 runs, 25 s cap, raw rows in `JS-SCORECARD-settle-raw.tsv`. **Browser-level row, not engine-only**, and the two arms' definitions differ: manuk = wall of the `navigate` tool call (returns after manuk's settle oracle); Chrome (V8) = Page.navigate to first moment after load with 0 requests in flight for 500 ms (500 ms subtracted). Stats use only URLs that settled in BOTH arms in that run (paired).

| arm | run1 | run2 | run3 (median ms, paired) |
|---|---|---|---|
| SpiderMonkey (manuk) | 3204 | 3530 | 3526 |
| V8 (Chrome 145 headless) | 1730 | 1988 | 1669 |

Pairs per run: 84 / 81 / 82 of 200. Settled counts over 600 attempts: manuk 522 OK, Chrome 270 OK (330 never reached 0-in-flight within 25 s: ad/analytics traffic; selection-biased towards quiet pages). 75 URLs settled in both arms in all 3 runs: median of per-URL medians SM 2958 ms, V8 1641 ms.

Reading: baselines exist; the bands do not overlap (SM ~3.2-3.5 s vs V8 ~1.7-2.0 s). The pre-registered bar (<= 0.9x the lower baseline median, i.e. <= ~1.5 s against V8) is unchanged. Caveat: this ratio measures whole-browser network/settle policy as much as the JS engine, so it does not by itself attribute the gap to the JIT; the own-engine hypothesis needs a same-browser arm swap (W7.T2).
Gate-can-go-red: `settle.py --break-arm chrome` fails the arm-completeness assert (0/2 OK rows).

## W7.T1.c result: test262 % and snapshot ms for SpiderMonkey and pinned V8 (measured 2026-12-11)
chrome_ver=145.0.7632.116. Rows: `test262_pct`, `test262_pct_executed`, `test262_subtests_executed`, `snapshot_ms` for `spidermonkey` and `v8-d8-14.5.201` in `JS-SCORECARD.tsv` (3 runs each). Harness: `python3 -I bench/js-scorecard/t262.py --root <test262> --runs 3` (`--selfcheck` is the red arm).
- **Corpus:** `third_party/test262` of the wpt checkout at `~/wpt-full-705f393`, test262 rev 2e58f87d (52308 files, 286 fixtures + 1495 staging excluded). This is NOT the HEAD 380d42b7 used by the Boa/Nova rows in W7.T2, so those percentages are not comparable with these; the own-engine arm has to be re-run on this corpus before any diff.
- **Arms:** SM = the existing `target/release/manuk-wpt test262` binary (built 2026-12-10, mozjs 0.27). V8 = `bench/js-scorecard/t262-d8`, which includes `tests/wpt/src/test262.rs` by path (same frontmatter, skip, assemble, verdict code) and runs each subtest in a fresh `d8` 14.5.201 process (10 s cap, 12 threads). Both arms execute the same 87761 subtests and skip the same classes (async, host-API `$262`, module, slow list), so the skips count against both in `test262_pct`.

| row | SpiderMonkey (3 runs) | V8 d8 14.5.201 (3 runs) |
|---|---|---|
| test262_pct (of defined; skips count as not passed) | 84.64 / 84.64 / 84.64 | 84.30 / 84.30 / 84.30 |
| test262_pct_executed | 97.78 (x3) | 97.39 (x3) |
| snapshot_ms | 0.752-0.843 (mean of 8 fork children, quiesced loaded manuk page, ~4.3 MB private dirty each) | 1.225-1.240 (mean of 50 new isolates) |

- **snapshot_ms is not one operation.** SM = `fork-probe quiesced` child fork of a loaded page process (the only snapshot-like primitive SM has here; process fork, not a heap snapshot API). V8 = new isolate created from V8's builtin startup snapshot (`d8` `Worker` create + first message + terminate, `bench/js-scorecard/v8-snapshot.js`); d8 offers no custom-snapshot build, so V8 "fork of a loaded heap" is unmeasured. The two numbers say what each engine's cheapest isolation primitive costs, not a like-for-like.
- **Deterministic:** test262 percentages were identical across the 3 runs on both arms; the only run-to-run spread is snapshot_ms.
- **Honest read:** on this harness both shipped engines are within 0.4 pt of each other (SM ahead by 0.34 pt of defined, 0.39 pt of executed); the ~15% gap to 100% is mostly the harness's own skips (async, host-API and module subtests are scored as not passed), not engine defects, so neither number is a conformance claim for the engine. Neither engine's failures were triaged here.
- **Red arm:** `t262.py --selfcheck` reruns the V8 arm with `--mutate-verdict` (every subtest treated as having run clean): 300-file sample 75.00% vs real 84.76%, assertion requires >1 pt difference; it also asserts both arms executed >100 subtests.

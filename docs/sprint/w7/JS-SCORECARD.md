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

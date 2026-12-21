# FL.J1.c.a — ownjs call path and dispatch (result: DONE, bar met)

chrome_ver=145.0.7632.116. Host: Ryzen 9 5900X, load avg 2-4 during the runs.

## What changed (safe Rust, `#![forbid(unsafe_code)]` kept)
1. One flat, append-only `Vm::code` vector; absolute pc; frames/handlers carry a function id instead of `Rc<Func>` (no refcounts on call/return).
2. `Call { u }`: receiver-less calls set `this` themselves (one op fewer per call).
3. `JLtI/JLeI/JNLtI/JNLeI`: compare-with-i16-literal jumps (`n<2` is one op, was LoadInt + JNLt).
4. `return c ? a : b` outside try compiles to a return per arm (no Move/Jmp/join).
5. `Value::num` range test before the saturating f64->i32 cast.
6. (from the earlier sonnet attempt, kept) dictionary-mode global inline cache for `GetGlobal` (the global has >128 builtins, so every `fib` lookup went to `get_prop_slow`): HEAD fib27 was 44 ms.

Profile method: perf is blocked (perf_event_paranoid=4), so a 40-line ptrace sampler (fork + PTRACE_TRACEME, SIGSTOP every 200 us, read RIP, addr2line on a line-tables build). Before: fib had ~12% on `Rc` inc/dec of the same counter (serial RMW chain), ~25% dispatch; prop ~30% in `Value::num`'s cast + compare.

## Gate: `python3 -I bench/own-js/run.py --runs 5 --no-sm`
| kernel | FL.J1 baseline (min-max, med) | this node | HEAD before (mutant) |
|---|---|---|---|
| fib27 | 20.57-22.07, 20.97 | 14.46-15.29, 14.51 (-30.8%) | 44.49-44.91, 44.82 |
| prop1m | 44.66-45.41, 44.76 | 35.40-39.34, 35.93 (-19.7%) | 44.06-47.01, 44.86 |

Bands disjoint, both medians >=15% below baseline; checksums equal V8's (run.py exit 0); 5x-Boa bar 4/4
(strb20k 5.22-5.58, asum200k 16.39-17.56, clos1m 63.14-66.46). The HEAD binary run through the same gate returns the old band (fails).

Intermediate same-host A/B (pinned to one core, 11 interleaved runs, medians): sonnet WIP 24.2 / 40.7 ms; +items 2-5 19.1 / 40.1; +flat code 14.6 / 36.4.
Tried and dropped: reading `cur.code[pc]` with no hoisted code Rc (fib -7%, prop +8%); moving the caller's code Rc into the frame (fib +15%, layout-sensitive).

Correctness: `cargo test -p manuk-ownjs` (17 tests, new `flat_code_calls_and_fused_imm_compares`: 22 edge cases — NaN/-0/string/undefined operands against literal compares, branchwise returns inside try, throw across frames, getter re-entry, `new`); 32 differential cases byte-identical to the HEAD binary. Mutant: `JNLeI` slow path with `or_eq=false` fails the new test.

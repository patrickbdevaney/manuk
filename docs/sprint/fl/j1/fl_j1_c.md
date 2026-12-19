# FL.J1.c — ownjs warm-path speedups (result: BLOCKED on the 15%/disjoint-band bar)

Change landed: `[profile.release.package.manuk-ownjs] opt-level = 3` (workspace was size-biased "s").
No source change to the interpreter; still `#![forbid(unsafe_code)]`-compatible (no unsafe added).

Interleaved A/B, 9 runs each, min-max ms (baseline binary = opt-level "s", same tree), chrome_ver=145.0.7632.116:

| kernel | opt "s" | opt 3 |
|---|---|---|
| fib27 | 22.39-26.16 / 22.58-25.53 | 18.54-26.61 / 18.55-20.79 |
| prop1m | 47.59-52.51 / 49.20-53.76 | 39.90-48.09 / 38.62-40.85 |

Min-to-min about -16..-17% on both. But `bench/own-js/run.py --runs 5 --no-sm` on a loaded host gave
fib27 18.75-22.46 (med 19.91), prop1m 39.17-46.84 (med 43.26) against the FL.J1 baseline bands
20.6-22.1 / 44.7-45.4: bands overlap, medians improve only ~7% / ~4%. The pre-registered bar
(>=15% AND disjoint bands) is NOT met by this run. Checksums unchanged, 5x-Boa bar holds 4/4.
Tried: `#[inline(always)]` on Heap::obj/obj_mut with a cold panic — no measurable change, reverted.
Mutant: the opt-level "s" binary returns the old band (table above).
Not done: per-call-site callee Rc cache and a register-window slice (need either unsafe or a larger
refactor of the `r!` macro); opened FL.J1.c.a.

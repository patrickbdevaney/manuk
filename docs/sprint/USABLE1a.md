# USABLE.1.a — why login.yahoo.com (h18) paints 0 px (2026-12-15)

chrome_ver=145.0.7632.116. Binary: release `manuk render --gui-path` + a temporary env-gated JS stack sampler
(`MANUK_JS_SAMPLE_MS`, branch `wip/USABLE.1.a`, not landed: it is engine code and the shared tree carries foreign WIP).

## Findings (measured)
1. **Not the JIT tier.** `render https://login.yahoo.com/ --jit-mode=baseline|full` with `MANUK_MAX_DRAIN_MS=40000`:
   both run the whole 40 s budget, hit PREEMPT once, content height 0 px (42.5 s / 43.1 s wall). The task is not "slow
   but finishing": it does not converge in 8x the default budget. (`MANUK_JIT_MODE` is ignored by the shipping
   binary; only `--jit-mode` counts. `--jit-mode=none` did not finish in 100 s.)
2. **Not one slow primitive.** 350 samples (200/20 ms interval, 5 s task): the root is always the React scheduler's
   `MessageChannel.postMessage` task -> `performWorkUntilDeadline` -> a *sync* render (`workLoopSync`), i.e. React
   never yields, so time-slicing cannot help. Leaf frames spread over the reconciler (beginWork/completeWork).
   Engine shims are the leaf in 37 % of samples (`__addEventListener` 13 %, `__recordMutation` 7 %, collections
   `asArray`/`ceActive` 5 %), but interrupt polls land at loop back-edges and function entries, so loop-bearing
   shims are over-attributed; treat as an upper bound, not a hotspot.
3. **A suspicious 18 %**: React's `describeNativeComponentFrame` (`DetermineComponentFrameRoot`/`ed`, called from
   `createCapturedValueAtFiber`, `r4/r5`) is the leaf in 44 of 246 samples of one run. In prod React that runs when a
   render throws (it calls the component function again to find its frame), and `console.error` shows only
   "CMP Error: Required oath:guce:consent-host meta tag is not present". So the render is plausibly throwing and
   retrying without converging. Not proven: caught exceptions are invisible to the sampler.
4. **Separate intermittent hang**: 2 of ~9 runs (both piped through a filter) ran >2 min at 100 % CPU on the main
   thread after the 5 s PREEMPT, with no armed drain (the sampler printed nothing after sample 246; ptrace and perf are
   blocked here, so no native stack). The 60 s harness timeout class (h10 apnews) may be the same shape.

Gate (h18 not engine-blank 3/3): **not met**; no fix landed. Follow-ups: USABLE.1.a.a (find the thrown error in the
React render), USABLE.1.a.b (the unarmed post-preempt spin).

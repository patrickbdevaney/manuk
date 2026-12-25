# FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a.a.a.a.a: skip the throwaway global on pooled prewarm
prewarm_global_eval creates its throwaway global + evals "0" only once per thread (it exists to register mozjs' lazy thread-locals); later pooled navigates skip it.
chrome_ver=145.0.7632.116, w7_p1ba_attrib 3x200 --keepalive (base = MANUK_PREWARM_ALWAYS_GLOBAL=1, same binary).
- base: ttfb_pw_global 126.5/124/125 us, ttfb_root_prewarm 149/146/147 us (docs/sprint/fl/p1/fl_p1_4_a_a_b_a_a_a_a_a_a_a_a_a_a_a_a_a_a.base.tsv)
- new:  ttfb_pw_global 9/9/9 us, ttfb_root_prewarm 30/31/31 us (docs/sprint/fl/p1/fl_p1_4_a_a_b_a_a_a_a_a_a_a_a_a_a_a_a_a_a.new.tsv) => -118 us p50
- mutant (env restores the global): pw_global_skipped gate FAIL (123 us / 147 us), rc=1
Residual 9 us is the env-var check + phase_log, not a global.

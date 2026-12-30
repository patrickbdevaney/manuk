# FL.H1.10.d — bing.com (h02), chrome_ver=145.0.7632.116

Paired 3-run A/B (ab.tsv): h02 plus 11 controls, shared Chrome references, arm order alternated. base = f9619d20f.
The machine was loaded (1-min loadavg 40-120), so cold_s is inflated; compare arms only.

Causes, in the order found:
1. `render --gui-path` settled, fired `load`, and never pumped again. bing sends its ~40 deferred scripts by XHR
   from `onload`: none reached the wire. 8 visible words -> 329.
2. A detached `new Image()` was never fetched and `decode()` rejected at once. bing's background photo waits on both.

| h02 | base | new |
|---|---|---|
| D vs the frozen reference (scored) | 53.7 x3, degraded | 51.0 / 50.7 / 50.9, degraded |
| D vs a 720 px-viewport Chrome reference (diagnostic, not scored) | 57.3 x3 | 28.6 / 28.3 / 28.5 |
| ink ratio vs frozen | 0.42 | 1.29 |

The gate "out of degraded" (D <= 25) is not met. Chrome against Chrome is D=32.3 between those two references (the
frozen one paints a 633 px viewport over a grey band), so no engine change reaches 25 on this site as scored.
Controls: class unchanged on all 11, D within 0.8. Cost: h02 cold 4.4 s -> 13 s, h58 netflix 15.6 s -> 19.2 s.

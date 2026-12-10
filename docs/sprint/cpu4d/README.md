# CPU.4.d — what `observe` costs on rfc-editor — chrome_ver=145.0.7632.116

Result: observe is **not** 0.115 cpu-s on the current tree. It is 0.010 cpu-s (median of 3, bar <= 0.04) on rfc-editor, 0.020 on mdn-css, 0.000 on w3c.
No product code changed; the CPU.4 row "a11y tree (+ observe serialisation under mcp)" 0.115 was measured before CPU.4.c (shield computed 4x per navigate, now cached)
and is not reproduced by a direct measurement of the observe call. What is measured here is observe alone; I did not re-derive which part of the old row
belonged to navigate.

## Method
`gate.py <page> [max] [runs]` -> `one.py`: real `manuk-mcp --deterministic --backend engine`, loopback-served frozen `demo/www/pages/<page>.html`;
`navigate`, then cpu-s (utime+stime, `/proc/<pid>/stat`, 10 ms ticks, all threads incl. exited) read just before and after the `observe` JSON-RPC.
Pass = median <= max AND observe text byte-identical across the runs (page id and loopback port normalised). Output is byte-identical by
construction: no code changed.

| page | observe cpu-s (3 runs) | median | bytes |
|---|---|---|---|
| rfc-editor | 0.01 0.01 0.01 | 0.010 | 31993 |
| mdn-css | 0.02 0.02 0.02 | 0.020 | 32016 |
| w3c | 0.00 0.01 0.00 | 0.000 | 3574 |

## Split inside observe (rfc-editor, process cpu clock, temporary instrumentation in `Session::observe`, reverted; 3 runs, values agree to 0.0005)
tree (a11y build + shield prune) 0.0025 | seed 0.0000 | pagestore 0.0000 | snapshot 0.0014 | serialise/fit 0.0020 | sum ~0.006.
The 0.010 externally is the sum plus JSON-RPC reply and tick rounding. mdn-css: tree 0.003, snapshot 0.0006, render 0.002.
For scale, navigate on the same runs cost 0.24-0.25 cpu-s (rfc-editor), 0.58-0.65 (mdn-css), so the remaining cost is in navigate (layout), not observe.

## Gate can go red
- `gate.py rfc-editor 0.005` -> exit 1 (median 0.010 > 0.005).
- Before the port/id normalisation the identical-bytes check failed (identical=False; diff = the random loopback port), exit 1.

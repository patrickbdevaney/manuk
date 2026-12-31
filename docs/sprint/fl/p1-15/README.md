# FL.P1.15: allocator A/B for manuk-mcp

Harness: `bench/conc/fl_p1_15_ab.py 3 200`. Raw rows: `run1.tsv`. chrome_ver=145.0.7632.116, host load 30-35 (24 cores).

| median [min-max], 3 runs | glibc (shipped) | mimalloc, purge delay 0 | jemalloc, decay 0, 2 arenas |
|---|---|---|---|
| /heavy N=5 peak PSS, MB/agent | 33.21 [33.20-33.21] | 43.47 [43.01-43.56] | 31.66 [31.62-31.68] |
| /heavy N=5 settled PSS, MB/agent | 33.19 [33.12-33.19] | 40.56 [40.23-41.25] | 28.67 [28.62-28.74] |
| tiny navigate p50, ms | 1.24 [0.80-1.87] | 1.29 [0.76-2.06] | 1.12 [0.76-1.98] |
| /form navigate p50, ms | 26.7 [21.8-27.0] | 26.8 [22.5-27.7] | 27.9 [21.7-28.4] |

- Pre-registered rule (in the script's docstring): jemalloc **ADOPT**, mimalloc **KEEP-GLIBC**.
- jemalloc: peak PSS -1.55 MB (-4.7%), settled -4.52 MB (-14%). Navigate latency is inside the band, so no speed claim.
- mimalloc: peak PSS +10.3 MB even with purge delay 0, same direction as PEAK.2 / PEAK.2.a on the GUI.
- Latency bands are wide because of host load; they could hide a difference of tens of percent.
- Only Rust allocations move. SpiderMonkey and other C/C++ code stay on glibc with the existing `mallopt` bounds.
- Not measured: CPU on large real pages under decay 0. That is the gate of FL.P1.15.a; the default stays glibc until then.

Build an arm: `cargo build --release -p manuk-mcp [--features alloc-jemalloc|alloc-mimalloc]`, copy to
`target/fl-p1-15/manuk-mcp-<arm>`. Red control: `--mutate=swap` (glibc binary labelled mimalloc) exits 1 at preflight.

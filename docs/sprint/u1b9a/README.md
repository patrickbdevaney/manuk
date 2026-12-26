# USABLE.1.b.a.a.a.a.a.a.a — apnews memo RSS (chrome_ver=145.0.7632.116), 2026-12-26

Method: `MANUK_LAYOUT_PROFILE=1 /usr/bin/time -v manuk render https://apnews.com/ --gui-path -o x.png`, memory PSI avg10 ~0, interleaved.

| arm | peak RSS (GB), one run each |
|---|---|
| memo off (MANUK_NO_SOLVE_MEMO=1), 10 runs | 4.27 4.29 4.32 4.32 4.33 4.34 4.38 4.41 (all 4.27-4.41) |
| memo on, 17 runs | **bimodal**: ~13 runs 4.30-4.62 (+0..+7%), ~6 runs 6.1-6.46 (+42..+49%) |

* The high mode is memo-only (0 of 10 memo-off runs) and random (~25-30% of memo runs), not tied to the page variant (node count) nor to a malloc tunable (MALLOC_ARENA_MAX=1 / MALLOC_TRIM_THRESHOLD_=65536 gave 6.14 / 6.37 in the high mode).
* High mode = 3-4 consecutive ~1 GB steps at the late full cascades (3.2 -> 4.0 -> 4.6 -> 5.2 -> 6.2 GB); low mode has one step (3.2 -> 4.3). smaps: [heap] 2.9 GB mid-run in both; 5.0 GB at the high peak (rss_shim.c, LD_PRELOAD, dumps smaps >100 MB at RSS>5.2 GB).
* glibc `malloc_stats()` called from the shim at 5.2 GB RSS reports only 0.86 GB in use, so the [heap] growth is not visible to glibc's counters (is the binary's malloc another allocator, or is brk used by a statically linked one?). Unexplained.
* The memo's own data is small: SOLVE MEMO SIZE entry_mb 14-29, style_mb 38.
* Side finding: taffy_ms sum over a load is 5.1-7.3 s with memo (was 2.7 s when USABLE.1.b.a.a.a.a.a.a landed; memo-off 17-18 s), so that node's `< 5000` gate no longer holds on today's apnews (hits 28-34k, full cascades 50-61).

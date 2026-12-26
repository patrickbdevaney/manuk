# USABLE.1.b.a.a.a.a.a.a.a.a — who owns apnews' [heap] (chrome_ver=145.0.7632.116), 2026-12-26

Tool: `heapsite.c` (LD_PRELOAD malloc interposer: live bytes by backtrace site, class histogram, dump per +500 MB RSS;
`-DMINSZ=8192` for the light variant), `grp.sh` (symbolize a dump with an unstripped build:
`CARGO_PROFILE_RELEASE_STRIP=false CARGO_PROFILE_RELEASE_DEBUG=line-tables-only cargo build --release --bin manuk`).

## Answer: allocator and holder (low mode, 4.4-4.8 GB RSS, 17 shimmed runs)
* The allocator is **glibc malloc** (the shim interposes it; `mallinfo2().arena` 4.34 GB ≈ [heap] 4.3-5.0 GB, live_all 4.33 GB at
  rss 4.71 GB). The earlier "malloc_stats shows 0.86 GB" was the wrong counter; it is not a second allocator and not
  fragmentation: **live bytes track RSS** (live_all/rss = 0.92 at the last dump; fordblks 17 MB).
* The bytes are **`manuk_css::ComputedStyle` values, 16.3 KB each** (436 MB / 26 699 allocations), in size classes 2^13 + 2^14
  = 3.67 GB of 4.33 GB live (130 692 + 94 054 blocks ≈ 225 k styles ≈ 8.4 full-page style sets of 27 k nodes).
* Sites (last dump, rss 4.75 GB, top by live bytes; all `ComputedStyle::clone` via `Arc::make_mut`):
  `stylo_engine::fold_effective_opacity::walk` 726 + 381 + 244 + 121 + 121 MB; `finish_passes::{closure#2}` (the vertical-align /
  visibility / mask-image recovery loop, `cs = Arc::make_mut(slot)`) 444 + 437 + 247 + 125 MB;
  `stylo_map::to_computed_style` 171 + 171 + 128 MB (a `Vec` growing inside each style). Each set comes from a different
  full cascade (`cascade_styles_inner`, `restyle_and_layout`, `container_query_recascade`).
* Each retained set is held by the per-pass memos that keep `(input Arc, …, output Arc)` for every node: `FoldMemo`
  (fold_effective_opacity) and `RecMap` (recovery). A memo miss makes a fresh full copy while the previous set is still alive.

## Not obtained: a >6 GB run
0 of 17 shimmed runs (full and 8 KB-only shim, with and without `taskset -c 0-3`) and 0 of 9 unshimmed runs (4.54-4.65 GB, the
unstripped build) reached the high mode, against 6 of 19 at 6.1-6.46 GB earlier today. The gate's "differ by >1 GB" comparison
therefore stands unmeasured; the shim run RSS is 4.84-5.0 GB (shim bookkeeping +0.3 GB). Hypothesis (unmeasured): each
extra late full cascade in the high mode is one more ~0.9-1.0 GB step (fold set + recovery set, 2 × 27 k × 16.3 KB = 0.89 GB),
which matches the +1 GB steps in u1b9a.

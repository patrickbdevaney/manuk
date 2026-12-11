# W7.H7.a.a — what makes duckduckgo / gitlab / bing scroll frames 32-48 ms (chrome_ver=145.0.7632.116)

Method: `manuk frame-bench <url> --width 1280 --frames 60 --profile` (stage timers in `manuk_paint::prof`, off unless
`--profile`; mean ms per frame, one release binary, same machine). Box-shadow was already ruled out (W7.H7.a).

## Profile BEFORE any lever (committed first; every site has one named stage >= 50% of its frame)
| site | frame | named stage | share |
|---|---|---|---|
| h01 duckduckgo | 26.1 ms | filtered group (`filter: drop-shadow` x2, blur of a full-viewport scratch surface) | 73.5% (drop_shadow filter alone 68.7%) |
| h37 gitlab | 13.4 ms mean (p95 30.6) | `backdrop-filter: blur(12.5px)` on sticky/overlay cards | 65.0% (blur 3.8 ms/call) |
| h02 bing | 14.2 ms mean (p95 26.1) | linear-gradient fill, 135deg/225deg/180deg alpha ramps over 1024x202 | 70.6% |

The shadow fixture `heavy.html` is unrelated; the real cost is filter blur and gradient fill.

## Levers (all in engine/paint)
1. `blur()` works only on the ink bounding box grown by 3r+1 (byte-identical; test `blur_matches_the_whole_surface_reference`).
2. Box-blur axes: vertical pass walks rows (sequential), horizontal pass uses an edge-padded strip, integer divide replaced by an
   exact multiply-shift (`blur_divide_is_exact`, exhaustive over every window and sum).
3. Blurs with sigma >= 8 run at half resolution (`blur_half_res_tracks_full_res`: mean abs error < 3/255 on a pessimal
   7x5-px bar pattern).
4. `fill_gradient`: per-row/per-column colour when the ramp is axis-aligned, 1025-entry ramp table otherwise, opaque stop = plain
   write, integer alpha blend (same rounding as the float form).
5. `backdrop-filter` writes the filtered copy back with a row copy instead of `draw_pixmap(Source)`.
6. `[profile.release.package.manuk-paint] opt-level = 3` (the crate's pixel loops did not vectorise at the workspace's `s`).

Gate: `scripts/h7aa-gate.sh` (median of 3 runs of frame-bench p95 per site; rows in `H7AA-FRAME.tsv`).
Result: duckduckgo 26.8 -> 13.8, gitlab 30.6 -> 13.1, bing 26.1 -> 13.0 ms p95 (bar 16.7).
Red control: with levers 1, 3, 4 (table + row/col fast paths) and 6 switched off, the gate reports bing 19.5 and gitlab 21.6 ms OVER (exit 1).

Not done / observed: bing paints a full-width translucent (34,34,34,230) plus an opaque (85,85,85) 1024x720 rect (~2.8 ms/frame);
whether those should be visible at all is a rendering question, not a paint-speed one.

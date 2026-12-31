# FL.H1.5.a: h54 tiktok after the getRandomValues fix (2026-12-31)

Numbers in runs.tsv (chrome_ver=145.0.7632.116; manuk = `render --gui-path` visible_words; Chrome = words in
`--dump-dom` with script/style/tags stripped, which is not the same counter).

Gate (>= 200 words 3/3): **NOT met** — 177, 105, 114 with the fixes (pre-fix 56-107). Chrome itself reached
200 in 1 of 6 loads today (39, 83, 95 at load; 53, 42, 232 after 30 s), some showing "Something went wrong".
The threshold is unchanged.

Fixed, each with a gate seen red:
1. `Request` had no body methods: tiktok's privacy loader calls `request.clone().text()` (`m.text is not a
   function`). `engine/page/tests/g_request_body.rs`.
2. `HTMLMediaElement.prototype.play` was undefined: the webmssdk signing VM calls `.toString()` on it
   (`N(...) is undefined` in dynamic.js). `g_media_prototype.rs`. After it, `/api/explore/item_list/` answers 200
   with 150-220 KB.
3. A grid item's height was measured at its max-content width even when taffy had passed the column width, so a
   child of `width:100%; aspect-ratio` gave a 0px row (grid-reduced.html: Chrome 182px, manuk 0px; now all 11
   values equal). tiktok's 200+ explore cards sat at one y and the infinite scroll never stopped.
   `fl_h15a_grid_row_height_uses_the_known_item_width` (manuk-layout).

Left (FL.H1.5.a.a): time. Runs still end with "load budget exhausted", and a webmssdk task is preempted at 5 s
while it probes fonts (append a span, read offsetWidth, remove; the leftover `mmmmmmmmmmlli` is on screen).
probe-reduced.html: about 21 ms per probe at 1755 elements (machine load ~95, so treat as an upper bound).

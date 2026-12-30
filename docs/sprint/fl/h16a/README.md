# FL.H1.6.a — disneyplus.com blank (chrome_ver=145.0.7632.116, 2026-12-30)

Cause: Stitches does `sheet.insertRule('@media{}')`, holds `sheet.cssRules[i]`, reads
`group.cssRules.length`. Our at-rule objects had no `cssRules`, so it threw and Next.js showed its
client-side-exception screen. Second defect on the same path: a held rule was bound to a fixed
index, so after a later `insertRule` in front of it, it addressed its neighbour.

Live `manuk render --gui-path` at 1024x768: visible_words 17 (before) -> 3005 (after), 3/3 runs.

Scorecard (`runs.txt`):
- frozen reference (the rubric as written): **no reference**. Chrome writes no PNG for this URL; by
  hand with the same flags it was still running at 420 s. example.com captures fine.
- `--ref-mode noads` (measurement mode: CDP screenshot after 12 s wall clock, engine's ad hosts
  refused): usable D=1.1 ink_ratio=1.01 in 3/3. `h60-noads-pair.png`: manuk left, Chrome right.

Host load average was 38-90, so the cold and RSS figures in `summary-noads.txt` are not a
performance measurement.

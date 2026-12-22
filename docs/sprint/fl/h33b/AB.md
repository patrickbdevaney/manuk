# FL.H3.3.b paired scorecard A/B (chrome_ver=145.0.7632.116)

Cause found by a shape-dump (scripts/fl-h32-shapedump.sh, manuk vs Chrome) on irs.gov: `<header>` was 220 px tall
against Chrome's 190 (first parent-relative miss, `y -30`; everything below sat 30 px low, total page 4231 vs 3906).
irs.gov ships `#header::after{content:"";position:relative;display:block;margin-top:-30px;height:50px}`. The placement
of a block-level `::after` in `layout_block` combined margins with `prev_margin.max(mt)`, which discards a NEGATIVE
margin, so the box added 50 px instead of 50-30 = 20. Fix: `collapse_margins(prev_margin, mt)` (CSS 2.1 §8.3.1).
Fixture: engine/page/tests/g_h33b_neg_margin_after_block.rs (red 100 vs Chrome 70 before, green after).

Arms: `base` = release manuk at 4d548659c (before the fix, same binary FL.H3.3 measured with); `new` = release manuk
with the fix. Interleaved per run, one Chrome reference per site, frozen rubric, driver scripts/h33-scorecard-ab.sh,
corpus docs/sprint/fl/h33b/ab-corpus.tsv (identical to h33's: 4 targets + every 10th site as controls). Raw lines: ab-lines.txt.

| site | base r1-r3 | new r1-r3 |
|---|---|---|
| h10 | broken broken broken | broken broken broken |
| h15 | degraded degraded degraded | degraded degraded degraded |
| h19 | degraded degraded degraded | degraded degraded degraded |
| h20 | broken broken broken | broken broken broken |
| h30 | usable usable usable | usable usable usable |
| h34 | noref noref usable | noref noref noref |
| h40 | noref noref noref | noref noref noref |
| h45 | degraded degraded degraded | usable usable usable |
| h50 | noref noref noref | noref noref noref |
| h60 | noref noref noref | noref noref noref |
| h70 | usable usable usable | usable usable usable |
| h80 | degraded degraded degraded | degraded degraded degraded |
| h90 | noref broken broken | broken noref noref |
| h100 | broken broken broken | broken broken broken |

h45 irs: degraded D=30.3 x3 -> **usable D=11.3 x3** (bar: out of degraded in >=2 of 3 runs: MET, 3 of 3).
Controls (every site except h45): class unchanged in every run for h10, h15, h19, h20, h30, h40, h50, h60, h70, h80, h100.
h34 and h90 differ only between `noref` (Chrome produced no usable reference that run) and a class; those flips are
reference availability, not engine output, and base shows them too (h34 base `noref noref usable`, h90 base `noref broken broken`).
Not worse: MET. h15 dailymotion and h19 proton stay degraded (their causes are separate, see FL.H3.3.a/c).

Remaining h45 divergences vs Chrome after the fix (not needed for the bar; ledgered as FL.H3.3.b.a): the "English"
language button sits 10 px low, and the hero checklist `<li>`s are 119 px wide where Chrome gives 212 so "Refund status" wraps.

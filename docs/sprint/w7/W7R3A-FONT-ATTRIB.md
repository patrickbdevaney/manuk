# W7.R3.a — attribution of the unicode-range loss (webfonts on vs forced fallback)

chrome_ver=145.0.7632.116 · 3 runs × 2 arms × 2 site sets · M1 fidelity only (`tri-sweep.sh --no-m2 --no-a11y --m1-timeout 60 --jobs 4`)
Sets, fixed before results were read: **unicode-range** = the 32 corpus sites whose cached CSS declares `unicode-range`;
**control** = the first 16 corpus sites whose cached external CSS has no `@font-face` (inline `<style>` is not in the cache, so the control is a heuristic).
Forced-fallback arm = `MANUK_NO_WEBFONT=1` (skips only the webfont byte fetch; the family stays declared). That switch is in the isolated
worktree and is **not on main**: the full wall was red at HEAD on gates outside it (see the node's notes), so it did not land.
Raw per-run TSVs: `docs/bench/tri-sweep-20261210-{182254..190314}.tsv`. Analysis: `scripts/w7r3a-font-attrib.py`.

**Pre-registered rule:** same sign of the unicode-range mean delta in all 3 runs, 3-run band excludes 0, and control |mean delta| ≤ 1.0 point.

# W7.R3.a font attribution (webfonts on vs forced fallback)

| set | run | sites scored (both arms) | mean delta on-off (shape pts) |
|---|---|---|---|
| unicode-range | 1 | 16 | -4.90 |
| unicode-range | 2 | 13 | +1.63 |
| unicode-range | 3 | 12 | +1.87 |
| control (no @font-face) | 1 | 5 | +0.22 |
| control (no @font-face) | 2 | 4 | +0.05 |
| control (no @font-face) | 3 | 4 | +0.00 |

unicode-range 3-run band of the mean delta: -4.90 .. +1.87
control max |mean delta|: 0.22 (tolerance 1.0)
verdict: RED — split NOT reproduced

**Reading.** The rule is RED. The mean delta flips sign between runs, and only 12–16 of 32 unicode-range sites were scored per run, because of timeouts at 60 s. The split is not measured reliably at this sample size, so no attribution of the loss to webfonts is claimed. The control is inert (≤ 0.22 points), which is the expected null.

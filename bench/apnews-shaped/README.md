# apnews-shaped offline fixture (USABLE.1.b.a.a.a.b.b.a.a.a, chrome_ver=145.0.7632.116)

## Why this exists
The real apnews.com cannot be captured any more. On 2026-12-25 a plain client gets
`HTTP 403` with a Cloudflare `<title>Just a moment...</title>` challenge page (5181 bytes, 17 tags),
so `manuk render https://apnews.com/` sees a bot wall, not the 26-28k-node article page that
`docs/sprint/USABLE1b.md` measured. We do not bypass bot challenges, so the real page is **unobtainable**
and this directory holds a synthetic stand-in instead.

## What it is, and what it is not
- `gen.py` is deterministic (fixed seed). It writes `index.html` (~31.7k nodes, 21k elements, ~1.2 MB),
  30 stylesheets x 300 rules (`:has()` in subject/relative positions, `::before`/`::after`, sibling and
  attribute selectors), and a trailing inline script that toggles classes on cards and forces a
  layout read in 30 rounds, so the render produces about 10 whole-document restyles.
- It reproduces the **shape** the `:has()` and pseudo cascade paths see. It is **not apnews**. No number
  from it may be reported as an apnews number, and it must not be diffed against the apnews history
  (3.1 s `has_ms+recover_ms` on apnews, 300 passes; here ~10 passes).

## Gate
`measure.sh` runs `MANUK_CASCADE_PROFILE=1 manuk render file://.../index.html --gui-path` three times,
sums `has_ms + recover_ms` over the `CASCADE PHASES` lines of each run, and fails when a run's sum is
`>= 3000` or when a run prints no `CASCADE PHASES` lines.

Measured on the fixture (chrome_ver=145.0.7632.116): 1959.1 / 1890.3 / 1918.8 ms, GREEN.
Red proofs: `LIMIT_MS=1000` turns the same runs RED (run3 1988.3 >= 1000); `MANUK_BIN=/bin/true` (no profile lines)
turns RED ("has no CASCADE PHASES lines").

## Regenerate
    python3 -I bench/apnews-shaped/gen.py /tmp/apnews-shaped
    WORK_DIR=/tmp/apnews-shaped bench/apnews-shaped/measure.sh

## Per-pass layout cost of a one-class toggle (USABLE.1.b.a.a.a.b.b.a.a.a.a.a, chrome_ver=145.0.7632.116)
Probe: the fixture with its script replaced by 12 rounds of `el.classList.toggle('pp')` (`.pp{color:#c00}`, paint only) on ONE
element + `document.body.offsetHeight`, `MANUK_LAYOUT_PROFILE=1 MANUK_CASCADE_PROFILE=1 manuk render --gui-path`.
- Layout `total_ms` per pass: 121-144 (median ~128) with the solve memo; 89-98 (median ~93) with `MANUK_NO_SOLVE_MEMO=1`. Gate bar 60: NOT met.
- Cascade per pass for the same toggle: ~215 ms, of which `has_ms` ~165 (the `:has()` rules re-evaluate; unrelated to layout).
- `memo_hits=0 memo_misses=0` is by construction, not a bug: `solve_memo` reuses only flex/grid solves, measures and items
  (`Site::{Solve,Measure,Item}`), and the fixture has no `display:flex|grid` (only `display:block`). Every pass is a full
  block-flow relayout of all 31.7k nodes: the layout dirty set is the WHOLE tree (31726 nodes) even though the style dirty set is 1.
- The memo is a net cost here: `memo_prep_ms` ~33-40 ms (document fingerprint) buys nothing, so skipping it when the
  document has no flex/grid container takes ~128 -> ~93 ms. The remaining ~93 ms is ordinary block flow (~3 us/node);
  getting under 60 needs incremental block layout (reuse of clean block subtrees), which does not exist.
- Live apnews (~70 ms/pass) is cheaper because its flex/grid subtrees DO hit the memo; the fixture's flex-free shape is why it is slower.

## Skip the memo fingerprint when no flex/grid (USABLE.1.b.a.a.a.b.b.a.a.a.a.a.a, chrome_ver=145.0.7632.116)
`layout()` now runs `solve_memo::begin` only when some style is `display:flex|grid|inline-flex|inline-grid`.
Gate `toggle-probe.sh` (12-toggle probe): median layout total_ms 91.5 (14 passes) vs 129.1 with `MANUK_FORCE_SOLVE_MEMO_PREP=1`
(the pre-skip behaviour, RED against the 100 bar); PNG byte-identical to `MANUK_NO_SOLVE_MEMO=1`.

## Block-flow subtrees reused across passes (USABLE.1.b.a.a.a.b.b.a.a.a.a.a.b, chrome_ver=145.0.7632.116)
`solve_memo` gained `Site::Block`: a block-flow child's whole `layout_block` is reused when its subtree is clean, the incoming
float context is empty (and stays empty), and cw/pch/prev_margin/fractional origin/float edges match; entries are kept for
subtrees of <=400 boxes and >=100 us. Gate `toggle-probe.sh` (LIMIT_MS now 60): median layout total_ms 51.4 and 53.4 over two
runs (14-15 passes; memo_hits 179, misses 61; memo_prep_ms ~31 is now the larger part), vs ~93 with `MANUK_NO_SOLVE_MEMO=1`
(red against 60). PNG byte-identical to the memo-off one; `MANUK_SOLVE_MEMO_VERIFY=1` logged no mismatch.

## Peak RSS of the Site::Block entries (USABLE.1.b.a.a.a.b.b.a.a.a.a.a.b.b, chrome_ver=145.0.7632.116)
Gate `bench/apnews-shaped/rss-probe.sh` (same one-class-toggle page as toggle-probe.sh; `/usr/bin/time -v` "Maximum resident set size";
3 interleaved runs per arm; PSI `some avg10` sampled before/after each run, all 0.00, none invalid; binary built from main HEAD 49a5387ef
in a clean worktree, so the uncommitted foreign engine/layout/src/taffy_tree.rs edit is not in it). Peak RSS per run, memo ON (default): 513852 / 514752 / 515068 kB; memo OFF (`MANUK_NO_SOLVE_MEMO=1`):
473716 / 473804 / 472800 kB. Median on 502.7 MB, off 462.6 MB, **delta +40.1 MB** against the 500 MB red line: GREEN, so
`BLOCK_MAX_BOXES` (400) stays as it is. Mutant `LIMIT_MB=1` on the same runs: delta 42.8 MB, RED. The fixture render is bimodal
even with the memo off, so the PNGs of the two arms are not compared here (informational only).
Each run is wrapped in `systemd-run --user --scope -p MemoryMax=16G`; the box had 28 GiB free and no memory pressure.

## Nondeterminism of index.html (USABLE.1.b.a.a.a.b.b.a.a.a.a.a.b.a.a, 2026-12-26)
`index.html` rendered memo-off (`MANUK_NO_SOLVE_MEMO=1`) 10x gives 5 distinct PNGs (host load avg ~25). Every run logs
`Script terminated by timeout ... PREEMPTED a blocking <script>`: the fixture's inline script (30 rounds of class toggles,
each with a forced reflow) is cut by the wall-clock script budget at a timing-dependent round, so the Card-alt toggle
state left in the DOM differs (diff bboxes start at y 876 or y 5705). Control: the same page with the `<script>` removed gives
ONE md5 over 10 memo-off renders and zero PREEMPTED lines. Not a layout, memo or paint nondeterminism.
chrome_ver=145.0.7632.116. toggle-probe.sh keeps accepting any of 4 memo-off PNGs as a workaround.

## Per-pass `:has()` re-evaluation of a one-class toggle (USABLE.1.b.a.a.a.b.b.a.a.a.a.b, chrome_ver=145.0.7632.116)
`has-probe.sh`: same one-element toggle as `toggle-probe.sh`, gate = median warm-pass `has_ms+recover_ms` <= 40 and PNG equal to the
`MANUK_NO_HAS_MEMO=1` one. Mechanism: `RelativeIndex::memo_fingerprint` hashes everything a `:has()` rule can read (class list cut to
the class names some `:has()` rule names); unchanged fingerprint + same selectors reuses last pass's per-node matched rules.
Measured on the fixture: memo on 16-32 ms (median 16.3 / 31.7 across two runs; the spread is machine noise), `MANUK_NO_HAS_MEMO=1` (the red
mutant) ~237-255 ms. ROUNDS=300 still yields only ~20 passes: the script wall-clock budget cuts the loop, and a pass costs ~150 ms
(cascade total_ms 55-68 of which has+recover ~25, plus ~50 ms layout), so cascade_passes>=150 needs a different cut (see GRAPH follow-up).

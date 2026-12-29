# FL.H1.10 — first divergence on the 12 degraded/broken D 25-60 sites of the 100-site corpus (2026-12-29)

chrome_ver=145.0.7632.116. Instrument: `scripts/fl-h32-shapedump.sh URL LOG` (manuk-wpt fidelity `--shape-dump 15`,
release at b0b683678). Logs in `h100/` are cut to the diagnostic lines. One run per site on a live page: diagnosis,
not a scored measurement.

## First divergence per site

| site | first divergence | class |
|---|---|---|
| h02 bing | search form 200 px wide vs 823; 345 of 415 paths missing; boot `ReferenceError: assignment to undeclared variable onload` | boot + unbuilt DOM |
| h32 linkedin | boot `e.toJSON is not a function`; oracle timed out | boot (site flaps usable/degraded) |
| h46 nasa | page 6181 px vs 7365; 180 of 252 misses differ on font advance; boot `wp.i18n` undefined | font metrics / boot |
| h56 tumblr | page 4012 px vs 6090; 1699 svg paths missing; boot `e.bottom` of undefined | boot |
| h59 hulu | 7 of 650 paths built; boot clean | app never builds |
| h61 primevideo | nav and hero boxes 43 px wide vs 333 | layout (cause not found) |
| h62 spotify | 222 of 222 misses differ on font advance; boot token fetch 401 | font metrics |
| h66 yahoo mail | probe blocked | no box diff (usable in this run) |
| h71 office | closed `<details>` menus 192 px columns painted over the page; `background-clip:text` painted a black box | hidden content painted |
| h72 notion | svg icons laid out 900000 x 900000; boot `.width` of null | svg sizing / boot |
| h83 booking | oracle timed out | no box diff |
| h87 ikea | marquee grid 2261 px wide in a 1200 px viewport | grid min-content |

## Grouped

| class | sites | state |
|---|---|---|
| A. A boot error or unbuilt DOM | h02 h32 h56 h59 h72 (h46 h62 secondary) | **largest class, no single mechanism** (each a different member); only `window.on*` fixed, which moved no site |
| B. Font advance | h46 h62 | not touched |
| C. Content the author hid or clipped is painted / sized | h71 h87 | fixed |
| D. Other layout | h61 h72 | not fixed |

## Fixed (each fixture red with the fix removed, green with it)

| fix | fixture `engine/page/tests/` | live effect |
|---|---|---|
| closed `<details>` hides its body over author `display` | `fl_h110_disclosure_window_handlers.rs` | h71 |
| `background-clip:text` paints glyphs, not a box | `fl_h110_background_clip_text.rs` | h71 |
| `window.on*` handler attributes exist | `fl_h110_disclosure_window_handlers.rs` | bing's first boot error; no score change |
| clipped grid item adds nothing to its grid's min-content (Chrome's widths) | `fl_h110_grid_clipped_item.rs` | ikea marquee; no score change |
| `:lang()` matches (cascade and querySelector) | `fl_h110_lang_pseudo.rs` | apple maps logo rule now matches; logo still not painted |
| `background-size` with an `auto` axis keeps the ratio | `fl_h110_background_size_auto.rs` | none measured on the corpus |

## Paired A/B (base = b0b683678, `human-scorecard` rubric, --gui-path)

- `h100/ab.tsv`: 12 census sites + 9 controls, 3 runs, taken before the `:lang` / `background-size` fixes.
  **h71 degraded 3/3 (D 25.1) -> usable 3/3 (D 5.5-5.7).** No other census site changed class; h32 flaps in both arms.
- `h100/ab-final.tsv`: h71 + 10 controls with the final binary: h71 degraded -> usable 3/3; controls identical
  (h66, a control here, is degraded at D 25.2 in BOTH arms in this run).
- `h100/screen-degraded.txt`: one run per arm on the other 24 degraded sites, with the first four fixes (h94 new
  exited rc=1 once; rc=0 in 3 of 3 reruns per arm). No site
  left degraded. h14/h34/h84 differences did not repeat in 3 paired runs (live content).

**Gate NOT met: it needs >= 2 sites out of degraded; 1 did.**

## Seen, not fixed

- h26 MDN: after its scripts hydrate, every inline `<a>`/`<code>`/`<strong>` in a paragraph lays out as a block
  (both arms; not with scripts missing; the `MANUK_NO_*` restyle toggles do not change it). Row FL.H1.10.a.
- The frozen reference paints 633 of 720 rows, so dark or viewport-height pages carry D from the bottom strip
  (h87: rows 27-35 average 82 against 9-15 above). The rubric is frozen; recorded, not changed.
- `width:min-content` on a block-level grid still counts a clipped item's text (the taffy path is fixed).
- An author `!important` display still reveals a closed `<details>` body (Chrome keeps it hidden).

# FL.H2.a — H2 gap census (29 tasks Chrome passes, manuk fails)

chrome_ver=145.0.7632.116. Source: `docs/sprint/fl/H2-results.tsv` (3 runs/arm, pass = >=2 of 3). Base: manuk passes 21/100 tasks;
on the 57 Chrome-passing tasks that is 37.0% (as recorded by the H2 row). Per-task before/after screenshot pairs (manuk, and chrome
where captured) are in `docs/sprint/fl/h2a/tNNN.{manuk,chrome}.{before,after}.png`; elementFromPoint probe output is
`h2a/hit.manuk.jsonl` (tool: `bench/human-tasks/gap_hit.py`, `gap_probe.py`). Verdicts: engine | oracle | site. A "site" verdict
needs evidence that Chrome's pass depends on something manuk is not given; where the probe timed out (120 s render) the verdict is
"engine (load stall)" and is NOT a hit-test claim.

## Mechanism ranking (tasks per mechanism, not per site)

| # | mechanism (manuk's failure detail) | tasks | n |
|---|---|---|---|
| 1 | link click did not navigate (follow3) | t006 t007 t035 t037 t039 t050 t097 t098 t099 | 9 |
| 2 | no control located by locator.js (form/menu/search) | t017 t034 t040 t054 t068 t083 | 6 |
| 3 | search submit leaves the page URL unchanged (title oracle sees the home page) | t001 t074 t075 t078 t085 | 5 |
| 4 | menu/form/media pixel diff ~0 | t055 t056 t057 / t018 t066 / t014 | 6 |
| 5 | first frame blank | t045 t046 t072 | 3 |

## Per task verdicts (mechanism 1, the top one)

| task | site | probe evidence | verdict |
|---|---|---|---|
| t097 | pypi.org | link centres resolved to `LI.site-menu__item`, not the `<a>`: `elementFromPoint` picked the SMALLEST box and a padded inline-block `<a>` is larger than its `display:inline` `<li>` | **engine** — hit-test rule (fixed here); probe now reads `A.site-menu__link` x3 |
| t006 | news.ycombinator.com | all 3 centres are on the anchor (`A.`) yet click 1 does not change the URL | engine — click lands, navigation does not complete; not hit-test (open: FL.H2.a.a) |
| t007 | bbc.com | centres covered by `DIV.Backdrop-styles__BackdropStyled` (a full-screen overlay painted over the nav) | engine — overlay/stacking or a consent layer Chrome dismisses; open (FL.H2.a.a) |
| t039 | crates.io | link 1 on anchor per probe, no navigation | engine — as t006 |
| t035 github, t050 npr, t098 docker hub, t099 developer.chrome.com | — | the 120 s `render` probe timed out | engine (load stall), no hit-test evidence either way |
| t037 | — | only 2 links located (locator finds <3 visible distinct links) | engine/locator — layout differs, 3rd link outside the first viewport |

Mechanisms 2-5, verdict by detail string (no deeper probe was run this node; each is a follow-up row, not a fix):
* 2 locator miss (t017 t034 t040 t054 t068 t083): engine — manuk lays out/renders the page so no visible matching control exists in the first viewport (locator runs in each arm's own engine).
* 3 (t001 t074 t075 t078 t085): engine — Enter in the located field does not navigate. t001 probe: the click point resolves to `TEXTAREA`, a real field.
* 4 menu diff 0 (t055 t056 t057), field diff (t018 t066 0.036 in one run, 0.000 in another: flaky, borderline vs the 1% bar... 0.036 > 0.01 so run-dependent), media diff 0 (t014): engine.
* 5 blank first frame (t045 t046 t072): engine. No `oracle` or `site` verdict is claimed for any of the 29 task: none was shown to be a harness artefact.

## The fix landed (mechanism 1, hit-test part)

`pick_topmost` in `engine/js/src/sm/dom_bindings.rs`: within a stacking layer a descendant paints over its ancestor whatever the
areas; area is only the tie-break for unrelated boxes. Shared by `elementFromPoint` and `elementsFromPoint`.
Gate `g_h2a_inline_li_hit`: green with the fix, RED with the descendant arms removed (`ib=li/li`).

## Measured effect (honest)

Re-ran the manuk arm, 3 runs, on all 9 mechanism-1 tasks with the rebuilt release binary (`h2a/rerun-links.tsv`):
**0/9 tasks pass (per-run passes 0,0,0)**. t097 moved from failing at link 1 (runs 1-2) to links 1 and 2 navigating and
failing at link 3 in runs 2-3, but no task flipped, so the H2 manuk-on-Chrome-passing rate stays 37.0%. The "rate rises with a band"
half of the gate is NOT met; hit-test was one cause of 1 of 9 tasks. The remaining 8 are not hit-test: see follow-ups.

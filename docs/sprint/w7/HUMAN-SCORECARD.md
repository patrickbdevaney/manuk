# HUMAN-SCORECARD (track H, W7.H0)

Re-run from one command: `scripts/human-scorecard.py` (3 runs, writes `target/human-scorecard/{rows.json,summary.txt}`).
Corpus: `docs/sprint/w7/human-corpus.tsv` (52 sites, 10 categories). Reference renderer: headless Chrome at
`$MANUK_CHROME_PIN` (`docs/sprint/CHROME_PIN`), same 1280x720 viewport, no --no-sandbox.

## Rubric (FROZEN before the first run — never tuned to results)

First viewport (1280x720) of the manuk engine (`manuk render`) vs the Chrome reference, both reduced to 64x36 gray.
- **broken**: engine exits non-zero or times out (60 s); or engine image is blank (>=99.5% one colour); or mean-abs-gray diff D > 60.
- **degraded**: not broken and not usable (25 < D <= 60, or ink ratio outside [0.5, 2.0]).
- **usable**: D <= 25 AND engine/Chrome ink-fraction ratio in [0.5, 2.0].
- **noref**: Chrome produced no usable reference (error or blank, e.g. a bot wall). Excluded from the usable % denominator and
  reported as its own count; engine failures on noref sites still count as broken only for error/blank.
Limits to state plainly: this is a visual-similarity proxy for "usable"; it does not test interaction, login, or below-the-fold.
Login pages (mail, banking) are scored as pages, not as completed logins.

Other rows (per site per run, then the median site per run, band = min-max over the 3 runs):
- scroll frame p95: `manuk frame-bench` — 60 viewport paints at evenly spaced scroll offsets (CPU raster `paint_scrolled`).
- cold start: wall seconds, process launch -> PNG written (fetch + layout + paint, includes network).
- MB per tab: resident MB reported by `manuk render`.

## Human view default
`manuk view-frame` / the shell human view default is the engine (`shell/tests/w6d1b_human_view.rs`; Chrome is opt-in
`--chrome-view` / `MANUK_HUMAN_VIEW=chrome`). `manuk browse` (the GUI) already runs the engine pipeline only.

Gate can go red: with a stub engine emitting white PNGs the harness reports broken 100% (checked 2026-11-28).

## Baseline result (2026-11-28, 3 runs, chrome_ver=145.0.7632.116, engine = target/release/manuk at this commit)
```
chrome_ver=145.0.7632.116 runs=3 sites=52

overall usable%: 26.7-28.9
overall degraded%: 33.3-33.3
overall broken%: 37.8-40.0
scored sites per run: [45, 45, 45]; no-reference sites: [7, 7, 7]

category usable% (min-max over runs) | n
banking-login  0-0 | 1
dev            33-33 | 6
docs-wiki      83-83 | 6
gov            0-0 | 5
mail-login     0-0 | 4
news           33-33 | 6
search         60-60 | 5
shopping       0-0 | 3
social         0-20 | 5
video          0-0 | 4

metric bands (min-max over runs of the per-run statistic)
scroll frame p95 ms (median site): 1.795-1.88
cold start s, process->PNG (median site): 1.085-1.3900000000000001
MB per tab (median site): 95.35-96.0
scroll frame p95 ms (worst site, all runs): 71.23
```
Reading: the engine is usable on a minority of this corpus today (overall usable 26.7-28.9%, broken 37.8-40.0%); docs/wiki and search are the only categories with a usable majority. No claim of parity is made; these are the baseline rows W7 Track H nodes must move. Per-site rows: target/human-scorecard/rows.json (not committed).

## W7.H1 (2026-11-28): measure the GUI load path; DOMContentLoaded/load now fire in the window
Finding: the baseline scored `manuk render` (streaming path: no deferred/async/module scripts, no lifecycle events), which is
NOT what the window runs. The window (`gui.rs`: prefetch -> blocking scripts -> paint -> deferred scripts) also never fired
`DOMContentLoaded`/`load` (every other load path does), so apps booted from those events stayed an empty root (Mastodon).
Changes: `manuk render --gui-path` mirrors the window pipeline (+ bounded settle); gui.rs fires both events after the deferred
pass; `scripts/human-scorecard.py` now measures `--gui-path` (`HUMAN_SCORECARD_LEGACY_RENDER=1` restores the old path).
Reduced-case gate: `shell/tests/w7h1_lifecycle_render.rs` (gui path 444px, default path is the red control).
Re-baseline on the GUI path, 3 runs, chrome_ver=145.0.7632.116 (docs/sprint/w7/HUMAN-SCORECARD-H1.txt): usable 25.0-26.1%,
degraded 27.1-30.4%, broken 43.5-47.9%. **This is NOT an improvement over the legacy-path band (usable 26.7-28.9, broken 37.8-40.0)
and the two numbers are different measurements.** Per-site diff vs the legacy run 1: gov.uk broken->usable, wellsfargo noref->usable,
mastodon now mounts (text 421 chars; Chrome reference was blank that run so it scores noref); 4 sites (duckduckgo, bbc, walmart,
h50) now exceed the 60 s timeout because a deferred-script pass spins CPU (duckduckgo: no `deferred done` in 90 s) and
yahoo/dailymotion/crates.io stay blank with no boot error. Follow-ups: W7.H1.a, W7.H1.b.

## W7.H3 (2026-11-30): built-in content blocking (EasyList + EasyPrivacy, network + cosmetic) in the human view
`engine/net/src/humanblock.rs` (pinned lists `engine/net/data/easylist.txt` + `easyprivacy.txt`, Brave `adblock` engine); network
refusal in `fetch_scoped` (page-initiated requests only; top-level navigation never blocked), cosmetic `display:none!important`
sheet appended at the single cascade chokepoint. ON in `gui::run` and `render --gui-path` (opt out `MANUK_CONTENT_BLOCK=0`); OFF
everywhere else (agent mode, headless, tests).
Gate 1: fixture conformance 39/40 = 97.5% (>=95%; `humanblock::tests`); page-level cosmetic gate `shell/tests/w7h3_content_block.rs`
(red before the cascade hook landed, red under an empty list).
Gate 2: same-HEAD A/B, 3 runs each, chrome_ver=145.0.7632.116 (HUMAN-SCORECARD-H3-off.txt / -on.txt):
| | blocking OFF | blocking ON |
|---|---|---|
| usable count per run | 14, 14, 14 | 13, 13, 14 |
| overall usable % | 28.6-29.2 | 26.0-28.6 |
| MB per tab (median site) | 153.5-155.8 | 157.9-169.3 |
| cold start s (median site) | 4.2-5.17 | 3.59-3.79 |
| scroll p95 ms (median site) | 1.41-1.48 | 1.41-1.475 |
**The "usable count not lower" half of the gate is NOT met by the band (13-14 vs 14).** Per-site diff: MDN (h26) usable->degraded in
3/3 runs because the blocker correctly hides MDN's house-ad banner (visible in target/hs-on/h26.r1.png) while the Chrome reference
is unblocked, so the pixel-diff rubric scores a correct block as divergence; amazon (h20) degraded->broken in 2/3 runs is a bot
interstitial page served that run (not attributable to blocking); facebook/paypal/bestbuy flipped on server-side variance. MB/tab
rose (+4 to +14 MB median: the 3.5 MB of lists compiled in the blocker thread); cold start median fell. Follow-up W7.H3.a.

## W7.H4 rows (chrome_ver=145.0.7632.116; detail in SPEEDOMETER.md)
- Speedometer 3.1: Chrome pin 20.2-21.0 runs/min (3 runs); manuk engine NO SCORE (stalls at step 1/58; iframe child documents never fetch external scripts/CSS) -> follow-up W7.H4.a, W7.H4.b.
- Scroll frame p95: light 3.5-4.2 ms, heavy 90.9-92.0 ms (100% dropped; Chrome 16.7) -> W7.H7.a/b.

## W7.H5 (2026-12-07): re-baseline at HEAD aafd6fc2, cause triage, and the CSS `url()` background lever (priced: 2 sites, BLOCKED)
Re-baseline, 3 runs, chrome_ver=145.0.7632.116, GUI path (HUMAN-SCORECARD-H5-base.txt): usable 32.6-34.8%, degraded 23.9-26.1%,
broken 41.3-43.5% (46 scored, 6 noref). Broken sites by cause (run 1, 20 sites): engine-blank on a client-rendered page 8
(startpage, twitch, dailymotion, login.live, login.yahoo, amazon, bankofamerica, paypal; heterogeneous roots, 4 already filed as
W7.H1.b.a); bot wall served to the engine 3 (etsy + reuters: DataDome 401/403 "Please enable JS"; stackoverflow: Cloudflare "Just a
moment..."; out of scope under the honest-UA rule, no fingerprint mimicry); bot wall served to the *Chrome reference* while the engine
rendered the real page 2 (ebay "SORRY", npmjs Cloudflare verification; a rubric artifact, the rubric is frozen); large-D layout/paint
divergence 5 (usa.gov, europa.eu, target, theguardian, crates.io); timeout 1 (apnews).
Finding: the human view never painted CSS `url()` backgrounds. The window's post-paint image task fetched only `<img src>` /
`<video poster>` (`pending_image_urls`); `fetch_and_apply_background_images` ran only on the agent load paths. Fix:
`Page::pending_background_urls` + binding in `apply_images_by_url` (an `<img>`'s own bitmap keeps its slot), used by `gui.rs` and by
`render --gui-path` (`MANUK_NO_BG_IMAGES=1` restores the old behaviour for A/B). Reduced-case gate:
`engine/page/tests/w7h5_human_path_backgrounds.rs` (red with the bind removed: hero [255,255,255]; red with the img/video exclusion
removed: the img paints its background instead of its src).
Price (HUMAN-SCORECARD-H5-price.txt, same binary off vs on, 1 run, refs of the base run): 2 sites move, both up, 0 down: usa.gov
broken -> degraded (D 71.3 -> 51.1; the flag hero now paints), bankofamerica broken (engine-blank) -> degraded (D 1.4); amazon goes
blank -> non-blank but stays broken (D 98.7). **2 < the 3-site floor in the node's PRICE FIRST rule, so the node is BLOCKED with this
price; no 3-run after-band is claimed.**

## W7.H5.1 (2026-12-07): the runtime-inserted `<script type=module src>` lever (priced: 2 scored sites, 1 of them a user-visible regression; BLOCKED)
Ranking input: the H5 triage (engine-blank 8; unfiled startpage, twitch, paypal). Probe at HEAD e23e9804, 1 run of the whole corpus with
stderr kept (chrome_ver=145.0.7632.116): the three unfiled engine-blank sites have three different roots: startpage = a runtime-inserted
`<script type=module src>` compiled as a CLASSIC script (`SyntaxError: import declarations may only appear at top level of a module`, the
hydration bundle never runs); twitch = event loop never converges (an IntersectionObserver polyfill's `_checkForIntersections` timer
loop, 3,847 queued copies of one web-vitals task, task ceiling + preemption); paypal = an obfuscated inline script throws
`_0xcac0d is undefined`. Only the first is shared: the same classic-compile error appears on 4 of 52 sites (startpage, x.com, irs.gov,
bestbuy).
Fix built and priced (not landed): `fetch_and_run_dynamic_scripts` routes a `type=module` node to a new `PageContext::eval_module`
(module compile, base = the script's own url, static import graph fetched through the capped on-demand fetcher, graph state dropped
after the drain); `MANUK_NO_DYN_MODULES=1` = old path. Reduced-case gate `engine/page/tests/w7h51_dynamic_module_script.rs`: with the
fix `#d` = `dep:true` (module compiled, `./lib/dep.js` resolved against `/app/`, own `import.meta.url`), old path `#d` = `x` (red).
Saved as `docs/sprint/w7/patches/W7.H5.1-dyn-modules.patch` (applies cleanly at e23e9804).
Price (HUMAN-SCORECARD-H51-price.txt, same binary off vs on, 1 run + 2 repeats on the movers, refs of the H5-base run): scored moves 2.
startpage broken (engine-blank) -> degraded (D 8.6; the real hydrated page now paints, while Chrome's reference is a "Access Temporarily
Suspended" page). x.com degraded -> usable (D 22.3 -> 2.3, deterministic over 3 runs per arm) **but that is a rubric artifact pointing
the wrong way**: Chrome's reference is a 403 "Access denied" page; the off arm showed X's real SSR login page, the on arm runs the
hydration module, which fails inside X's app and paints X's own "Something went wrong" error boundary. In user terms: +1 (startpage),
-1 (x.com). irs.gov stays degraded (D 26.8 both arms; the error is gone), bestbuy stays noref. linkedin (usable/degraded) and walmart
(timeout) flipped in single runs but are arm-independent noise (repeats). **2 < the 3-site floor and net user-visible effect 0, so the
node is BLOCKED with this price; the engine change is not landed** (landing it as is trades x.com's login page for an error page).
Follow-up W7.H5.1.a: find what X's hydration trips on under the module path, then land the patch.
Also seen in the same probe (for the next ratchet, not priced): forced reflow consumes most of the 5 s event-loop TIME budget on
theguardian (reflow_ms 3557 of 5008), target (5451 of 6124) and ebay (5783 of 5849); ebay's Chrome reference is a bot wall, so this
is 2 scored large-D sites, not 3.

## W7.H5.2 (2026-12-07): forced-reflow lever priced at its upper bound (0 sites) and the redirect lever (1 site, 0 scored); BLOCKED
Ranking input: the W7.H5.1 probe (17 broken of 46: engine-blank 11, large-D 5, timeout 1) plus its unpriced candidate, forced reflow
eating the 5 s event-loop TIME budget on theguardian/target/ebay. Raw rows: `HUMAN-SCORECARD-H52-price.txt` (1 run per arm,
chrome_ver=145.0.7632.116, refs of the H5-base run, frozen classify).
**Lever A, forced reflow: priced by its upper bound, not built.** Any reflow speedup can at most reach what the same pages reach with
more time, so the same binary ran with default budgets vs `MANUK_MAX_DRAIN_MS=60000 MANUK_LOAD_BUDGET_MS=60000` (12x). Scored up-moves:
**0**. theguardian (D 97.8), ebay (119.7), crates.io (82.2), europa.eu (76.1) and apnews (engine-blank) are byte-for-byte the same
class and D; target goes D 110.3 -> 66.4 but stays broken; facebook (usable -> broken) and paypal (degraded -> engine-blank)
get WORSE with more time. In user terms the trio is also not what the probe suggested: target's and ebay's Chrome references are bot
walls ("Quick verification" / "SORRY"), and the engine shows the real storefront in both, so only theguardian is a real defect, and its
cause is layout (the page is laid out shifted left with the masthead clipped), not time.
**Lever B, redirects: built, gated, priced at 1 site.** `render --gui-path` (what this scorecard scores) never followed a redirect, and
the window dropped one asked for from DOMContentLoaded/load (it looked only right after the blocking scripts). europa.eu is exactly
that: a Drupal behavior on jQuery-ready `location.replace`s to the browser-language page, so Chrome shows the EU homepage and manuk
showed the language-picker stub. Fix: `render --gui-path` follows a sub-second `<meta refresh>` / script navigation after the blocking
scripts and after load (5-hop bound, self-target refused; `MANUK_NO_FOLLOW_NAV=1` = old behaviour), and `gui.rs`
`run_deferred_scripts` checks `follow_script_navigation` after DOMContentLoaded/load. Gate: `shell/tests/w7h52_redirect_follow.rs`
(DCL redirect lands on /dest 555 px; red with the after-load follow removed: 111 px, the stub). Price (off/on, same binary, whole
corpus): 1 site issues a followable redirect (europa.eu); class flips 0 (europa.eu now paints the real homepage but stays broken,
D 76.1 -> 93.2: its blue nav bar and hero image do not paint). 1-run tallies at this HEAD: usable 34.8% degraded 28.3% broken 37.0%
(both arms; drift since H5-base from other landings, 1 run, not a band). **Both levers < the 3-site floor: BLOCKED with this price.**
For the next ratchet: degraded-by-ink-deficit (D <= 25 but engine ink < half of Chrome's) is 4 sites (google, youtube,
accounts.google, bankofamerica; BofA's reference is an "Access Denied" page) with at least two different-looking roots (youtube's app
shell does not render; accounts.google's sign-in card text is missing; google's buttons overlap).

## W7.H5.2, opus retry (2026-12-08): a box's own text clipped by its own `overflow` (priced: 0 scored sites; BLOCKED)
Re-probe at HEAD f246388a (refs regenerated: target/ had been wiped; chrome_ver=145.0.7632.116). Looking at the degraded/broken pairs
side by side, one defect showed on several real pages at once: screen-reader-only text painted on the page (irs.gov "Main navigation"
and "Information M..." over its menu, vimeo's "Search video" label doubled over its search box, ghost labels in gitlab's hero). Reduced
case: `overflow: hidden` clipped every descendant BOX but never the text runs a box lays out itself (they rode in the box's own paint
group, whose clip is its ancestors'), so text in `<div style="overflow:hidden">` and the 1x1 `.sr-only` idiom painted in full. Fix
(`engine/paint`, `layered_groups`): a run takes the `clip_map` entry of its own text node (`TextFragment::origin`), splitting the paint
group where that clip differs; `MANUK_NO_TEXT_OVERFLOW_CLIP=1` = old path. Gate: `engine/page/tests/w7h52_text_overflow_clip.rs`
(0 ink past a 100 px nowrap box and 0 from an sr-only label; with the fix off 938 and 1361 ink px).
Price (`HUMAN-SCORECARD-H52b-price.txt`, same binary off/on, 1 run, frozen classify): **0 arm-dependent class flips**; D moves <= 0.5 on
8 sites (the hidden labels are small against a 64x36 grid). linkedin degraded -> usable in the single run is noise (3 repeats per arm:
usable/degraded/degraded in BOTH arms); mastodon noref -> usable is a reference asymmetry. 1-run tallies (off): usable 30.4%
degraded 28.3% broken 41.3%. **0 < the 3-site floor: BLOCKED with this price; landed as a user-visible fix.**
Also seen, for the follow-up: inter-word spaces vanish in web-font text on gitlab ("Agenticsoftwareengineeringfor"), vimeo
("Contactsales", "IndigenousPeoples'Day") and proton ("Everydayemail,but private"), filed as W7.H5.2.a.

## W7.H5.3 (2026-12-09): `fetch(Request)` / `Request` identity / `Headers` iteration (priced: 0 scored sites; BLOCKED)
Ranking input: the H5.2 state (broken 17, large-D 6 incl. crates.io, whose `<main>` is empty while Chrome shows the install buttons, stats
and news). Chasing crates.io's empty body found three engine defects on its data path, all general (SvelteKit's patched `window.fetch`
is on every SvelteKit site): (1) `fetch(requestObj)` stringified the first argument into the wire line (`[object Object]`); (2) our
`Request` was a bare object, so the `input instanceof Request ? input.url : String(input)` test that SvelteKit-style wrappers run failed
and its summary call went to `/[object%20Object]` (404, HTML, then `JSON.parse` threw); (3) the Request/Response `headers` object had no
iterator (`for (const [k, v] of request.headers)` threw `headers is not iterable`). Fix (`engine/js/src/event_loop.rs`): `fetch` adopts a
Request's url/method/headers/body/signal (init overrides), `new Request` returns a real `Request.prototype` instance, `__makeHeaders`
gains `entries/keys/values/[Symbol.iterator]`. Gates: `engine/page/tests/w7h53_fetch_request_object.rs` (red without the fix: wire URLs
`[object Object]`) and `w7h53_request_instanceof.rs` (red with the instanceof/iterator pieces removed: `/[object%20Object]`).
Price (`HUMAN-SCORECARD-H53-price.txt`, 1 run per arm, old binary vs new, frozen classify): **0 scored class flips** (the two diffs are
paypal's known flake and npr timeout->noref). crates.io itself still paints an empty `<main>`: after the fetch layer works, two
page-side errors remain: SvelteKit `missing_context` (`n is null` reading `.nodes`) and `Failed to parse blog feed` (the XML feed
via DOMParser); its header/search icons also paint as white boxes. **0 < the 3-site floor: BLOCKED with this price; landed as a
user-visible fix.** Follow-up W7.H5.3.a (crates.io remainder).

## W7.H3.a (2026-12-09): blocking-fair Chrome reference + MB/tab cut (priced: 1 attributable site, BLOCKED)
Price from the W7.H3 same-HEAD A/B (3 runs ON vs 3 OFF, chrome_ver=145.0.7632.116; per-site diff recorded in the W7.H3 section above).
Sites the blocking-fair reference lever (Chrome reference with the same EasyList network + cosmetic rules applied, via CDP Fetch + injected
`display:none` sheet) would move: **1** (MDN h26, usable->degraded 3/3 runs, a correctly hidden house ad scored as divergence). The other
ON-vs-OFF flips are not attributable to blocking (amazon: bot interstitial served that run; facebook/paypal/bestbuy: server-side variance).
1 < the 3-corpus-site floor, and the ON-vs-OFF usable count (13-14 vs 14) is a 1-site / <=1-count move, inside the row's band.
MB/tab: ON 157.9-169.3 vs OFF 153.5-155.8 (+4 to +14 MB median); the gate wants blocker RAM +<=5 MB median, the upper end exceeds it, but
the lever (compile lists lazily / drop the 3.5 MB source text after compile) is a separate item with its own measurement: follow-up W7.H3.a.a.
The frozen rubric is untouched. No new measurement was taken; this is a pricing verdict from existing banded data.

## W7.H5.4 (2026-12-09): 3-run base band at HEAD 44620fec, ink-deficit triage (no single lever >=3 sites; BLOCKED)
Base band, 3 runs, GUI path, chrome_ver=145.0.7632.116 (HUMAN-SCORECARD-H54-base.txt; 46-47 scored, 5-6 noref): usable 27.7-28.3%,
degraded 36.2-37.0%, broken 34.8-36.2%. Per-site class is stable across the 3 runs for nearly every site. Versus the H5-base band
(broken 41.3-43.5, degraded 23.9-26.1) broken fell and degraded rose: sites moved broken -> degraded from the H5.x landings, not new usables.
Triage of what is left (run 1): broken 16 (engine-blank 9: stackoverflow, npmjs, reuters, twitch, dailymotion, amazon, etsy, login.live,
login.yahoo; timeout apnews; large-D theguardian, ebay, target, crates.io, europa.eu), degraded 17 of which 7 are ink-deficit
(engine ink < 0.5x Chrome: bing, google, startpage, youtube, accounts.google, bankofamerica, reddit).
Looked at: wikipedia Main_Page is "broken" (D 72.8) only because Chrome's reference carries a full-width donation banner the engine does
not get (the engine shows the real page): a rubric artifact, not an engine defect. reddit's reference is a "blocked by network security"
page (artifact). google/bing/accounts.google: the engine paints the no-JS skeleton (google: search buttons overlap logos; accounts.google:
sign-in heading and card absent, only the SSR "Email or phone" field; bing: hero image + search box not hydrated), i.e. JS-hydrated UI
absent, with different roots per site; no single shared defect surfaced that moves >=3 scored sites, and no lever was built.
**0 priced levers >= the 3-site floor: BLOCKED with this base band and triage; H5.5 appended with the narrowed hint.**

## W7.H5.4, opus retry (2026-12-09): corrected base band; stacking contexts, pseudo boxes, rounded borders (priced: 1 real site, BLOCKED, landed)
**Correction.** The band in the section above was taken with a stale binary (target/release/manuk built 16:38, before the engine commits of
17:24 and 17:54), so ignore it. Re-taken on a rebuilt HEAD binary, 3 runs, n=46 scored, 6 noref, chrome_ver=145.0.7632.116
(`HUMAN-SCORECARD-H54b-base.txt`): **usable 32.6-34.8%, degraded 30.4-32.6%, broken 34.8%**; scroll p95 2.16-2.23 ms, cold start
5.46-6.05 s, 200.9-201.6 MB/tab (median site).
**Lever.** On the ink-deficit sites the boxes were laid out but buried or never painted: one flat page-wide z layer instead of stacking
contexts, and an out-of-flow `::before`/`::after` was never laid out. Both fixed, plus rounded borders, `%` radius, hard inset rings, centred
grey placeholders and the `mask` shorthand. Mechanism: `docs/wiki/paint-order-is-a-tree-of-stacking-contexts.md`.
**Price** (`HUMAN-SCORECARD-H54-price.txt`): 2 class flips up, 0 down, both 3/3 on repeat. accounts.google degraded->usable (ink 0.13->0.66)
is real: the sign-in card, heading and Next button are visible. reddit degraded->usable is an artifact: its Chrome reference is a block page
and the engine paints a near-blank shell. **1 real site < the 3-site floor: BLOCKED, landed as a user-visible fix.** No 3-run after-band was
taken. Seen on the renders without a class change: vimeo's hero copy, nasa's hero text and button, irs.gov's banner, youtube's page skeleton.
On those D rose slightly (irs 26.5->29.3, nasa 53.8->55.2, vimeo 44.2->46.7, youtube 2.0->6.6): a low-resolution gray difference charges a
misplaced block more than a missing one.
**Gates.** `w7h54_stacking_and_pseudo_paint` (4 of 6 red under MANUK_FLAT_Z=1, 2 of 6 under MANUK_NO_ABS_PSEUDO=1),
`w7h54_rounded_corner_paint` (red under each of 5 mutations).
**Frame cost.** frame-bench wikipedia/Web_browser, 3 runs per arm: p50 5.70-5.85 -> 5.63-6.04 ms, p95 9.98-10.32 -> 9.52-9.97 ms.
**Two limits of the instrument, recorded and not changed** (frozen rubric). (1) The Chrome reference is laid out in a 633 px viewport, not 720
(`--headless=new --window-size=1280,720`), and its bottom 87 px are unpainted; cropping both to 632 px on run 1 moves google and gitlab up and
bbc down. (2) Several sites can never reach usable whatever the engine does, because one side of the comparison is a bot wall
(W7.H5..H5.3 name them), so broken <=10% may be out of reach on this corpus.

## W7.H5.3.a (2026-12-09): crates.io main section (module registry lifetime)
Root cause: the shared Svelte chunk was evaluated twice (INST 1 / INST 2 trace through a patching proxy) because the module registry was emptied per script pass, so a late `import("entry/app")` recompiled the closure; the page component then ran against a null `active_effect`. Fix: the registry is emptied per document (`PageContext::load`) and on `Page::drop` (engine/js dom_bindings.rs, engine/page lib.rs). Gate `engine/page/tests/w7h53a_module_single_instance.rs` (red with the per-pass clear: `late-saw=2 evals=2`).
Measurement (`HUMAN-SCORECARD-H53a-crates.json`, frozen classify, 3 runs, chrome_ver=145.0.7632.116): crates.io (h39) D=52.4, ink_ratio=0.79 on all 3 runs, class degraded (before, H5 corpus: broken D=82.2 ink_ratio=0.35); no `missing_context`/`n is null` in stderr. Install Cargo / Getting Started buttons, the stats block and news card paint. Remaining on this page: header/search/stat icons paint as flat boxes (CSS mask-image), and `Failed to parse blog feed` (XML DOMParser). Follow-ups W7.H5.3.a.a / .b.

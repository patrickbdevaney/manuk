# HUMAN-SCORECARD (track H, W7.H0)

Re-run from one command: `scripts/human-scorecard.py` (3 runs, writes `target/human-scorecard/{rows.json,summary.txt}`).
Corpus: `docs/sprint/w7/human-corpus.tsv` (100 sites, 11 labels; FL.H1 widened 52 to 100, ids h01-h52 stable). Reference renderer: headless Chrome at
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

## W7.H5.4.d (2026-12-10): size of the 633 px reference effect (measurement only; rubric unchanged)
Question: the frozen Chrome reference (`--window-size=1280,720`) paints only 633 of its 720 rows. How much does that move the per-site class?
**Geometry.** Probe page with a 1280x720 red block: `--window-size=1280,720` paints rows 0-632 (633 px; bottom 87 px white); `--window-size=1280,807` paints rows 0-719. Chrome's browser chrome takes 87 px. Harness gained `--ref-mode frozen|720` (default `frozen` = the rubric as written; `720` = window 1280,807 cropped to 1280x720). Gate proof: the probe gives last painted row 632 under `frozen` and 719 under `720`, so the mode is observable.
**Paired control (the measurement).** `scripts/human-scorecard-paired.py` captures both reference variants back-to-back per site, then classifies the engine PNGs already rendered by each pass (3 runs each) against each pair with the frozen `classify()`. Engine output is fixed per column, so only the reference varies. `chrome_ver=145.0.7632.116`. Raw rows: `docs/sprint/w7/HUMAN-SCORECARD-H54d-paired-rows.json`; table: `scripts/human-scorecard-paired-table.py`.

| engine PNGs (pass) | reference | usable | degraded | broken | noref |
|---|---|---|---|---|---|
| A (frozen pass) | frozen 1280x720 (633 px painted) | 32.1% | 26.3% | 30.1% | 11.5% |
| A (frozen pass) | 720 px painted | 35.3% | 25.0% | 28.2% | 11.5% |
| B (720 pass) | frozen 1280x720 (633 px painted) | 32.7% | 26.9% | 28.8% | 11.5% |
| B (720 pass) | 720 px painted | 34.6% | 26.9% | 26.9% | 11.5% |

(156 site-runs per cell; 52 sites x 3 runs.) **Effect size:** the 87 px band is 12.1% of the reference height. On the same engine PNGs the 720 reference moves usable by +1.9 to +3.2 points and broken by -1.9 points in both sets. Mechanism: the frozen reference is 12% white at the bottom, so any engine content painted there adds D even when the page is right.
**Sites whose class changes between references (both engine sets, 9 of 52):** h19 (degraded 36.9 -> usable 11.1), h37 (degraded 38.3 -> usable 12.7), h49 (broken 72.4 -> usable 7.1) and h04 (usable 10.1 -> degraded 10.5, borderline) are viewport-driven. h32 flips within engine variance (mixed classes across engine runs). h07, h13, h24, h34 flip only because one reference variant produced no PNG (see below), not because of the viewport.
**Capture failures (instrument limit).** Chrome wrote no PNG for 14 of 104 paired captures (7 per variant), and retries of those sites succeed in 13-16 s. They are scored `noref` under the rubric, which is correct, but they add noise: the unpaired passes disagree with each other on h07/h34 for this reason. Unfixed; see the follow-up row.
**Why the unpaired passes are not a valid diff.** The two scorecard passes captured references at different times. Shared-region drift (top 633 rows, same pair of captures) reaches D=38 on h14, D=32 on h19 and D=21 on h02, so live content moves between captures. Use the paired table for the viewport effect; use the 3-run summaries only as the band for each pass: frozen `docs/sprint/w7/HUMAN-SCORECARD-H54d-frozen-summary.txt` (usable 39.1-42.2%, broken 31.1-32.6%, 45-46 scored), 720 `docs/sprint/w7/HUMAN-SCORECARD-H54d-720-summary.txt` (usable 35.4%, broken 29.2%, 48 scored). Those bands are not comparable across columns on this corpus.
**Limits.** One reference capture per site per variant, so the paired control has no run-to-run band on the reference side. Engine PNGs come from the earlier passes, so engine-side live drift is in both columns. The rubric is unchanged, so the frozen column remains the published rubric's number; the 720 column is the measured alternative for the record.

Per-site table (class and D per run; engine A = frozen pass, engine B = 720 pass):


engine PNGs from the frozen pass (156 site-runs per reference):
  frozen 1280x720 ref: usable 50 (32.1%), degraded 41 (26.3%), broken 47 (30.1%), noref 18 (11.5%)
  720 px ref:          usable 55 (35.3%), degraded 39 (25.0%), broken 44 (28.2%), noref 18 (11.5%)
  sites whose class sequence differs between the two references: 9 of 52: h04 h07 h13 h19 h24 h32 h34 h37 h49

engine PNGs from the 720 pass (156 site-runs per reference):
  frozen 1280x720 ref: usable 51 (32.7%), degraded 42 (26.9%), broken 45 (28.8%), noref 18 (11.5%)
  720 px ref:          usable 54 (34.6%), degraded 42 (26.9%), broken 42 (26.9%), noref 18 (11.5%)
  sites whose class sequence differs between the two references: 9 of 52: h04 h07 h13 h19 h24 h32 h34 h37 h49

(site, reference variant) pairs with no usable reference (Chrome wrote no PNG, or blank), over both engine sets: 12: h07/720 h13/720 h23/720 h23/frozen h24/frozen h34/frozen h40/720 h40/frozen h50/720 h50/frozen h52/720 h52/frozen

| site | cat | frozen ref: engine A (frozen pass) r1/r2/r3 | 720 ref: engine A | frozen ref: engine B (720 pass) | 720 ref: engine B |
|---|---|---|---|---|---|
| h01 | search | usab 4.8 / usab 4.8 / usab 4.8 | usab 4.1 / usab 4.1 / usab 4.1 | usab 4.8 / usab 4.8 / usab 4.8 | usab 4.1 / usab 4.1 / usab 4.1 |
| h02 | search | degr 37.0 / degr 37.0 / degr 37.0 | degr 42.2 / degr 42.3 / degr 42.3 | degr 37.0 / degr 37.0 / degr 37.0 | degr 42.3 / degr 42.3 / degr 42.3 |
| h03 | search | usab 3.9 / usab 3.9 / usab 3.9 | usab 4.1 / usab 4.1 / usab 4.1 | usab 3.9 / usab 3.9 / usab 3.9 | usab 4.1 / usab 4.1 / usab 4.1 |
| h04 | search | usab 10.1 / usab 10.1 / usab 10.1 | degr 10.5 / degr 10.5 / degr 10.5 | usab 10.1 / usab 10.1 / usab 10.1 | degr 10.5 / degr 10.5 / degr 10.5 |
| h05 | search | degr 9.7 / degr 9.7 / degr 9.7 | degr 10.9 / degr 10.9 / degr 10.9 | degr 9.7 / degr 9.7 / degr 9.7 | degr 10.9 / degr 10.9 / degr 10.9 |
| h06 | news | usab 3.4 / usab 3.4 / usab 3.4 | usab 1.8 / usab 1.8 / usab 1.8 | usab 3.2 / usab 3.2 / usab 3.2 | usab 1.6 / usab 1.6 / usab 1.6 |
| h07 | news | brok 72.0 / brok 72.0 / brok 72.0 | nore / nore / nore | brok 72.0 / brok 72.0 / brok 72.0 | nore / nore / nore |
| h08 | news | brok / brok / brok | brok / brok / brok | brok / brok / brok | brok / brok / brok |
| h09 | news | brok 100.5 / brok 100.6 / brok 100.5 | brok 117.0 / brok 117.1 / brok 117.0 | brok 100.5 / brok 100.5 / brok 100.5 | brok 117.0 / brok 117.0 / brok 117.0 |
| h10 | news | brok / brok / brok | brok / brok / brok | brok / brok / brok | brok / brok / brok |
| h11 | news | usab 6.6 / usab 6.6 / usab 6.6 | usab 5.3 / usab 5.3 / usab 5.3 | usab 6.6 / usab 6.6 / usab 6.6 | usab 5.3 / usab 5.3 / usab 5.3 |
| h12 | video | degr 6.6 / degr 6.6 / degr 6.6 | degr 6.6 / degr 6.6 / degr 6.6 | degr 6.6 / degr 6.6 / degr 6.6 | degr 6.6 / degr 6.6 / degr 6.6 |
| h13 | video | degr 46.7 / degr 46.7 / degr 46.7 | nore / nore / nore | degr 46.7 / degr 46.7 / degr 46.7 | nore / nore / nore |
| h14 | video | brok / brok / brok | brok / brok / brok | brok / brok / brok | brok / brok / brok |
| h15 | video | brok / brok / brok | brok / brok / brok | brok / brok / brok | brok / brok / brok |
| h16 | mail-login | usab 1.3 / usab 1.3 / usab 1.3 | usab 2.6 / usab 2.6 / usab 2.6 | usab 1.3 / usab 1.3 / usab 1.3 | usab 2.6 / usab 2.6 / usab 2.6 |
| h17 | mail-login | brok / brok / brok | brok / brok / brok | brok / brok / brok | brok / brok / brok |
| h18 | mail-login | brok / brok / brok | brok / brok / brok | brok / brok / brok | brok / brok / brok |
| h19 | mail-login | degr 36.9 / degr 36.9 / degr 36.9 | usab 11.1 / usab 11.1 / usab 11.1 | degr 36.9 / degr 36.9 / degr 36.9 | usab 11.1 / usab 11.1 / usab 11.1 |
| h20 | shopping | brok / brok 114.8 / brok 114.8 | brok / brok 121.9 / brok 121.9 | brok / brok 114.8 / brok 114.8 | brok / brok 121.9 / brok 121.9 |
| h21 | shopping | brok 117.9 / brok 117.9 / brok 117.9 | brok 117.7 / brok 117.7 / brok 117.7 | degr 51.2 / degr 51.2 / degr 51.2 | degr 51.3 / degr 51.3 / degr 51.3 |
| h22 | shopping | brok / brok / brok | brok / brok / brok | brok / brok / brok | brok / brok / brok |
| h23 | shopping | nore / nore / nore | nore / nore / nore | nore / nore / nore | nore / nore / nore |
| h24 | shopping | nore / nore / nore | brok 103.2 / brok 103.2 / brok 103.2 | nore / nore / nore | brok 103.2 / brok 103.2 / brok 103.2 |
| h25 | docs-wiki | usab 9.2 / usab 9.2 / usab 9.2 | usab 9.2 / usab 9.2 / usab 9.2 | usab 9.2 / usab 9.2 / usab 9.2 | usab 9.2 / usab 9.2 / usab 9.2 |
| h26 | docs-wiki | usab 17.2 / usab 17.6 / usab 17.4 | usab 21.1 / usab 20.8 / usab 21.0 | usab 17.5 / usab 17.7 / usab 17.7 | usab 21.0 / usab 20.7 / usab 20.7 |
| h27 | docs-wiki | usab 3.9 / usab 3.9 / usab 3.9 | usab 3.5 / usab 3.5 / usab 3.5 | usab 3.9 / usab 3.9 / usab 3.9 | usab 3.5 / usab 3.5 / usab 3.5 |
| h28 | docs-wiki | usab 1.0 / usab 1.0 / usab 1.0 | usab 0.9 / usab 0.9 / usab 0.9 | usab 1.0 / usab 1.0 / usab 1.0 | usab 0.9 / usab 0.9 / usab 0.9 |
| h29 | docs-wiki | degr 8.3 / degr 8.3 / degr 8.3 | degr 8.3 / degr 8.3 / degr 8.3 | degr 8.3 / degr 8.3 / degr 8.3 | degr 8.3 / degr 8.3 / degr 8.3 |
| h30 | social | usab 7.7 / usab 7.7 / usab 7.7 | usab 7.7 / usab 7.7 / usab 7.7 | usab 7.7 / usab 7.7 / usab 7.7 | usab 7.7 / usab 7.7 / usab 7.7 |
| h31 | social | degr 15.8 / degr 15.8 / degr 15.8 | degr 15.7 / degr 15.7 / degr 15.7 | degr 15.8 / degr 15.8 / degr 15.8 | degr 15.7 / degr 15.7 / degr 15.7 |
| h32 | social | degr 28.5 / usab 5.3 / usab 5.3 | usab 4.7 / degr 30.0 / degr 30.0 | usab 5.3 / usab 5.3 / usab 5.3 | degr 30.0 / degr 30.0 / degr 30.0 |
| h33 | social | usab 22.6 / usab 22.6 / usab 22.6 | usab 15.6 / usab 15.6 / usab 15.6 | usab 22.6 / usab 22.6 / usab 22.6 | usab 15.6 / usab 15.6 / usab 15.6 |
| h34 | social | nore / nore / nore | degr 14.8 / degr 14.8 / degr 14.8 | nore / nore / nore | degr 14.8 / degr 14.8 / degr 14.8 |
| h35 | dev | usab 7.8 / usab 7.8 / usab 7.8 | usab 5.2 / usab 5.2 / usab 5.2 | usab 7.8 / usab 7.8 / usab 7.8 | usab 5.2 / usab 5.2 / usab 5.2 |
| h36 | dev | brok / brok / brok | brok / brok / brok | brok / brok / brok | brok / brok / brok |
| h37 | dev | degr 38.3 / degr 38.3 / degr 38.3 | usab 12.7 / usab 12.7 / usab 12.7 | degr 38.3 / degr 38.3 / degr 38.3 | usab 12.7 / usab 12.7 / usab 12.7 |
| h38 | dev | brok / brok / brok | brok / brok / brok | brok / brok 103.3 / brok 103.3 | brok / brok 103.3 / brok 103.3 |
| h39 | dev | degr 52.5 / degr 52.5 / degr 52.5 | degr 29.6 / degr 29.6 / degr 29.6 | degr 52.5 / degr 52.5 / degr 52.5 | degr 29.6 / degr 29.6 / degr 29.6 |
| h40 | banking-login | nore / nore / nore | nore / nore / nore | nore / nore / nore | nore / nore / nore |
| h41 | banking-login | degr 1.4 / degr 1.4 / degr 1.4 | degr 1.4 / degr 1.4 / degr 1.4 | degr 1.4 / degr 1.4 / degr 1.4 | degr 1.4 / degr 1.4 / degr 1.4 |
| h42 | banking-login | usab 6.8 / usab 6.8 / usab 6.8 | usab 5.5 / usab 5.5 / usab 5.5 | usab 6.8 / usab 6.8 / usab 6.8 | usab 5.5 / usab 5.5 / usab 5.5 |
| h43 | banking-login | degr 6.7 / brok / brok | degr 6.7 / brok / brok | brok / brok / brok | brok / brok / brok |
| h44 | gov | degr 51.1 / degr 51.1 / degr 51.1 | degr 38.5 / degr 38.5 / degr 38.5 | degr 51.1 / degr 51.1 / degr 51.1 | degr 38.5 / degr 38.5 / degr 38.5 |
| h45 | gov | degr 29.3 / degr 29.3 / degr 29.3 | degr 26.1 / degr 26.1 / degr 26.1 | degr 29.3 / degr 29.3 / degr 29.3 | degr 26.1 / degr 26.1 / degr 26.1 |
| h46 | gov | degr 56.7 / degr 56.7 / degr 56.7 | degr 48.8 / degr 48.8 / degr 48.8 | degr 56.7 / degr 56.7 / degr 56.7 | degr 48.8 / degr 48.8 / degr 48.8 |
| h47 | gov | usab 15.1 / usab 15.1 / usab 15.1 | usab 1.7 / usab 1.7 / usab 1.7 | usab 15.1 / usab 15.1 / usab 15.1 | usab 1.7 / usab 1.7 / usab 1.7 |
| h48 | gov | brok 93.2 / brok 93.2 / brok 93.2 | brok 88.0 / brok 88.0 / brok 88.0 | brok 93.2 / brok 93.2 / brok 93.2 | brok 88.0 / brok 88.0 / brok 88.0 |
| h49 | docs-wiki | brok 72.4 / brok 72.4 / brok 72.4 | usab 7.1 / usab 7.1 / usab 7.1 | brok 72.4 / brok 72.4 / brok 72.4 | usab 7.1 / usab 7.1 / usab 7.1 |
| h50 | news | nore / nore / nore | nore / nore / nore | nore / nore / nore | nore / nore / nore |
| h51 | dev | usab 0.8 / usab 0.8 / usab 0.8 | usab 0.8 / usab 0.8 / usab 0.8 | usab 0.8 / usab 0.8 / usab 0.8 | usab 0.8 / usab 0.8 / usab 0.8 |
| h52 | shopping | nore / nore / nore | nore / nore / nore | nore / nore / nore | nore / nore / nore |


## W7.H5.4.d.a (2026-12-11): scorecard reference capture retry (measurement tool; rubric unchanged)
Problem: Chrome wrote no reference PNG for about 13% of captures, so those sites scored `noref` and flipped between runs (h07, h13, h24, h34 in the paired control above).
Fix: `scripts/human-scorecard.py --ref-retry` makes one retry per missing reference and logs it (`<site> ref-retry: recovered|failed`, plus a `reference retries:` line in summary.txt). Off by default, so the legacy run is unchanged. The frozen constants (W, H, GRID, USABLE_D, DEGRADED_D, INK_LO/HI, BLANK_FRAC) are not in the diff.
Gate: `scripts/w7h54da-gate.sh` (local fixture pages, a Chrome wrapper that writes no PNG on each site's first capture, FLAKY=1; or on every capture, FLAKY=2). Log: `HUMAN-SCORECARD-H54da-gate.txt`, chrome_ver=145.0.7632.116.
- A, retry off: 3 of 3 flaky sites noref, 0 retries logged.
- B, retry on, FLAKY=1: 3 of 3 scored (usable), 3 of 3 retries recovered.
- C, retry on, FLAKY=2 (broken-input control): 3 of 3 still noref, 3 retries logged failed; the site is not silently scored.
- Mutation (retry condition disabled): B and C go red and the gate exits 1 (`GATE RED`).
The real corpus was not re-run here; the flip evidence above is the input to the follow-up that measures it.

## W7.H5.1, revisit (2026-12-13): gate re-run with the module fix landed (W7.H5.1.a)
3 runs per arm, same binary at HEAD 610c37d84, `MANUK_NO_DYN_MODULES=1` (off) vs default (on), chrome_ver=145.0.7632.116
(HUMAN-SCORECARD-H51-revisit.txt). On arm: usable 41.3-44.4%, degraded 32.6-34.8%, broken **22.2-23.9%**. Off arm: usable
42.2-44.4%, degraded 29.8-33.3%, broken 24.4-27.7%. Paired on one reference per site (n=46): broken on 21.7% x3, off 23.9-26.1%.
Against the H5-base band (broken 41.3-43.5%) the gate is met, but **most of that drop is other landings** (the off arm already
reads 24.4-27.7%). This fix's own share is **1 site**: startpage, blank -> real page (3/3). paypal's difference is one blank
off-arm run out of three, not the fix. The targets (broken <=10%, degraded <=25%) are still not met.
**The rubric misses a regression.** x.com is "degraded" in both arms (D 22.3 off, 15.8 on), but with modules on the page keeps the
"Happening now" heading, the logo and the QR card and **loses every sign-in button and the email field**; with modules off the
server-rendered form is all there. Deterministic (3/3 byte-identical PNG, reproduced by a separate `render --gui-path`). Filed as
W7.H5.1.b.

## W7.H5.4.d.a.a (2026-12-14): paired reference control with the one-retry capture (measurement; rubric unchanged)
`scripts/human-scorecard-paired.py` gained the same one-retry capture as the harness (`capture_retry`, logged per missing reference). Three paired passes, each re-capturing both reference variants per site (52 sites). Engine PNGs fixed from passes A and B. `chrome_ver=145.0.7632.116`. Log: `HUMAN-SCORECARD-H54da-paired.txt`.
- **Missing reference PNGs after one retry: 12, 12, 14 of 104** (before: 14 of 104). The retry recovers 3, 2 and 1 captures per pass; it does not recover the rest.
- **Persistent:** h23, h40, h43, h50, h52 have no reference PNG in all three passes, both variants. h36 too, but it reads `broken` rather than `noref`, because its engine PNG is blank and the rubric checks the engine first. So the table's `noref` count under-reports missing references; use the PNG count.
- **Pass-to-pass class changes** (same engine PNG, same reference variant): h02 (degraded -> broken), h07 (gains noref in pass 3), h19 and h44 (usable/degraded split), h25 (broken -> usable on the 720 reference), h49 (broken in pass 3 only).
- Cause of the persistent missing captures is not established here; the 45 s harness timeout was not tested.
- Broken-input control: with a Chrome wrapper that writes no PNG, the count reads 4 of 4 missing, retries logged failed (the count can go red).
- Frozen rubric constants: no change to W, H, GRID, USABLE_D, DEGRADED_D, INK_LO/HI, BLANK_FRAC.

## FL.H1 (2026-12-18): 100-site daily-driver corpus, 3-run baseline (finish-line row H1)
Corpus widened 52 -> 100 (h53-h100: instagram, tiktok, pinterest, netflix/hulu/disney+/prime/spotify, gmail/outlook/yahoo/icloud mail, google docs/office/notion/dropbox, 10 maps/travel, aliexpress/costco/homedepot/ikea, nyt/wapo/cnn, 5 more search, reddit/pypi/docker/chrome-dev, cdc). Rubric unchanged. Run: `--runs 3 --ref-retry`, chrome_ver=145.0.7632.116, GUI load path. DRM sites (netflix, hulu, disney+, prime) count as noref when Chrome gives no reference. Full output: `HUMAN-SCORECARD-FL.H1-base.txt`.
```
overall usable%: 33.3-34.9   (finish-line bar >= 80)
overall degraded%: 45.3-48.8
overall broken%: 17.9-19.8   (finish-line bar <= 5)
scored sites per run: [86, 84, 86]; no-reference: [14, 16, 14]
```
Bars NOT met. 14-16 sites have no Chrome reference (18 ref retries, 4 recovered), so the denominator is 84-86. Gate can go red: `--manuk /bin/false` scores broken 100%.

## FL.H2 (2026-12-18): task-usability suite, 3-run baseline (finish-line row H2)
`bench/human-tasks/` — 100 scripted tasks, one per H1-corpus site, kind fixed per category before the first run (30 search, 20 follow-3-links, 16 read+scroll, 14 sign-in form [logged out: no test account], 10 video-play-10s, 10 menu). Rules and arm descriptions: `bench/human-tasks/README.md`. One command runs both arms x3: `python3 bench/human-tasks/run.py --jobs 3`. manuk arm = the real `manuk browse` window under Xvfb driven by XTEST pointer/keyboard; Chrome arm (the ceiling) = Chrome 145.0.7632.116 over CDP `Input.dispatch*`. chrome_ver=145.0.7632.116. Rows: `docs/sprint/fl/H2-results.tsv`.
```
H2 task pass % per run   manuk 22.0, 22.0, 22.0 (band 22.0-22.0)   chrome 45.0, 46.0, 46.0 (band 45.0-46.0)   bar >= 90
tasks passing (>=2 of 3 runs)   manuk 21/100   chrome 46/100
manuk on the tasks Chrome passes: 17/46 = 37.0%
tasks passing per kind (manuk/chrome): follow3 2/11 of 20, form 2/7 of 14, menu 1/5 of 10, read_scroll 11/13 of 16, search 4/9 of 30, video 1/1 of 10
```
Bar NOT met. Two readings, both stated: (1) the ceiling itself is only 46%: with the frozen rules (first-viewport targets only, no consent-banner handling, headless Chrome bot-walled on many sites) the suite under-reports what a person can do in Chrome, so the absolute number is a lower bound; (2) relative to that ceiling manuk passes 37%. 29 tasks pass in Chrome and fail in manuk; by mechanism: follow3 "link 1 did not navigate" 7 (some may be the title-oracle blind spot: a same-title navigation scores as a fail), search submit did not change the address 5, menu click changed nothing 3, first frame blank 3, form field not located 3 (+2 typed text not painted), menu not located 2, video not playing 1, other 3. 4 tasks pass in manuk only. A manuk-side "no ... located" row cannot be told apart from a locator failure (timeout, or a page without a script: the engine creates no JS context for those): the harness does not record which, so some of those rows count against manuk by construction (follow-up FL.H2.b).
Gate can go red: `--mutate click` (the pointer button is never pressed) on the 6 local fixtures (`docs/sprint/fl/H2-mutation-click-fixtures.tsv`): without the mutation manuk passes 5/6 and Chrome 6/6; with it every click-dependent task fails in both arms (read_scroll is keyboard-only and still passes).
Fixture findings (manuk, real window): `<canvas>` 2D renders black and never repaints from a `setInterval`; clicking a `<video controls>` does not start playback (Chrome does).

## W7.H1.a.a.b.a (2026-12-21): `--ref-mode noads` (measurement only; frozen rubric and default mode unchanged)
`scripts/human-scorecard.py --ref-mode noads` captures a fully painted 720 px Chrome reference through CDP `Fetch`, failing page-initiated
requests whose host matches a plain `||host^` rule (95,128 hosts) in the engine's pinned EasyList/EasyPrivacy; cosmetic rules are NOT applied.
h07 (bbc.com/news), 3 runs, chrome_ver=145.0.7632.116: noads D=68.3 broken (ink 1.92) vs frozen D=75.7 broken (ink 1.61, same-day capture;
the 2026-12-12 frozen figure was D=62.2). Network-only blocking leaves BBC's 290 px grey ad slot AND the subscribe banner in Chrome's reference
(target/hs-noads/h07.ref.png) while the engine collapses the slot, so the mode does NOT explain the gap: h07 stays broken. Red proof: `--manuk /bin/false` -> broken `engine:rc=1`.

# FL.H3 — broken/degraded sites of the human corpus, clustered by root MECHANISM (2026-12-18)

Moves finish-line row **H1** (static render, daily-driver corpus; steering rule 2). chrome_ver=145.0.7632.116.
Population: the 28 sites that were `broken` or `degraded` in >=1 of 3 runs in the last scored round
(`docs/sprint/USABLE1-round3-scorecard.log`, 52-site corpus `docs/sprint/w7/human-corpus.tsv`, SCOREBOARD row 2026-12-17T14:55:00).
Evidence: one fresh, **unscored** engine capture on 2026-12-18 (`manuk render <url> --gui-path`, release binary at HEAD, machine
loaded: loadavg ~12) — console/stderr errors, content height, wall time. This is diagnosis, not a measurement: no SCOREBOARD
row, no before/after claim. Verdicts (B/D) are the round-3 ones. Shape-dumps were NOT taken (see FL.H3.2); where a row says
"no console error" the mechanism is a hypothesis to confirm with a shape-dump diff.
Two sites differ from round 3 today: h10 apnews finished in 5 s (page title "Just a moment..." = bot interstitial; no longer a
60 s timeout) and h52 bestbuy rendered in 47.7 s (round 3: 60 s timeout x3) — both load-dependent, so timeout is a phase, not a mechanism.

## Ranked mechanisms (sites it would unbreak; each site appears once)

| # | mechanism | n | engine-fixable? | sites | follow-up |
|---|---|---|---|---|---|
| 1 | Server-side bot wall / fingerprint challenge (Cloudflare "Just a moment", Amazon continue-shopping, Kasada kpsdk, DataDome) | 6 | no — Chrome headless is walled too (noref); correct the *classification*, not the engine | h10 h14 h20 h22 h36 h43 | FL.H3.1 |
| 2 | Layout/paint divergence with **no script error** (ink_ratio/D only) | 6 | yes, unknown sub-causes | h04 h17 h29 h39 h44 h48 | FL.H3.2 |
| 3 | Missing/incorrect Web API called by page script | 4 | yes | h19 h45 h15 h34 | FL.H3.3 |
| 4 | Reference-side artifact (Chrome's PNG is an error page / ad or donation banner; manuk page readable) | 4 | no — measurement | h07 h21 h24 h38 | FL.H3.4 |
| 5 | Engine budget caps truncate the page (fetch round 40, module cap 256/512, settle wall budget) | 3 | yes (raise/adapt, keep determinism) | h12 h35 h37 | FL.H3.5 |
| 6 | Dependency fetch/script fails -> dependent scripts abort (blocked third party, unloaded jQuery/wp.i18n) | 3 | partly | h09 h31 h46 | not opened (tie at 3 with #5) |
| 7 | Slow / pathological loop (time-to-render, not wrong content) | 2 | yes | h52 h41 | not opened |

## Per-site table (one mechanism each, with evidence)

| site | round-3 verdict | mechanism | evidence |
|---|---|---|---|
| h10 apnews | broken 3/3 (timeout 60 s) | 1 bot wall | today title "Just a moment..." 1024x720, 5.0 s |
| h14 twitch | degraded/broken/degraded | 1 bot wall | `TypeError: can't access property "TextEncoder", e(...) is null` in `k.twitchcdn.net/.../fp?x-kpsdk-v=j-1.2.1124` (Kasada fingerprint); "load budget exhausted with page fetches in flight"; 720 px |
| h20 amazon | broken (engine-blank, D=118.8) | 1 bot wall | content height 24 px; "Click the button below to continue shopping" interstitial (USABLE1.md round 3) |
| h22 etsy | broken 1/3, noref 2/3 | 1 bot wall | content 724 px, title "etsy.com" (challenge shell); no reference in 2/3 |
| h36 stackoverflow | broken 3/3 engine-blank | 1 bot wall | title "Just a moment...", 720 px, 1.3 s |
| h43 paypal | broken 1/3, noref 2/3 | 1 bot wall | title "paypal.com", 724 px, 1.7 s; no reference in 2/3 |
| h04 startpage | degraded D=9.3 ink 0.42 | 2 layout/paint | no console error; 5507 px; ink_ratio 0.42 |
| h17 login.live | degraded D=8.7 ink 0.16 | 2 layout/paint | no console error; 726 px; ink_ratio 0.16 (little ink vs Chrome) |
| h29 w3 html52 | degraded D=8.3 ink 2.74 | 2 layout/paint | no error; content 35901 px, PNG capped at 20000; ink_ratio 2.74 |
| h39 crates.io | degraded D=51.6 | 2 layout/paint | only `xml5ever stop_parsing for XML5 not implemented`; 2789 px |
| h44 usa.gov | degraded D=29.0 | 2 layout/paint | no error; 3737 px |
| h48 europa.eu | degraded D=54.0 | 2 layout/paint | only `DUPLICATE NETWORK REQUEST webtools.europa.eu/load.js?theme=eu` x3 (a shared-widget script fetched twice) |
| h19 proton | degraded D=35.3 ink 0.27 | 3 missing API | `TypeError: e.headers.set is not a function` in `slim-api.*.js` cache path (Response/Request headers not mutable Headers); 8 unhandled rejections; React error #418 |
| h45 irs | degraded D=30.3 | 2 layout/paint (reclassified by FL.H3.3.b; relList was real but not the cause) | FIXED: negative `margin-top` on a block `::after` (`#header::after{margin-top:-30px;height:50px}`) was dropped, header 220 px vs Chrome 190, page 30 px low; usable D=11.3 x3 (docs/sprint/fl/h33b/AB.md) |
| h15 dailymotion | degraded D=20.5 ink 0.15 | 3 missing API / fetch semantics | `[Apollo] Could not create client ... JSON.parse: unexpected character at line 1 column 1` x7 (fetch returned a non-JSON body to `json()`); 1450 px |
| h34 mastodon | degraded D=29.0 ink 0.15 | 3 missing API | unhandled rejection `no object store named bn` (IndexedDB `db.transaction` on an object store the page created in `onupgradeneeded`); 720 px; also fetch queue 110>40 |
| h07 bbc | broken 3/3 D=66.5 | 4 reference artifact | manuk page is complete, 5472 px (USABLE1.md: Chrome ref carries ad block / banner); manuk blocks ad hosts via content blocker |
| h21 ebay | broken 3/3 D=72-97 | 4 reference artifact | Chrome ref = "SORRY, something went wrong"; manuk 2527 px full home page |
| h24 target | broken 3/3 D=100.9 | 4 reference artifact | Chrome ref is an error/wall page (USABLE0.md); manuk 8720 px |
| h38 npmjs | broken 3/3 D=108 ink 22 | 4 reference artifact | Chrome ref a bot-wall page (USABLE0.md); manuk 2062 px |
| h12 youtube | degraded D=6.6 ink 8.93 | 5 budget caps | `settle wall budget spent — remaining dynamic scripts are not run ran=0`; page script threw `b is undefined` (.prototype); 1024 px |
| h35 github | degraded D=8.3 ink 0.43 | 5 budget caps | `on-demand module fetch hit its cap of 256` x47; `customElements.upgrade is not a function` x5; 14 unhandled `Loading chunk` rejections; 32.5 s, 1.4 GB |
| h37 gitlab | degraded D=37.9 ink 0.18 | 5 budget caps | `page queued more fetches than one round performs queued=84 performed=40`; `module graph pre-fetch hit the 512-module cap`; `geofeed is not defined` |
| h09 guardian | broken 3/3 D=99.7 | 6 dependency fails | 8 unhandled rejections `Failed to fetch` (ophan beacons blocked by the content blocker); content 23025 px (PNG capped 20000); 21.6 s, 880 MB |
| h31 x.com | degraded D=21.8 ink 11 | 6 dependency fails | `Input2SSO: Failed to load https://accounts.google.com/gsi/client`; 731 px |
| h46 nasa | degraded D=47.3 | 6 dependency fails | `jQuery is not defined`, `wp.i18n is undefined`, `event is not defined`; 1.0 GB, 14.6 s |
| h52 bestbuy | broken 3/3 (timeout) | 7 slow | today renders 11906 px in 47.7 s (round 3 hit the 60 s harness timeout); Apollo duplicate-fragment warnings only |
| h41 bankofamerica | degraded D=1.4 ink 0.30 | 7 slow/pathological | 82 repeated `setAttribute`->`write@dom_event.js` polyfill frames; `asm.js optimizer disabled`; unhandled `addEventListener of null`; 8.1 s |

## Reading

- Of 28, **10 are not engine-fixable** (6 bot walls + 4 reference artifacts). They are 36 % of the list and ~half of the
  *broken* verdicts; closing H1 (broken <= 5 %) therefore needs the measurement/classification honest first (FL.H3.1, .4),
  then the 18 engine-fixable sites, largest cluster = layout/paint with no console signal (6).
- Rubric note (frozen, not edited): engine-blank is checked before noref, so bot-wall pages count as broken.
- Not in this population: usable sites and sites with no reference in every run; the round-3 log lists them.

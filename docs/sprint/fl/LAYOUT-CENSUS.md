# FL.H3.2 — layout/paint-divergent sites with no script error: first divergence per site (2026-12-21)

chrome_ver=145.0.7632.116. Instrument: `scripts/fl-h32-shapedump.sh URL LOG` = `manuk-wpt fidelity --urls URL --shape-dump 15`
(release binary at HEAD; the scorer's own manuk-vs-Chrome box/computed-style diff, parent-relative, d = chrome - manuk).
Raw logs: `docs/sprint/fl/h32/*.log`. **Diagnosis, not a scored measurement** — one run per site on a live, drifting page; no SCOREBOARD row, no before/after claim.
Population = the mechanism-2 sites of `docs/sprint/fl/MECHANISMS.md` (h04 h17 h29 h39 h44 h48).

**Red control** (the dump can fail): a plain page (`control-ok.log`) gives `SHAPE MISSES: 0 of 4`; the same page with
`position:sticky; transform:translate(120px,35px) scale(1.5)` and a `shape-outside` float (`control-alt.log`) gives
`SHAPE MISSES: 1 of 6 ... y +45 ... body/div[2]` and shape 83.3%.

## First divergence per site

| site | instrument | first divergence (selector / property / resource) | evidence |
|---|---|---|---|
| h04 startpage | shape-dump | Header: after `header/div[2]/div[2]/nav/section[3]/ul/li[2]/a/span`, `main/section[1]/div/section/div/div` is already **dy=74** off (header/hero block height). Later, footer `nav/ul` is 84px tall in Chrome vs 52 in manuk with 2 `li` missing; `section[3]/div/div/div` 652 wide vs 634. Separately 12 `span 1x1` sr-only-style boxes are placed at x=1111/1063/999 in manuk vs x=24/40 in Chrome (absolute-positioned hidden text, static-position wrong). | `h04.log`: 36 missing (div×12 path×6 a×4 span×4 li×2), 361 misplaced, shape 87.8%, abs placement 21.5% (median dy=90); manuk load 12.2 s vs chromium 3.4 s ("OURS IS SLOW") |
| h17 login.live | shape-dump | Root login container `body/div[1]/.../div[2]/div[1]` is **440x386 at x=20 in manuk vs 1200x800 at x=0 in Chrome**, and the card inside it is 312x29 vs 352x251: the form subtree (form×2, input, button×2, iframe, div×23 = 31 elements) is never built. All 10 misses also disagree on `Segoe UI` advance (138 vs 151 on the probe string) — fallback-font metrics, not display. | `h17.log`: 25 of 56 Chrome paths exist in ours, shape 60.0%, display mismatches 0/10 |
| h29 w3 html52 | shape-dump | `body/h2[1]` (first heading after the ToC) is **y +48**: Chrome 450 vs manuk 402; the +48 carries to every later `h2`/`ol`. Cause class: `li` computed `display:list-item` in Chrome, laid out as `block` in manuk on 22 of 69 misses (e.g. `ol[2]/li[17]` DISPLAY c=list-item/m=block); inline `a`/`code` in the ToC are also 32px narrower / x shifted 27-31px. | `h29.log`: 0 missing, 4397 of 4466 misplaced absolute but shape 98.5% (the whole page is one +48/-26px stagger); content 35901 px |
| h39 crates.io | screenshots (dump blocked) | Two stages. (a) `manuk render` (no JS) gives a blank green `body` — 720 px, the SvelteKit app never hydrates, so the whole page is absent; (b) on the GUI path (`--gui-path`, what the corpus uses) the app renders (2789 px) and the first visible divergence is the `a.button` pills "Install Cargo"/"Getting Started" (no gradient background, no rounded-pill shape/border) and the search button (square, no yellow rounded cap); then the News list shows "The latest posts could not be loaded" (Chrome shows 3 posts: a cross-origin fetch fails in manuk) and the stat icons are rasterised blurry. | `fidelity` cannot score it: oracle `curl` gets HTTP 403/404 (crates.io blocks UA-less curl) -> `UNMEASURABLE [http-404]`; `h39-chrome.png` vs `h39-manuk-guipath.png` |
| h44 usa.gov | shape-dump | Header: `header/div[1]/.../button/span` laid out at **x=-12787** in manuk vs x=0 in Chrome (off-canvas/skip-link style `position:absolute; left:-Npx` applied to the wrong box), and `header/div[2]/div[2]/div[1]/div[1]` is **224x76 in manuk vs 229x0 in Chrome** (collapsed menu panel not collapsed). Those 76px (+ ~99px at `main/div/div/div[7]`, dy=81 first reported) shift all of `main` by +75. | `h44.log`: 1 missing (footer div), 279 misplaced, shape 87.7%, 6/37 misses also font advance, 0 display mismatches |
| h48 europa.eu | screenshots + page source (dump blocked) | **Navigation, not layout**: `europa.eu` -> 301 -> `/select-language?destination=/node/1`; the Drupal behavior in `js_Vaczydd2...js` (`browser_language=navigator.language ... window.location.replace(available_urls[lang])`) sends Chrome to `https://european-union.europa.eu/index_en` (English home: blue nav, hero image, cookie banner). manuk stays on the language-picker page (604 px, "EU official languages" grid). Also `webtools.europa.eu/load.js?theme=eu` is requested twice. | Chrome dump-dom canonical `.../index_en`; manuk title "Language selection \| European Union"; dump `UNMEASURABLE [probe-blocked]` on both URLs (`h48.log`, `h48-final.log`) |

## Grouped by cause

| cause | sites | notes |
|---|---|---|
| A. Wrong block offset from a height difference earlier in the page (header/hero/ToC) | h04 h29 h44 | h29: `list-item` laid out as `block` (known class: `docs/wiki/list-item-lays-out-as-a-block-and-must-not-report-as-one.md`); h44: collapsed menu panel keeps height 76 and an off-canvas button is at -12787; h04: header block +74 |
| B. Absolutely-positioned / hidden 1x1 or off-canvas boxes placed by the wrong static position | h04 (12 spans), h44 (button span) | same family, two sites |
| C. Page script does not complete its effect (JS-built DOM absent, or script-driven navigation not followed) | h17 (form subtree), h39 (no-JS path blank; News fetch), h48 (`location.replace` language redirect) | no console error in any; h48 is a clean, single, checkable cause |
| D. Paint of styled controls (gradient / radius / svg icon) | h39 | visible on GUI path only |
| E. Fallback-font advance mismatch (`Segoe UI`) | h17 (10/10 misses), h44 (6/37) | secondary |

## Follow-ups
Rows appended to `docs/sprint/GRAPH.tsv` (FL.H3.2.a h48 redirect, FL.H3.2.b h17 form subtree, FL.H3.2.c h44 collapsed panel / off-canvas).
Limits: h39 and h48 have no box-tree diff (oracle channel blocked) — their rows are from screenshots and page source; one run each.

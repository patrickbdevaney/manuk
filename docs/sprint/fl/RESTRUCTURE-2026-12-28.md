# Finish-line restructure, 2026-12-28 (observer)

Owner asked for every yellow/red finish-line bar to be attacked at once. Three read-only research passes produced the cause histograms and node lists below; GRAPH.tsv carries the resulting FL.* rows (DIAGONAL) and the PARKED churn. Loop change: scripts/sprint-next.py rules 5 (quiet-machine hold) and 6 (follow-up depth cap 6).


---

## Research: the fastest path to closing H1 and H2 (read-only, 2026-12-28)

Sources read on desktop:~/manuk: docs/research/FINISH-LINE.md, docs/sprint/GRAPH.tsv (parsed with python csv),
docs/sprint/USABLE1.md (rounds 2-3, USABLE.2, USABLE.2.b), docs/sprint/USABLE2b-scorecard.log (the newest full
100-site band, 2026-12-20), docs/sprint/fl/{MECHANISMS,BOTWALL,LAYOUT-CENSUS,H2-GAPS,H2V2}.md,
docs/sprint/fl/H2v2-results.tsv + bench/human-tasks/{run.py,tasks.tsv}, scripts/human-scorecard.py (frozen rubric),
shell/src/gui.rs (navigation plumbing), docs/sprint/loop.log, git log since 12-20. Nothing was built or run, and
nothing on the desktop was modified.

**Staleness warning.** The newest full-corpus H1 band is USABLE.2.b (12-20, 100 sites). About 1,100 commits have landed
since. Several FL.H3 fixes moved individual sites after that run: h100 cdc broken->usable, h34 mastodon ->usable,
h45 irs ->usable, plus twitch, dailymotion and login.live. The histogram below comes from the 12-20 log, with those
known later moves noted. FINISH-LINE.md still quotes the 52-site numbers; the corpus file has 100 sites.

---------------------------------------------------------------------------------------------------------------------

### 0. Headline findings

1. **H2 cannot be reached on the current suite.** Chrome, which is the ceiling, passes only **45/100** tasks
   (H2V2.md: per-run 43-46 %). Among Chrome's 55 failing tasks, 32 are "no element" (the generic locator.js finds nothing:
   ebay/amazon search, youtube video, reddit menu, nytimes/cnn links), 8 are bot walls and 14 are unlabelled. A bar of
   >= 90 % is impossible until the suite gives each task a target and a postcondition that Chrome actually passes.
   Manuk passes 21/100, which is 17 of Chrome's 45.
2. **The largest engine-owned H2 cause is concrete and visible in code.** In `shell/src/gui.rs`, script-initiated
   navigations (`follow_script_navigation`, i.e. `location.href=`/`assign`/`replace`) and `form.submit()/requestSubmit()`
   (`pump_form_submits`) are drained **only inside the load path** (`finish_load` L1546, `finish_load_prefetched`
   L1715/1719, `run_deferred_scripts_inner` L1985).
   - After a click (L830-845), pumps run for fetches, history ops and messages, but **not** for form submits or script
     navigations.
   - When the keydown handler calls `preventDefault()` (L5321-5324), the code calls `rerender()` and returns. **Nothing
     is pumped.** This is the usual shape of a JS search box: `onKeyDown` Enter → `preventDefault` → `form.submit()` or
     `location.href=`.
   - `pump_live_page` (L514) advances timers and drains nothing.
   - The window title changes only on a full load (L1516/1692/4319). It ignores `pushState` (handle_history_ops updates
     `self.url` only) and JS `document.title` writes.

   The H2 manuk oracle is history.json plus the window title (run.py L156-170). So both "link click did not navigate"
   (8 tasks) and "Enter does not submit" (6 tasks) fit this hypothesis: the navigation is either never taken, or taken
   but invisible until a slow full load finishes past the 15-20 s task window. This is a hypothesis with code evidence,
   not a measured cause, so the first node must start with fixtures.
3. **H1's broken <= 5 % is not reachable by engine work on the current corpus under the frozen rubric.** 6 of the 83
   scored sites are broken because of the reference or the origin: h09 guardian (consent modal in Chrome's PNG),
   h10 apnews (Chrome-side Cloudflare wall), h20 amazon (AWS WAF on both sides), h21 ebay (Chrome got an error page),
   h24 target and h38 npmjs (reference-side walls or errors). 6/83 = 7.2 % > 5 % before any engine defect is counted.
   Usable >= 80 % needs about 67 of 83 sites usable. Today about 29-30 are usable, so roughly **+37 sites** are needed.
   That is nearly every engine-addressable site in the corpus (section 1). Corpus or rubric hygiene is an owner
   decision and is needed for H1 to be closable at all.
4. **The USABLE.1.b chain is pure churn.** It has 99 rows (41 DONE, 38 BLOCKED, 11 TODO, 7 PARKED, 1 IN_PROGRESS),
   26 levels deep, and **289 of 1,117 commits since 12-20 (26 %)**. All of that work served one site:
   - h10 apnews is Chrome-side walled (BOTWALL.md: noref) and has been a live 403/Cloudflare page since
     USABLE.1.b.a.a.a.b.b.a.a.a.
   - It already moved broken -> degraded on 12-20.
   - The chain now micro-optimises a synthetic "apnews-shaped fixture": has_ms/recover_ms of a one-class toggle,
     a 10.15 ms -> 6 ms bar.
   - Every leaf is BLOCKED on three things: `loadavg<8` (the shared box runs at 9-23), orphaned foreign WIP in
     engine/css/src/{incr,stylo_engine}.rs plus layout/taffy_tree.rs, and "failed on every tier up to opus".
   - The loop keeps re-dispatching it and the agents keep exiting. loop.log at 13:59-14:13 today shows two more
     no-op attempts that each escalated to opus.
   - It breaks steering rule 2 (a per-site chain at depth >= 4 with no H1/H2 move must be PARKED).

---------------------------------------------------------------------------------------------------------------------

### 1. H1 failure-cause histogram (100-site corpus, USABLE.2.b 12-20, majority verdict of 3 runs)

Totals: 83 scored per run, 17 noref. Usable 34.9-36.1 %, degraded 42.2-45.8 %, broken 19.3-21.7 %.
Rubric: usable needs D<=25 **and** 0.5 <= ink_ratio <= 2.0 on the first 1280x720 viewport. Degraded is D<=60.

#### 1a. Grouped by mechanism (each site once)

| # | mechanism | owner | n | sites | evidence / status |
|---|---|---|---|---|---|
| A | **Chrome reference has no usable reference (noref)**: Chrome walled, or wrote no reference | outside | 17 | h07 bbc, h22 etsy, h29 w3 (no ref; manuk renders 35k px), h34 mastodon, h36 stackoverflow, h40 chase, h50 npr, h52 bestbuy, h63 soundcloud, h65 outlook, h68 zoho, h77 bing maps, h81 tripadvisor, h85 costco, h86 homedepot, h90 cnn, h93 baidu | Excluded from the denominator. If the bar is read as "of 100 sites", these cap usable at 83 %. |
| B | **Reference-side artifact / origin bot wall scored as broken** | outside | 6 | h09 guardian, h10 apnews, h20 amazon, h21 ebay (2/3), h24 target, h38 npmjs | Eyeballed in USABLE1.md, ARTIFACTS.md and BOTWALL.md. These keep broken >= 7.2 %. |
| C | **Ink-ratio-only fail, LOW ink** (D<=25 but manuk paints < 0.5x Chrome's ink: images, tiles or canvas missing) | engine | 11 | h04 startpage .44, h15 dailymotion .15, h17 login.live .16, h35 github .38, h41 BoA .29, h53 instagram .04, h74 google maps .01, h75 OSM .10, h76 apple maps .39, h82 google travel .48, h92 yandex .12 | Shape agrees. Something visual is absent: maps (3) = tiles/WebGL/canvas; others = hero images, thumbnails, lazy-loaded imgs. **Largest single engine-owned cohort that is one clause from usable.** |
| D | **Ink-ratio-only fail, HIGH ink** (manuk > 2x Chrome's ink) | likely reference-side; eyeball first | 6 | h12 youtube 8.4, h31 x.com 11.3, h43 paypal 2.9 (DataDome per BOTWALL), h80 yelp 2.4, h89 washpost 6.5, h95 perplexity 2.5 (+ h91 ecosia flaps, 17.6) | A huge ratio usually means Chrome's reference is a near-empty skeleton, a challenge or a consent page. Unverified. |
| E | **Shape divergence** (25 < D <= 60) | engine (mostly) | 19 | h02 bing 36, h14 twitch 38, h19 proton 38, h32 linkedin 29, h37 gitlab 38, h39 crates 52, h44 usa.gov 29, h45 irs 30 (**fixed → usable after 12-20**), h46 nasa 40, h48 europa 54, h56 tumblr 33, h59 hulu 36, h61 primevideo 57, h62 spotify 39, h66 yahoo mail 40, h71 office 26, h72 notion 44, h83 booking 53, h87 ikea 29 | Censused so far (52-site corpus): h39, h44, h48 (LAYOUT-CENSUS), h19 and h45 (FL.H3.3), h37 (cap regression FL.H3.5.a.b), h14 (settle CPU FL.H3.1.a.a). The rest (h02, h32, h46, h56, h59, h61, h62, h66, h71, h72, h83, h87) **have never been censused**. |
| F | **Engine broken: big D / inverted luminance** (D > 60, never censused) | engine (unverified) | 5 | h60 disneyplus D=224 ink 0.00, h69 fastmail D=158, h99 developer.chrome D=168, h84 aliexpress D=114 (Chrome lands on aliexpress.us?gatewayAdapt=glo2usa, a geo redirect), h97 pypi D=88 | D > 150 on a gray-diff grid means the luminance is roughly inverted: a dark page painted light or the reverse. Hypothesis: root/canvas background propagation, `color-scheme`/dark theme, or an un-followed redirect (h84). |
| G | **Engine-blank** (never censused) | engine or wall, unverified | 3 | h54 tiktok (1.9 s), h78 mapquest (9.8 s; Chrome reference retry also failed in FL.H1 base), h23 walmart (12.6 s; Chrome reference retry failed → probably PerimeterX wall = outside) | Run the BOTWALL checker first. |
| H | **Engine exit / timeout** | engine | 2 | h94 search.yahoo `engine:rc=1` at 0.3 s (2/3 runs), h88 nytimes `engine:timeout` 60 s (3/3) | Cheap, unambiguous engine-owned failures. |
| I | Fixed since 12-20 (should be usable in a fresh band) | engine | 3 | h100 cdc (broken→usable, a1ab90269), h34 (usable in A/B), h45 (usable in A/B) | |

Mechanism-level H1 arithmetic (83 scored):
* Outside our control: B = 6 broken, A = 17 noref, D = 6 probably reference-side. Total ≈ 23-29 sites.
* Engine-addressable non-usable: C 11 + E 19 + F 5 + G 2-3 + H 2 ≈ **39-40 sites**. +37 are needed for usable >= 80 %,
  so essentially all of them must convert. **Reaching the bar on this corpus is improbable without a corpus/rubric
  decision** (section 3, FL.H1.9).
* Broken <= 5 % (<= 4 broken) needs B moved out of "broken": reclassified as noref or replaced. No engine work does that.

#### 1b. What the old 52-site census (MECHANISMS.md) adds

Its 28 sites split into these mechanisms: 6 bot wall, 6 layout with no script error, 4 missing API, 4 reference
artifact, 3 caps, 3 dependency fetch fail, 2 slow. FL.H3.1-.5 executed all of them. The pattern across them is that
fixing the named API or script error rarely flips the scored class. In FL.H3.3, 4 API fixes produced 1 site move.
Sites stay degraded for a second, usually layout or ink, cause. That favours **cohort-level instruments** (ink census,
shape census) over one-site chains.

---------------------------------------------------------------------------------------------------------------------

### 2. H2 failure-cause histogram (H2 v2, 100 tasks x 3 runs x 2 arms; pass = >= 2/3)

| | Chrome pass | Chrome fail |
|---|---|---|
| **manuk pass** | 17 | 4 |
| **manuk fail** | **28** | 51 |

#### 2a. The 28 tasks where Chrome passes and manuk fails, by mechanism

| # | mechanism | owner | n | tasks | hypothesis / evidence |
|---|---|---|---|---|---|
| 1 | **Link click → no navigation observed** within 15 s | engine | 8 | t006 HN, t007 bbc (link 3), t035 github, t037 gitlab, t039 crates.io, t050 npr, t097 pypi (link 2/3), t099 developer.chrome | Hit-test was 1 of 9 (fixed in FL.H2.a). For the rest, the click lands on the `<a>` (probe) and the title does not change. Candidates in code, all in gui.rs: (a) SPA routers `preventDefault`+`pushState` (github Turbo, crates.io SvelteKit, gitlab, developer.chrome), which update `self.url` but never the window title; (b) a click handler doing `location.href=` that is not drained after a click; (c) the title is set only after the FULL load+settle, and github cold is 39 s, npr 28 s, gitlab 23 s, developer.chrome 16 s, all beyond the 15 s wait. |
| 2 | **Enter in search field → no navigation** | engine | 6 | t001 DDG, t002 bing, t074 google maps, t075 OSM, t078 mapquest, t085 costco | DDG and Bing use `<textarea>` with a JS keydown handler. If the handler calls `preventDefault()`, gui.rs L5321 returns **without pumping form submits / script navigations / fetches**. The maps sites submit via XHR+pushState, which never touches the title. |
| 3 | Locator found no control in manuk's render | engine (mixed) | 5 | t017 login.live, t023 walmart (engine-blank, likely wall), t040 chase, t068 zoho, t083 booking | The locator runs in `render --gui-path`, a separate process from the `browse` window that receives the click. t017's form now builds (FL.H3.2.b), so it may already pass. |
| 4 | Menu click → no visible change | engine | 3 | t055 pinterest, t056 tumblr, t057 discord | JS-toggled menus. Probably the same post-event drain gap (fetch/timer/animation after click), or transition-gated visibility. |
| 5 | First frame blank | engine | 3 | t045 irs, t046 nasa, t072 notion | The GUI paints only after the load completes (finish_load → rerender); cold 15/10/25 s exceeds the harness pre-wait. Progressive first paint is the fix. |
| 6 | Form: typing leaves no pixel change | engine/harness | 2 | t018 yahoo login, t066 yahoo mail | field_diff flips 0.036/0.000 between runs; FORM_MIN noise (FL.H2.b.b). |
| 7 | Video: no frame change | engine | 1 | t014 twitch | Stream player (HLS/MSE). Chrome also fails 9/10 video tasks. |

**Navigation plumbing (rows 1+2+5) = 17 of 28.** That is the one diagonal on the engine side. If every one of the
28 converted, manuk would reach 45/100. The ceiling is the other half of the problem.

#### 2b. Chrome's 55 failing tasks (the ceiling problem)

no element 32 · unlabelled 14 · bot wall 8 · 1 other. By kind: search 20, follow3 10, video 9, form 7, menu 6, read_scroll 3.
The "no element" cases are mostly **locator failures on pages that plainly have the control**: amazon/ebay/etsy/target/
bestbuy/yelp search, youtube/hulu/disney/prime video, reddit/linkedin/facebook/instagram menus, nytimes/washpost/cnn
links. Login-gated flows (icloud, outlook, fastmail, wellsfargo, paypal) cannot pass without accounts. Video tasks need
a site-specific play control. **H2 needs a v3 suite with per-task targets (selector or role+name, recorded once against
Chrome) and replacements for walled or login-only tasks, pre-registered before running.**

---------------------------------------------------------------------------------------------------------------------

### 3. Ranked new graph nodes (biggest diagonal sweep first)

| rank | id | title (<=150) | gate (measurable) | expected move | deps |
|---|---|---|---|---|---|
| 1 | **FL.H2.d** | Drain script navigations, form.submit/requestSubmit, fetches and history ops after every page event (click, key incl. prevented keydown, timer, fetch end) | Fixtures in bench/human-tasks/fixtures run through `browse` + run.py, each red on HEAD and green after: (a) onclick→`location.href`, (b) textarea keydown Enter→`preventDefault`+`form.submit()`, (c) `setTimeout`→`location.assign`, (d) fetch.then→`requestSubmit`. A `MANUK_NO_EVENT_NAV_DRAIN=1` mutant turns them red again. Rerun the 14 nav tasks (t001 t002 t006 t007 t035 t037 t039 t050 t074 t075 t078 t085 t097 t099), 3 runs both arms: >= 4 flip to pass | 4-10 H2 tasks | - |
| 2 | **FL.H2.e** | Window title and URL follow `document.title` writes and `pushState`, and are set at navigation commit, not after full load+settle | Fixture: SPA link (preventDefault+pushState+`document.title=`) changes the window title within 1 s. Fixture: a page with a 20 s blocking script shows its `<title>` within 2 s of the click. Mutant red. The H2 nav-task rerun adds >= 2 passes on top of FL.H2.d | 2-6 tasks (SPA follow3: github, crates, gitlab, developer.chrome) | FL.H2.d |
| 3 | **FL.H2.f** | H2 v3 suite: per-task pre-registered target (selector/role+name) and postcondition; replace walled or login-only tasks with public same-category flows | README "H2 v3" committed before any run. Chrome arm >= 95/100 tasks pass, 3 runs, chrome_ver=145.0.7632.116; the manuk arm is re-measured on the same suite; the v2 file is kept. Needs owner sign-off on the task replacements (FINISH-LINE: logged-out flows) | Makes the 90 % bar reachable (ceiling 45 → >= 95) | - |
| 4 | **FL.H1.2** | Fresh 100-site band at HEAD plus a one-mechanism-per-site census of every non-usable site (48 sites never censused) | scripts/human-scorecard.py --runs 3 (paired with a /bin/true red control) plus docs/sprint/fl/MECHANISMS-100.md with one row per non-usable site: mechanism, owner (engine/reference/origin), evidence path, eyeball PNG pair for D>60 and ink>2 sites | 0 directly; it retires the 8-day-stale band and names causes for ~25 sites | - |
| 5 | **FL.H1.3** | Low-ink cohort: first-viewport image/tile/canvas census Chrome vs manuk on 11 sites; fix the top missing-visual mechanism | A per-site table of painted image-like boxes in the first viewport (img, background-image, svg, canvas) Chrome vs manuk, naming the top cause (lazy data-src/IntersectionObserver, transformed map tiles, canvas/WebGL...). After the fix: >= 3 of h04 h15 h17 h35 h41 h53 h74 h75 h76 h82 h92 usable in 3/3 paired runs, 0/10 controls worse | 3-8 sites | FL.H1.2 (or run standalone on the listed 11) |
| 6 | **FL.H1.10** | Shape-dump census of the 12 never-censused D 25-60 sites; cluster first divergences by cause class and fix the largest class | LAYOUT-CENSUS-100.md with a first divergence per site (scripts/fl-h32-shapedump.sh). The fix's fixture goes red→green. >= 2 sites out of degraded in a paired 3-run A/B; controls not worse | 2-6 sites | FL.H1.2 |
| 7 | **FL.H1.6** | Broken with D>60 never censused: h60 disneyplus h69 fastmail h99 developer.chrome h84 aliexpress h97 pypi — name one mechanism each, fix the shared one | A PNG pair plus one mechanism per site. Hypothesis to test first: inverted luminance = root/canvas background or color-scheme propagation; h84 = un-followed geo redirect. >= 2 of 5 out of broken in 3/3 | 2-5 sites | - |
| 8 | **FL.H2.g** | GUI progressive first paint: paint the parsed document before blocking/deferred scripts finish on slow pages | Fixture with a 15 s script after `<body>` text: the first frame shows the text within 2 s in `browse`. t045 t046 t072 rerun: >= 2 of 3 flip. H3 cold-start median not worse | 2-3 tasks (+ helps slow follow3) | - |
| 9 | **FL.H1.9** | OWNER DECISION: pre-registered corpus rule — a site whose Chrome reference is walled/error/absent in >= 2 of 3 runs is replaced by the next same-category site | Rule committed before the rerun. Corpus v2 = 100 sites, each with a usable Chrome reference in 3/3 runs. Both corpora reported side by side; rubric thresholds untouched | Makes broken <= 5 % reachable (removes 6 broken + 17 noref) | owner |
| 10 | **FL.H1.5** | Engine-blank sites h54 tiktok, h78 mapquest, h23 walmart: wall check, then the first script error for the non-walled | scripts/fl-h31-botwall-check.py verdict per site. Each non-walled site paints >= 200 visible words in --gui-path, 3/3 | 1-2 sites | - |
| 11 | **FL.H1.4** | search.yahoo (h94) exits rc=1 in 0.3 s in 2 of 3 runs: name the exit and fix | 10 consecutive `manuk render https://search.yahoo.com/ --gui-path` runs exit 0. h94 is scored in 3/3 | 1 site + task t094 becomes possible | - |
| 12 | **FL.H1.7** | Corpus cold-start: re-root the generic apnews leftovers (skip re-applying applied sheets on --gui-path; coalesce restyles across timer ticks) with a corpus gate; nytimes h88 60 s timeout | Paired A/B over the 100 corpus: median cold start falls outside the band, no site's class worse; h88 renders < 45 s 3/3 | h88 + indirect H2/H3 | - |
| 13 | **FL.H2.h** | JS menu toggles leave no visible change after click (t055 pinterest, t056 tumblr, t057 discord) | Fixture: a click-toggled dropdown with a CSS transition becomes visible within 1 s in `browse` (red on HEAD if that is the gap). >= 2 of 3 tasks flip | 2-3 tasks | FL.H2.d |

Priority logic:
* Nodes 1-2 are the only engine changes that move more than 5 H2 tasks at once.
* Node 3 is what makes the H2 bar meaningful at all.
* Nodes 4-6 attack the two largest H1 cohorts, 11 low-ink and 19 shape sites.
* Node 9 is the only way broken <= 5 % becomes reachable, and it needs the owner.

---------------------------------------------------------------------------------------------------------------------

### 4. Rows to PARK as churn

**Park the whole open USABLE.1.b subtree: 38 BLOCKED + 11 TODO + 1 IN_PROGRESS = 50 rows.** That includes:
* USABLE.1.b, .b.a, .b.a.a, .b.a.a.a
* every open `USABLE.1.b.a.a.a.*` row: the has_ms/recover_ms/CandList/lazy-scroll-geometry retries and the
  `loadavg<8`-gated retry chain, including the IN_PROGRESS `…a.a.a.a.a.a.a`
* USABLE.1.b.b.a.b.a.a (memo A/B)

Reasons:
* The target site is Chrome-side walled (noref) and the live page is a 403.
* The remaining work measures a synthetic fixture, not H1.
* Gates depend on a quiet box that the owner's priority workloads never give.
* Foreign WIP blocks landing.
* 289 commits have produced no H1 move since 12-20.
* It breaks steering rule 2.

Three generic ideas are worth keeping. Re-root them under FL.H1.7 with a corpus gate:
* `…b.a.a.b` (skip re-applying already-applied stylesheets on --gui-path, 4.9 s)
* `…b.a.a.c` (coalesce restyles across timer ticks)
* lazy per-node scroll geometry (`…b.a.b.a.a.a.a.a`)

Separately, the owner should commit or discard the orphaned CandList WIP in engine/css/src/{incr,stylo_engine}.rs
(saved on wip branch `…a.a.a.a.a.a.a`). It also blocks other nodes.

Also park:
* **USABLE.2** (BLOCKED): its own text says the target is unreachable under the frozen rubric. Superseded by FL.H1.2/FL.H1.9.
* **USABLE.1.d.a** (bestbuy h52 42-44 s): h52 is noref (Chrome writes no reference), so the work cannot move H1.
  Its generic part belongs in FL.H1.7.
* **USABLE.0.a.b.b.a, .a.b, .a.b.a** (old twitch chain): duplicates FL.H3.1.a.a. Keep only FL.H3.1.a.a.
* **FL.H3.4.a.a** (ebay select text centring): h21 is a reference artifact and the fix moves no score.
* **FL.H2.b.a** (label the 44 unlabelled Chrome v2 failures): superseded by FL.H2.f (v3 suite). Labelling a suite
  being replaced is wasted.
* **USABLE.1.b.a.a.a.b.a.a.a.a** (capture the apnews solve-memo blank "when it recurs"): this is an unbounded wait.

Keep, at low priority:
* FL.H2.a.a and FL.H2.a.b: fold them into FL.H2.d/e as their measurement half.
* FL.H2.a.c (locator census): run it after FL.H2.d.
* FL.H2.b.c (Xvfb liveness, cheap).
* FL.H3.5.a.a + .a.b (gitlab cap/regression): merge into one row.
* FL.H3.1.a.a (twitch settle CPU).
* FL.H3.2.b.a, FL.H3.2.c.a, FL.H3.3.a.a, FL.H3.3.b.a, FL.H3.3.c.a: these are per-site depth 3-4. Re-rank them under
  FL.H1.10, and park any that reaches depth 4 without a scored move.

---------------------------------------------------------------------------------------------------------------------

### 5. Caveats

* The H1 per-site classes come from one 3-run band on 12-20. Live sites drift, and FL.H3 fixes landed after it.
* Classes A, B and D (reference-side) rest on prior eyeballing (USABLE1.md, ARTIFACTS.md, BOTWALL.md) or, for D,
  on inference from the ink ratio. D is unverified.
* The gui.rs navigation-drain gap is read from code: call sites of `follow_script_navigation` / `pump_form_submits`
  and the prevented-keydown early return. That it causes the 14 H2 nav failures is a hypothesis. FL.H2.d's fixtures
  test it before any fix.
* Sites G and F were never censused; their mechanism labels are hypotheses.

---

## Agent finish-line bars A2 / A3 / A5 / A6 / S1 — fastest path (research, read-only, 2026-12-28)

Sources read on desktop:~/manuk at f07b5ee17: docs/research/FINISH-LINE.md, docs/sprint/fl/LIGHTPANDA-GAP.md (§0-7.3),
fl0aa/AGENT-SCORECARD-N1.md, w7/AGENT-SCORECARD.md, w7/p2/ATTRIBUTION.md, fl/p1/fl_p1_6_a_a.md, fl/D1-2-HELPERS.md, fl/DEPS-live.tsv,
fl/p1-1b-b/README.md, fl/p1-2b/calls/*.tsv, fl/A5-SOAK.md, A5B-REPLAY.md, A5C-SOAK.md, fl/A6-TURNAROUND.md, fl/a6/a6-{runs,turns}.tsv
(re-analysed locally), A7-FAST-DRIVERS.md, s1bb/README.md, w7/LEAKAGE.md, w7/fuzz-results.tsv, .github/workflows/*, GRAPH.tsv FL.* rows,
mcp/src/server.rs (spare realm loop), engine/page/src/lib.rs fire_hover_events, bench/conc/{harness,a6}.py, gh run logs.
Nothing was built, run or modified on the desktop. Numbers marked "est." are my estimates, everything else is quoted from a file.

---------------------------------------------------------------------------------------------------------------------------

### A2 — time per agent action, p50 <= 2x Lightpanda

#### 0. The bar itself is ambiguous (owner call)
LIGHTPANDA-GAP pins the bar at 8.2 ms (2x the W7.A0 Lightpanda 4.1 ms). The FL.0.a.a re-band measured Lightpanda at **2.8 [2.4-3.5] ms**
on the same run, so "2x Lightpanda" read relative-to-same-run is **5.6 ms**. Pin one of them before more work is priced against it.

#### 1. Gap decomposed
Today: 14.8 [13.5-17.3] ms (FL.0.a.a, load1 13-19, binary already had the spare realm); 12.1-12.2 ms on a quieter host (FL.P1.2.b).
The p50 is an order statistic: the 14th of 27 calls per cell. One cell (p1-2b/calls/lazy-r1.tsv), sorted:

| rank | call | ms |
|---|---|---|
| 1-9 | snapshots (observe) | 0.7-1.9 |
| 10 | form click | 5.3 |
| 11 | walk nav (tiny script page) | 7.3 |
| 12 | form type | 9.2 |
| 13 | late nav | 9.6 |
| **14 (p50)** | **walk click 2 (navigates)** | **12.9** |
| 15-16 | iso nav, form nav (tiny script pages) | 15.6, 16.8 |
| 17 | walk click 1 | 18.2 |
| (heavy/rfc/w3c/mdn navs, heavy click, late click) | | 190-1118 |

To reach X ms at p50, 14 calls must be <= X; today 11 are <= 8.2. Mechanisms behind ranks 12-17:

| mechanism | size | evidence |
|---|---|---|
| **Spare realm not ready on back-to-back calls.** The scripted trace has zero think time; the spare is built only after 20 ms of idle (`SPARE_IDLE_MS`, mcp/src/server.rs). iso nav→nav→form nav run back-to-back, so tiny script navs pay the ~9 ms realm build | tiny script nav 9.6-16.8 ms vs **4.0-4.3 ms** with spare ready (FL.P1.1.b.b, 3 quiet passes) | calls/lazy-r1.tsv; p1-1b-b/README.md |
| Walk click (navigating click), ~9.5 ms isolated: `fire_hover_events` | **2.56 ms** (pointerover/enter + mouseover/enter per entered ancestor, each a JS dispatch; also builds a HashMap of every node's rect + a ReflowScope per call) | LIGHTPANDA-GAP §7.3; engine/page/src/lib.rs:13543 |
| — pointer pair (4 more JS dispatches) | 0.62 | §7.3 |
| — load_async of next page (spare adopted) | 2.33 | §7.2 |
| — two settles (act_click_settle + settle) | 0.59 + 0.64 | §7.1-7.2 |
| — loopback fetch + finish_loading | 0.48 + 0.21 | §7.2 |
| — page's own click handler | 0.27 | §7.3 |
| — ask_overhead (tool dispatch) | 0.14-1.2 | §7.1 |
| `type` call | 9.2 ms, **unattributed** (likely per-keystroke keydown/keypress/input/keyup JS dispatches, same shape as hover) | calls/lazy-r1.tsv |

#### 2. New nodes, ranked
| id | title | gate | expected effect | deps | quiet machine? |
|---|---|---|---|---|---|
| **FL.P1.8** | No-listener fast path: skip JS dispatch of hover/pointer/mouse/key events whose type has no listener on the target path, document, window or an on* attribute | fl_p1_2_b_a_a_a_attrib.py 3 15: act_click_event p50 3.5 -> <= 1.2 ms, bands disjoint vs off-switch; existing event-order/idlharness tests green; mutant (a mouseover listener on body) still dispatches and is counted | -2.5..-3.0 ms per click (walk click ~9.5 -> ~6.7); likely -2..-5 ms on `type` | — (precedent: CLICK_LISTENER_NODES registry exists in sm/dom_bindings.rs) | no: same-process paired A/B, relative |
| **FL.P1.9** | Attribute the 9.2 ms `type` call stage by stage (keystroke dispatch vs input/restyle vs settle), then cut the top stage | sum-check within 0.5 ms like fl_p1_2_b_a_gate.py; red when a stage is dropped | names the 3rd call needed below the bar | — | no |
| **FL.0.a.c** (owner decision first) | Pre-register a think-gap arm for the A2 mix: a fixed 50 ms untimed gap between calls for ALL arms incl. Lightpanda, reported next to the zero-gap mix | harness.py --think-ms 50; LP and engine interleaved in one run; both numbers published | with spare always ready, tiny navs ~4 ms → mix p50 est. ~5-6 ms. It is how a model-driven agent sees the engine (every real turn is >= 300 ms), but it changes the instrument, so the owner must accept it and the zero-gap row stays published | FL.P1.8 not required | no: arms interleaved, LP same run |
| FL.P1.10 | Fold the two act settles when the page has no pending fetch/timer/microtask | walk-click settle sum 1.2 -> <= 0.3 ms; late-trace (fetch+timer) stays 100% in the grid; mutant (fold with pending work) fails the late trace | -0.9 ms per act | — | no |
| FL.P1.11 | Hover path: build the per-node rect map lazily (only if a JS listener reads geometry) | act_click_event sub-stage drop >= 0.3 ms | -0.3..-0.8 ms | FL.P1.8 | no |

Projection (est.): FL.P1.8 + P1.9 + P1.10 put the walk clicks at ~6 ms and `type` at ~5 ms → zero-gap mix p50 ≈ 6.5-8 ms
(meets 8.2, not 5.6). With the think-gap arm, p50 est. 4.5-6 ms.

#### 3. Park as churn
- **FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a.a.a.a.a.a.a.a and every remaining FL.P1.4.a.a.b.\*** — a 20-deep chain chasing ~150 µs of a
  pooled keep-alive loopback fetch that the bench's HTTP/1.0 server does not even use. Its last real win (prewarm global skip) is landed.
- FL.P1.4, FL.P1.4.a — recorded nulls (nothing to fold after FL.P1.2). Close as DONE-null, do not retry.
- FL.P1.2 / FL.P1.2.a — their PSS half was met by FL.P1.2.a.a (lazy 17.17 -> 12.92 MB < 13.69). Mark DONE so the loop stops escalating them.

#### 4. Verdict
8.2 ms: **reachable** in ~3 nodes (P1.8, P1.9, P1.10), with no change to layout truth. 5.6 ms on the zero-gap trace: **not with
known levers**. It needs the think-gap definition, or a realm build that is interruptible or done off the session thread, which SpiderMonkey's thread-affine realms rule out.

---------------------------------------------------------------------------------------------------------------------------

### A3 — memory per agent at N=5 <= ~26 MB (2x Lightpanda 12.7)

#### 1. The "117 MB" is stale; the honest "today" is ~38-44 MB
117.4 is the W7.A0 cell from Nov 28. It was never re-banded (FL.0.a.a re-banded A2 only). What landed since, per agent at N=5:
drop-before-load 117 → 83 (W7.P2), computed-style dedup → 46/44 (W7.P2.a.a, −12.6 MB on /heavy), box Vec trim → 44.4, cold-code link
ordering −1.7..−1.9 (FL.P1.7.a), lazy BoxExt −2.3 (FL.P1.5). /heavy N=5 = **42.3 MB** with `cargo build --release -p manuk-mcp`
(fl_p1_6_a_a.md). **72.5 MB** if the binary is built `--bin`/workspace, which links Stylo through manuk-shell's feature unification. The shipped MCP artifact (mcp-artifact.yml) uses `-p` (MinimalCascade).
The scorecard peak is set when all 5 agents are on `/heavy` (1,500 rows, ~9,000 DOM nodes, 3,000 onclick buttons, 6,004 boxes). So A3 is in practice
"bytes to hold a 9,000-node page", not a floor. The tiny-page floor at N=5 is already **12.92 MB** (script-less, FL.P1.2.a.a)
and 13.75 (script page). That is Lightpanda's level.

#### 2. Breakdown of an agent at the /heavy N=5 peak (≈42 MB, -p build)
| holder | MB/agent | source |
|---|---|---|
| binary r-x + r-- (file-backed, PSS = shared/5) | 3.8 | FL.P1.7.a |
| SpiderMonkey private: prelude stencils 2.1, source strings 1.1, realm/atoms/shapes 0.5, JIT/IC 0.25, gc-heap ~1.8 (tiny) → ~3 on /heavy | ~6-7 | W7.P2.b livealloc; W7.P2.a.a |
| SM objects for 3,000 onclick handlers + reflectors | ~1-3 (est., inside the gc-heap/SM figures) | W7.P2.a.a |
| SM helper threads (8) | ~0.1 (stacks reserved, not touched) | D1-2-HELPERS.md (FL.D1.2: 15→8 threads moved PSS 0.07 MB) |
| tokio (livealloc 3.6 at /heavy; capping workers moved 0.0) | ≤3.6, not reducible by worker count | FL.P1.6 null |
| fonts (shared fontdb) | ~0.6 | W7.P2.b |
| layout boxes after trim + ext (96 B box, 448 B ext chunk for 3,000 bg/border boxes) | ~4.5-5 | FL.P1.5.a.a probe |
| DOM arena (resident part) + text | ~3-3.5 | W7.P2.a.a.a |
| computed styles after dedup | ~1 | W7.P2.a.a |
| MCP session snapshot map | 1.3 | W7.P2.a.a.a |
| **unattributed: transient load-time scratch + allocator retention** | **~8-12 (remainder)** | W7.P2.a.a.a: "the N=5 peak is set while a page is loading"; trim-after-load moved 0.1 MB |

Per node: (42 − 13 floor)/9,000 ≈ **3.2 KB/node**. Lightpanda ≈ (12.7 − ~5)/9,000 ≈ 0.9 KB/node. The bar needs ≈ 1.4 KB/node.
**SpiderMonkey is not the binding constraint.** Its private share is ~6-9 MB of the 26 MB budget. The gap is page-proportional data and
the transient peak while a page loads.

#### 3. Would a zygote, a shared process or a realm skip reach 26 MB?
- Zygote: measured −0.2..−1.4 MB (W7.P2.b; engine-fork 116.7 vs proc 117.4 at W7.A0). The binary is already file-shared between
  exec'd processes, and SM realms are thread-affine, so a plain zygote cannot share them. Not the lever.
- One process for several agents: shares the duplicated per-process init (stencils 2.1 + source strings 1.1 + fonts + tokio): est. −3..−5 MB per agent.
  It loses per-agent crash and site isolation, which conflicts with A5 and S1. Even with that saving the cell stays above 26.
- Skipping the realm on script-less pages: already landed (12.92 MB). /heavy has 3,000 onclick handlers, so a skip cannot apply to the page that sets the peak.
- **Isolation default-on (S1) costs +18.5 MB per agent tree** (156 → 174.5 MB median, s1bb/README.md). If agent contexts get broker+renderer,
  A3 at N=5 becomes ≈ 60 MB. **A3 and S1-for-agents conflict.** This needs an owner decision.
- Stylo in the agent (the human path's cascade, rule 5 "one engine"): 72 vs 42 MB. This is also an owner decision. It is still open (FL.P1.6.a.a.a).

#### 4. New nodes, ranked
| id | title | gate | expected | deps | quiet? |
|---|---|---|---|---|---|
| **FL.0.a.b** | Re-band A3 at HEAD: harness grid engine-proc-full N=5 x3 with the -p build, Lightpanda in the same run, and replace the stale 117.4 in FINISH-LINE | w7_a0_report.py rows; the check_mcp_bin guard proves a -p build | the scoreboard moves from 117 to ~38-44 | — | no (PSS is load-insensitive; needs >= 20 GB MemAvailable) |
| **FL.P1.12** | Peak-moment heap attribution on /heavy: a high-watermark allocation snapshot (livealloc peak mode or heaptrack) naming the holders at the PSS peak, not after load | holders sum within 10% of smaps Pss_Anon at the peak sample; red when one holder is hidden | names the ~8-12 MB remainder | — | no (deterministic counting) |
| **FL.P1.13** | Cut the transient load peak named by FL.P1.12 (e.g. free parse/cascade scratch before layout, build the snapshot/a11y output streaming) | /heavy N=5 PSS −3 MB, bands disjoint vs off-switch, a11y digest unchanged | −3..−8 MB (est.) | FL.P1.12 | no |
| FL.P1.14 | Lazy compile of inline event-handler attributes (compile on first dispatch or on a read of el.onclick) | /heavy N=5 −1 MB disjoint; event-order and idlharness on* tests green; mutant (eager) restores it | −1..−3 MB | — | no |
| FL.P1.15 | Allocator A/B behind a feature: mimalloc or jemalloc with fast decay vs glibc for manuk-mcp | /heavy N=5 PSS and tiny nav p50, 3 runs interleaved | 0..−5 MB (unknown; retention is suspected) | — | PSS no; p50 paired |
| FL.P1.16 | Split BoxExt (432 B, 448 B chunk) so a background-only or border-only box does not pay for the whole extension | /heavy box bytes −0.8 MB; layout tests identical | −0.8..−1.2 MB | — | no |
| FL.OWN.A3 | Owner decisions: (a) agent isolation design vs A3 (+18.5 MB), (b) Stylo in the agent (42 vs 72), (c) A3 measured on /heavy peak vs a page-size-normalised figure | decisions recorded | unblocks the bar's definition | — | — |

#### 5. Park as churn
FL.P1.5.a.a (0.15 MB of an A/B gate above its structural ceiling; the opus probe already said a human must decide),
FL.P1.6 / FL.P1.6.a / FL.D1.2 (recorded nulls: workers and helper threads do not move PSS; close them DONE-null instead of auto-BLOCKED),
FL.D1.3 (rmcp replacement: A3 effect ~0; keep only as an S1 supply-chain item), W7.P2.b.a.a.a (~0.14 MB), W7.P2.a (image ceiling measured 0),
W7.P2.a.a.a (superseded), FL.D1.1.a.d/.f/.e.a + FL.D1.1.b (ownjs preludes: J1 lane, not on A2/A3's shortest path), FL.A5.d.a (zygote per-session RSS, not an A3 lever).

#### 6. Verdict
With the known levers, A3 lands at **~30-36 MB** (agreeing with LIGHTPANDA-GAP §4). 26 MB is **reachable only if** FL.P1.12 finds ≥ 8 MB of
transient or retained memory at the peak. That is plausible (the trim-after-load null says the peak happens during load, not after it), but it is unproven.
It is **not blocked by SpiderMonkey**: SM is ~6-9 MB of the agent. If agents get broker+renderer isolation by default, or the agent
switches to the Stylo cascade, 26 MB is **unreachable** (+18.5 or +30 MB). Lightpanda reaches 12.7 because it never lays the page out. The finish line keeps layout truth, so the
honest comparison is per node, not per process.

---------------------------------------------------------------------------------------------------------------------------

### A5 — reliability (0 crashes/hangs met; replay 100% identical not met: 18 mismatches)

#### 1. The 18 mismatches
They are all flow **B04**, in every non-first cycle: 1,000 flows = 19 cycles of 54, so B04 passes in cycle 1 and fails in cycles 2-19 = 18.
The result is deterministic and identical in all three FL.A5.c runs (18/18/18). Cause: B04 ("login redirect returns to the page you wanted",
bench/agent-tasks/full-browser/flows.py:43) expects the login form at /private. On the shared profile an earlier flow's session cookie
persists, so /private is already signed in, the `User` field is absent, and the type step fails. With a fresh profile per cycle, FL.A5.b finds
**0 mismatches in 216** comparable outcomes, and the counterfactual attribution (FL.A5.b.a) is in place. This is a **non-idempotent flow, not
engine nondeterminism.** The browser keeping the session is correct behaviour.

#### 2. Nodes
| id | title | gate | expected | deps | quiet? |
|---|---|---|---|---|---|
| **FL.A5.e** | Make B04 idempotent: start it from a logged-out state (goto /logout, or clear only that origin's cookies through the storage tool) and keep the shared profile for all other flows | soak.py --flows 1000 x3 on one shared-profile process tree: replay 1000/1000 identical, 0 crashes, 0 hangs; mutant (drop the precondition) brings back 18 B04 mismatches; --selftest still red on --mutate-random | 18 → 0 mismatches; the A5 bar is met | — | no (~19 min per run, correctness only) |
| FL.A5.f (optional) | Pre-flight lint: run each flow twice back-to-back on one profile; any flow whose verdict changes is flagged non-idempotent before a soak | lint names B04 on today's flows.py and nothing else | prevents recurrence | — | no |

Park: FL.A5.d.a (per-session RSS is not an A5 bar). Close FL.A5.b.a as done.

#### 3. Verdict
**Met within one node.** The only open item is a test-fixture defect.

---------------------------------------------------------------------------------------------------------------------------

### A6 — end to end >= 3x Chrome-backed MCP with a fast model (today 1.96x)

#### 1. Where the time goes (re-analysis of fl/a6/a6-turns.tsv and a6-runs.tsv, Groq gpt-oss-120b, seq, non-infra runs)
| arm | model s/task | browser s/task | "harness" s/task | turns | tokens_in/turn (median) | tokens_out/turn | model s/turn (HTTP 200 turns) | browser s/call (median) |
|---|---|---|---|---|---|---|---|---|
| engine-proc-full | 3.67 | 0.10 | 1.34 | 6 | 1,910 | ~90 | 0.58 | 0.002 |
| chrome-mcp | 4.57 | 4.93 | 0.73 | 6 | 1,903 | ~100 | 0.73 | 0.16 (≈0.8 mean per turn) |
| pw-proc | 5.45 | 1.56 | 2.88 | 7 | 3,270 | ~73 | 0.66 | 0.011 |

**Finding: the "harness" time is entirely Groq 429 round trips, so the bench misattributes it.** `harness_s` is 0.000 on every turn that got HTTP 200,
in all three arms. On turns that hit 429s it is 0.23-0.29 s, because a6.py's `chat()` counts only the retry sleep as throttle, not the
rejected request's round trip. The engine arm hit 429 on 41 of 54 turns against 25 of 53 for chrome. The faster arm runs into the free-tier
8,000 TPM limit more often, so the instrument **penalises the faster browser**. Scored as model + browser per run, the existing rows give
**engine 3.89 vs chrome-mcp 9.79 s/task = 2.52x** (vs Playwright MCP 7.60 → 1.96x). This is an accounting correction, not a speedup.

Other facts:
- Observation size is the same on engine and chrome-mcp (same MCP surface). Turn 1 is ~1,660 tokens, mostly tool schemas.
- Prefill is 0.07-0.4 s per turn and decode of the tool call 0.1-0.3 s (A7 §104). Provider caching moves only prefill, so it **cannot decide e2e**.
  The FL.A7 cache A/B was inconclusive (48→67% cached, bands overlap).
- The algebra per turn: ratio ≈ (m + k·b_chrome)/(m + k·b_engine). Here m is model s/turn, k is tool calls per turn, b_chrome ≈ 0.82 s/call and b_engine ≈ 0.017.
  With k=1, **3x needs m ≤ ~0.39 s/turn**. Fewer turns do not change the ratio: Chrome's cost is per call, so cutting turns shortens both arms.
  Smaller observations barely change m. What moves the ratio is **a faster model** or **more tool calls per turn** (parallel tool calls or
  batched actions). With k=2 at today's Groq m ≈ 0.6 s, est. ratio ≈ 3.5x.
- Against Playwright MCP (b ≈ 0.2 s/call, 7 turns, 1.7x the tokens), 3x needs m ≤ ~0.15 s/turn. Say this openly: "3x Chrome-backed
  MCP" is met first against manuk's own Chrome backend (≈0.8-1 s per call, the W7.A0 p50 of 1,068 ms), and later or never against Playwright.
- The one rep at 48.5% browser share is the model's own `wait_for text='idle' timeout=15` on text that had already gone.

#### 2. Nodes
| id | title | gate | expected | deps | quiet? |
|---|---|---|---|---|---|
| **FL.A6.b** | a6.py accounting: bill a rejected 429/5xx request's round trip to throttle_s, move reuse_frac/LCP out of the turn clock, regenerate the A6/A7 tables from the existing raw rows | on the existing rows harness_s ≤ 0.05 s/turn; a stubbed 429 lands in throttle_s and not in harness_s (red control) | 1.96x → ~2.5x (honest re-score, no new runs) | — | no |
| **FL.A7.d (unblock)** | Cerebras gpt-oss-120b arm (a CEREBRAS key var is now in .env, name only), reasoning_effort default and low, 3 tasks x 3 reps x 3 arms | the existing node gate plus per-turn m reported | m est. 0.2-0.35 s/turn → **3.0-3.8x vs chrome-mcp**; ~2x vs pw-proc | FL.A6.b | no (model dominates; arms interleaved) |
| **FL.A6.c** | More work per turn: send `parallel_tool_calls` and tool text that allows several independent actions per turn (e.g. fill several fields, then click), identical on all arms | tool calls per turn ≥ 1.5 at equal pass (3x3x3); ratio reported | +0.5..+1.0x on the ratio at any model speed | FL.A6.b | no |
| FL.A6.d | wait_for returns early when the awaited text is absent and the page has no pending fetch, timer or navigation (reply "not present, page idle") | the late-rep3 replay drops from 15.1 s to < 0.5 s; a mutant with a pending timer still waits | removes the 48.5% browser-share tail | — | no |
| **FL.A6.a (rewrite)** | Haiku through the claude CLI on the Claude plan (owner: no API key), `--output-format stream-json`, per-turn split from event receipt times, tool time from the server-side act log | 3x3x3 rows labelled claude-cli-haiku | reporting arm only. Expect ~1.4x (SCOREBOARD with claude -p: 7.0 vs 10.0 s); cannot meet 3x | — | no |

#### 3. Park as churn
FL.A7.c and FL.A7.c.a (prefix-cache A/B on Groq: prefill cannot decide e2e, per A7's own finding), FL.A7.a (local MoE on the
3090, which belongs to Kimi first; Cerebras covers the fast-driver arm), FL.A7.b.a.a.a.a.a.a.a and its siblings (Groq gpt-oss-20b HTTP 400 retries,
a provider bug and not a bar).

#### 4. Verdict
**Reachable against chrome-mcp** with Cerebras-class latency (≤ ~0.39 s/turn) or ≥ 1.5 tool calls per turn, once FL.A6.b fixes the
accounting. The engine side is finished: 0.10 s of browser per task. **Against Playwright MCP, 3x needs ≤ ~0.15 s/turn models**,
which is not demonstrated anywhere. Haiku via the CLI cannot meet the bar and is a reporting arm.

---------------------------------------------------------------------------------------------------------------------------

### S1 — isolation on by default, 0 consent bypasses, 0 hidden-text leaks, fuzz green nightly, Linux/Windows/macOS release builds

#### 1. Status by item
| item | status | evidence |
|---|---|---|
| Isolation by default | **Not flipped, and stuck on the graph's wiring**: FL.S1.c (TODO) depends on FL.S1.b, which is BLOCKED/superseded. Its replacement FL.S1.b.b is DONE (suite 39-40/40 vs 39-40/40 in-process; human corpus 26-28 vs 18-22, live-web drift not credited). Cost: +18.5 MB per task tree, +0.2 s per task | GRAPH.tsv; s1bb/README.md |
| Sandbox platforms | Landlock + seccomp: **Linux only** (isolation/Cargo.toml) | — |
| Hidden-text leaks | 0 leaks on 45 canary techniques x 5 surfaces; 30 controls with 0 false-hides; 1 known open gap recorded and not asserted | w7/LEAKAGE.md |
| Fuzz nightly | **Green**: 10 targets x 3600 s on 2026-12-28, 0 crashes (cron 03:15) | w7/fuzz-results.tsv |
| Consent bypasses | **No counter on the scoreboard.** Consent events exist (W7.S1.a.a). I did not verify a bypass count | — |
| Linux release | static release green (CI run 52358019990) | gh |
| macOS arm64 | **static release (headless, --no-default-features) green** in run 52358019990. The default/GUI cross-platform leg was cancelled (unknown). release-path-legs last ran 2026-12-21 and failed | gh |
| Windows x86_64-msvc | **fails**: manuk-isolation (lib) uses `std::os::unix`, `CommandExt::pre_exec`, `ExitStatus::signal` (6 errors, E0433/E0599). The earlier manuk-agent CLOCK_PROCESS_CPUTIME_ID error is no longer in the log. Windows uses the dynamic CRT (VC++ redistributable) | gh run 52358019990 --log-failed |

#### 2. Nodes
| id | title | gate | expected | deps | quiet? |
|---|---|---|---|---|---|
| **FL.S1.c (rewire)** | Point deps at FL.S1.b.b; flip MANUK_ISOLATE on for GUI tabs on Linux; agents per the owner's A3 decision | node's own gate (isolate_requested() true with env unset, opt-out works, mutation red) | the S1 isolation item met on Linux | FL.S1.b.b, FL.OWN.A3(a) | no |
| **FL.S1.d** | Windows build: cfg(unix)-gate manuk-isolation's sandbox/spawn code; on non-Linux, isolation reports "unavailable" loudly and runs in-process | CI static-release windows leg green + smoke render; a unit test that isolate_requested() on Windows reports unavailable | the next error layer becomes visible (unknown depth) | — | no (CI) |
| FL.S1.e | Re-run release-path-legs (cargo auditable, SBOM) on both legs; make the macOS default (GUI) cross-platform leg finish | both legs' release-path step green; mutant red | Win/mac release artefacts proven | FL.S1.d | no |
| FL.S1.f | Renderer sandbox on macOS (Seatbelt profile) and Windows (AppContainer/restricted token + job object) so "isolation on" means the same on all three OSes | a renderer cannot open ~/ or a socket (escape tests per OS) | large: weeks, not nodes | FL.S1.d | no |
| FL.S1.g | Consent-bypass counter: a red-team fixture suite (password, card, upload, download, window.open exfil) counted on the scoreboard | count printed by finish-line.sh; a mutant gate-bypass shows 1 | makes "0 consent bypasses" a measured value | — | no |

Park: FL.S1.b (superseded, BLOCKED); FL.D1.3 counts as S1 supply-chain work only.

#### 3. Verdict
Linux S1: **reachable in 1-2 nodes** (rewire plus flip, and a consent counter). Windows and macOS release builds: macOS headless already builds;
Windows needs at least FL.S1.d and an unknown number of follow-up layers. **"Isolation on by default" on macOS and Windows with a real OS sandbox
is multi-week (FL.S1.f)**. Until then the honest wording is "Linux".

---------------------------------------------------------------------------------------------------------------------------

### Cross-cutting
- **Most of these nodes do not need a quiet machine.** Memory (PSS, livealloc), correctness (A5 soak, S1 CI) and model-dominated e2e (A6)
  are load-insensitive or measured inside the same run. Only the A2 timing A/Bs are sensitive, and they are already interleaved, paired
  and same-process. Rewrite any "PSI avg60 < 1" or "load < 8" precondition as a paired-ratio gate (steering rule 3). FL.P1.1.b.b shows the
  interleaved A/B was decisive (4.0-4.3 vs 12.4-12.8 ms).
- The loop is spending its attempts on 20-deep chains (FL.P1.4.a.a.b…, USABLE.1.b…) and on auto-BLOCKED nulls. Closing the nulls as DONE-null
  and parking the deep chains frees the picker for the ~12 nodes above.
- Owner decisions that gate bars: A2 bar pin (8.2 absolute vs 2x same-run LP = 5.6); the think-gap A2 arm; agent isolation vs A3;
  Stylo in the agent; A6 comparator (chrome-mcp vs Playwright MCP).

---

## Research: closing finish-line bars J1 / J2 / D1 (manuk), 2026-12-28

Read-only. Sources: `docs/research/FINISH-LINE.md` rows J1/J2/D1, `docs/sprint/GRAPH.tsv` (FL.J*, FL.D1*), `docs/sprint/fl/{OWN-JS,JS-POLICY,DEPS,D1-1-PRELUDE,D1-3-RMCP,D1-2-HELPERS}.md`,
`docs/sprint/w7/JS-SCORECARD.md`, `engine/ownjs/src/*`, `engine/js/src/{lib.rs,sm/hardening.rs}`, git log.
New measurement made for this report: a **lexical feature census of the test262 corpus** (rev 2e58f87d, the W7.T1.c corpus
at `~/wpt-full-705f393/third_party/test262`; 42,265 non-module files under built-ins+language, Temporal/intl402/_FIXTURE excluded).
Script: `/tmp/claude-1000/s/414213709442/scratchpad/census262b.py`, output `census262b.out` (and v1 `census262.out`). It is heuristic
(regexes over comment-stripped source + included harness files, merged with frontmatter `features:`) — an *unlock upper bound*,
not a pass prediction. No cargo/build/bench was run; `target/release/ownjs` does not exist on the desktop, so ownjs was not executed.

### 0. Corrections to the brief (state is further along than "not started" in two places)
- **J2 is mostly built.** FL.J2 DONE: `docs/sprint/fl/JS-POLICY.md` has a policy table with measured cost per SM tier (kernels,
  agent call ms, MB/realm, settle on 200 sites x3, rechecks FL.J2.c.a/.c.b), CVE history by tier (FL.J2.a.a: 308 JS-engine CVEs
  since 2020, 97 unlabelled) and the selector `tier_for()` in `engine/js/src/sm/hardening.rs`. FL.J2.a is marked BLOCKED in the
  graph but its children .a.a/.a.b/.a.a.a are DONE — stale status.
- **D1 census is DONE** (`docs/sprint/fl/DEPS.md`, 523 rows, check.py gate). Of the 3 candidates: FL.D1.3 (rmcp -> own MCP
  stdio) **landed** (f7f58270c; rmcp absent from Cargo.lock; -20 locked crates, chrono gone) but the graph row still says
  BLOCKED; FL.D1.2 landed an opt-in `MANUK_JS_HELPERS=1` (safety run D1.2.a: 40/40 vs 39/40) with the default not flipped;
  FL.D1.1 (SM -> ownjs for the agent realm) is the open one and it *is* the J1 path.
- FINISH-LINE.md's "today" column for J2 ("policy table not built") and D1 ("UNMEASURED: census not done") is stale.
- ownjs is no longer "no Promise/regex/new/try": new/prototypes/instanceof/in/delete/for-in/switch, try/catch/finally, Error
  ctors, accessors + defineProperty, Map/Set/WeakMap/Reflect/JSON/Symbol(shim) all landed 2026-12-20. test262 was last run
  **before** those (2026-12-18, 0/42272), so the current pass rate is unknown — the single most informative next step is a re-run.

### 1. Where ownjs is and what it is
- `engine/ownjs` (crate `manuk-ownjs`, lib `ownjs` + bin `ownjs <file.js>`), **7,877 lines / 294 KB**, no dependencies,
  `#![forbid(unsafe_code)]`. vm.rs 2,480 · compiler.rs 1,914 · builtins.rs 1,463 · parser.rs 585 · gc.rs 205 · lexer.rs 176,
  `prelude.js` 163 lines (JS-side shims), tests/semantics.rs 755 + closures.tsv.
- Architecture: **register bytecode VM** (flat append-only code vector, absolute pc, frames hold fid), NaN-boxed u64 values,
  hidden classes + per-site inline caches, dict mode past 128 props, precise stop-the-world mark-sweep over an index heap, rope
  strings, capture analysis + heap environments for closures. No JIT.
- Not wired into anything: no `impl JsEngine`/`JsRuntime` for ownjs; `JsEngine` has one impl (SpiderMonkey).
- **Language surface (from ast.rs/lexer.rs):** ES5 subset. Missing: comma operator, `void`, labels, regex literals, template
  literals, arrows, classes, destructuring, spread/rest, default params, computed keys, for-of, generators, async/await,
  `new.target`, `with`, `debugger`, octal/binary/separator/BigInt literals, `\x`/`\v`/legacy-octal/line-continuation string
  escapes (6 lexer **panics**), identifier `\u` escapes, `?.`/`??`/`**`. `let/const` parse but are **function-scoped, no TDZ**.
- **Semantic debt that will block test262 regardless of syntax:** strings are UTF-8-byte indexed (wrong for any non-ASCII
  `length`/`charCodeAt`); `Symbol` is a string (`typeof 'string'`); Map/Set iterate as arrays; WeakMap holds strongly;
  Array.prototype.map/filter/forEach etc. are JS shims without hole/ToObject/ToLength/descriptor semantics; relational compares
  skip ToPrimitive (FL.J1.c.a.a). These shims were built to make the *preludes* run, not to be conformant — a tension that
  must be resolved by a spec-shaped intrinsic layer before builtin-area test262 numbers can climb.

### 2. Gap per bar, decomposed

#### J1 — bar: >=5x Boa cold kernels; >= SM interpreter; beats SM and V8 on realm cold start and MB/realm; test262 >= 97% before GUI
| sub-bar | status | evidence |
|---|---|---|
| >=5x Boa on cold kernels | **MET** (subset engine) | FL.J1: 4/4; after FL.J1.c.a (125862f4c, with all prelude features in): fib27 med 14.5 ms vs Boa 135.5 (9.3x), prop1m 35.9 vs 265 (7.4x) |
| >= SM interpreter (`none`) | **MET 3/4, tie on string-build** | fib27 14.5 vs 82.3; prop 35.9 vs 178; asum 13.5 vs 39; strb 6.0 vs 6.5 (bands overlap) |
| beats SM+V8 realm cold start, MB/realm | **NOT MEASURABLE** | bare `Vm::new()` 0.03 ms / 0.05 MB vs SM 0.08 / 0.22 — explicitly *not a claim* (12 builtins, no DOM). The real number needs the 19 preludes + a host binding layer (SM's = `sm/dom_bindings.rs` 25.7k + `event_loop.rs` 10.2k lines); target from FL.D1.1: realm p50 <= 4.5 ms (half of SM's 9.0) |
| test262 >= 97% | **0.00% (stale, pre-feature)** | 0/42272, 6 panics (12-18). The harness (assert.js+sta.js, rev 2e58f87d) uses **no** syntax ownjs lacks now (census: empty set) — it very likely parses at HEAD |
| preludes 19/19 (FL.D1.1.a) | **3/19 ok** | doc_proto, reflect_table, inline_handlers. Blockers: **regex literal 9** (collections, attrs, reflect, mse, xpath, window, cssom, iframe, listener, and event_loop's `'#'` is `/^#…/`), host globals 5 (document/Element/Document — census has no host stubs), `new.target`+Date 1 (clock_skew) |

**Critical calibration of the 97% bar:** under the repo's own harness (W7.T1.c, rev 2e58f87d) **SpiderMonkey scores 97.78% of
executed (84.64% of defined) and V8 97.39% / 84.30%**. Boa 0.22 = 95.09%, Nova 1.0 = 89.33% (different rev 380d42b7 and harness).
So ">= 97%" means **SM/V8 parity on the executed denominator, and is impossible even for SM on the defined denominator.** The bar
does not name harness, rev or denominator; it should (W7.T1.c.a — re-run Boa/Nova on 2e58f87d — is still TODO).

**test262 unlock structure (census, 42,265 files):**
- 9,349 files (22.1%) use none of the flagged syntax/builtins = the **ES5-core ceiling**. Big ES5-free areas: built-ins/Array 2,420,
  language/expressions 2,384, Object 1,778, String 770, statements 605, Function 229, Number 204, language/literals 196, function-code 192, Math 157.
- Files per missing feature (source or its includes): class 10,199 · destructuring 8,099 · arrow 7,222 · generators 7,200 ·
  async 6,771 · let/const 6,153 · real Symbol (well-knowns) 5,678 · **comma operator 5,570** · private `#` 4,355 · static 4,352 ·
  spread/rest 3,097 · ArrayBuffer 3,005 · TypedArray 2,858 · for-of 2,537 · template 2,449 · Promise 2,296 · default params 2,268 ·
  regex literal 2,004 · `\u` escapes 1,776 · RegExp builtin 1,715 · computed keys 1,631 · BigInt 1,601 · Date 961 · eval 922 · label 813 · Proxy 551 · with 426 · void 300.
- **The comma operator is the cheapest big lever:** `propertyHelper.js` (included by 4,353 files, the #1 include) uses it in a
  `for(;;a,b)`; 1,422 files need *only* the comma operator.
- Greedy cumulative unlock ceiling: +comma 25.5% → +Date 26.9 → +labels 28.2 → +real Symbol 29.5 → +regex literal 30.9 →
  +RegExp 33.0 → +template 34.4 → +destructuring 35.7 → +let/const 37.4 → +for-of 39.3 → +generators 41.4 → +class 43.4 →
  +spread 45.5 → +default params 47.8 → +static 50.5 → +private 55.1 → +`\u` 58.1 → +arrow 60.9 → +async 71.2 → +Promise 74.4%.
  (Greedy is myopic: ES2015 syntax is a cluster — tests combine class+arrow+destructuring — so implementing the cluster jumps
  ~40→60%; async+Promise is the next ~15 pts; the last ~25 pts are RegExp (unicode props, v-flag), TypedArray/ArrayBuffer/
  DataView/Atomics, Proxy invariants, Iterator helpers, DisposableStack, BigInt, Date parsing, and spec-exact builtin edge cases.)
- These are ceilings: an unlocked file still has to pass. With prelude-style shims, built-in areas will score far below ceiling.

#### J2 — bar: a policy table with measured cost per choice, wired behind the JsEngine trait
| part | status |
|---|---|
| policy table, measured cost per SM tier | DONE (JS-POLICY.md) |
| CVE exposure by tier | DONE (308 CVEs, 97 unlabelled, bounds stated) |
| selector in code + test | DONE for SM tiers (`tier_for`, `JsTier::{SpiderMonkey(JitMode), NoScript}`) |
| "engine ... Boa, our own engine" arms | **GAP**: `JsTier` has no `OwnJs`/`Boa` variant; `JsEngine` has one impl; JS-POLICY says "not selectable today" |
| "wired behind the JsEngine trait" | **PARTIAL**: tier lives in `sm::hardening`, not in an engine-neutral selector that returns `Box<dyn JsEngine>` |
| Speedometer per tier | FL.J2.b DONE as "unscoreable" (1/58 steps) |
Smallest close: an `OwnJsEngine: JsEngine/JsRuntime` (eval only, no DOM) + `JsTier::OwnJs` + a selector moved to `engine/js/src/lib.rs`
returning the engine, with the ownjs row measured (kernels, bare realm, test262 %) and assigned to **no** default context until it
clears a bar (or to a narrow context such as "script-eval service / conformance runner"). That closes J2 honestly without
pretending ownjs is ready.

#### D1 — bar: every runtime dep ranked by agent-path time/memory, unsafe, CVE history; replaced only where it moves a row
| part | status |
|---|---|
| ranking (523 crates) with method + gate | DONE |
| CVE history for C/C++ (SpiderMonkey) | DONE elsewhere (JS-POLICY-CVE.tsv) but **not joined** into DEPS.tsv's mozjs row ("n/c") |
| per-crate resident memory / CPU share | NOT measured (most rows `n/m`; owned by FL.P1.7) |
| candidate 3 rmcp | DONE (landed; graph stale) |
| candidate 2 helper threads | opt-in landed; default unflipped (safety-gated) |
| candidate 1 SpiderMonkey | = J1/FL.D1.1 — the remaining D1 work *is* the ownjs agent-realm path |
D1 is closable as a *census* bar with a refresh node (re-run census after rmcp removal, join CVE counts, fix statuses); its only
replacement with a real row behind it (SM, 65% of tiny-navigate time) rides on J1 stage 1.

### 3. Proposed graph nodes (ordered so test262/prelude coverage climbs fastest)
Quiet = needs an idle machine (timed benchmarks, or full test262 where 10 s timeouts can flip under load). Feature nodes gate on
`cargo test -p manuk-ownjs` (node-verified expectations) + a test262 slice; that does not need quiet.

| # | id | title (<=150) | gate | expected effect | deps | quiet |
|---|---|---|---|---|---|---|
| 1 | FL.J1.b.c | ownjs: re-run test262 at HEAD on the W7.T1.c corpus (rev 2e58f87d, same as SM/V8) and publish pass %, executed/defined denominators, clusters | `t262.py --root ~/wpt-full-705f393/third_party/test262 --runs 3` byte-identical; pass/fail/panic/skip with both denominators in OWN-JS.md; first-blocker table; `--selfcheck` mutant detected | replaces the stale 0% (pre-new/try/accessors); confirms whether assert.js+sta.js now parse (census: they need nothing ownjs lacks); gives the baseline every later node diffs against | FL.J1.b | yes (or --jobs <=4 and 3 identical runs) |
| 2 | FL.J1.b.d | ownjs test262 ratchet: a stratified ~2,000-file slice runs in the tick; per-file PASS set may only grow; kernels checksum+5x-Boa smoke | `scripts/ownjs-ratchet` exits 1 if any previously-passing file fails or the 5x-Boa smoke fails; mutant (break `instanceof`) turns it red; stored pass list in docs/sprint/fl/j1/ | the loop's instrument for an agent-built engine: every feature node lands against a monotonic number; catches hot-path regressions (FL.J1.c.b's 2x fib regression went unseen) | .b.c | no |
| 3 | FL.J1.b.b | (exists, TODO) fix the 6 lexer panics on string line continuation | as written; extend: lexer/parser never panic on any test262 file (panic=0 in .b.c's run) | I6 crash class gone; trivially cheap | — | no |
| 4 | FL.J1.d.a | ownjs ES5 syntax completeness: comma operator, void, labelled break/continue, debugger, all string escapes (\x \v \b \f legacy octal, line continuation), 0o/0b literals, separators | node-verified cargo cases per construct; t262 slice: propertyHelper.js-including files reach their own code; pass count rises vs .b.c | unlocks propertyHelper.js (4,353 includes) + 1,422 comma-only + ~400 label-only + ~150 separator files; ceiling 22.1%→~28% | .b.c | no |
| 5 | FL.D1.1.a.d | (exists, TODO; raise to ring 0) regex literals + RegExp engine, backtracking with a step budget (no ReDoS hang), g/i/m/s/y/u, named groups, lookaround | as written + t262 built-ins/RegExp pass count reported; census regex blocker gone on 9 preludes | the #1 prelude blocker (9 of 16 remaining) + 2,004 regex-literal + 1,715 RegExp files; ceiling +~4 pts | .a.b | no |
| 6 | FL.J1.d.b | ownjs strings become UTF-16 code-unit sequences (length, charCodeAt, indexing, surrogates, \u{…}, identifier \u escapes), ropes kept | node-verified cases with non-ASCII/astral text; strb kernel band within 10% of HEAD; t262 built-ins/String pass count up | removes a silent wrong-answer class on every non-ASCII page; unlocks 1,776 `\u` files; must precede more String builtins | .b.c | kernel check: yes |
| 7 | FL.J1.d.c | ownjs spec-shaped intrinsics: replace prelude.js shims for Object/Function/Array/String/Number/Math/JSON/Error with natives that honour descriptors, length/name, holes, ToObject/ToLength/ToPrimitive | t262 pass counts per area (Object, Array, String, Number, Math, JSON, Function, Error) each up vs .b.c; prelude census stays >= its count; FL.J1.c.a.a folded in | ES5-free built-ins ≈5.6k files become actually passable (ceiling is useless while shims fail descriptor checks) | .d.b | no |
| 8 | FL.J1.d.d | ownjs real Symbol primitive + well-known symbols + iteration protocol: for-of, spread in calls/arrays, rest params, Array/String/Map/Set iterators | typeof Symbol()==='symbol'; node-verified iteration cases; t262 delta reported | 5,678 real-Symbol + 2,537 for-of + 3,097 spread files; Map/Set become spec iterables | .d.c | no |
| 9 | FL.J1.d.e | ownjs ES2015 syntax tier 1: block-scoped let/const with TDZ and per-iteration loop bindings, arrows (lexical this), template literals, default params, shorthand + computed keys | node-verified cases incl. closure-in-loop per-iteration capture and TDZ ReferenceError; closures.tsv still green; kernel smoke within band | ~6.2k let/const + 7.2k arrow + 2.4k template + 2.3k default + 1.6k computed files; the cluster that moves the overall ceiling most | .d.a | no |
| 10 | FL.J1.d.f | ownjs destructuring (binding + assignment, object rest, defaults, holes) in declarations, params, catch and for-in/of heads | node-verified cases; t262 language/{statements,expressions}/…/dstr-* pass count | 8,099 files (largest after class) | .d.d, .d.e | no |
| 11 | FL.J1.d.g | ownjs classes: constructors, methods, accessors, static, extends (incl. builtins), super, new.target, public/private fields and #methods | node-verified cases; census clock_skew passes its `new.target` line; t262 language/{statements,expressions}/class pass count | 10,199 + 4,355 private + 4,352 static files; `new.target` also unblocks a prelude (split out early if .D1.1 path wants it first) | .d.e, .d.f | no |
| 12 | FL.J1.d.h | ownjs generators (resumable register frames), then async/await + Promise + microtask job queue (supersedes the Promise half of FL.D1.1.a.f) | node-verified ordering cases (then/await/microtask interleave); t262 async tests complete (`asyncHelpers.js`); census Promise uses run | 7,200 generator + 6,771 async + 2,296 Promise files (~+15 pts ceiling); Promise is in 170 prelude sites | .d.d | no |
| 13 | FL.D1.1.c | ownjs host seam: `OwnJsEngine: JsEngine+JsRuntime` with native host-function registration, plus census host stubs (document/Element/Document ctors) so preludes are judged on the engine, not the missing DOM | census reports first errors that are engine errors only; `OwnJsEngine` passes a JsRuntime eval test; mutation: drop a stub → that prelude's row flips | unblocks honest 19/19 + the FL.D1.1.b realm-build measurement; first step of the engine-neutral binding layer | .D1.1.a.d | no |
| 14 | FL.J2.d | JS policy gets the ownjs arm: `JsTier::OwnJs` behind the JsEngine selector (moved out of sm::hardening), measured row (kernels, bare realm, test262 %), assigned to no untrusted context until it clears a bar | unit test: each ExecContext maps to its tier and engine; JS-POLICY.md row with 3-run bands; red: forcing OwnJs on AgentUntrusted fails the test | closes the J2 bar's "our own engine" + "behind the JsEngine trait" clauses | .D1.1.c | yes (for the bands) |
| 15 | FL.D1.4 | DEPS.md refresh: re-run census after rmcp removal, join SpiderMonkey CVE counts from JS-POLICY-CVE.tsv into mozjs row, fix stale FL.D1.3/FL.J2.a statuses and FINISH-LINE "today" cells for J2/D1 | check.py PASS on the new TSV; mozjs advisories column non-empty with source; grep shows no "UNMEASURED: census not done" | D1 census bar closed on current data; graph stops showing landed work as BLOCKED | — | no |
Later (after the above, each a node of its own): Date (961 files + clock_skew prelude), Proxy (exists: FL.D1.1.a.e.a; 551 files),
ArrayBuffer/TypedArray/DataView (~6k files), BigInt (1.6k), eval/Function ctor/with (~1.8k), Iterator helpers, RegExp unicode
property escapes / v-flag, then FL.D1.1.b realm-build vs SM.

Also an owner/doc node (no engine work): **pin the J1 test262 bar** to "rev 2e58f87d, harness X, % of executed (the denominator on
which SM = 97.78%)" and add the stage ladder below to FINISH-LINE.md.

### 4. Rows to park / close
- **FL.J1.c** (BLOCKED, warm-path speed): park. Speed sub-bars are met; perf work before conformance is waste and will be
  eroded by spec semantics. Keep perf protected by the ratchet (#2) instead.
- **FL.J1.a.a** (BLOCKED fib regression from closures): superseded by FL.J1.c.a (fib27 14.5 ms) — close as superseded.
- **FL.J1.c.a.a** (ToPrimitive in compares): fold into FL.J1.d.c.
- **FL.D1.1.b** (realm build vs SM): park until FL.D1.1.c + 19/19 preludes.
- **FL.D1.1.a.f** (Promise + census 19/19): re-scope to "census 19/19" only; Promise moves into FL.J1.d.h.
- **FL.D1.2** (BLOCKED): close DONE-with-band (opt-in landed, default flip safety-gated by D1.2.a) or park the default flip.
- **FL.D1.3** (BLOCKED in graph, landed f7f58270c): mark DONE.
- **FL.J2.a** (BLOCKED, children DONE): mark DONE.
- **FL.J1.b.a** (TODO harness): fold into FL.J1.b.c (the census says the harness needs nothing missing; measure before building).
- **Own-engine JIT**: explicitly parked (JS-POLICY: ceiling 3.5x, only pays for the local row; not before the interpreter passes test262).
- **W7.T1.c.a** (Boa/Nova re-run on 2e58f87d): keep, low priority; needed only to compare stage bars against Boa/Nova on one corpus.

### 5. Reachability verdict (frank)
- **J2: reachable in ~1–2 nodes** (FL.D1.1.c + FL.J2.d). The measured table exists; only the ownjs/Boa arm and the
  engine-neutral selector are missing.
- **D1: reachable now as a census bar** (FL.D1.4, docs + a re-run). Its one row-moving replacement (SpiderMonkey) is J1.
- **J1 speed sub-bars: met today** on a subset engine (9.3x Boa fib, 5.7x SM-interp fib); they will erode as UTF-16, TDZ,
  descriptors and Proxy hooks land — hence the ratchet.
- **J1 realm cold start / MB: weeks, not months**, if scoped to the agent realm: regex + host seam + preludes 19/19 +
  realm measurement. Bare-engine numbers already beat SM by ~3–4x; whether that survives 18k prelude lines is the open question.
- **J1 test262 >= 97%: not soon, and should not gate anything near-term.** 97% of executed is SM/V8 parity (SM 97.78, V8
  97.39 under this repo's harness); Boa took years with many contributors to reach 95.09, Nova sits at 89.33. ownjs is a
  7.9k-line ES5 subset with prelude shims; the ES5-core ceiling is 22% of files, the ES2015 syntax cluster brings the ceiling to
  ~60%, async/Promise to ~75%; the last 20+ points are long-tail builtins and spec edge cases, realistically 10^5 lines of engine.
  An agent loop with a per-file monotonic test262 ratchet is the right machine for exactly this (the corpus is an executable
  spec), so the owner's vision is credible — but as a multi-month program, not a sprint row.
- **Recommendation: split J1 into stages**, each with its own bar on one pinned corpus/harness/denominator:
  - **J1.0 spike** — DONE (kernels).
  - **J1.1 agent-realm engine** — 19/19 preludes, realm p50 <= 4.5 ms and MB/realm < SM with identical window.* surface,
    0 panics on test262, ES5-core test262 slice >= ~90% of the 9.3k ES5-only files. Ships nowhere by default; J2 row exists.
  - **J1.2 ES2015 language** — overall test262 >= 50%; kernels still >= 5x Boa.
  - **J1.3 Nova parity** — >= 89%; candidate for a narrow headless context (reader with script / script-eval service).
  - **J1.4 Boa parity** — >= 95% (the pre-registered reader bar).
  - **J1.5 ship** — >= 97% of executed (SM parity) before the GUI, as the owner set.

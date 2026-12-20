# USABLE.1 — round 2 re-measure of the human corpus (2026-12-15)

Command: `scripts/human-scorecard.py --runs 3` (frozen rubric untouched), 52 sites, release `manuk render --gui-path`
built at HEAD 328b284a2 (contains USABLE.0.a 36187320e), chrome_ver=145.0.7632.116. Raw log: `USABLE1-scorecard.log`.

| | USABLE.0 (before) | USABLE.1 (now) |
|---|---|---|
| usable % | 42.2-46.5 | 43.5-46.7 |
| degraded % | 27.9-30.2 | 30.4-33.3 |
| broken % | 23.3-28.9 | 22.2-26.1 |

Target (broken <= 10 %): NOT met.

Moved: h15 dailymotion broken -> degraded in 3/3 runs (D=20.5; was engine-blank), the USABLE.0.a effect (closes USABLE.0.a.a).
Broken in 3/3 runs: h07 bbc, h09 guardian, h10 apnews (60 s timeout), h14 twitch (engine-blank), h18 yahoo (engine-blank 2/3,
timeout 1/3), h22 etsy (engine-blank), h24 target, h25 wikipedia, h36 stackoverflow (engine-blank), h38 npmjs. h20 amazon and h43 paypal 1/3.

Eyeballed against the PNGs: h07 bbc and h25 wikipedia render fully readable pages; the rubric scores them broken
because Chrome's reference carries an ad block / donation banner (D=69, 77). Same class as h24 target and h38 npmjs
(USABLE0.md). So of the 10 consistently broken sites at least 4 are rubric artifacts (manuk readable). Not eyeballed this round: h09, h22.

## Attempted: h18 yahoo (largest real cause, SPA renders nothing)
The 5 s React task preempted at `set@mutation.js:194 -> get@collections.js:266` on every run, which suggested the
`slice.call(childNodes)` snapshot (O(n^2) on a live proxy). That quadratic is real and is fixed on branch `wip/USABLE.1`, NOT landed on main because it moves no page (`snapKids`, gate
`engine/page/tests/g_mutation_snapshot_linear.rs`: red = 5.6 s + page left at 'start'; green = 1.1 s), but the yahoo page
does NOT change: after the fix the preempt stack lands in a different frame (`o@inline#16:1:45187`) and the page is still
1x1 px in 3/3 runs. The timeout sample is wherever the 5 s expires; yahoo's task is long in general. Microbenchmarks
(textContent set 5 us, childNodes get 0.3 us, appendChild 2.3 us) show no single slow primitive.
No page moved broken -> usable this node. twitch h14: the kpsdk fingerprint script (VM-obfuscated, runs in an iframe) reads
`.TextEncoder` of a null `e()`; not decoded without more tooling.

## Round 3 re-measure and close (2026-12-17)
Command: `MANUK_CHROME_PIN=145.0.7632.116 scripts/human-scorecard.py --runs 3 --ref-retry --manuk <bin>`, release `manuk`
built from a clean worktree at shared-tree HEAD 3460596e9, whose non-docs tree equals origin 0592e0380 (includes 4050cfb66
USABLE.1.a.a, dbe7ff35a, 059cd058d; NOT the later 5e415ca8f, 317047b2d, a3ef60366, 52394098a), fresh Chrome references, chrome_ver=145.0.7632.116, memory PSI some avg300 <= 9 throughout. Raw log: `USABLE1-round3-scorecard.log`.
SCOREBOARD rows 2026-12-17T14:55:00 (task human-corpus runs 1-3, task h18 runs 1-3).

| | USABLE.0 | USABLE.1 round 2 | USABLE.1 round 3 (now) |
|---|---|---|---|
| usable % | 42.2-46.5 | 43.5-46.7 | 41.7-43.5 |
| degraded % | 27.9-30.2 | 30.4-33.3 | 34.8-37.0 |
| broken % | 23.3-28.9 | 22.2-26.1 | 19.6-22.9 |

Broken <= 10 %: NOT met. Gate met through its second clause: the named cause (h18 login.yahoo.com, SPA renders nothing)
moved broken (engine-blank 2/3, timeout 1/3) -> usable 3/3 (D=6.1, cold 3.5-5.7 s). Red: the same scorecard on h18 alone
with `--manuk /bin/true` -> broken 3/3 (engine:rc=0).

Other movements (round 2 -> 3): h14 twitch engine-blank 3/3 -> degraded 2/3 + broken(D=64.7) 1/3; h25 wikipedia broken -> usable 3/3
(reference no longer carries the donation banner). Newly broken: h21 ebay (D=72-97) — eyeballed, a rubric artifact: Chrome's
reference got ebay's "SORRY, something went wrong" page while manuk rendered the full home page; h20 amazon (engine-blank 1, D=118.8 x2)
— amazon served manuk its "Click the button below to continue shopping" bot interstitial (page rendered correctly, server-side
gate); h52 bestbuy engine:timeout 3/3 (60 s; no Chrome reference either). Still broken 3/3: h07 bbc, h24 target, h38 npmjs
(reference-side artifacts per USABLE0/round 2), h09 guardian (D=99.7, not eyeballed), h10 apnews (timeout, USABLE.1.b chain), h36 stackoverflow (engine-blank).
Unlanded: the O(n^2) childNodes snapshot fix remains on branch wip/USABLE.1 (moves no page) -> USABLE.1.c.

## USABLE.2 (2026-12-19): h09 guardian eyeballed — reference-side artifact, no page moved
Command: `MANUK_CHROME_PIN=145.0.7632.116 scripts/human-scorecard.py --runs 1 --ref-retry --corpus <h09 only>`, release `manuk`
(target/release, Dec 18 build), chrome_ver=145.0.7632.116, PSI memory avg300 0.05, load 1.9. Result h09: broken, D=99.7 (identical to round 3's 3/3).
Eyeballed engine vs reference PNG: Chrome's reference is covered by a grey "Legal Terms and Privacy" consent modal overlay plus a grey
ad slot (whole frame dimmed); manuk paints the real header, carousel and nav un-dimmed. So D=99.7 is a rubric artifact of the same class as
h07/h21/h24/h38 and cannot move to usable by any engine fix (and the rubric must not be tuned). Not claimed as improvement.
Separate REAL manuk defect seen in the same PNG: below the nav the main content is pushed to the right edge (x>=1170, "Twenty-" clipped,
"News" heading overlapping a card) with ~250 px of blank space at left, and the carousel "next" arrow sits at (132,208) instead of the row's
right edge. Does not affect the score; tracked as USABLE.2.a. Remaining real broken causes: h10 apnews and h52 bestbuy (own BLOCKED/TODO chains),
h20 amazon (server-side bot interstitial), h14 twitch (flapping degraded/broken). No broken% change measured this node.

## USABLE.2 re-dispatch (2026-12-20): re-score of the 8 non-artifact broken sites at HEAD — none usable, target unreachable
Command: `scripts/human-scorecard.py --runs 3 --ref-retry --corpus docs/sprint/USABLE2-corpus.tsv --manuk target/release/manuk`
(MANUK_CHROME_PIN=145.0.7632.116), release `manuk` rebuilt at shared-tree HEAD c8ae1df9e (contains USABLE.1.c, 1.d, 1.e, 2.a),
fresh Chrome references, PSI memory avg300 <= 4 at start. Raw log: `USABLE2-scorecard.log`. SCOREBOARD rows 2026-12-20T15:40:00 (task human-corpus-broken8).

| site | round 3 (12-17) | now (3 runs) |
|---|---|---|
| h09 guardian | broken 3/3 D=99.7 | broken 3/3 D=98.0 (reference-side consent modal, see above) |
| h10 apnews | broken 3/3 (60 s timeout) | **degraded 3/3** D=56.6, cold 47.9-52.6 s, rss 3.7-3.9 GB |
| h14 twitch | degraded 2/3, broken 1/3 | **degraded 3/3** D=37.4 |
| h20 amazon | broken 3/3 | broken 3/3 (engine-blank 1, D=106.9 x2: bot interstitial) |
| h22 etsy | broken 1/3, noref 2/3 | noref 3/3 |
| h36 stackoverflow | broken 3/3 engine-blank | noref 3/3 (Cloudflare challenge painted, USABLE.1.e) |
| h43 paypal | broken 1/3, noref 2/3 | broken 1/3 (engine-blank), noref 2/3 |
| h52 bestbuy | broken 3/3 (60 s timeout) | noref 3/3 (renders, cold 44.5-45.7 s; Chrome writes no reference) |

Gate: NOT met. No named cause moved broken -> usable. Broken <= 10 % is out of reach for engine work under the frozen rubric:
the 5 eyeballed reference-side artifacts (h07 h09 h21 h24 h38) plus the amazon bot interstitial (h20) are 6 broken sites,
and at most 48 sites are scored per run, so broken >= 12.5 % until those references change (no full-corpus re-measure was taken this
invocation; that is a projection from round 3, not a band). The engine-fixable broken causes left in round 3 (apnews timeout, bestbuy timeout,
stackoverflow blank) are no longer broken. Next H1 moves are in degraded (FL.H3.2/.3/.5) and in classification (FL.H3.1/.4).

## USABLE.2.b (2026-12-20): full-corpus band at HEAD, 100 sites
Command: `MANUK_CHROME_PIN=145.0.7632.116 scripts/human-scorecard.py --runs 3 --ref-retry --manuk target/release/manuk --out target/human-scorecard-USABLE2b`
(default corpus docs/sprint/w7/human-corpus.tsv, sha256 3cfd5cec…). Release `manuk` at 91f8bb1e2; no engine/crates commit after the 15:05 build.
Raw log: `USABLE2b-scorecard.log`. SCOREBOARD rows 2026-12-20T17:18:33 (task human-corpus runs 1-3). PSI memory avg300 0.12 at start.
Note: the corpus file has 100 sites (h01-h100, FL.H1 on 12-18), not the 52 quoted in older notes; the 12-17 band above was on the earlier corpus.

| run | usable % | degraded % | broken % | scored / noref |
|---|---|---|---|---|
| 1 | 36.1 | 44.6 | 19.3 | 83 / 17 |
| 2 | 34.9 | 45.8 | 19.3 | 83 / 17 |
| 3 | 36.1 | 42.2 | 21.7 | 83 / 17 |

Band: usable **34.9-36.1 %**, degraded **42.2-45.8 %**, broken **19.3-21.7 %**. Broken <= 10 %: NOT met (USABLE.2 target unchanged).
Reference retries: 17 attempted in total (one per missing reference), 2 recovered (h13, h78); the rest have no Chrome reference and are noref in all 3 runs.
Category usable % (min-max): banking-login 33, dev 33, docs-wiki 67-78, gov 17, mail-login 50, maps 12, news 43, search 33-44, shopping 0-17, social 44, video 22.
Metrics (median site, min-max over runs): scroll frame p95 1.77-2.13 ms; cold start 6.2-7.0 s; 240.5-241.9 MB per tab.

Red control (same command, `--manuk /bin/true`, out target/human-scorecard-USABLE2b-red, reference PNGs reused): all 300 site-runs
broken (engine:rc=0), overall broken 100.0 %. Log `USABLE2b-red-bin-true.log`; SCOREBOARD row task human-corpus-red-bin-true.

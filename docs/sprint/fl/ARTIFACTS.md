# FL.H3.4 — reference-artifact sites (chrome_ver=145.0.7632.116)

Four corpus sites have a Chrome reference that is an error, ad, or bot page, while manuk renders the real
site readably: h07 bbc, h21 ebay, h24 target, h38 npmjs. The scored rubric and thresholds are unchanged
(`scripts/human-scorecard.py`, `docs/sprint/w7/HUMAN-SCORECARD.md`). This file adds a labelled eyeball record
for each pair and reports the H1 numbers both with and without these four sites. The "with" numbers stay the
official H1 result; the "without" numbers are informational.

## Eyeball record (4 PNG pairs, 1280x720, `--window-size=1280,720` for Chrome, `manuk render --gui-path` for manuk)

Files: `docs/sprint/fl/artifacts/<id>.chrome.png`, `<id>.manuk.png`, plus `<id>.chrome.log` and `<id>.manuk.log`.
Each pair was viewed before the verdict was written.

| id | site | Chrome reference shows | manuk shows | verdict | engine list? |
|---|---|---|---|---|---|
| h07 | bbc.com/news | Real BBC news page, but a "BBC subscribers get unlimited access" banner covers the lead headline and an advert fills the top | Real headlines ("Four Seasons frontman Frankie Valli dies aged 92", "Vance calls out hecklers..."); news images are grey placeholders, no ad | **Reference artifact**: the Chrome frame is covered by an ad and a subscribe overlay. manuk is readable; the D=66.5 gap is mostly the ad and images, not a broken page. | no |
| h21 | ebay.com | "SORRY — Something went wrong on our end" error page with a stock image | Real eBay home (hero, eBay Live tiles). Header text overlaps in places: "Skip to main content" over "Hi! Sign in", "Shop by category" over the logo, "All Categories" over the search box | **Reference artifact**: the Chrome reference is an error page. manuk is readable, but the header overlap is a real layout defect; it is recorded as follow-up FL.H3.4.a. | no (readable) |
| h24 | target.com | "Quick verification — Press & hold to confirm you're a human" bot wall | Real Target home (Gifts hero, Account menu open in the header) | **Reference artifact**: the Chrome reference is a bot challenge. manuk is readable. | no |
| h38 | npmjs.com | Cloudflare "Performing security verification / Verifying..." interstitial | Real npm home ("Build amazing things", Search, Sign Up/Sign In) | **Reference artifact**: the Chrome reference is a Cloudflare challenge. manuk is readable. | no |

No site in this set has a manuk render that is unreadable, so none moves to an engine list. Under the
FL.H3.1 rule ("if Chrome gets the challenge, the site is noref"), h24 and h38 would be noref, and h21 is
arguably noref because the Chrome reference is an error page. FL.H3.1 is DONE and the rubric is frozen, so
this node does not reclassify them. That is an owner decision; see "Open decision" below.

## H1 from the round-3 log (`docs/sprint/USABLE1-round3-scorecard.log`, 52-site corpus, 3 runs)

Denominator = scored sites (noref excluded), matching the log's own summary lines. The "all" rows reproduce the
log's overall bands (usable 41.7–43.5, broken 19.6–22.9).

| set | run | scored | usable | degraded | broken | noref | usable% | broken% |
|---|---|---|---|---|---|---|---|---|
| all 52 (official) | r1 | 48 | 20 | 17 | 11 | 4 | 41.7 | 22.9 |
| all 52 (official) | r2 | 46 | 20 | 16 | 10 | 6 | 43.5 | 21.7 |
| all 52 (official) | r3 | 46 | 20 | 17 | 9 | 6 | 43.5 | 19.6 |
| without h07 h21 h24 h38 | r1 | 44 | 20 | 17 | 7 | 4 | 45.5 | 15.9 |
| without h07 h21 h24 h38 | r2 | 42 | 20 | 16 | 6 | 6 | 47.6 | 14.3 |
| without h07 h21 h24 h38 | r3 | 42 | 20 | 17 | 5 | 6 | 47.6 | 11.9 |

Bands (min–max over runs):
* with the four sites (official): usable **41.7–43.5%**, broken **19.6–22.9%**
* without the four sites: usable **45.5–47.6%**, broken **11.9–15.9%**

All four artifact sites are `broken` in every run, so removing them lowers broken% by about 4–7 points and
raises usable% by about 4 points.

Finish-line row H1 bar (broken ≤5%, usable ≥80%) is **not met** either way. Removing the artifact sites moves
the number but does not reach the bar. The 100-site baseline is in `docs/sprint/w7/HUMAN-SCORECARD-FL.H1-base.txt`
(usable 33.3–34.9%, broken 17.9–19.8%); it has no per-site rows here, so it is not recomputed.

## Open decision (owner)

Should h24 and h38 (and arguably h21) be reclassified as `noref` by the FL.H3.1 Chrome-challenge rule? That would
change the official numbers. This node did not make that change. The numbers above are the frozen-rubric
numbers, with the artifact split shown alongside.

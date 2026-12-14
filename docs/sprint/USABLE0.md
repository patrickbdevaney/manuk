# USABLE.0 — broken share of the human corpus (2026-12-14)

Command: `scripts/human-scorecard.py --runs 3` (frozen rubric in `docs/sprint/w7/HUMAN-SCORECARD.md`, untouched),
52 sites, engine = `target/release/manuk render --gui-path`, chrome_ver=145.0.7632.116.

| run | scored (non-noref) | broken | broken % |
|---|---|---|---|
| 1 | 45 | 13 | 28.9 |
| 2 | 43 | 11 | 25.6 |
| 3 | 43 | 10 | 23.3 |

usable 42.2-46.5 %, degraded 27.9-30.2 %, broken 23.3-28.9 % (baseline 2026-11-28: usable 26.7-28.9, broken 37.8-40.0).
Target is broken <= 10 %: NOT met.

## Broken sites by cause (union over runs, 14 sites), eyeballed against the reference PNGs

| cause | sites | n | a person can... |
|---|---|---|---|
| Chrome reference is itself a bot wall / error page, manuk rendered the real page (rubric artifact) | h21 ebay, h24 target, h38 npmjs | 3 | read it — manuk is USABLE here |
| bot wall, no reference, manuk blank (Cloudflare/DataDome interstitial) | h36 stackoverflow, h43 paypal (h52 bestbuy: timeout in the harness, 27 s alone) | 3 | nothing, nor in Chrome headless |
| JS app never produces content: event loop hits task ceiling / script timeout / fingerprint script throws | h14 twitch (`k.twitchcdn.net` `TextEncoder` of null), h15 dailymotion (task ceiling, 0 px height), h18 yahoo (script timeout in React useMemo, 0 px height) | 3 | nothing (blank page) |
| AWS WAF challenge (`x-amzn-waf-action: challenge`, `AwsWafIntegration is not defined`) | h20 amazon | 1 | nothing |
| 60 s harness timeout | h10 apnews | 1 | wait |
| dim overlay / partial content | h02 bing, h09 guardian, h33 facebook (run 2 only) | 3 | partly |

Removing the 3 rubric artifacts (rubric untouched; this is a reading, not a re-score): 7-10 broken of 43-45 = 16.3-22.2 %.
Largest REAL cause by site count: JS-app-renders-nothing (3 sites, SPAs that need a long script run to converge).
No page was moved broken->usable by this node; the fixes are the follow-up rows USABLE.0.a-c on the graph.
Rubric limit (stated in HUMAN-SCORECARD.md): a visual-similarity proxy; engine-blank is checked before noref, so bot-wall pages count as broken.

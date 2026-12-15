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

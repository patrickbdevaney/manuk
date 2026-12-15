# USABLE.0.b — adjudication of rubric artifacts (2026-12-14)

Measurement: `scripts/human-scorecard.py --runs 3 --out target/human-scorecard-USABLE0b` (frozen rubric in
`docs/sprint/w7/HUMAN-SCORECARD.md`, not edited), engine = `target/release/manuk` (built 22:13, after the last
engine commit 36187320e), `chrome_ver=145.0.7632.116`, 52 sites. Summary: `target/human-scorecard-USABLE0b/summary.txt`
(not committed; rows and PNGs are local).

Adjudication: `scripts/usable_adjudicate.py`, table `docs/sprint/w7/USABLE-ADJUDICATION.tsv`.
Check: `scripts/usable_adjudicate.py --check` (exit 0 now; exit 1 if an adjudicated id is removed from the corpus).

## Numbers (3 runs)

| | broken % | usable % | degraded % | scored per run | noref per run |
|---|---|---|---|---|---|
| as-scored (frozen rubric) | **22.7–24.4** | 45.5–46.7 | 28.9–31.8 | 45, 44, 44 | 7, 8, 8 |
| adjudicated (3 overrides) | **15.9–17.8** | 52.3–53.3 | 28.9–31.8 | 45, 44, 44 | 7, 8, 8 |

Target is broken <= 10%: NOT met either way. Adjudication moves broken by about 6.7 points (3 sites of 44–45).

## What the adjudication does and does not do

- Only a site whose **Chrome reference is a bot wall or an error page** can be overridden to usable, and only when the
  engine's own PNG shows the real page readably in every run. The rule is written into the check: `override=usable`
  requires `ref_kind` in {botwall, error-page}.
- The override does not touch the rubric. It changes the class of the three sites in the reading only.
- The rule was written after looking at the reference and engine images of the candidate sites. That order is a
  real caveat; the rule and the three cases are stated here so a reader can audit them.

## Per-site decisions

| site | reference (Chrome) | engine (manuk), this run | decision |
|---|---|---|---|
| h21 ebay | "SORRY / Something went wrong" error page | real home page, readable (r1, r2 viewed; r3 same D and class) | **override usable** |
| h24 target | "Quick verification / Press & hold" bot wall | real home page, readable; sign-in popover covers part of top-right | **override usable** |
| h38 npmjs | Cloudflare "Performing security verification" | real home page, readable; 3 runs byte-identical | **override usable** |
| h20 amazon | real Amazon home page | 2 runs "Click the button below to continue shopping" interstitial, 1 run blank | **keep as-scored**: the reference is not the artifact; manuk is the one blocked. Genuine broken. |
| h36 stackoverflow, h43 paypal | (no reference, or noref) | blank in some runs | **keep as-scored**: not shown to be a reference artifact |

## Notes

- h38 was blank in 2 of 3 runs on 2026-12-14 (USABLE0.md era, `target/human-scorecard`) and renders in all 3 runs here. The
  adjudication does not count that as a stable engine state; the blank is flaky and recorded only here.
- Run-to-run noise on the engine is visible (h20, h43, h36 change class between runs); the 3-run band is what is reported.
- Denominators do not change under the override: the three sites were already scored (not noref) in the as-scored view.
- This node does not fix any site. A broken-to-usable move would need engine work (USABLE.0.a.b for h14/h18; h10 timeout
  is USABLE.1.b; the amazon interstitial is the follow-up row USABLE.0.b.a).

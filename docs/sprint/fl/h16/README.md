# FL.H1.6 — the five never-censused broken sites (chrome_ver=145.0.7632.116, 2026-12-29)

Paired arms: `base` = HEAD de6d6fda7, `new` = the same plus this node. `scripts/human-scorecard.py
--runs 3 --ref-retry --corpus corpus.tsv`, both arms at once on the same loaded host. Rows: `ab-runs.txt`.

| site | mechanism | base (3/3) | new (3/3) |
|---|---|---|---|
| h69 fastmail | `background-image: var(--gradient-dark)` painted nothing: white text on white | broken D=157.9 | degraded D=29.4 |
| h97 pypi | donation widget's shadow-root `.banner` rule applied to the page's `.banner` hero | broken D=108.9 | degraded D=43.9 |
| h99 developer.chrome | `<link rel=stylesheet disabled>` dark theme was applied | broken D=168 | usable D=8.9 |
| h84 aliexpress | bot wall: both browsers are challenged (Chrome a reCAPTCHA overlay, manuk a full "unusual traffic" page). The geo redirect to aliexpress.us IS followed | broken D=118-121 | noref (Chrome capture failed) |
| h60 disneyplus | page script throws `t.cssRules is undefined`, Next.js shows nothing | broken D=222.6 | noref (Chrome capture failed) |

Controls (10): no class got worse; h35 github moved degraded D=37.7 -> usable D=4.3.
h60 and h84 `noref` is the reference side; neither is claimed as fixed.
`*-before.png` / `*-after.png`, `h60.png`, `h84.png`: manuk left, Chrome right.

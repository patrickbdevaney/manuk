# FL.H3.3.a paired scorecard A/B (chrome_ver=145.0.7632.116)

Base = release `manuk` before this node; new = release `manuk` with the two container fixes below. Same driver and
corpus as FL.H3.3 (scripts/h33-scorecard-ab.sh, docs/sprint/fl/h33/ab-corpus.tsv), 3 interleaved runs, one shared
Chrome reference per site. Raw lines: ab-a-lines.txt.

## What was wrong on h19 (proton.me/mail)
React #418 was a red herring for layout. The first visible divergence vs Chrome was the trust row (Trusted by /
app rating / Recommended): a column in manuk, a row in Chrome. Two independent causes, both in the `@container` path
Tailwind v4 emits (`@container/aside` -> `.\@container\/aside{container:aside/inline-size}`, `@xl/aside:flex-row`):
1. Stylo's `container` SHORTHAND is gecko-only (stylo-0.19 shorthands.toml), so it was dropped at parse. Now expanded
   to `container-name` + `container-type` (cq_units::expand_container_shorthand, sheets and `style=`).
2. `extract_container_blocks` (the `@container` supplement scanner) read an escaped quote in a selector
   (`.before\:content-\[\"\"\]:before`) as a string start and swallowed the rest of the minified sheet, so every
   `@container` rule after it was never extracted. Same scan bug fixed in incr.rs `has_nested_rules`.

## Result
| site | base r1-r3 | new r1-r3 |
|---|---|---|
| h19 proton | degraded D=36.9 x3 | degraded D=46.3 x3 |
| h100 gov (control) | broken D=131.6 x3 | **usable D=13.5 x3** |
| h15, h45, h34 | degraded | degraded (D unchanged within 0.4) |
| other 10 controls | same class | same class (h50/h90 noref/broken flip in base too) |

**Bar (h19 out of degraded in >=2 of 3 runs): NOT MET (0 of 3).** Controls not worse: met (h100 improved).
h19's D went UP because the page now lays out the trust row correctly and then shows its hero image: manuk's load
got the "A fresh and private start for your inbox" copy variant, Chrome's reference the "Secure email that protects
your privacy" variant (an experiment arm), with different hero artwork. Whether the reference variant is stable per
load is the open question -> FL.H3.3.a.a.

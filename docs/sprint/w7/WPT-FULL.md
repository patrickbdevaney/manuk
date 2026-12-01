# WPT-FULL — full-tree WPT run beside wpt.fyi (W7.W1)

Track F, axis incumbent-watch. Machine table: `docs/sprint/w7/WPT-FULL.tsv` (one row per top-level directory, plus `ALL`).
Check: `MANUK_CHROME_PIN=145.0.7632.116 scripts/wpt-fyi-compare.py check docs/sprint/w7/WPT-FULL.tsv <run-dir>`.

## What was measured

- **WPT revision `705f393a62c09264ce8afa9ee758c9c5794c46b1`** (2026-11-29), the one revision that wpt.fyi holds
  runs for in all three products: Chrome 160.0.8192.0 (linux 22.04), Firefox 163.0a1 (linux 22.04),
  Ladybird 1.0-5007ca8cebf (linux 26.04). Chosen so the three browsers answer on one test set.
- **Full checkout**, not sparse: `/home/patrickd/wpt-full-705f393` (blob-filtered clone fetched at that revision).
  The W7.J0 sparse checkout at `/home/patrickd/wpt` was not touched.
- **manuk**: `manuk-wpt wpt <dir>` (release, `--features spidermonkey`), one run per top-level directory via
  `scripts/wpt-full.sh`. 278 directories measured. `tools`, `docs`, `resources`, `common` and dot/underscore
  directories are left out (not tests; the runner skips the support files anyway). 0 directories failed to run.
- **wpt.fyi**: the `summary` of each product's run at that revision, fetched from the public API and cached outside
  the repo. Per-file counts `c = [passing subtests, total subtests]`.
- Pin: `chrome_ver = 145.0.7632.116` (`MANUK_CHROME_PIN`) on every row. That is manuk's oracle pin. The wpt.fyi
  browser versions are different builds and are listed above, not diffed against the pin.

## Test-set definition (what "comparable" means here)

Two denominators are reported, and they are not the same thing:

1. **Like-for-like (the comparison that counts):** the 25,228 test files that BOTH manuk's discovery accepts AND wpt.fyi's
   chrome run also contains. Manuk's and wpt.fyi's subtest counts are compared over exactly these files.
2. **Unmatched:** 707 files manuk ran that wpt.fyi's summary does not key under the same path (mostly
   `encoding/legacy-mb-*` large-encode files, 1.21M manuk subtests). These are reported, not hidden, and are NOT in the
   like-for-like percentages.

manuk's discovery excludes `.any.js`/`.window.js` (generated wrappers), reftests, `-manual` tests and tests that need
`testdriver.js`. wpt.fyi's runs include them. So wpt.fyi's whole-run totals are context only and are not the comparison.

## Result

Like-for-like, same 25,228 files, subtests:

| product | pass / total | % |
|---|---|---|
| **manuk (this build, chrome_ver 145 pin)** | 267,243 / 601,469 | **44.4** |
| wpt.fyi Chrome 160 | 720,762 / 737,314 | 97.8 |
| wpt.fyi Firefox 163 | 689,725 / 735,793 | 93.7 |
| wpt.fyi Ladybird 1.0 | 701,135 / 735,193 | 95.4 |

**The gap is 53.4 points to Chrome, 49.3 to Firefox, 51.0 to Ladybird.** Restricting to files where the harness
reported (`harness == OK`, 17,035 files) gives manuk 46.6% against Chrome 97.9%. The gap does not come from timeouts
or the harness alone.

Top areas by manuk subtest volume (like-for-like):

| area | files | manuk pass/total | manuk % | Chrome % | Firefox % | Ladybird % |
|---|---|---|---|---|---|---|
| wasm | 312 | 50,348 / 188,705 | 26.7 | 99.9 | 100.0 | 99.9 |
| css | 7,789 | 92,192 / 174,132 | 52.9 | 95.7 | 87.7 | 93.4 |
| html | 6,408 | 79,663 / 100,191 | 79.5 | 97.7 | 95.4 | 95.6 |
| selection | 97 | 17,569 / 35,650 | 49.3 | 99.9 | 97.5 | 99.6 |
| editing | 94 | 4,126 / 15,116 | 27.3 | 92.8 | 97.2 | 98.1 |
| svg | 595 | 4,820 / 12,402 | 38.9 | 98.2 | 98.0 | 94.8 |
| dom | 571 | 8,576 / 11,825 | 72.5 | 99.5 | 98.1 | 98.2 |
| shadow-dom | 197 | 976 / 10,966 | 8.9 | 98.2 | 98.6 | 98.5 |
| referrer-policy | 1,482 | 1 / 8,797 | 0.0 | 100.0 | 95.2 | 99.3 |
| custom-elements | 194 | 2,609 / 4,719 | 55.3 | 97.6 | 97.7 | 96.8 |
| content-security-policy | 883 | 155 / 3,853 | 4.0 | 95.2 | 80.6 | 81.2 |
| mathml | 207 | 339 / 2,818 | 12.0 | 99.0 | 82.0 | 98.0 |
| fetch | 248 | 52 / 2,293 | 2.3 | 93.2 | 93.3 | 78.7 |
| mixed-content | 387 | 0 / 2,279 | 0.0 | 97.8 | 95.4 | 93.8 |
| service-workers | 277 | 2 / 1,392 | 0.1 | 93.4 | 86.4 | 8.4 |
| webrtc | 208 | 1 / 1,051 | 0.1 | 91.3 | 96.3 | 31.4 |
| webxr | 170 | 18 / 562 | 3.2 | 90.5 | 3.9 | 3.9 |
| encoding | 111 | 178 / 524 | 34.0 | 99.6 | 99.8 | 100.0 |

Full per-area numbers, including the unmatched column, are in the TSV. Notable here: `html-aam` (94.6%) and `dom`
(72.5%) are where we are closest to the browsers; `referrer-policy`, `mixed-content`, `upgrade-insecure-requests` and
`service-workers` are at or near zero.

Other counts from the run: 7,728 TIMEOUT (testharness never completed), 13 NO_REPORT, 707 files absent from wpt.fyi's
summary, and 1 HANG (Bar 0): `html/semantics/forms/the-select-element/options-length-too-large.html`, which the
harness stepped over and counted. A HANG is an incident and stays open.

## Instrument faults (the check refuses these, and they are not scored)

`check` exits 1 on the table. It flags six areas that ran files but produced zero subtests: `acid`, `appmanifest`,
`conformance-checkers`, `nav-tracking-mitigations`, `storage-access-api`, `webtransport`. The cause is discovery, not
conformance. The runner's support-file rule skips only a top-level `resources/`, so helper pages under nested
`*/resources/` (iframes, redirect helpers) are run as tests and report nothing. They add files and NO_REPORT counts,
not subtests. Fixing this changes `tests/wpt` and is a follow-up.

Two more measurement differences, both known and not corrected here:

- On 2,037 matched files manuk's subtest total differs from wpt.fyi's. Net, manuk counts 135,845 fewer subtests on
  those files. Examples: `selection/addRange-*` count 464 subtests where wpt.fyi counts 232 (duplicated subtests in
  our harness). This is an instrument difference, and it is why the matched totals (601k vs 737k) are not equal.
- The unmatched 707 files are in manuk's denominator only and are excluded from the percentages above.

## Reproduce

```
git -C /home/patrickd/wpt-full-705f393 rev-parse HEAD        # 705f393a62c0...
WPT_FULL_DIR=/home/patrickd/wpt-full-705f393 WPT_FULL_OUT=/home/patrickd/wpt-full-runs/705f393 scripts/wpt-full.sh
python3 -I scripts/wpt-fyi-compare.py fetch 705f393a62c09264ce8afa9ee758c9c5794c46b1
python3 -I scripts/wpt-fyi-compare.py report /home/patrickd/wpt-full-runs/705f393 705f393a62c09264ce8afa9ee758c9c5794c46b1 docs/sprint/w7/WPT-FULL.tsv
MANUK_CHROME_PIN=145.0.7632.116 python3 -I scripts/wpt-fyi-compare.py check docs/sprint/w7/WPT-FULL.tsv /home/patrickd/wpt-full-runs/705f393
```

## Gate evidence

`check` was run against three broken copies of the table and each went red: a zeroed `fetch` total (the
`ALL`-row sum fails), a dropped `dom` row (`area missing` plus `ALL`), and a wrong `chrome_ver` on `css`. The real table
also fails, on the six instrument faults above, which is the intended result until the discovery fix lands.

## What this says about the claim

The claim this node makes checkable is not that manuk is good at WPT. It is that the numbers now share a revision and
a file set with three browsers, so a reader can rerun them. On that shared set manuk is at 44.4% and the browsers are at
94–98%. Any external sentence about WPT must quote this table and its denominator.

# PEAK.1.4: cpu-profile as a regression instrument (fixture mode)

Status: **BLOCKED**. The instrument lands (`scripts/cpu-profile.sh --fixtures`); the node's gate is not met on this box.
`chrome_ver=145.0.7632.116` for every number below.

## What landed

- `scripts/cpu-fixtures-record.py`: wget-records the 15 pages (10 baseline + 5 heavy, from `scripts/cpu-profile.py`) into
  `target/cpu-fixtures/` (not committed: 60 MB for 9 pages) and writes `docs/perf/cpu-fixtures.tsv` (origin, local path, status).
- `scripts/cpu-profile.py --fixtures`: serves the recorded pages on 127.0.0.1, runs `--rounds` passes (default 3) of
  `--runs` runs per page (default 3), reports per-page wall band `(max-min)/median` and the medians. Verdict GREEN only when
  all 15 pages are recorded, every run is OK (paint_raster reached), and each page's band is under 5% on every pass.
  `--write-baseline FILE` writes min/max/median per page; `--baseline FILE` flags a page red when its median is more than
  5% above the baseline max, and the comparison is red at 3 or more such pages.
- `docs/perf/cpu-fixtures-baseline.json`: the band file from one pass of 3 runs (see below; measured on a loaded host).
- `scripts/cpu-profile.sh --fixtures` skips the profile report and exits with the gate verdict.

## Measured

Pass-by-pass wall bands, `--rounds 3 --runs 3`, 9 recorded pages. Host load during the run was 19-147 (other jobs).

| page | median s (3 passes) | band % per pass |
|---|---|---|
| mobile.bg | 13.09 | 21.1 / 15.0 / 24.1 |
| app.ordertime.com | 5.14 | 6.5 / 6.2 / 19.3 |
| puentedemando.com | 19.88 | 26.4 / 6.3 / 21.6 |
| admin.zoomph.com | 3.97 | 6.4 / 2.4 / 3.8 |
| en.wikipedia World_War_II | 20.27 | 24.0 / 11.7 / 9.5 |
| bbc.com/news | 6.41 | 16.8 / 2.9 / 5.6 |
| react.dev | 6.86 | 9.0 / 14.5 / 2.1 |
| ja.wikipedia 日本 | 25.45 | 15.9 / 32.9 / 11.4 |
| en.wikipedia GDP (nominal) | 10.61 | 26.6 / 20.4 / 5.1 |

Only 4 of 27 page-passes are under 5%. The same page moved from a 20.3 s median (pass 1-2) to 12.5 s (pass 3) on World_War_II,
so the drift is between passes, not inside them. Verdict: **RED** (9/15 pages recorded; bands not under 5%).

Baseline band (`--rounds 1 --runs 3`, host load 18-79): mobile.bg 10.0-13.7 s, app.ordertime 4.4-4.6, puentedemando 18.9-19.2,
admin.zoomph 3.7-3.9, World_War_II 12.9-13.9, bbc 5.6-7.0, react 6.2-6.3, ja.wikipedia 22.3-23.3, GDP 9.1-9.3.

Slowed-build comparison (wrapper `sleep 3; exec manuk`, which adds 3 s to every page; `--rounds 1 --runs 1 --baseline`):
8 of 9 pages sit above their baseline max by more than 5%. The comparison goes **RED** (threshold: 3 pages). This shows the
comparison can go red. The mutation is a wrapper, not a sleep-spin injected into cascade, which is the mutation the gate names.
The honest build compared with the same baseline was not run, so no false-positive rate is claimed.

## Why the gate is not met

1. **6 of 15 pages cannot be recorded from this box.** wget (and curl with a browser User-Agent) gets 403 from
   comix.to and basescan.org, 404 from client.dkitrxmdwoqruvsi.net, a DNS/connect failure (000) from mkp.gem.gov.in,
   ebanking.bdm-sa.com and virtual.lapampa.edu.ar. admin.zoomph.com answers with a redirect, but its page was saved, so it counts as recorded. The six
   unrecorded pages are the same ones the node already lists as failing on this box (mkp.gem.gov.in, virtual.lapampa.edu.ar) plus four more. Recording them needs a real browser.
2. **Network variance is not removed.** The recorded pages still fetch live resources at run time (mobile.bg renders 10-14 s
   from identical local copies). Removing this needs a network namespace or a proxy switch. `unshare -n` needs root here,
   and manuk has no offline or proxy switch.
3. **The host is loaded.** Other jobs drove load to 19-147 during the runs. Bands stay above 5% even with 3 runs per page.
   A gate on a loaded box cannot be green; the quiet-box condition the PEAK.1.3 notes name (CPU PSI some avg60<5) was not met.

## Follow-ups

- PEAK.1.4.a: record the 6 unrecordable pages through the pinned Chrome (CDP `Network.getResponseBody`), so the manifest reaches 15 pages.
- PEAK.1.4.b: remove the residual live fetches (offline switch in the net layer, or record and serve every requested URL).
- PEAK.1.4.c: rerun the gate on a quiet host (CPU PSI some avg60<5) and check in the baseline band taken there.

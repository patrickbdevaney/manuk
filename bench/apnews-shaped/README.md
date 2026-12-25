# apnews-shaped offline fixture (USABLE.1.b.a.a.a.b.b.a.a.a, chrome_ver=145.0.7632.116)

## Why this exists
The real apnews.com cannot be captured any more. On 2026-12-25 a plain client gets
`HTTP 403` with a Cloudflare `<title>Just a moment...</title>` challenge page (5181 bytes, 17 tags),
so `manuk render https://apnews.com/` sees a bot wall, not the 26-28k-node article page that
`docs/sprint/USABLE1b.md` measured. We do not bypass bot challenges, so the real page is **unobtainable**
and this directory holds a synthetic stand-in instead.

## What it is, and what it is not
- `gen.py` is deterministic (fixed seed). It writes `index.html` (~31.7k nodes, 21k elements, ~1.2 MB),
  30 stylesheets x 300 rules (`:has()` in subject/relative positions, `::before`/`::after`, sibling and
  attribute selectors), and a trailing inline script that toggles classes on cards and forces a
  layout read in 30 rounds, so the render produces about 10 whole-document restyles.
- It reproduces the **shape** the `:has()` and pseudo cascade paths see. It is **not apnews**. No number
  from it may be reported as an apnews number, and it must not be diffed against the apnews history
  (3.1 s `has_ms+recover_ms` on apnews, 300 passes; here ~10 passes).

## Gate
`measure.sh` runs `MANUK_CASCADE_PROFILE=1 manuk render file://.../index.html --gui-path` three times,
sums `has_ms + recover_ms` over the `CASCADE PHASES` lines of each run, and fails when a run's sum is
`>= 3000` or when a run prints no `CASCADE PHASES` lines.

Measured on the fixture (chrome_ver=145.0.7632.116): 1959.1 / 1890.3 / 1918.8 ms, GREEN.
Red proofs: `LIMIT_MS=1000` turns the same runs RED (run3 1988.3 >= 1000); `MANUK_BIN=/bin/true` (no profile lines)
turns RED ("has no CASCADE PHASES lines").

## Regenerate
    python3 -I bench/apnews-shaped/gen.py /tmp/apnews-shaped
    WORK_DIR=/tmp/apnews-shaped bench/apnews-shaped/measure.sh

# W7.P3 — lean agent mode: what it already skips, what it still costs, and the first cut

chrome_ver = 145.0.7632.116 on every row (`MANUK_CHROME_PIN`). Host: shared dev box, load 5-10 (grid) — comparable within this file only. Raw: `grid-before.tsv`, `w3c-ab.txt`.

## 1. The lean profile already exists (W4.E2) and is opt-in

`--agent-profile=lean` / `MANUK_AGENT_PROFILE=lean`: no image bodies until a screenshot (`load_visuals` + `VisualGuard`), image sizes from a ranged header read, tracker hosts refused. The agent path never paints on
navigate (paint only runs for `screenshot`), and `navigate` returns the accessibility tree, which needs cascade + layout (boxless nodes and hidden text are filtered by layout), so **layout cannot be deferred past a
`navigate`/`observe` without dropping layout truth** — that part of the node is a refusal, not a TODO.

## 2. Does lean move the scorecard? No — measured (harness grid, 3 runs, N=1 and 5, same 8 traces)

| arm | N | p50 ms/call (3 runs) | peak PSS MB (3 runs) |
|---|---|---|---|
| engine-proc-full | 1 | 17.1, 20.2, 17.2 | 103.4, 101.3, 104.4 |
| engine-proc-lean | 1 | 17.9, 17.2, 16.7 | 101.0, 100.9, 101.6 |
| engine-proc-full | 5 | 19.9, 18.2, 18.3 | 415.4, 415.4, 417.0 (83 MB/agent) |
| engine-proc-lean | 5 | 19.3, 18.1, 19.0 | 415.6, 418.1, 415.6 (83 MB/agent) |

Bands overlap on both axes. Why: one navigation each, in a fresh process (`/tmp` probe, `MANUK_IMG_LOG`): /heavy 68.9 vs 69.2 MB, mdn 68.2 vs 67.2, form 31.9 vs 31.9, rfc 56.8 vs 56.8 (no `<img>` at all);
only w3c (the one trace with images: 5 SVG + 4 JPEG, 9 distinct bitmaps) differs: **69.5 -> 39.4 MB**. The walk's peak is set by the no-image pages, so the scorecard cannot see it.

## 3. The cost lean has on an image page, and the cut

w3c navigate (3 runs interleaved): full 458/384/442 ms; lean before this change 1478/1547/1531 ms; lean after 1048/1079/1048 ms. Cause: the lean size probe of an `.svg` URL cannot ever succeed from a
header (2 KB range, 32 KB range, then the whole body = 3 serial requests) and then **rasterised the SVG just to read its size**. Now an `.svg` URL is fetched once, whole, and its size read from the
parsed tree (`svg_dims`, same media-fragment and decode-cap rules as `decode_svg`, so layout is unchanged); a raster's size is read from its container header after a whole fetch (`dims_from_bytes`) instead of
decoded. `MANUK_LEAN_SVG_PROBE=0` is the old ladder (A/B arm / gate mutant).

Remaining: lean w3c is still 2.4x full (1.05 s vs 0.44 s). Every size probe on the page, SVG and JPEG alike, finishes together at ~870 ms (`MANUK_IMG_LOG` prints `LEANDIMS <dims> <ms> <url>`),
against ~150 ms for one request alone: the ranged-prefix path of the 4 large JPEGs appears to contend with the rest (connections dropped unread, new handshakes). Follow-up W7.P3.a.

Gate: `python3 -I bench/conc/w7_p3_check.py` — padded SVG page under lean: 0 raster decodes, 4 server requests (1 per SVG) and the same navigate text as the full profile; `--mutate` (old ladder) shows 12 requests and FAILs.

## 4. Verdict against the node's gate

The gate asked for scorecard p50 and MB bands to fall outside; **they do not** (section 2): lean = full on the 8 traces, and the harness traces carry one image page. What landed is the lean
image-size path made cheaper (-30%), not the scorecard. Making lean the default is NOT done here: it also changes tracker blocking, and needs the 40-task suite pass (W7.P3.b).

## 5. W7.P3.a — why every probe finished together at ~850 ms, and the cut

`fetch_prefix_until` (the ranged size probe) bypassed the per-origin gate every other subresource passes (`host_permit_for` + `origin_probe`), so 11 probes to w3.org each opened their own TCP+TLS connection at once;
the full profile sends one request first and the rest ride its h2 connection. The probe now takes the permit, waits for the origin probe, and reports an h2 response so the origin's stream cap widens. `MANUK_PREFIX_GATE=0` is the old path.

w3c navigate (3 interleaved, chrome_ver=145.0.7632.116, raw `w3c-ab-p3a.txt`): full 514/399/386, lean 358/311/346, lean ungated (mutant) 1050/1057/1132. Lean is now at or below full; `w7_p3_check.py` PASS, `--mutate` FAIL.

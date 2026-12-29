# FL.H2.g: a slow page is on screen before its scripts finish

chrome_ver=145.0.7632.116 on the `*.tsv` rows. Sandboxed-tab path only (the default on Linux).

## What happens now
A tab load whose document has an external script (or 256 KiB of inline script) paints the parsed document first:
stylesheets applied, no script or `on*` handler run, four viewports tall, so the window can scroll it while the load
goes on. A blank paint is not sent. `MANUK_NO_INTERIM_PAINT=1` turns it off.

The paint is sent **before** the first script request, not on a timer: a sandboxed renderer's network requests are
synchronous and served one at a time, so while a slow script is on the wire nothing else gets through.

## Gate
`python3 bench/human-tasks/interim_gate.py` (real window, script held by the server).
`gate-new.txt`: 3/3 runs pass, document shown 0.81-1.75 s (script-free control page 0.92-1.55 s).
`gate-red.txt` (switched off): all rows "never". One earlier run at load average 156 failed with the control page
itself at 7.87 s. `isolation/tests/interim_paint.rs` is red with the switch set.

## Live tasks, 3 interleaved runs per arm, same binary (`live-{new,off}-run{1,2,3}.tsv`)
| task | on | off |
|---|---|---|
| t045 irs.gov | 3/3 | 0/3 |
| t046 nasa.gov | 3/3 | 0/3 |
| t072 notion.so | 0/3 | 0/3 |

Load average was 34-156 during these runs. notion.so: its 41 stylesheets are fetched one at a time and the early
paint landed at about 9 s in a probe at load 44-81, after the harness takes its first frame (FL.H2.g.a).

## Cost
H3's cold-start metric times `manuk render`, which never asks for the early paint, so that path is unchanged
(not re-measured). A sandboxed tab's full load does pay for one extra layout and paint: `load-cost.tsv`
(site, run, arm, loaded, early paint s, full load s). Median of per-site medians: 0.70 s on, 0.76 s off (five sites;
tripadvisor fails to load in both). Per site it is not free: facebook.com about +0.5-0.7 s and Wikipedia about
+0.2 s in runs 2-3. Run 1 is cache-cold and the "on" arm always ran first, so do not compare run 1.

## Not covered
The in-process path (`MANUK_ISOLATE=0`, Windows, macOS) has no early paint (FL.H2.g.b).

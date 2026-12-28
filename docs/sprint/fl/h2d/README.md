# FL.H2.d — drain script requests after every page event

chrome_ver=145.0.7632.116 on every row. 14 tasks: t001 t002 t006 t007 t035 t037 t039 t050 t074 t075 t078 t085 t097 t099.

## Finding (the node's hypothesis was half right)
The default GUI on Linux serves http(s) tabs from `manuk-renderer`, not the in-process path in `gui.rs` the node named.
On HEAD the renderer already followed `location` after clicks and pumps, but never performed `form.submit()` /
`requestSubmit()`, discarded `history` ops and load-time navigations. The in-process path (`MANUK_ISOLATE=0`, `file:`,
no sandbox) performed none of them after an event. Both are fixed.

## Fixtures (`run.py --nav-fixtures`, 1 run)
| binary | path | click | keydown | timer | fetch |
|---|---|---|---|---|---|
| HEAD | renderer | pass | FAIL | pass | FAIL |
| HEAD | in-process | FAIL | FAIL | FAIL | FAIL |
| new | both | pass | pass | pass | pass |
| new + `MANUK_NO_EVENT_NAV_DRAIN=1` | both | FAIL | FAIL | FAIL | FAIL |

`click` and `timer` were already green on HEAD on the default path: the gate's "each red on HEAD" holds only in-process.

## Live tasks (3 runs, pass = >=2 of 3)
| arm | tasks passing /14 | per run | file |
|---|---|---|---|
| manuk recorded baseline (`../H2-results.tsv`) | 1 (t002) | | |
| manuk HEAD, same day | 6 | 5,6,7 | live-head-manuk.tsv |
| manuk new, final binary | 8 | 7,8,8 | live-final-manuk.tsv |
| chrome, same day | 11 | 11,12,11 | live-first-build-both-arms.tsv |

Against the recorded baseline 7 tasks flip (t001 t006 t007 t039 t050 t074 t097). Against same-day HEAD only **2 are
attributable to this change (t001, t074)**; the others already pass on HEAD (landed since the baseline, or site drift).

`live-first-build-both-arms.tsv` was the first build (7/14, t050 0/3): a queued request of the outgoing page could be
applied after a new load had started. Guarded in `iso_surface.rs`; t050 then passed 3/3.

Still failing: t035 t037 t099 (a link click does not navigate: FL.H2.a.a), t075 t078 t085 (search: FL.H2.a.b).

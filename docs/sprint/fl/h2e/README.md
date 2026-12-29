# FL.H2.e: title and address follow the document from commit on

chrome_ver=145.0.7632.116 on every row (`*.tsv`). manuk arm only, same binary for both arms; "old" is
`MANUK_NO_TITLE_SYNC=1` (title only when a load has finished). **Gate not met: the two fixture clauses pass, the
navigation-rerun clause does not.**

## Fixtures (`python3 bench/human-tasks/title_gate.py`, real window, isolated and in-process paths)

| row | new | old (red control) |
|---|---|---|
| pushState + `document.title =` on click (limit 1 s) | 0.11 s | fail |
| link to a page with a 20 s blocking script (limit 2 s) | 0.11 s | fail |
| `document.title =` from a click-armed timer (limit 3 s) | 0.11 s | fail |

Same numbers on both paths; 0.11 s is one poll interval. `isolation/tests/title_commit.rs` is red with the renderer's
commit message removed.

## Navigation rerun: 14 tasks, 3 interleaved runs per arm, `--jobs 2` (`live-{new,off}-run{1,2,3}.tsv`)

Per-run passes: new 7, 8, 5; old 8, 8, 7. Required: at least 2 passes above FL.H2.d's 8/14. **No gain.**
t097 (pypi) failed two of the three new runs; run alone 5 times per arm it passes 5/5 in both (`t097-off{0,1}.tsv`).

## Why the title fix does not move these tasks

One probe of github.com (not a repeated measurement): the commit title appeared 2 s after launch, the window was still
blank at 16.9 s when the first link was clicked, and the next page's title appeared at 56.8 s. The click waited for the
first page's load. That is FL.H2.e.a. The other causes of failure in the rerun were not probed here; the search tasks
t075/t078/t085 are FL.H2.a.b.

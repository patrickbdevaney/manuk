# FL.H2.h — menus that do nothing in the window (2026-12-30)

**Gate: half met.** Fixture half: met. Task half (>= 2 of t055 t056 t057 flip): **not met**.

## Causes fixed (mechanism: docs/wiki/the-window-tells-the-page-about-the-pointer-and-time.md)
1. The GUI never told a page about pointer moves (`dispatch_hover_at` had one caller, the agent).
2. `:hover`/`:focus`/`:active` never matched `visibility` (second cascade treated them as never matching).
3. No window path advanced a CSS transition after input.

## Fixture
`python3 bench/human-tasks/hover_gate.py`: 5/5 on the sandboxed and in-process paths. `MANUK_NO_GUI_HOVER=1` fails
the two hover rows; `MANUK_NO_GUI_TRANSITIONS=1` also fails the click-toggle row. `g_hover` goes red when `:hover`
is put back to never-matching in the second cascade (`visibility` = "hidden").

## Tasks, frozen harness (`results-v2.tsv`, chrome_ver=145.0.7632.116, load average high and moving: 150 at start)
t055 2/3, t056 0/3, t057 0/3. The t055 passes are **not attributed to this change**: the same 0.064 pixel change
appeared in a run before it. Earlier post-hover runs gave 1/3 and 1/3 for t055.

## Why each site still fails (`sites-after.png`: columns = settled, +20 s, after click, +15 s; rows = t055 t056 t057)
* **t057 discord** works when the page has finished loading: with a 20 s wait the dropdown opens at the pointer
  (0.13 of the viewport) and the click lands on `/servers` (0.99). The harness clicks as soon as two grabs match,
  which is the early paint; full load in the window took 25-54 s (sandboxed) in one 60 s probe per path. Owned by
  FL.H2.g.a (serial subresource fetch) and FL.H2.e.a (input during load). Follow-up FL.H2.h.a re-runs it.
* **t056 tumblr**: the posts (where the menu button lives) never appear in the window, sandboxed or
  `MANUK_ISOLATE=0`, in 60 s; `manuk render --gui-path` does lay them out. Cause not found. FL.H2.h.b.
* **t055 pinterest**: blank for several seconds, then a `/login/` page with the login dialog already open, so a
  menu click has nothing left to open. Not diagnosed further.

The probes above are single runs, not bands. The harness, its thresholds and the task list were not changed.

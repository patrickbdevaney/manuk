# H2 — task usability suite (finish-line row H2)

100 scripted human tasks, one per site of the 100-site H1 corpus (`docs/sprint/w7/human-corpus.tsv`), run in two arms
by `python3 bench/human-tasks/run.py` (default: both arms, 3 runs, `results.tsv`). The task list (`tasks.tsv`) and every
rule below were fixed **before the first measured run** and are not tuned to results.

Bar (docs/research/FINISH-LINE.md): **>= 90% of 100 tasks pass in the GUI on our engine**, Chrome = ceiling.
A task passes if >= 2 of 3 runs pass. Both the per-run pass % (the band) and the task-level count are reported, plus the
manuk rate **on the tasks Chrome itself passes** (bot walls, geo walls and DRM sites fail Chrome too; that is the ceiling).

## Kind per category (fixed)
search, shopping, maps -> `search` (30) · news, dev -> `follow3` (20) · docs-wiki, gov -> `read_scroll` (16) ·
mail-login, banking-login -> `form` (14; this is the logged-OUT sign-in form, no test account exists) · video -> `video` (10) ·
social -> `menu` (10).

## Success rule per kind (viewport 1024x692 in both arms)
| kind | action | passes iff |
|---|---|---|
| read_scroll | 3 x PageDown | first frame not blank AND >= 5% of viewport pixels changed |
| menu | click the first visible menu-like control (`aria-haspopup`, `aria-expanded=false`, `summary`, menu button...) | >= 0.5% of pixels changed, or the page changed |
| search | click the first visible search/text field, type `manuk browser`, Enter | the address changes AND it contains `manuk` within 20 s |
| form | click the first visible text/email field, type `manuk test` | >= 1% of the field's rectangle (inset 3 px: a hovered or focused border is not typing) changed |
| follow3 | click each of the first 3 distinct visible links, Back between | all three clicks change the page address |
| video | click the `<video>` (else a play control), wait 1 s, grab; wait 10 s, grab | >= 2% of the media rectangle differs and >= 8 colours |
"Visible" = centre inside the first viewport, >= 8x8, not `display:none|visibility:hidden|opacity:0`. Targets are found by
`locator.js`, the same script in both arms, run in each arm's OWN engine (a page manuk lays out differently is clicked where manuk
put the element).

## Arms
* **manuk**: the real `manuk browse` window under Xvfb (software Vulkan), XTEST pointer/keyboard events: the same path a person's mouse takes.
  Fresh profile, no D-Bus session. The window cannot expose its address bar, so "address" = the profile's visit log joined with the window
  title. Link clicks are not in the visit log (observed on the fixtures), so a navigation to a page with an identical title is invisible and
  scores as a fail: a known bias AGAINST manuk, stated here rather than hidden.
* **chrome**: Chrome for Testing at `docs/sprint/CHROME_PIN` (145.0.7632.116), headless=new, input through CDP `Input.dispatch*`
  (the browser-process input path, not a synthetic JS event), address = the real URL. Chrome is the ceiling arm.

## Limits (said once)
Logged-in flows need a test account; none has been supplied, so no task signs in. Locating needs a page script (the engine only creates
a JS context for pages with scripts): a script-less page cannot be located in the manuk arm and scores `no ... located`.
Live sites move; a run is a measurement at one time. Rows carry `chrome_ver`.

## Harness self-check (the gate can go red)
`python3 bench/human-tasks/run.py --fixtures --runs 1 --jobs 1` runs one task of each kind on `fixtures/` (local, no network).
`--mutate click` never presses the pointer button; every click-dependent kind must then fail in both arms.

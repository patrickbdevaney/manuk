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

---

# H2 v2 — pre-registered rules (FL.H2.b)

Written and committed **before** the v2 run. v1 (above) stays the H2 row and is not edited; v2 is reported beside it, never
in its place. Selected by `run.py --rules v2` (default `v1` is unchanged). Locator: `locator_v2.js` (`locator.js` is untouched).
Thresholds and kind actions are the v1 ones in the table above, unchanged.

## V2-1 Failure classes (recorded for every failed run, in the `detail` field as `class=<X>;`)
| class | meaning |
|---|---|
| `LOCATE_TIMEOUT` | the locator run produced no result within its budget (manuk: `render --gui-path` 120 s; Chrome: the evaluate 60 s) |
| `LOCATE_ERROR` | the locator ran but no parseable JSON came back (manuk: no `HTLOC` line; Chrome: null value or exception) |
| `EMPTY_LOCATE` | the locator returned JSON with no candidate of the kind the task needs (in the first viewport OR the scroll band) |
| `ACTION_TIMEOUT` | a target was located and clicked/typed, and the wait window elapsed without the success condition (search URL, follow3 navigation) |
| `ACTION_FAIL` | a target was located and acted on, and the pixel/URL success rule was not met (menu, form, video, read_scroll) |
| `ARM_ERROR` | an exception in the arm (window did not start, CDP error) |

## V2-2 Consent dismissal (both arms, every task, before the task action)
The locator returns `consent` = the first visible (first viewport) `button`, `a`, `[role=button]`, `input[type=button|submit]` whose
visible text (trimmed, lower-cased, whitespace collapsed) is exactly one of: `accept`, `accept all`, `accept all cookies`,
`accept cookies`, `i accept`, `i agree`, `agree`, `allow all`, `allow cookies`, `got it`, `i understand`. If present, the arm clicks its
centre once and waits. Dismissed = the pixels inside that rectangle changed by >= 5% (`pdiff` as in v1). Otherwise the state is
`still_present`. `consent=none` when no candidate exists. No other consent logic exists (no CMP-specific selectors).

## V2-3 Below-the-fold targets (both arms, same rule)
A kind's target is taken from the first viewport when one exists. If none exists, the first candidate whose centre lies in document
y in [H, 1.9H) (H = 692) is used (`below=1`). For such a target the arm presses PageDown once (the same key in both arms), then
clicks at `y - S`, where S = the arm's measured scroll step:
* Chrome: `window.scrollY` read before and after the key (exact).
* manuk: `S = min(0.9 * H, docH - H)` (0.9 x viewport height is gui.rs's PageDown step, `shell/src/gui.rs` PageDown arm, clamped to
  the document; `docH` from the locator). A target whose `y - S` is not in [0, H) after the scroll is `ACTION_FAIL` ("off-screen after scroll").
follow3 uses the band only when fewer than 3 in-viewport links exist; each band link is reached by a fresh load of the task URL
(scroll 0), then one PageDown, then the click. The scroll step S used is written to the detail field (`S=`).

## V2-4 Labels for Chrome-arm failures (automatic, from the failed page's text and the classes above)
Applied only to failed Chrome runs, in this precedence order; first match wins:
1. `bot wall`: page title or body text matches `captcha|are you a robot|verify you are human|unusual traffic|access denied|just a moment|attention required|request blocked`.
2. `geo`: body text matches `not available in your (country|region|area)|unavailable in your (country|region|location)|region is not supported`.
3. `consent`: the consent state is `still_present`.
4. `no element`: class `EMPTY_LOCATE`.
5. `unlabelled`: anything else. Reported as such; never folded into the other four.
The labels are written to the detail field as `label=<X>`. Manuk-arm failures get the class but no label.

## V2-5 Reported numbers
Per arm: per-run pass % (band = min-max over the 3 runs), task pass (>=2 of 3 runs), count of the 100 tasks; the failure-class counts;
for Chrome, the label counts. The **Chrome ceiling** is the mean per-run pass % of the Chrome arm, compared with the v1 value (46%).
Gate (FL.H2.b): the ceiling rises above 46%, OR every remaining Chrome failure carries one of the four labels (`unlabelled` counts as
not labelled). Both results are reported whichever way they fall. chrome_ver=145.0.7632.116 on every row.

## V2-6 Self-check (the gate can go red)
`python3 bench/human-tasks/run.py --rules v2 --fixtures --runs 1 --jobs 1` runs the v1 fixture kinds plus `consent.html` (an
"Accept all" banner, follow3 links and a text field only below the first viewport). `--mutate click` must turn every click-dependent
task red in both arms.

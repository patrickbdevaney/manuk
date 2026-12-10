# HUMAN-UX parity matrix (track H, W7.H6)

Owner 2026-11-28: "match as closely as possible or beat Chrome on all axes" for the human-facing browser.
Re-run all checks from one command: `python3 scripts/human-ux.py` (writes `target/human-ux/rows.tsv`, prints the matrix).
Reference: headless/real Chrome at `$MANUK_CHROME_PIN` (docs/sprint/CHROME_PIN), same box. Never diff rows across chrome_ver.

## Scoring (FROZEN before the first run of scripts/human-ux.py)
- **missing**: the scripted check finds no implementation evidence, or the feature fails its probe.
- **works**: the check finds the feature implemented/exercised, but no Chrome-parity evidence (or a numeric row is outside target).
- **matches-Chrome**: numeric row inside the pre-registered band vs the Chrome pin measured on the same box; or a Chrome-equal
  behaviour check passes.
- **beats-Chrome**: numeric row better than Chrome outside the band (>=20% on the same box), or a capability Chrome lacks.
- **unmeasured**: no scripted check exists yet; counts as missing for ranking and is itself a follow-up.
Presence checks (kind `code`) are static evidence only: they can say `works` at most, never `matches`. Only `num` and `probe`
rows can reach matches/beats. A presence check must be able to go red: removing the pattern's file/symbol turns the row missing.

Reachability: **beatable** (architecture gives us an edge), **matchable** (effort, no structural obstacle), **long-tail**
(real but large; ratchet), **not-reachable** (DRM etc., stated plainly per constitution I7).

## Matrix (target = pre-registered goal; check = what scripts/human-ux.py runs)
| id | axis | check (kind) | reachability | target |
|---|---|---|---|---|
| visual-fidelity | visual fidelity | HUMAN-SCORECARD usable% (num, scripts/human-scorecard.py) | long-tail | usable>=60%, broken<=10%, degraded<=25% (W7 north star) |
| scroll-smooth | scroll/animation smoothness | frame-bench p95 median site (num) | matchable | p95 <= 16.7 ms median site, worst site <= 33 ms |
| input-latency | input latency | key->paint latency probe (probe) | matchable | unmeasured: probe is follow-up; target p95 <= 50 ms |
| cold-start | cold start | HUMAN-SCORECARD cold s vs Chrome pin cold s, same box (num) | beatable | <= Chrome cold s on the median site |
| warm-start | warm start / second tab | second-tab open time (probe) | beatable | unmeasured: follow-up; target <= 0.5x cold |
| mb-per-tab | MB per tab | `manuk render` resident MB vs Chrome renderer RSS (num) | beatable | <= 0.5x Chrome MB/tab |
| tabs | tabs | shell tab module (code) | matchable | works |
| omnibox-suggest | omnibox suggestions | chrome.rs/visited.rs suggest (code) | matchable | works |
| history | history | history store (code) | matchable | works |
| bookmarks | bookmarks | bookmark store (code) | matchable | works |
| session-restore | session restore | session.rs (code) | matchable | works |
| downloads | downloads | download UI (code) | matchable | works |
| find | find in page | find.rs (code) | matchable | works |
| zoom | zoom | zoom in chrome/gui (code) | matchable | works |
| hidpi | HiDPI / scale factor | winit scale_factor handled in gui.rs (code) | matchable | works |
| dark-mode | dark mode (prefers-color-scheme) | paint/css support (code) | matchable | works |
| text-edit | text editing + selection | scripted keystroke probe on <input>: select-all+type, Backspace x3, value + caret vs frozen expectation and Chrome pin (probe, W7.H9.d) | matchable | probe |
| clipboard | clipboard | scripted probe: Ctrl+V into <input> at caret, Ctrl+C copies selection, vs expectation and Chrome pin (probe, W7.H9.d) | matchable | probe |
| ime | IME composition | winit Ime events handled in gui.rs (code) | long-tail | works |
| spellcheck | spellcheck | spellcheck engine integrated (code) | long-tail | works |
| autofill | autofill | address/card autofill (code) | long-tail | works |
| password-mgr | password manager | credential store + fill UI (code) | long-tail | works |
| video | video playback | media.rs decode path (code) | matchable | works |
| audio | audio playback | audio.rs cpal output (code) | matchable | works |
| pdf | PDF viewing | in-browser PDF viewer (code) | long-tail | works |
| print | print / save-as-PDF | print-to-PDF entry point in shell (code) | long-tail | works |
| crash-isolation | crash isolation | process-per-tab renderer separation (code) | matchable | works; I7 states process-per-tab |
| blocking | privacy / tracker blocking | engine/net blocker.rs with filter lists (code) | beatable | works (Chrome ships none without extension) |
| a11y | accessibility tree | accesskit tree exposed from gui.rs (code) | beatable | works |
| agent-consent | agent-in-browser with consent | grant choke point (code) | beatable | works (Chrome has no equivalent) |
| extensions | extensions | extension host (code) | long-tail | works |
| sync | account sync | sync service (code) | long-tail | works |
| drm | DRM / Widevine | none | not-reachable | missing, stated plainly (I7) |

## Ranking rule for follow-ups
Follow-up nodes `W7.H6.<k>` are opened for every row that scores missing/works/unmeasured and is beatable or matchable,
ranked by user impact: (1) things every page load touches (visual-fidelity, scroll, input latency), (2) daily shell
ergonomics (omnibox, text editing, clipboard, hidpi), (3) differentiators (mb-per-tab, cold-start, blocking, a11y, consent),
(4) the rest. Long-tail rows are tracked, not scheduled here.

## First run (2026-11-28, chrome_ver=145.0.7632.116, `python3 scripts/human-ux.py`, numeric rows: 6 corpus sites x 3 runs, Chrome pin and manuk measured back-to-back on the same box)
Scores: works 19, missing 11, unmeasured 2, beats-Chrome 1. Full table: `target/human-ux/rows.tsv` (not committed; re-run the command).
- **beats-Chrome**: mb-per-tab — manuk 281 MB vs Chrome process-tree RSS 1609 MB (ratio 0.17; Chrome figure includes browser+GPU+network processes, manuk's is one process: state both). Target <=0.5x met.
- **Losing**: cold-start — manuk 15.77 s vs Chrome 3.58 s median (GUI path, includes the H1 spin-prone settle); visual-fidelity usable 25.0-26.1% / broken 43.5-47.9% (H1 GUI-path band; target usable>=60); scroll-smooth worst site 92 ms (median 2.65-3.04 ms ok).
- **missing**: hidpi, ime, spellcheck, autofill, pdf, print, crash-isolation (check finds no renderer-process code — may be a pattern miss), extensions, sync; drm not-reachable by design.
- **Caveats**: `code` rows are presence evidence only (`works` means "implemented in source", not "feels like Chrome"); password-mgr/agent-consent patterns are loose. Gate-can-go-red: hidpi/ime rows are red today, and a bogus pattern against audio.rs flips works->missing (checked).
- Follow-ups opened in GRAPH.tsv: W7.H6.1 cold start, .2 hidpi, .3 scroll worst site, .4 input-latency/warm-start probes, .5 crash isolation, .6 IME. (visual-fidelity is owned by W7.H5.)

## Amendment 2026-12-10 (W7.H9.d)

`text-edit` and `clipboard` moved from presence checks (`code`, capped at `works`) to behaviour probes (`probe`), as the
rubric's own rule for presence rows allows. The expectation (`TEXTEDIT_EXPECT` in `scripts/human-ux.py`) was fixed before
the first probe run and is not tuned to results. Scoring: `matches-Chrome` = manuk and the Chrome pin both meet it and agree;
`works` = manuk meets it, Chrome does not or they disagree; `missing` = manuk fails it. Arms: `manuk textedit-probe`
(shell/src/text_probe.rs, engine key path `Page::press_key`/`dispatch_key_mods`, not the GUI's own key handler) and
`scripts/ux-probe-textedit-chrome.mjs`. Recorded on the pin `chrome_ver` (145.0.7632.116).
First measurement (3 runs each, identical every run): text-edit missing (manuk value "hello world again", caret 17, Backspace
ignored in `<input>`); clipboard missing (Ctrl+V into `<input>` leaves "XY"; Ctrl+C copy matches Chrome). Follow-ups W7.H9.d.a-c.

# Recovery of parked work-in-progress

One section per parked branch. Every file in the stash gets one disposition.

## wip/h1aa-unrelated-wip (stash 3f2c550b0, parked 2026-12-11 06:18, base 8f4ba6d9c) — W7.WIP.1

The parked media work was W7.H8.a (long clips), .b (Opus/Vorbis), .c (frame pacing) and .d (MSE High/Main), none of
it in HEAD. It is landed by the `W7.WIP.1` commit. chrome_ver=145.0.7632.116.

Landed from a local clone, not a `git worktree`: `tick.sh` cannot commit from a worktree (W7.S5.t.media_demux.20261211.b).
The shared tree was never stashed, popped or checked out to the branch. The stash and branch are kept.

### Tracked diff (27 files)

| file | disposition | detail | red-then-green |
|---|---|---|---|
| `Cargo.lock` | LANDED-NOW | only the `opus-pure` 0.2.6 entry (+7 lines). The stash's `windows-sys` version churn is not carried: cargo does not need it | `audio_decode` (below) |
| `agent/src/lib.rs` | LANDED-EARLIER | 07fe65d52 (W7.P1.a.a) holds the same rustfmt reflow of `process_cpu_ms` | - |
| `docs/sprint/LEDGER.tsv` | LANDED-NOW | 22 cost-ledger rows from 2026-12-10/11 appended; none was in HEAD | row-presence check: 22 missing before, 0 after |
| `docs/sprint/MEDIA-H8.md` | LANDED-NOW | the W7.H8.f decoder-survey section (its data, MEDIA-H8F.tsv, landed in 106b71e80; the prose did not) | section-presence: absent in HEAD before this commit |
| `docs/sprint/MEDIA-H8.tsv` | LANDED-NOW | re-measured on the merged code instead of copying the 12-10 rows: 7/7 real files, fixtures all PLAY | `media-bench.py --selftest`: corrupt file goes red |
| `docs/sprint/w7/fuzz-corpus.tsv` | LANDED-EARLIER | all 8 rows in 423da996e (OWNER-1213) | - |
| `docs/sprint/w7/fuzz-results.tsv` | LANDED-EARLIER | all 8 rows in 147caf96b (W7.S5.e.b.a) | - |
| `docs/wiki/INDEX.md` | SUPERSEDED | generated file; `scripts/wiki-index.sh` regenerates it from the topic files in this commit | - |
| `docs/wiki/media-pipeline.md` | LANDED-NOW | W7.H8.a-d notes, merged after HEAD's W7.S5.t parser section | - |
| `engine/css/src/animation.rs` | LANDED-EARLIER | byte-equal to HEAD; landed in 69506bbfb (W7.J1.b) | - |
| `engine/js/src/lib.rs` | LANDED-NOW | W7.H8.d: OS-decoder flag | `g_mse_join`/`g_mse_high` |
| `engine/js/src/mse_js.rs` | LANDED-NOW | W7.H8.d: Main/High playable only with the OS decoder | removing the `4d\|64` arm: red (`its-high:false`) |
| `engine/js/src/sm/dom_bindings.rs` | LANDED-NOW | W7.H8.d: `__mseOsDecoder` | `g_mse_high` |
| `engine/js/src/sm/event_loop.rs` | LANDED-NOW | W7.H8.d: `canPlayType` follows the same answer | `g_mse_high` (`cpt-high`) |
| `engine/media/Cargo.toml` | LANDED-NOW | W7.H8.b: `opus-pure` under feature `audio` | `audio_decode` |
| `engine/media/examples/media_bench.rs` | LANDED-NOW | W7.H8.a: frame index + peak RSS | `media-bench.py --long` |
| `engine/media/src/audio.rs` | LANDED-NOW | W7.H8.b: Opus and WebM-Vorbis decode | reverting `can_decode`: `audio_decode` red |
| `engine/media/src/osdec.rs` | LANDED-NOW | W7.H8.a: windowed decode | `media-bench.py --long` |
| `engine/media/src/playback.rs` | LANDED-NOW | W7.H8.a lazy timeline + W7.H8.c pacing, merged with HEAD's W7.H8.e.a.c decode budget (both kept) | lazy off: `--long` 219 frames, seek FAIL, 390 MB (red; on: 1253, ok, 173 MB). `PACE_MAX_LATE=0`: 60 fps drops 12-20 of 300 (red; on: 0-3) |
| `engine/media/tests/audio_decode.rs` | LANDED-NOW | W7.H8.b tests | red with `can_decode` reverted |
| `engine/page/src/lib.rs` | LANDED-NOW | W7.H8.d: forwards the flag to the JS engine | `g_mse_high` |
| `engine/page/tests/g_animation_events.rs` | LANDED-EARLIER | 69506bbfb (W7.J1.b); HEAD differs only by rustfmt | - |
| `scripts/media-bench.py` | LANDED-NOW | W7.H8.a: `--long` gate | red/green as under playback.rs |
| `shell/src/a11y_bridge.rs` | LANDED-EARLIER | byte-equal to HEAD; landed in 5cce56300 (W7.H4.b.a) | - |
| `shell/src/media.rs` | LANDED-NOW | W7.H8.d: `g_mse_high` append-loop gate | red with the `4d\|64` arm removed |
| `shell/src/ux_probe.rs` | LANDED-EARLIER | 5cce56300; 828c394e4 (W7.H6.5.c) then added to it, nothing from the stash is missing | - |
| `tests/wpt/src/main.rs` | LANDED-NOW | W7.R3.b settle fix (also kept as W7R3B-FIX.patch in a84899649) | `w7r3b-gate.sh` green; `--mutate` red (`tree-divergence-302`) |

### Untracked third parent (7 files)

| file | disposition | detail | red-then-green |
|---|---|---|---|
| `docs/sprint/MEDIA-H8-long.tsv` | LANDED-EARLIER | 5cce56300 (identical blob); re-measured here, unchanged | - |
| `docs/sprint/W7.H8.a-commit-msg.txt` | LANDED-EARLIER | 5cce56300 (identical blob) | - |
| `docs/sprint/W7.H8.b-commit-msg.txt` | LANDED-EARLIER | 5cce56300 (identical blob) | - |
| `docs/sprint/W7.H8.c-commit-msg.txt` | LANDED-EARLIER | 5cce56300 (identical blob) | - |
| `docs/sprint/W7.H8.d-commit-msg.txt` | LANDED-EARLIER | 5cce56300 (identical blob) | - |
| `engine/media/tests/data/h264-high-frag.mp4` | LANDED-NOW | fixture for `g_mse_high` | `g_mse_join` includes it at compile time |
| `scripts/w7r3b-gate.sh` | LANDED-NOW | gate for the W7.R3.b fix | itself: green, and `--mutate` exits 1 |

## wip/h8a-others (stash 57fbccb31, parked 2026-12-10 12:29, base 2e4b09a65) — W7.WIP.2

Parked work from W7.H6.1.a.a.a (`<html>` class flips) and CONC.3.a (Groq driver), plus bookkeeping rows.
chrome_ver=145.0.7632.116. Gate: `python3 -I scripts/wip-recovery-check.py wip/h8a-others`.

No file under `engine/` or `tests/wpt` lands, so the `W7.WIP.2` commit is a direct commit, not a `tick.sh` one.
The shared tree was never stashed, popped or checked out to the branch. The stash and branch are kept.

### The `<html>` shortcut was re-measured before it was retired

`manuk render <wikipedia Alan_Turing> --gui-path` with `MANUK_INCR_VERIFY=1`, HEAD with and without the parked
`engine/css` hunks, alternating, live page, 2026-12-13:

| binary | run | incremental-vs-full mismatch | `<html> changed` full-pass fallbacks |
|---|---|---|---|
| HEAD | 1 | 0 | 2 |
| HEAD + shortcut | 1 | 28 nodes | 0 |
| HEAD | 2 | 0 | 2 |
| HEAD + shortcut | 2 | 28 nodes | 0 |

The shortcut does remove the two full passes, but leaves 28 nodes with stale style. W7.H6.1.a.a.a.a.a (TODO) owns
the missed selector shape; the diff and its unit test stay on the branch.

### Tracked diff (11 files)

| file | disposition | detail | red-then-green |
|---|---|---|---|
| `bench/conc/layer2.py` | SUPERSEDED | 423da996e (OWNER-1213) PARKED CONC.3 and CONC.3.a; no Groq smoke ever ran. Reopening CONC.3.a can take the numbered-credential fallback from the branch | - |
| `tests/sprint/test_conc3_drivers.sh` | SUPERSEDED | 423da996e: the offline gate of that fallback only | - |
| `docs/sprint/LEDGER.tsv` | LANDED-NOW | 28 cost-ledger rows from 2026-12-10 appended; none was in HEAD | recovery check: 28 missing before, 0 after |
| `docs/sprint/w7/fuzz-corpus.tsv` | LANDED-EARLIER | all 8 rows in 423da996e | recovery check |
| `docs/sprint/w7/fuzz-results.tsv` | LANDED-EARLIER | all 8 rows in 147caf96b | recovery check |
| `docs/wiki/INDEX.md` | SUPERSEDED | generated file; its one new entry indexes the retired wiki section | - |
| `docs/wiki/incremental-restyle-reuse-by-fingerprint.md` | SUPERSEDED | 535b2b8ff: HEAD's section records that the shortcut is not in and why; the parked text describes it as working | - |
| `engine/css/src/incr.rs` | SUPERSEDED | 0d5b6a723 keeps transitioning and animating nodes incremental, which exposes the shortcut's 28 stale nodes (table above); HEAD keeps the full-pass fallback | mismatch 28 with, 0 without (2/2) |
| `engine/css/src/lib.rs` | SUPERSEDED | 0d5b6a723, as above (`html_style_unmoved`) | as above |
| `engine/css/src/stylo_engine.rs` | SUPERSEDED | 0d5b6a723: the two "abort" trace lines belong to abort paths it removed; the walked-count trace and unit test belong to the retired shortcut | as above |
| `engine/page/src/lib.rs` | SUPERSEDED | 607464d57 (W7.H7.a.a) profiled and fixed scroll-frame paint; this hunk is only an unconditional per-frame timing `eprintln!` | - |

### Untracked third parent (2 files)

| file | disposition | detail | red-then-green |
|---|---|---|---|
| `docs/sprint/W7H6.1.a.a.a-commit-msg.txt` | SUPERSEDED | 0d5b6a723: the message describes the shortcut retired above, so it never gets a commit | - |
| `docs/sprint/W7H6.1.a.a.a-reflow-cost.tsv` | LANDED-NOW | the baseline W7.H6.1.a.a.a.a's gate and notes cite; it was not in HEAD | recovery check: absent before, identical blob after |

## wip/w7s4cb-foreign (stash ae79d28b5, parked 2026-12-11 13:01, base e2938f1b7) — W7.WIP.3

The whole stash is `cargo fmt` output: for each of the 7 files, `rustfmt --edition 2021` of the base version is
byte-equal to the stash version. No feature or fix was parked here, so there is nothing to land and no `tick.sh`
commit; `W7.WIP.3` is a docs-only commit. HEAD already holds all 7 files in formatted form.
chrome_ver=145.0.7632.116. Gate: `python3 -I scripts/wip-recovery-check.py wip/w7s4cb-foreign`.

The format-only claim, re-runnable (prints nothing when it holds):

```sh
for f in $(git diff --name-only e2938f1b7 wip/w7s4cb-foreign); do
  cmp -s <(git show e2938f1b7:$f | rustfmt --edition 2021 --emit stdout -q) <(git show wip/w7s4cb-foreign:$f) || echo "$f"
done
```

The shared tree was never stashed, popped or checked out to the branch. The stash and branch are kept.

### Tracked diff (7 files; the stash has no untracked third parent)

| file | disposition | detail | red-then-green |
|---|---|---|---|
| `mcp/src/session.rs` | LANDED-EARLIER | 5cce56300 (W7.H4.b.a) holds the same reflow; later commits added to the file | recovery check: 0 of 6 stash lines missing |
| `shell/src/a11y_bridge.rs` | LANDED-EARLIER | byte-equal to HEAD; 5cce56300 | recovery check |
| `shell/src/gui.rs` | SUPERSEDED | 8b82ddb7d (W7.S6.a.c.a) applied the same reformat and reworded one comment (`locked keyring` to `locked secret store`); that comment is the only one of 147 stash lines not in HEAD | recovery check reads red (1 of 147) if this row says LANDED-EARLIER |
| `shell/src/spell.rs` | LANDED-EARLIER | byte-equal to HEAD; 5cce56300 | recovery check |
| `shell/src/ux_probe.rs` | LANDED-EARLIER | 5cce56300; 828c394e4 (W7.H6.5.c) then added to it | recovery check: 0 of 80 stash lines missing |
| `store/src/prompt.rs` | LANDED-EARLIER | byte-equal to HEAD; 5cce56300 | recovery check |
| `store/tests/w7h9b_prompt.rs` | LANDED-EARLIER | byte-equal to HEAD; 5cce56300 | recovery check |

## wip/W7.T0.b.a-foreign-wip (stash 8e5f2f88d, parked 2026-12-12 08:06 by W7.H1.b.a.b, base 4f091db3c) — W7.WIP.4

Parked by W7.H1.b.a.b and never restored (OWNER-1213). The tracked diff is the W7.T0.b.a port of `dom_bindings.rs`
and its companions; the untracked third parent (8e5f2f88d^3) holds the W7.T0.b.a.a `css_host.rs` and five more files.
Nothing from this branch is in HEAD except the two files recorded LANDED-EARLIER. Those two were landed by W7.WIP.1
(dec15ddc5) with identical blobs; the rest is parked and the owner lands it.

Disposition meaning: **PARKED-OWNER** = not landed here, the stash keeps it (the branch is the durable copy), and the
named graph node lands it with its own gate. The shared working tree was never stashed, popped or checked out to the
branch. The stash and branch are kept. chrome_ver=145.0.7632.116.

Gate: `python3 -I scripts/wip-recovery-check.py wip/W7.T0.b.a-foreign-wip`.

### Untracked third parent (6 files)

Red-on-HEAD evidence was taken in a clean worktree at HEAD 62cbaca47 (`cargo test --no-fail-fast -p manuk-page
--features stylo,spidermonkey --test ...`, chrome_ver=145.0.7632.116). The three tests are not run by the wall
from the tree (they are not in it); the numbers say what the owners must turn green.

| file | disposition | detail | red-then-green |
|---|---|---|---|
| `engine/js/src/css_host.rs` | PARKED-OWNER | W7.T0.b.a.a: the new `css_host.rs` (0 `mozjs::`) that the parked `dom_bindings.rs` hunk re-exports; needs the tracked W7.T0.b.a diff | - |
| `engine/media/tests/data/h264-high-frag.mp4` | LANDED-EARLIER | dec15ddc5 (W7.WIP.1), identical blob df83cf30 | recovery check: in tree equals the stash copy |
| `engine/page/tests/w7h53aa_mask_var.rs` | PARKED-OWNER | W7.H5.3.a.a: `mask: var(--un-icon)` test. On HEAD 2 of 3 pass; `var_mask_shorthand_is_applied` RED (`left: 0, right: 1`). The fix is in the stash's `engine/css` tracked diff | - |
| `engine/page/tests/w7h53ab_atom_feed.rs` | PARKED-OWNER | W7.H5.3.a.b.a: namespaced Atom feed through DOMParser. On HEAD RED (`expected perr:0, got: -`). The fix is the XML sink hunk in the stash's `engine/html` tracked diff | - |
| `engine/page/tests/w7h8eaa_hero_video.rs` | PARKED-OWNER | W7.H8.e.a.a.b: github hero `<video>`. On HEAD 4 of 5 pass; `real_github_rules_give_video_a_box` RED (`got 0x0`). The fix (`cq_units_as_viewport`) is in the stash's `engine/css/src/stylo_engine.rs` | - |
| `scripts/w7r3b-gate.sh` | LANDED-EARLIER | dec15ddc5 (W7.WIP.1), identical blob 0231b18a | recovery check: in tree equals the stash copy |

### Tracked diff (10 files)

Every tracked file of the stash is the W7.T0.b.a working-tree diff (plus the rustfmt-only `fuzz/Cargo.lock`), so each
is PARKED-OWNER to W7.T0.b.a until that node lands it from this branch.

| file | disposition | detail | red-then-green |
|---|---|---|---|
| `docs/sprint/LEDGER.tsv` | PARKED-OWNER | W7.T0.b.a: cost-ledger rows in the stash | - |
| `engine/css/src/lib.rs` | PARKED-OWNER | W7.T0.b.a, and carries the W7.H5.3.a.a and W7.H8.e.a.a fixes | - |
| `engine/css/src/stylo_engine.rs` | PARKED-OWNER | W7.T0.b.a, and carries the W7.H5.3.a.a and W7.H8.e.a.a fixes | - |
| `engine/css/src/transition.rs` | PARKED-OWNER | W7.T0.b.a | - |
| `engine/html/src/lib.rs` | PARKED-OWNER | W7.T0.b.a, and carries the W7.H5.3.a.b XML sink hunk | - |
| `engine/html/src/sink.rs` | PARKED-OWNER | W7.T0.b.a, and carries the W7.H5.3.a.b XML sink hunk | - |
| `engine/js/src/lib.rs` | PARKED-OWNER | W7.T0.b.a | - |
| `engine/js/src/sm/binding_glue.rs` | PARKED-OWNER | W7.T0.b.a: 96-slot pool replaced by one generic trampoline | - |
| `engine/js/src/sm/dom_bindings.rs` | PARKED-OWNER | W7.T0.b.a: removes the css/crypto/viewport hooks (-390 lines) | - |
| `fuzz/Cargo.lock` | PARKED-OWNER | W7.T0.b.a: rustfmt/lock churn | - |

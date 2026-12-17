# USABLE.1.b — apnews (h10) 60 s harness timeout (2026-12-15, chrome_ver=145.0.7632.116)

Gate (scripts/human-scorecard.py h10 not engine:timeout in 3/3) NOT met; node BLOCKED. WIP on branch `wip/USABLE.1.b`.

## Finding: the page is not stuck, it is slow — a finished document at 67-89 s
`manuk render https://apnews.com/ --gui-path` returns (content height 25468 px, 20k chars of text) in 67-89 s wall,
rss 2.1-2.8 GB, 8 runs. The scorecard's 60 s cap converts that into `engine:timeout`. 28k nodes, 29-32 sheets.
Time (RUST_LOG=info, one run): whole-document cascade ~37 s + layout ~7 s over ~28 restyles (3-5 s cascade each when
the sheet set or DOM changed, 0.3 s otherwise); the rest is JS and network.
Where the restyles come from (caller lines): 30 forced reflows from geometry reads in 4 script rounds (35 s in the
first baseline run); `fetch_and_apply_stylesheets` repeated 5x back to back (~5 s each) from the dynamic-script rounds
inside `settle_async`->`pump_page_fetches` (load_deadline is None there, so the between-rounds bound never applied);
post-load stylesheet + image-load restyles (~5 s each) in shell/src/main.rs.

## Attempts (all on wip/USABLE.1.b, NOT landed: no measurable gain beyond noise of +-10 s)
1. Per-document cumulative forced-reflow budget (10 s, `MANUK_REFLOW_PAGE_BUDGET_MS`), gate
   g_forced_reflow_page_budget.rs (red under mutation, green restored). Forced reflows 30 -> 7; run time 86/69/89 s.
2. `fetch_and_run_dynamic_scripts` breaks between rounds past `load_deadline` (unit test red under mutation).
3. `pump_page_fetches` lends its own deadline to those rounds. Settle phase 30 s -> ~28 s; 3 runs 79/67/71 s.
Each cut was real, but the next whole-document restyle took its place: the cost is the 3-5 s whole-document cascade itself.

## Hypothesis for the follow-up (not verified)
`stylo_engine.rs` disables the incremental cascade when `dom.all_shadow_roots()` is non-empty (`incr_on`); apnews uses
custom elements (console shows connectedCallback of a Leaderboard element). If it has shadow roots every restyle is a
full 28k-node cascade. Verify first (log `all_shadow_roots().len()`), then either support incremental restyle with
shadow roots or cache the per-sheet stylist rebuild (cascade is 2.4-5 s when n_sheets changes, 0.3 s otherwise).

## USABLE.1.b.a (2026-12-16, chrome_ver=145.0.7632.116): shadow-root hypothesis REFUTED; gate NOT met; node BLOCKED
Work saved on branch `wip/USABLE.1.b.a` (a stash commit: tree = engine/css/src/incr.rs + stylo_engine.rs).
- **Shadow roots: no.** `MANUK_INCR_TRACE` on apnews: `shadow_roots=0 incr_on=true` on every one of 55 passes. The
  incremental cascade is on; the hypothesis in the parent note is wrong.
- **Where the 2.5 s passes come from.** Not full cascades (those are ~8 and cost 2.5-3 s). ~25 *incremental* passes walk
  ~10k elements: `incr_plan` names two whole subtrees (`.Page-header-stickyWrap` 13.7k nodes, `.Page-content` 10.8k nodes) as
  roots although nothing in them changed (fp_changed=false, not in `extra`). They come from sibling expansion
  (`cache_sib & SIB_LATER`): an ad inserted under `.Page-body` makes every later sibling a root, because the Stylo path
  passes `settle = None` (every sibling candidate becomes a whole-subtree root) and the sheets contain a bare sensitive
  compound with a descendant part (`.Page-twoColumn .Page-main * ~ * .PageList-header-alternativedivider`, so
  `all` and `deep_all` are true). Cascade total on one traced run: 72.8 s of ~100 s wall over 297 passes, 25 of them > 1 s.
- **What was built (on the branch, correct, unit-tested, no effect on apnews wall: 100-112 s vs 104-105 s before, load 3.5-5.7)**:
  1. `SibKeys::deep` carries the selector's subject key; a deep candidate whose subtree holds no possible subject settles
     alone (Minimal path; test `bare_deep_sibling_compound_does_not_rewalk_subtrees_without_a_subject`, red when mutated).
  2. Stylo path: `incr_plan_ex` returns `prunable` roots (sibling-only changes, fingerprint split into own/neighbour halves,
     sheet-rule hits); the walk skips a prunable root's subtree when its own `ComputedStyle` came out equal
     (`PRUNED_SUBTREES`; test `a_sibling_whose_style_did_not_move_keeps_its_subtree_unwalked`). ~90 small roots/pass pruned.
  The two big roots stay: both ARE `deep_candidate` by the loose key test, so they are walked whole. Nothing landed.
- **Pre-existing failure found**: `cargo test -p manuk-css --features stylo --lib html_class_flip_the_minimal_cascade_cannot_see_is_not_reused`
  fails at HEAD (`html::before appears with the class: pass was not incremental`), independent of this work.
- **Next (USABLE.1.b.a.a)**: make the deep test exact instead of loose: a deep sensitive compound `L ~ n` / `:nth-*` only
  moves n's descendants if n's match status changed, so test that with real selector matching on n (before/after the
  mutation) instead of by tag/class key; or, in the Stylo path, restyle a deep candidate alone first and walk its subtree
  only if its style moved AND a descendant could match the subject. Then cherry-pick the branch.

## USABLE.1.b.a.a (2026-12-16, chrome_ver=145.0.7632.116): exact deep test built, apnews gate NOT met; BLOCKED
Branch `wip/USABLE.1.b.a.a` (= wip/USABLE.1.b.a + `SibKeys::deep` left key: an earlier unmoved sibling matching `L` proves `L ~ n` status unchanged). Unit tests pass (minimal 67, stylo 100; the earlier stylo failure no longer reproduces); loosening it turns `exact_sibling_status_spares_subtrees_when_an_earlier_sibling_stays` red.
On apnews the big roots remain with `sib_only=true extra=true selfish=true fp_changed=false` (sizes 13717/26244/10898), so they are named by another expansion, not by deep_candidate. Wall: 3 runs hit a 200 s timeout at load 10-13 (fuzzers running), not informative.

## USABLE.1.b.a.a.a (2026-12-16, chrome_ver=145.0.7632.116): big sibling re-walks gone, apnews still times out; BLOCKED
Branch `wip/USABLE.1.b.a.a.a` (commit c220b892d; includes wip/USABLE.1.b.a + wip/USABLE.1.b.a.a). Not landed.
- **Which expansion named the roots.** On the trace of this tree the 13.7k/10-11k roots had `sib_only=false extra=false`:
  deep candidates from the sibling expansion. The deep entries reaching them came from two selector shapes:
  `.Page-twoColumn .Page-main * ~ * .X` (the `*` key matches every node; `.Page-header-stickyWrap` is not under `.Page-main`)
  and `div:nth-of-type(N) > div.TwoColumnContainer7030-container > div:nth-of-type(1) > div.PageListStandardH` (subject key `div`).
- **Built.** (1) Deep entries carry the ancestor keys left of the sibling chain (a node with no ancestor matching them
  cannot be the compound before or after) and the child/descendant chain down to the subject (a descendant is a subject
  only if the chain fits between it and the root, backtracking). (2) The Stylo walk is selective under deep and prune
  roots: below an element whose ComputedStyle AND ComputedValues (`same_style`) came out unchanged it descends only toward
  chain-fitting subjects and `changed` nodes (whose subtree is walked whole). Tests: `a_deep_sibling_root_is_walked_only_toward_its_subjects`,
  `a_deep_compound_needs_its_ancestors_before_it_rewalks_a_subtree`, `a_deep_root_restyles_only_subjects_its_child_chain_reaches`
  (each red under its own mutation: 63 / 64 elements walked, or `<b>` differs from the full cascade). manuk-css minimal 67/67, stylo 103/103.
- **apnews trace.** Elements walked under roots >1000: 197,334 (prior binary's trace) -> 38,266 (selective walk only) -> 21,535
  (with ancestor + chain keys). `.Page-header-stickyWrap` is now a sib_only prune root (no big walk); `.Page-content`
  is still a deep root but is walked selectively (<1000 elements). The remaining >1000 walks are under `.Page-body`
  with `fp_changed=true` (its own attributes changed), which is legitimate. Literal gate item NOT met: `INCR rootwhy size>1000 fp_changed=false`
  lines remain (18x stickyWrap as sib_only, 17x Page-content as deep), because roots are still named; they are just not walked whole.
- **Still slow.** Render wall 74-95 s (4 runs, load 1.9-5.7); `scripts/human-scorecard.py` h10: engine:timeout 3/3 (60.2 s).
  `MANUK_CASCADE_PROFILE=1`, one run, 300 passes, cascade 41.6 s: minimal 16.0 s, has 7.0 s, recover 5.4 s,
  computed 5.2 s, element 3.6 s, unattributed 3.1 s, pseudo 0.9 s, flush 0.3 s. The MinimalCascade `cascade_subtrees` still walks every root's
  FULL subtree (prune/deep roots included) and is now the largest share.
- **Environment note.** Earlier attempts at this node were OOM-killed (rc 137): `/dev/shm/manuk-build/debug-incremental`
  had grown to 9.1 GB (cap 4 GB) and was charged to backseat.slice (MemoryMax 9.6 GB). Flushed with `scripts/ramdisk.sh --flush`.

## USABLE.1.b.a.a.a.b.a — re-measure at load<3 after the minimal-pass prune (2026-12-16, chrome_ver=145.0.7632.116)

Build: target/release/manuk from 11:25 (includes 059cd058d; 04173ca01 only changes `cfg(test)` counters). Each step began at
1-min loadavg < 3 (2.48-2.86; another session's codec_measure/kimi_run still running on the host).

- `scripts/human-scorecard.py` (h10 only, 3 runs): broken engine:timeout 3/3, cold 60.31/60.28/60.26 s. Still red.
- `manuk render https://apnews.com/ --gui-path` untimed, 3 runs: wall 65.3/65.3/66.5 s (user 59.5/59.0/59.2 s, sys 1.8 s,
  0-3 major faults, RSS 2.6-2.7 GB). Gate wall < 50 s not met; same as the 65.9-66.4 s measured at load 7, so the earlier
  figure was not inflated by host load.
- `MANUK_CASCADE_PROFILE=1 MANUK_LAYOUT_PROFILE=1`, 3 runs (wall 67.2/67.6/66.1 s). Phase sums per run
  (target/u1baaaba/sum.py; a log without the profile vars sums to 0 passes):

| phase | run 1 | run 2 | run 3 |
|---|---|---|---|
| cascade total (301-302 passes) | 31.6 s | 31.1 s | 31.1 s |
| . has | 7.5 | 7.3 | 7.2 |
| . recover | 5.9 | 5.7 | 5.6 |
| . computed | 5.3 | 5.3 | 5.4 |
| . minimal | 4.7 | 4.7 | 4.7 |
| . element | 3.8 | 3.8 | 3.8 |
| . unattributed | 3.2 | 3.2 | 3.1 |
| . pseudo + flush | 1.2 | 1.2 | 1.2 |
| layout total (293 passes) | 17.2 s | 17.3 s | 17.1 s |
| . taffy | 15.8 | 15.9 | 15.7 |
| outside cascade+layout | ~18.4 s | ~19.2 s | ~17.9 s |

minimal fell 16.0 s -> 4.7 s, as in USABLE.1.b.a.a.a.b. Six passes per load have computed_ms > 500 ms; they look like full
cascades, about 2.4-2.7 s each. Layout runs taffy at about 0.4 s on nearly every one of the 293 passes, so it is now the
largest single phase. :has (7.3 s) and recover (5.7 s) come next. About 18 s of wall falls outside both profilers
(scripts were 5-6 s in USABLE.1.b.a.a.a.a.a).

## USABLE.1.b.a.a.a.b.a.a — where the apnews wall goes, stage by stage (2026-12-17, chrome_ver=145.0.7632.116)

New: `MANUK_RENDER_PHASES=1 manuk render <url> --gui-path` prints one `RENDER PHASE name=.. ms=.. cpu_ms=..` line per
pipeline stage, from `main` to the page's teardown, so the stages cover the whole wall. `scripts/render-phases.py WALL LOG ...`
charges each CASCADE/LAYOUT PROFILE line to the stage it ran in, and prints `other` = stage − cascade − layout and
`idle` = stage − process CPU (all threads, from /proc/self/stat). Raw logs are in target/u1baaabaa/ (run.sh waits for 1-min load < 3).

**Gate.** The named stages cover 98.6 / 98.6 / 98.6 % of the external wall in runs m1-m3 (and 99.2 % x3 on the earlier base, and 98.1-98.2 % x3 on
c1-c3). The ~0.9 s left over is exec, mozjs init before `main`, and exit. A run with the profile off (`off1`, `coff`) attributes 0.0 %.
Deleting one stage line from m1's log drops it to 70.3 %, so the check can fail.

**⚠ Base regression found along the way.** With origin/main at 6bd29c75a, `manuk render https://apnews.com/ --gui-path` writes a
**blank** page: c1-c3 PNGs have 14 colours (the earlier base had ~27k), are 436 KB instead of 7.5 MB, raster takes 27 ms, and the wall is 49-52 s.
`MANUK_NO_SOLVE_MEMO=1` restores the content (30-34k colours); `MANUK_NO_PASS_MEMO=1` does not. So the layout solve memo from
a3ef60366 (USABLE.1.b.a.a.a.a.a.a) is what blanks the page, and its "taffy 15.6 s -> 2.7 s" speedup comes with output that is wrong.
The measurement of record is therefore m1-m3, with `MANUK_NO_SOLVE_MEMO=1` (correct render): wall 61.8 / 65.8 / 65.7 s.

| stage (m1-m3, s) | wall | cascade | layout | other | idle (wall − CPU) |
|---|---|---|---|---|---|
| prefetch_document (network) | 2.0-4.3 | 0 | 0 | 2.0-4.3 | 1.8-4.0 |
| blocking scripts + first cascade (12 cascade passes) | 14.4-14.7 | 9.3-9.4 | 3.3-3.4 | 1.8-1.9 | 0 |
| deferred scripts | 2.9-3.0 | 0.8 | 1.2 | 0.9-1.0 | 0 |
| DOMContentLoaded | 5.8-6.4 | 1.7-1.9 | 2.5-2.8 | 1.6-1.7 | 0 |
| settle_async (8 s cap; 262 cascade / 257 layout passes) | 17.5-19.3 | 5.3-5.8 | 5.7-5.8 | 6.5-7.8 | 1.6-2.5 |
| load event | 6.0-6.1 | 1.8-1.9 | 2.4 | 1.8-1.9 | 0 |
| external stylesheets (2 cascade passes, ~2.5 s each) | 6.1 | 4.9 | 0.5 | 0.7 | 0 |
| images: fetch + decode + apply (532 images) | 4.7-5.1 | 1.1-1.2 | 2.1-2.2 | 1.5-1.8 | 0.2 |
| paint/raster + PNG write | 0.9 | 0 | 0 | 0.9 | 0 |
| **total** | 60.9-64.9 | 25.0-25.7 | 18.0 | 17.9-21.3 | 3.6-6.8 |

What is outside cascade and layout (17.9-21.3 s): network idle before the document arrives, 1.8-4.0 s; settle_async
script/timer CPU, ~5 s, plus 1.6-2.5 s of idle waits inside its 8 s window; 1.6-1.9 s of script per lifecycle stage (blocking,
DCL, load), 0.9 s deferred; 1.5-1.8 s of image decode/apply; 0.7 s stylesheet apply; 0.9 s raster+PNG. Two findings worth acting on:
(1) after load, `fetch_and_apply_stylesheets` triggers 2 cascade passes that cost 4.9 s and re-applies 3 sheets that the
gui-path prefetch had presumably already applied; (2) settle_async makes 262 cascade + 257 layout passes, so about 11 s of
cascade+layout comes from roughly one restyle per timer tick.

## USABLE.1.b re-dispatch (2026-12-17, chrome_ver=145.0.7632.116): main-thread sampling profile of apnews

The loop re-dispatched the parent from a diverged local main; origin keeps it BLOCKED (open work is in its children).
Before that was noticed, a sampling profile was taken, which no earlier node had (perf is blocked: `perf_event_paranoid=4`).
- **Method.** Unstripped build (`CARGO_TARGET_DIR=target/prof CARGO_PROFILE_RELEASE_STRIP=false CARGO_PROFILE_RELEASE_LTO=false
  CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16`, 4 min). gdb launches the render (yama `ptrace_scope=1` allows a parent tracer),
  and a shell loop sends SIGWINCH every 0.3 s; `handle SIGWINCH stop print nopass` (note that `noprint` implies `nostop`).
  Each stop dumps `thread apply all bt 40`. Scripts, the 217 samples and a matching `MANUK_NET_TRACE` are in `target/u1b-prof/`
  (`an.py samples.txt manuk` gives inclusive counts; `callers.py samples.txt <regex>` gives call chains).
- **Engine caveat.** The binary was built from the shared tree: local main plus the 5e415ca8f css WIP. It lacks 317047b2d
  (iframe slot eviction), a3ef60366 (layout solve memo) and 27c91b101. Shares on origin/main will differ. The cascade code
  named below is byte-identical on origin.
- **Main thread busy in 206 of 217 samples.** `cascade_via_stylo_sized` 111. Inside it: `fold_effective_opacity::walk` **32**
  (29 of them in `Arc::make_mut` -> `ComputedStyle::clone` -> `Vec::clone`), `to_computed_style` thread-local HashSet 18,
  Stylo `from_str` 8, `:has` winners 5. `container_query_recascade` 33 (it calls the cascade again). Layout (taffy grid
  intrinsic track sizing) ~60. JS ~33. Of all 284 cascade/layout passes, 28 are forced reflows (`MANUK_NET_TRACE` `reflow forced`),
  and their full layouts cost 11.4 s on this binary.
- **Why the fold is hot.** 5e415ca8f made the fold clone a style only when the fold changes it. But every element under a
  translucent ancestor still gets a whole-`ComputedStyle` deep copy (custom-property `Vec` included) on **every** pass,
  even when neither its input Arc nor its ancestors' opacity moved. The fix has the same shape as `RecMap`: keep
  (input Arc, parent effective opacity, output Arc) per node and reuse the output when the input is `ptr_eq` and the parent
  value is equal. Filed as USABLE.1.b.b.

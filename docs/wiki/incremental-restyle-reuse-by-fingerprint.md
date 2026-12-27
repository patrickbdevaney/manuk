# Incremental restyle: reuse a node's style when its fingerprint did not move

> Landed PERF.1.2.b (cascade phase down on script-heavy pages; settle bar NOT met: see docs/sprint/PERF.md "PERF.1.2.b").
> Gates: `incr::tests::incremental_minimal_cascade_equals_full_after_mutations`,
> `stylo_engine::incr_tests::incremental_restyle_equals_full_cascade_after_mutations`, `MANUK_INCR_VERIFY=1`.

## Mechanism (engine/css/src/incr.rs, lib.rs `cascade_incremental`, stylo_engine.rs `IncrCache`)

- A node's walk result is a function of its own element data, its ancestors', its siblings' (only for sheets with sibling combinators or
  structural pseudo-classes), the sheets and the viewport. So the previous pass's per-node results are kept (thread-local, keyed by a hash
  of viewport + quirks + every sheet source) and only the subtrees of nodes whose **fingerprint** moved are re-walked.
- The fingerprint is computed from the `Dom` (tag, attrs, hover/focus/active, parent id; neighbour ids / has-children only when the sheet flags
  ask), NOT from the dirty bits: the bits are cleared by other consumers and a mutator that forgot `mark_dirty` would be an invisible stale style.
- A re-walked subtree inherits from its parent's *cached* entry; removed nodes are dropped from the cache; the Stylo path also keeps each
  element's `ComputedValues` so a re-walked root inherits from the real parent value.
- Whole-map passes (`:has`, MinimalCascade property recovery, effective opacity, legacy block align, shadow fill) are not incremental: they
  run on a clone of the post-walk map through the one `finish_passes` function the full cascade also calls, so the two cannot drift.
- Falls back to the full cascade: sheet list / viewport changed, `<html>` moved (root font size feeds `rem`), shadow DOM, > 1/3 nodes moved,
  animation or transition in flight (the Stylo path aborts and redoes the pass in full), container-query re-pass.

## Gotchas

- Descendant/child combinators and `:lang` depend on ancestors without the ancestor's computed style changing, so a changed node re-walks its
  WHOLE subtree; "recompute only if the parent's computed style changed" would be wrong.
- The profiler counts cascade time as `cascade`, not `settle`: a faster cascade does not move the settle bar.
- Cost of an incremental pass is dominated by the 32 ms cache clone on a 19k-node page; most remaining full passes are sheet-list changes.

## PERF.1.2.b.a: what a pass can now reuse across (chrome_ver=145.0.7632.116)

- **Sheet list moves.** The cache holds the sheets (not just hashes). A pass reuses it when the list differs only by sheets that appeared or
  vanished (LCS on source hash, `sheet_diff`); the elements those sheets' rules can match (`appended_matches`, our selector matcher over the
  moved sheets only) are re-walked, nothing else. A moved sheet with `@import/@layer/@scope/@container/@property/...` is never layered
  (full pass); `@keyframes` and `@counter-style` are safe (a pass with an animating element is never cached; `@counter-style` defines a name).
  Sibling flags may not GROW across a move (the fingerprint's shape would change).
- **Two cache slots** (`INCR_SLOTS`): the page's own callers disagree on the sheet list (some rebuild it from inline `<style>` only), so passes
  alternate between two lists. `incr_pick` takes the slot with the smallest sheet diff; a slot a pass did not consume is kept.
- **Sibling expansion by side.** Sheet flags are bits: `+ ~ :nth-child :nth-of-type :first-of-type` read the siblings BEFORE the subject (the
  LATER ones move), `:nth-last-* :last-of-type` the ones after (EARLIER), `:only-of-type` both, `:first/:last/:only-child` need only the
  neighbours (already moved through their prev/next ids in the fingerprint). Wikipedia's `:nth-*` used to expand every sibling of a changed node.
- **`<html>` class flips** (`client-nojs` -> `client-js`, feature flags) no longer force a full pass. When only the class list changed, the
  elements matched by rules that look at a changed class (`matches_mentioning`, evaluated with `<html>`'s class as it was AND as it is, via
  `CLASS_OVERRIDE`: a rule that stopped matching must restyle too) are re-walked, and `<html>` itself is restyled alone
  (`style_of_root_alone`): if its style is unchanged it counts as clean. A parsed-vs-textual `.token` count bails if the parser dropped a rule
  naming a changed class. Pointer/focus state on `<html>` is part of the snapshot, so a state change is still a full pass.
- Gotcha: matching "what changed" only in the NEW dom misses the nodes whose rule stopped matching (the old class is gone); that was the first
  INCR MISMATCH this found (Alan_Turing, `li#ca-bookmark`).
- The Stylo path has its own check (below): there the MinimalCascade's answer is necessary, not sufficient.

## A starting transition/animation no longer aborts the incremental pass; a running one no longer turns it off (W7.H6.1.a.a.a.a)

On wikipedia Alan_Turing `--gui-path` a `<button>` transition aborted the incremental stylo pass (`abort_incr` -> full redo), and while
any real-time transition ran `incr_on` was false, so every later pass was full too (~0.9 s each). Now: the transition/animation
sampling runs inline in the incremental walk; a real-time transition's node is added to the next pass's `extra` (dirty roots) via
`transition::running_realtime_nodes`, and does not make the pass `dynamic` (virtual-clock transitions still do). The published
before-change table is `parent_cv` overlaid with `next_prev`. Forced-reflow cascade 4.46 s -> 2.32 s (docs/sprint/W7H6.1.a.a.a.a-reflow-cost.tsv,
chrome_ver=145.0.7632.116).
- ⚠ The abort MASKED a real incremental bug: W7.H6.1.a.a.a's `html_style_unmoved` shortcut (skip the full pass when `<html>`'s own style
  is unmoved by a class flip) makes `INCR_VERIFY` report 28 mismatched nodes on wikipedia (display none<->block on nav/menu divs) once the
  pass is no longer aborted. It is NOT in this change; landed by the next section.

## "`<html>` did not move" must be Stylo's answer, not the MinimalCascade's (W7.H6.1.a.a.a.a.a)

- The planner drops `<html>` from the walk when `html_style_unmoved` (MinimalCascade, old vs new class) says its style is the same. But the
  clean nodes keep **Stylo's** styles, and Stylo sees things the small cascade does not: a custom property read by a descendant's
  `display: var()`, `font-size: var()/calc()/clamp()` on the root, `writing-mode`, `zoom`, `color-scheme`. Each left ~36 descendants stale
  in a reduced case.
- Fix (stylo_engine.rs): when `<html>`'s attributes changed and the planner skipped it, cascade `<html>` alone with Stylo and compare every
  style struct plus `custom_properties()` (`same_style`) with the cached values. Different -> full pass. Same -> incremental, and `<html>` is
  restyled without its subtree (`self_only`), for `::before`/`::after` rules the small matcher cannot see.
- Gate: `stylo_engine::incr_tests::html_class_flip_the_minimal_cascade_cannot_see_is_not_reused` (red with the check off, red with the
  self-only restyle off).
- The 28 stale wikipedia nodes did not reproduce on 2026-12-14, on HEAD or on the base they were measured on: the live page changed. Their
  cause is therefore not confirmed to be this one.
- Still open: the DESCENDANT set of an `<html>` class flip comes from the small matcher, which misses CSS-nested rules (`.js { .m {} }`)
  and `.js a:any-link`: each left a stale node in a probe, with or without the shortcut (W7.H6.1.a.a.a.a.a.a).

## A `calc()` breakpoint the matcher could not read left 28 stale nodes (W7.H6.1.a.a.a.a.b.a)

- `media_matches` answered Unknown (= does not apply) for `max-width: calc(1120px - 1px)`, the breakpoint around Wikipedia's
  narrow-viewport `.client-js .vector-pinned-container { display: none }` rules. Stylo applied them; the planner's matcher did not list
  their elements, so after `client-nojs` -> `client-js` they kept `display: block`.
- Same evaluator serves `window.matchMedia` and the MinimalCascade, so both were wrong too.
- Fix: `calc()` media lengths go through `values::parse_dim` (px result only; a percentage stays Unknown).
- Gate: the `calc()` case in `html_class_flip_the_minimal_cascade_cannot_see_is_not_reused` and `media_calc_breakpoints_evaluate`;
  wikipedia `--gui-path` `MANUK_INCR_VERIFY=1`, 3 runs: 0 mismatches (chrome_ver=145.0.7632.116).
- The lesson: any rule the small matcher cannot evaluate is a stale node waiting for a class flip. It is not a second opinion on Stylo;
  it decides which nodes get one.

## W7.H1.a.a.a (npr.org): the `@container` page was never incremental (chrome_ver=145.0.7632.116)

- **The unsized pre-pass is not a style change event.** It holds container rules off, so treating its styles as "before" restarted every
  query-gated `transition` on each restyle (npr: 58 `span.credit`), sampled them mid-flight, and held incremental restyle off.
- **The sized pass has its own cache** (`INCR_SIZED`), keyed also on the sizes of query containers (width only for `inline-size`).
- **Animating and transitioning elements are `volatile`**: re-walked every pass instead of aborting it or refusing to cache.
- **An incremental walk must be told the root style** (`publish_root_style`): its new device otherwise resolves `rem` against 16px
  (`html { font-size: 62.5% }` pages got 1.6x text in restyled subtrees; this was wrong before this node too).
- **The planner's matcher skips `@container` blocks**, so the sized pass hands it their rule bodies (`container_rule_bodies`).
- **`restyle_and_layout` first guesses the last container sizes** and keeps the result only if this layout measures them the same
  (one cascade + one layout instead of two + two); otherwise it re-passes as before.
- **The restyle after blocking scripts keeps the fetched external CSS** (it restyled from inline `<style>` alone).
- Gates: `stylo_engine::incr_tests::the_sized_container_pass_is_incremental_and_equals_the_full_cascade`,
  `engine/page/tests/g_container_restyle_is_not_a_transition.rs`. Numbers: `docs/sprint/w7/H1aaa-npr.txt`.
- Residue: a node whose only change is a neighbour (a `<script>` inserted beside `<main>`) is still re-walked with its subtree
  (npr ~0.9 s per such pass): W7.H1.a.a.a.a.

## Transition time and history (W7.H6.1.a.a.a.a.b.b)

- The real-time transition clock is read when script is entered (`ReflowScope::install`) and at each macrotask; the reflow a
  geometry read forces runs under `transition::freeze_clock`. Chrome 145 does the same: the value stands still inside a task.
- The before-change and running tables are keyed by `NodeId`, so they are swapped per `Dom::serial`
  (`transition::enter_document`). Anything that asks `any_running_realtime` or drains events sees the current document only.
- The seven transition/animation page tests need `--features stylo,spidermonkey`; without it they do not compile.
- USABLE.1.b.a.a.a.a: a sibling-combinator pass re-walks the *selected* roots selectively. Deep/prune sibling roots
  (`sib_only`) are walked only where a sibling-sensitive rule can reach, and deep keys are tightened by ancestor and
  child-chain, so a DOM mutation on apnews no longer re-walks whole 11-14k-node sibling subtrees (elements walked under
  roots>1000: 197334 -> 21535). `MANUK_INCR_VERIFY=1` + `MANUK_INCR_TRACE=1` on apnews gives 0 `INCR MISMATCH`.
- `incr::tests` share global pass counters and `TEST_LOCK`; a same-binary run flaked "pass was not incremental" before this
  change too (27/80 on main), so read a single red there as a race, not as a restyle regression.
- USABLE.1.b.a.a.a.b: the MinimalCascade pass under the Stylo walk (`cascade_subtrees_selective`) follows the same prune/deep
  `need` sets as the Stylo walk, so a pruned sibling subtree keeps its old minimal entries instead of being re-derived whole.
  apnews, `MANUK_CASCADE_PROFILE=1`, 3 runs, ~293 passes: sum of `minimal_ms` 16024 -> 3916 / 3847 / 3954 (chrome_ver=145.0.7632.116).

**Test counters are per-thread.** In `cfg(test)` builds `INCR_PASSES/FULL/RESTYLED/MISMATCH` (`incr::Ctr`) count per thread, so a test that diffs `incr_stats()` cannot be disturbed by another test running a pass in parallel (an unlocked bump made `pass was not incremental` flake). Release builds keep the global atomics.

- USABLE.1.b.a.a.a.b.b: `finish_passes` no longer deep-copies every style each pass. The `:has()` supplement is bucketed by the
  subject compound's key (`RelativeIndex`: id/class/tag/universal, lowercased) and clones a style only on a hit; the property
  recovery keeps `RecMap` (input Arc, MinimalCascade Arc, output Arc per node) and reuses last pass's output when both inputs are
  pointer-identical; opacity fold and legacy block align `make_mut` only when they change something. apnews, `MANUK_CASCADE_PROFILE=1`,
  3 runs, ~302 passes: has_ms+recover_ms 12.4 s -> 3.1 s (1119/1091/1087 + 1955/1951/1959 ms) at load 2.4 (chrome_ver=145.0.7632.116).
  ⚠ Known and NOT fixed: the incremental MinimalCascade does not re-run for a `:has()` subject whose witness changed, so a recovered
  property (`visibility`, …) set by a `:has()` rule stays stale until its own subtree is restyled. Tests keep `:has()` to Stylo-held properties.
**The cache slots are per thread, not per document (USABLE.1.b.a.a.a.a.a.b).** apnews runs 4-43-node `<iframe>` documents through the same cascade at 300x150 / 300x600; their viewport differs so they never reuse the main document's cache, but each one used to be inserted newest-first and truncate the 26k-node main cache out of the two `INCR_SLOTS`, so its next pass was a whole non-incremental cascade (`reuse=false`, slots `[false,false]`). `evict_slots` now drops the smallest cache (older of equals) when it is >=8x smaller than the largest, else the oldest. apnews `MANUK_INCR_TRACE=1 MANUK_CASCADE_PROFILE=1`, 3 runs: `reuse=false` passes 10 -> 2 total (the 2 are the cold unsized pass and the cold sized pass, which has its own slots), summed `total_ms` of those 5160 / 5217 / 5223; 0 `INCR MISMATCH` under `MANUK_INCR_VERIFY=1` (chrome_ver=145.0.7632.116).
- **`html_style_unmoved` compares what descendants inherit, not the generated boxes (USABLE.1.b.a.a.a.b.b.a).** The MinimalCascade root style carries `before`/`after`/`first_letter`; a class that only makes `html::before` appear moved that field, so the planner put `<html>` in `changed` and took the full pass (`INCR plan: full, <html> changed`). The three pseudo boxes are now cleared on both sides before comparing; the Stylo path restyles `<html>` alone and re-attaches them. Gate: `html_class_flip_the_minimal_cascade_cannot_see_is_not_reused` (red on HEAD before this, green after).

## <html> class flip with nested CSS rules (W7.H6.1.a.a.a.a.a.a)

The class-flip planner enumerates descendants with `MinimalCascade::matches_mentioning`, whose parser drops rules
nested inside a style rule (`.js { .m { display: none } }`). The outer `.js` still counts as parsed, so the
text-vs-parsed check passed and `.m` stayed stale. `incr::has_nested_rules` now scans each sheet's source for a
`{` opened inside a style-rule block; any such sheet sends an `<html>` class flip to the full pass. Gate:
`stylo_engine::incr_tests::html_class_flip_rules_the_matcher_cannot_see_are_not_stale` (`:any-link` and
`html.js { .m {} }` shapes were already equal to the full cascade).

## The opacity fold is memoized per node (USABLE.1.b.b)

`fold_effective_opacity` rewrites every style under a translucent ancestor, so each pass deep-copied the whole subtree
(apnews sampling: 32 of 206 main-thread samples). The incremental cache now keeps a `FoldMemo` beside `RecMap`:
`(input Arc, parent opacity bits, output Arc)` per changed node. A node whose input `Arc` is `ptr_eq` and whose parent
opacity is bit-equal gets last pass's output `Arc` back; the memo holds the `Arc`s so addresses cannot be reused.
Gate: `opacity_fold_is_memoized_across_passes` (0 deep copies on an unchanged second pass; red when the hit is disabled).

## What a warm pass still paid per node of the PAGE (USABLE.1.b…c.c)

A one-class toggle on the 31.7k-node apnews-shaped fixture walked 1.2k nodes but spent ~6.7 ms in `plan_ms` and ~5.9 ms
in `post_ms`, both ∝ the page. Measured pieces (release, `MANUK_CASCADE_PROFILE=1`, chrome_ver=145.0.7632.116):

- `selective_need` walked every root's whole subtree with a parent `HashMap` insert and a child `Vec` per node (~5 ms
  over 178 roots = the whole document once). It now carries the path on the DFS stack, skips the flat-tree checks when
  `Dom::shadow_attaches() == 0`, dedupes identical subject keys and uses `incr::FastSet`.
- `transition::publish_pass` replaced the 31k-entry before-change table every pass (+ a `MEMO.retain` over it).
  `publish_pass_delta` rewrites only the walked nodes, last pass's overrides and the removed ones, and is refused (full
  publish) unless the table is still the generation the cache published (`PREV_GEN`; `enter_document` bumps it).
  `MANUK_NO_PREV_DELTA=1` is the red mutant.
- `finish_passes` re-lifted 3977 `:has()` rules (`has_relative_rules`, `relative_rules`, bucket maps) every pass:
  positions + specificity are now a `OnceLock` on the `Stylesheet`, the id/class/tag buckets are built on first match.
- The shadow-content fill hashed all 31k `minimal` entries to add one node (the document). With no shadow root ever
  attached it replays last pass's list; `MANUK_NO_FILL_MEMO=1` is the red mutant.
- The fingerprint table is a `FpMap` (multiply hash), not SipHash.

Not done: `selective_need` is still one pass over the document (~1.9 ms of pure traversal, ~1.5 ms of subject
matching); getting `plan_ms` under 3 ms needs a candidate list kept in the cache instead of a traversal.

## The `:has()` memo and recovery stage on a warm one-class toggle (USABLE.1.b…b.a.a.a.a.a)
- `HasMemo::memo_fingerprint` walks the whole tree each pass; it now hashes a word at a time, tests class tokens against a 4096-bit
  hash filter (a false positive only costs a memo miss) instead of SipHash over a lowercased `String`, and `flat_descendants` no
  longer allocates a `Vec` per node. Measured in isolation (`has_fp_bench`, ignored test): ~2 ms for ~32k nodes.
- `same_rules` compares a hash of the `:has()` sheets' sources first; the deep `Selector` compare is only the fallback.
- A reused memo also keeps, per hit node, (style in, parent font size, style out) in `HasMemo::applied`: the same input `Arc` gets
  last pass's output back, with no deep copy and an unmoved `Arc` for the recovery stage to recognise.
- `RecMap` is updated in place (it used to be rebuilt, three `Arc` clones per node) and keyed with an identity-style hasher.

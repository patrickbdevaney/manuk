# FL.H3.5.a paired live-site A/B: raised engine caps on h12 / h35 / h37 (chrome_ver=145.0.7632.116)

**Verdict: RED.** The gate (no cap-hit warning in any run, and closer-to-Chrome on at least 2 of 3 sites) is not met.
Two things fail: (1) the raised caps still truncate gitlab (h37) in 3 of 3 runs, and (2) only h37's ink ratio moved toward
Chrome, while its rubric distance D got worse. h12 is unchanged, and h35 is identical in D across arms.

## Arms

- `new` = HEAD `7b113ba5e` (FL.H3.5 caps: fetch round 160, module pre-fetch 2048, on-demand import 1024).
- `base` = the same HEAD with only the three caps reverted (fetch round 40, pre-fetch 512, on-demand 256). Done in a
  detached worktree (`/home/patrickd/manuk-wt-FL.H3.5.a-base`); the diff is 4 lines in `engine/page/src/lib.rs` and
  `engine/js/src/sm/dom_bindings.rs`. Both arms built from clean worktrees, not from the shared tree (which carries
  foreign WIP in `engine/layout/src/taffy_tree.rs` and `engine/page/src/lib.rs`).
- Driver: `scripts/h33-scorecard-ab.sh`-style interleaved runs (base r1, new r1, base r2, ...), 3 runs, one shared Chrome
  reference per site (`frozen` rubric, unchanged). Corpus `ab-corpus.tsv` (h12 youtube, h35 github, h37 gitlab; the
  URLs from `docs/sprint/w7/human-corpus.tsv`). Stderr of every engine call is kept by `make-shims.sh` so the cap-hit
  warnings can be counted; the scorecard harness itself discards stderr.
- Raw lines: `ab-lines.txt`. Shim stderr logs stayed in `target/fl-h35a/shims/` (not committed; 1-2 MB of tracing).

## Rubric distance per run (D = mean abs gray diff vs Chrome on 64x36; lower is closer; ink_ratio 1.0 is ideal)

| site | base r1 | base r2 | base r3 | new r1 | new r2 | new r3 | verdict |
|---|---|---|---|---|---|---|---|
| h12 youtube | degraded D=6.5 ink 10.35 | same | same | degraded D=6.5 ink 10.35 | same | same | identical, no change |
| h35 github | broken engine:timeout (60 s) | degraded D=8.7 ink 0.26 | degraded D=8.7 ink 0.26 | degraded D=8.7 ink 0.26 | same | same | identical D; r1 base timeout is a flake at the 60 s cap |
| h37 gitlab | broken D=164.4 ink 0.01 | same | same | broken D=179.6 ink 0.20 | same | same | D worse x3; ink closer x3 |

Closer to Chrome on at least one measure: h37 (ink only); h12 and h35 no. Under the gate's "closer" reading (content
height/ink_ratio closer on >= 2 of 3 sites) the count is at most 1 of 3, and D regresses on h37. **Not met.**

## Cap-hit warnings (stderr, all 3 runs)

| cap | base (old) | new (raised) |
|---|---|---|
| on-demand module import | `hit its cap of 256` x98 (h35, h37) | `hit its cap of 1024` x6, all on h37 gitlab (2 per run) |
| module graph pre-fetch | `hit the 512-module cap` x4 | `hit the 2048-module cap` x0 |
| fetch round (`queued=N performed=40`) | not in these runs | not in these runs |

The raised pre-fetch cap removed every github (h35) cap warning, and the h35 render is unchanged in content (D 8.7 both
arms). gitlab still exceeds the on-demand import cap of 1024 in every run, so the cap is not sufficient for h37. The
gate's "any run" clause is red on the new arm.

Mutation check: the base arm (old caps) produces the warnings above (98 + 4 in these runs) and the new arm produces
6 (1024 cap). So the cap-hit check can go red, and it does on both arms.

## Other observations (not the gate)

- h35 cold render is 55-59 s against the harness's 60 s timeout, in both arms. One base run timed out (r1); that is the
  only timeout in 18 renders and is a flake, but the headroom is thin.
- h37 logs `a page <script> threw error=ReferenceError: geofeed is not defined` in both arms; this is a separate dependency
  failure, not a cap.
- The settle wall budget (h12 `ran=0`, the MECHANISMS.md census item) did not reproduce in either arm: no `ran=0` line in
  any run. Not chased further in this node.
- `refs rc=1` on the reference-capture step is the harness's own summary (`overall` band with no rows, `--runs 0`); the
  PNG references were all written (`h12/h35/h37.ref.png`). Harmless to the comparison.

## Caveats

- 3 runs, 3 sites. Bands are the per-site min/max above; nothing was tuned after seeing results.
- The cap A/B is only a measurement of three sites. It does not show the caps are wrong, only that they do not close
  gitlab and do not improve the rubric distance on the one site where they changed the content.

# Owner decisions, 2026-12-13 (OWNER-1213)

Mandate (owner, 2026-12-13 00:10): "Make the smartest owner decisions for manuk and optimize and fix everything in that
loop so we reach our goals." Standing priority (2026-12-01): agents and security first, the human browser matters, no thrash.
All graph edits went through `scripts/sprint-graph.py set|add`. The driver is `.git/observer/owner1213.py`, and the
pre-edit graph is kept at `/tmp/claude-graph-pre-1213.tsv` on the desktop.

## 1. Wall red on a clean checkout (W7.H1.a.a.c)

**G_H5_FORK corpus: option (a), as one tracked file.** The oracle reads `engine/html5ever/tests/corpus.pack`, a 1.7 MB
snapshot of fuzz/corpus/html_parse stored as u32-LE length + bytes records. W7.O1.a.a.a is landing it now. A bare checkout
then needs nothing else. A missing pack must fail with a message that names the path, not with an unwrap panic.
The git-ignored local corpus leg becomes opt-in (`MANUK_H5_LOCAL_CORPUS=1`). The wall must give the same answer on every
box and every night, and new local divergences belong to fuzz triage (W7.S5.t.*), not to the wall.
- Why not commit the 9588 loose files: that is noisy history, and the pack carries the same bytes.
- Why not seeds-only: that narrows the gate from 9588 inputs to 8.
- Why not a fetch step: it would add a network dependency to the wall.

Node: W7.H1.a.a.c.a.a (now depends on W7.O1.a.a.a; it verifies on a fresh clone with a mutation).

**F2 large/mid: keep 7.5x and judge the median of 3 runs.** Twenty unloaded runs read 6.72-7.10x (median 6.914x). Single
reads under loadavg 8-9 were 7.19-8.15x. The floor catches superlinear scaling, and a superlinear regression moves the
median as well. One noisy read should not be able to fail a wall. The bench always runs 3 times (no "retry only on red"),
so the median is honest. Node: W7.H1.a.a.c.b.b (test hook proves red and green). Recorded in SUCCESS-AMEND.md.
W7.H1.a.a.c.b.a (the loaded 20-run study) is parked. Reopen it if the median still flaps.

## 2. Blocked nodes awaiting an owner (status PARKED is new: never picked, never revisited, reopen by setting TODO)

| node(s) | decision | reason |
|---|---|---|
| GUARD.R0 chain (6 rows) | PARKED, superseded | Live-site self-agreement cannot be reached (the reachable set moves, timeouts land on different sites). W7's 3-run tri-band and HUMAN-SCORECARD are the human-view guard. Bands are never widened. |
| W3.18 | PARKED | REAL measured: manuk 6/47 vs playwright 24/47, restore 1/141. The verdict stands. Reopen only with checkpoint v2 (R3.2.a). |
| W4.A0, .a, .a.a, .a.a.a, .a.a.a.a | PARKED (history) | Superseded by hand labels (W4.A0.b DONE). |
| W4.E1 | WONTFIX (parked) | Three measured routes: nothing keeps. What remains is late discovery and server latency. |
| W4.A6.a | PARKED, no new suite version | F08 is a literal-string grader rejecting a paraphrase, and the rule applies to both arms. A suite fork for one task would restart every comparison. |
| W3.19.a | PARKED, not pursued now | Needs an operator-held, registered Web Bot Auth identity: days of owner time, and no W7 row needs it. |
| W3.20.b, W3.20.b.c, CHROME.156/157/158 | PARKED: **no oracle Chrome re-pin during W7** | A re-pin re-baselines every band mid-wave (thrash). Do one re-pin (reopen CHROME.158 or the then-newest major) after W7 closes. |
| R0.1.a.a.a.a.a (4 rows) | WONTFIX (parked) | ebanking.bdm-sa.com drops TCP handshakes for every client, openssl included. Chrome gets through only on HTTP/3. |
| W5.B2, W5.B2.b, W5.B2.a.a | PARKED | Needs a container runtime installed as a system change, plus ~56 GB of images, on a box where Kimi comes first. |
| W5.B3, W5.B3.a, W5.B3.b | PARKED, optional owner click | Accept the terms at huggingface.co/datasets/osunlp/Online-Mind2Web with the account behind ~/.cache/huggingface/token, then set W5.B3.a TODO. |
| RG.2.0.b.a.a.a.a.a.b | No | Rubrics are frozen. A superset answer is not accepted after the fact. |
| 57 other pre-W7 BLOCKED rows with no open follow-up (RG.*, W5/W6 measurement dead ends, R1.5 cross-platform lanes now covered by W7.S2.b.a.a.a.*, CONC/CPU/SHIP.3 ...) | PARKED in bulk | Dead ends that the W7 scorecards supersede. Parking also stops the revisit rule from re-picking them. Reopen any by setting TODO with a new approach. List in the row notes ("OWNER-1213 PARKED"). |
| RG.S1.c.b.a.b, CONC.4 | PARKED | Their only dependency was parked. |
| RG.2.0.b.a.a.a.a.a.c (invalid status PENDING), W6.D1 (floor opus) | fixed | `sprint-graph.py check` is clean for the first time since November. |

W7 BLOCKED rows were left alone: they are the current plan. Net effect: BLOCKED 151 -> 68, PARKED 92.

## 3. Fuzz

- **Kimi first, but the run happens.** `.git/observer/fuzz-nightly.sh` now runs `scripts/fuzz.sh` inside
  `systemd-run --user --scope --slice=backseat.slice -p MemoryMax=10G -p MemoryHigh=9G` with 4 targets at a time and a
  2048 MB libFuzzer rss limit per target, still 3600 s per target (rows stay comparable).
  - The old "skip when MemAvailable < 20G" rule skipped 2026-12-12 at 19G. The new rule waits up to 2 h for a fresh back-seat budget of 14G or more (10G scope + 4G for the loop), then skips.
  - It never runs unconfined. The pin comes from docs/sprint/CHROME_PIN.
- **Crash count bug (W7.S5.a.a) fixed** in scripts/fuzz.sh: the count covers only artifacts newer than a per-run marker. The node stays TODO for its proof run.
- **Lost rows: the cause was found and the rows are restored.** The 12-10 and 12-11 rows were not lost to a checkout.
  - Agents stashed the nightly's uncommitted TSV appends as "foreign WIP" (stashes 57fbccb31 and 3f2c550b0).
  - The 16 corpus rows were restored byte-for-byte from those stashes.
  - Their result rows match the log-restored rows 16/16.
  - W7.S5.e.b.a is DONE.
- **Durable appends from now on:** each night's rows are copied to .git/observer/fuzz-rows/, committed with
  `git commit --only` (tested: other staged files are untouched), and pushed.
  - The sentinel W7.S5.NIGHTLY-1213 is set DONE by the first such night, which releases W7.S5.e.b.a.a for its verification.
- **Triage nodes:** W7.S5.t.media_demux.20261211 (164 crash, 34 timeout, 3 oom), W7.S5.t.css_parse.20261211 (49 crash),
  and W7.S5.t.html5_fork.20261211 (~1497 differential).
  - From now on the nightly adds one `W7.S5.t.<target>.<date>` triage node per target with new artifacts, unless one is already open.

## 4. Loop fixes

- **Stranded WIP.** Four "foreign WIP" stashes were never restored. Together they hold unlanded media playback, the
  dom_bindings port (css_host.rs), CSS fingerprint restyle, and shell work.
  - Each is pinned as a branch: wip/W7.T0.b.a-foreign-wip, wip/h1aa-unrelated-wip, wip/h8a-others, wip/w7s4cb-foreign.
  - Recovery nodes: W7.T0.b.a.a (notes updated) and W7.WIP.1-4.
  - No stash was popped or dropped.
- **Prompt rule (scripts/sprint-loop.sh).**
  - Agents must never stash, run `checkout -- .`, `reset --hard` or `clean` on the shared tree.
  - When foreign changes block a landing, they land from a git worktree.
  - Their own unfinished WIP is saved as a branch wip/<node>.
- **Between-node hygiene (scripts/sprint-loop.sh).**
  - LEDGER/GRAPH/JOURNAL leftovers are committed by pathspec between attempts, so the next node starts on a clean tree.
  - Any new stash an attempt leaves is pinned as wip/auto-<node>-<sha> and logged.
- **Guards blind since the move to backseat.slice.** linger-guard and disk-guard only scanned app.slice, so they
  could not see any agent after 2026-12-12. They now scan app.slice and backseat.slice, and were restarted by PID.
  - scripts/ops-check.sh's stale-scope cleaner now resolves each scope's real cgroup. Before, it would have read a backseat scope as empty.
- **Wall hangs** (gate P stuck on Chrome ~2 h): W7.WALL.1 adds per-gate time bounds without weakening any check.
- **Snapshot churn:** refs/manuk/snapshots, from snap.sh on every verify/tick, is capped at 40 by design. It is not
  refs/stash, so no change was needed.

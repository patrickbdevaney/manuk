# PEAK.3.b — PGO binary on the render and agent surfaces; CI leg; BOLT

chrome_ver=145.0.7632.116 (pin: docs/sprint/CHROME_PIN). No speed claim is made here; timings are PEAK.3's.

## What was run

1. `scripts/pgo-build.sh` (local, this host, `CARGO_BUILD_JOBS=3`, inside `systemd-run --user --scope`): exit 0.
   - training: 27 pages, held-out measurement set `bulma cloudflare vercel github` excluded (the script refuses on overlap).
   - output `target/pgo/manuk`, 75273160 bytes. Log: `target/pgo-logs/pgo-build-PEAK3b.log`.
   - BOLT: `llvm-bolt` is not installed on this host, so the script skips it cleanly. BOLT is therefore **not measured**;
     `scripts/pgo-build.sh` also has no BOLT wiring yet (it says sampling needs perf, which is blocked here).
2. `tests/sprint/test_peak3b_pgo_gate.sh` (new): 3 surfaces, plus red controls.
   - render: 9 pages (4 held-out, 5 training) rendered by `target/pgo/manuk` and `target/release/manuk`.
     - Byte identity is checked only on pages the plain binary renders identically twice. Eight pages were stable
       (cloudflare, vercel, github, xkcd, hackernews, wikipedia, mdn-css, lobsters) and matched byte for byte.
     - `bulma` is **unstable on the plain binary itself**: two runs of `target/release/manuk` give different PNGs
       (2323101 vs 2314673 bytes; 62611 differing pixels in PIL, against 55455 between plain and PGO and 48465 between two PGO runs). For it the gate checks rc=0 and equal size only.
   - agent: `manuk agent-task <bulma> … --script replies.json --grant all` (model-free replay: click, then finish).
     Stdout identical between the two binaries; `ANSWER: done`, exit 0.
   - red controls: `/bin/false` as the PGO binary is refused (every page rc!=0); a wrapper that flips one byte of the
     PNG is refused (every stable page differs). Both must fail for the gate to pass.
   - result: `4 passed, 0 failed` (`target/pgo-logs/peak3b-gate2.out`).
3. Not run: the full `scripts/tick.sh` / `verify.sh` wall. Its gates `cargo test` or `cargo run` their own binaries,
   not `target/pgo/manuk`, so running it would not test the PGO artifact. The PGO-specific surface is the two checks above.

## CI runner: why the PGO build is not run on GitHub-hosted runners

`scripts/pgo-build.sh` refuses unless `MemAvailable >= 20G` (its own guard). `.github/workflows/ci.yml` states that
GitHub's standard runners are 2-core with about 7 GB, so the guard would refuse there. The run needs a runner with
at least 20 GB available, plus `rustup component llvm-tools`. Not done in this node: adding a CI leg is outward-facing
and needs such a runner, so this is recorded as the reason, not as a passing CI run.

## Follow-ups

- `PEAK.3.b.a`: find the source of `bulma` render nondeterminism in the plain binary (see the graph row).
- A PGO CI leg needs a runner with >= 20 GB available; until then the local build above is the only PGO evidence.

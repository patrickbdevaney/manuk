# SEC.DID.7 review: bench-only exec/fork sites on the tripwire (W7.H5.1.a.a)

Scope: the three allowlist rows added or needed for the bench tree, so that `scripts/sec-did7-exec-tripwire.py` reports 0 problems.

| file | token | count | reviewed |
|---|---|---|---|
| bench/own-engine/fork_common.rs | libc::fork | 1 (line 27) | yes |
| bench/js-scorecard/t262-d8/src/main.rs | Command::new | 2 (lines 29, 53) | yes |

Not in scope: `mcp/src/zygote.rs` (`libc::fork`, shipped, reviewed under the P7 row of SECURITY.md) and the rest of the inventory.

## Why these sites are outside shipped code

1. **Not workspace members.** The root `Cargo.toml` `[workspace] members` list contains no `bench/` path. Each bench crate declares its own `[workspace]` table (`bench/own-engine/Cargo.toml:6`, `bench/own-engine-nova/Cargo.toml:6`, `bench/js-scorecard/t262-d8/Cargo.toml:6`), so a root `cargo build` does not compile them.
2. **Not linked.** No `Cargo.toml` in the repo depends on `own-engine-bench`, `own-engine-nova` or `t262-d8` (`grep -rn own-engine\|t262-d8 --include=Cargo.toml` finds only their own manifests), and no `bench/` path appears in any Cargo manifest.
3. **Not fed page content.** `fork_common.rs` is `include!`d only by `bench/own-engine/src/bin/fork.rs` and `bench/own-engine-nova/src/bin/fork.rs`. Its child runs the same fixed in-repo JavaScript (`objs(...)`, `fib(10)`), and it leaves via `libc::_exit`; it never execs. The fork is guarded by an assert that the process is single-threaded (`/proc/self/task` count == 1). Its only inputs are the kernel file path and child count from argv, both from the bench runner script.
4. **Fixed argv for the d8 driver.** `t262-d8` spawns the operator-supplied `--d8 PATH` binary (the V8 shell, set by the bench runner) with a single argument: a temp file the harness wrote from the test262 suite files. Line 53 runs `d8 -e "print(version())"` with fixed argv. The subtest source reaches d8 as a file, not as argv, and no page or web content is involved: the suite is the pinned test262 tree.

## Verdict

Confirmed as bench-only and not shipped. The two rows stay as reviewed exec/fork sites with counts equal to the live inventory. The tripwire still scans `bench/` (no scope change), so a new exec site in any bench crate, or an extra occurrence in these files, turns the gate RED.

Limits of this review: it is a code-reading review by the sprint agent, not an independent human security sign-off, and it does not confirm the bench binaries' runtime sandboxing (they are never run against page content by design).

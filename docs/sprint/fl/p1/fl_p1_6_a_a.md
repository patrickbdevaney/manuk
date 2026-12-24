# FL.P1.6.a.a — the +30 MB/agent "rise" is a build recipe, not a commit (chrome_ver=145.0.7632.116)

Verdict: **explained.** `/heavy` N=5 PSS per agent is 42.3 MB for `cargo build --release -p manuk-mcp` and 72.5 MB for
`cargo build --release --bin manuk-mcp` (no `-p`), from the same source tree. No commit adds the memory.

## Cause
`--bin manuk-mcp` without `-p` resolves features across the whole workspace (resolver 2, no default-members). manuk-shell
turns on `manuk-page/stylo`, so the manuk-mcp binary links Stylo's cascade; `-p manuk-mcp` builds `manuk-page` with only
`spidermonkey,cssom` (`cargo tree -p manuk-mcp -e features -i manuk-page` vs `--workspace`). The binary grows 56.03 -> 61.4 MB and
the 1,500-row page's malloc arena grows 25.7 -> 55.6 MB (smaps: Pss_Anon 40.0 -> 68.3 MB per N=1 agent).

## Measurements (same box, `bench/conc/fl_p1_6_ab.py 3`, 6 reps/arm, `MANUK_NET_WORKERS` arms agree)
| build | bytes | /heavy N=5 PSS per agent, MB |
|---|---|---|
| `-p manuk-mcp` (HEAD c64dd8423) | 56,029,944 | 42.32 [42.25-42.40] (on), 42.27 [42.09-42.38] (off) |
| `--bin manuk-mcp` (HEAD c64dd8423, clean worktree) | 61,376,056 | 72.70 (1 rep), 72.47 [72.34-72.53] (3 reps) |
| `--bin`, D1.3 commit f7f58270c (worktree) | 60,263,712 | 72.71 |
| `--bin`, FL.S1.a 1be69c5b7 | - | 72.60 |
| `-p`, build of 07:24 (pre-D1.3, rmcp) | 56,062,944 | 43.14 |

Bar check: `--bin` build > 45 MB at every commit tested from f7f58270c to HEAD (the bisect for a commit found none: the
parent of the "first bad" commit measured 72.71 too); `-p` restores <= 45 MB at HEAD. Red proof: the `--bin` arm of the same
gate stays at 72.5 MB, so the 45 MB bound goes red on it. The 2026-12-18 numbers (43.4 for FL.D1.2/FL.P1.6/FL.D1.3) came from `-p`
builds; the 2026-12-19 19:25 binary (73.5) from a `--bin`/workspace build. FL.P1.5 (73.06, 12-18 18:22) used a `--bin` build too.
Other knobs measured, none moves it: MANUK_SPARE_REALM=0 (72.43), MANUK_IDLE_GC=0, MALLOC_ARENA_MAX=1, MALLOC_TRIM_THRESHOLD_ (all within 0.15 MB).
MANUK_STYLE_DEDUP=0 adds 12.6 MB on top (85.3 MB) in the `--bin` build.

## Consequence
`target/release/manuk-mcp` is whichever build ran last, 42 or 72 MB per agent. Every PSS A/B in the sprint is valid only against one
binary (both arms of each gate used the same one), but absolute numbers across nodes were not comparable.

## Recipe (FL.P1.6.a.a.a)
Release manuk-mcp for every PSS/RSS bench: `cargo build --release -p manuk-mcp`. Do not use `--bin manuk-mcp` for
memory measurements. `bench/conc/harness.py` `mcp_bin()` now refuses a binary carrying the Stylo marker string
(`Stylo cascade panicked`, present only in `manuk-page/stylo` builds) unless `MANUK_ALLOW_STYLO_MCP=1` is set, and then
prints a warning. Gate run, chrome_ver=145.0.7632.116:
- `--bin` build, copy of target/release/manuk-mcp at 61,396,600 B: refused, rc=1 (guard fires).
- `-p` build at HEAD f0becdec3, target/release/manuk-mcp 56,050,456 B: passes, rc=0 (silent).
- `--bin` copy with `MANUK_ALLOW_STYLO_MCP=1`: warning printed, rc=0.

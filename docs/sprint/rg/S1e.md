# RG.S1.e: is the RG.S1 AHEAD failure a regression?

Measurement: gomail-8, networkin-3, networkin-4, opendining-8, 6 runs each, Haiku driver, judge `openai/gpt-oss-120b` on every row, `chrome_ver=145.0.7632.116`. Pre-RG.S1 binary = `9bf333bf2` (parent of `dd79e2f9c`, the first RG.S1 commit). HEAD = `e1f7cb7da`. Both binaries ran the same day, concurrently (2 jobs each). Raw rows: `S1e-real-pre.tsv`, `S1e-real-head.tsv`, `S1e-real-head-fullprofile.tsv`. Tally: `S1e-tally.txt` (from `bench/agent-tasks/rg_s1e_tally.py`, which exits 1 on a wrong pin, a wrong judge, a judge_unavailable row, or a missing run).

## Result

Pass counts out of 6 (regressed = HEAD at least 2 below pre-RG.S1, the pre-registered rule):

| task | pre-RG.S1 (profile full) | HEAD, as shipped (profile lean) | HEAD, profile forced full | verdict as shipped | verdict profile-matched |
|---|---|---|---|---|---|
| gomail-8 | 6/6 | 2/6 | 1/6 | REGRESSED | REGRESSED |
| networkin-3 | 1/6 | 2/6 | 2/6 | no | no |
| networkin-4 | 3/6 | 0/6 | 3/6 | REGRESSED | no |
| opendining-8 | 0/6 | 4/6 | 5/6 | no | no |

Reading:
- **gomail-8 is a regression from RG.S1-era code or from something else between `9bf333bf2` and HEAD.** It survives the profile match (6/6 to 1/6), so the W7.P3.b lean-profile default does not explain it. Attribution to a specific commit is not done here (see follow-up RG.S1.e.a).
- **networkin-4's drop is the agent profile.** HEAD defaults to `lean` (W7.P3.b); the pre binary defaults to `full`. Forced to `full`, HEAD gets 3/6 again.
- **The AHEAD guard in RG.S1 stays BLOCKED** on gomail-8 under either profile. networkin-3 and opendining-8 are not regressions in this measurement; opendining-8 is higher at HEAD than pre (0/6 pre, which is the old binary's failure, not a HEAD win to claim without the SCOREBOARD row).

## Caveats (stated plainly)

- The `manuk` arm config passes `--backend engine`, which the pre-RG.S1 binary rejects (`--backend takes chrome`). Both binaries ran behind `S1e-mcp-wrap.sh`, which drops that pair. The default backend is the engine for both, so the comparison is unchanged, but the launch path differs from `run_arm.py` as written.
- The as-specified comparison confounds the RG.S1 code with the profile default. Only table column "profile forced full" isolates code.
- Each cell is 6 LLM runs, so a 2-run difference is inside noise; the verdict rule uses the 2-run margin only as pre-registered.
- Build provenance: the pre binary is `manuk-mcp` built at `9bf333bf2` in a worktree with the pinned mozjs archive for that commit (sha256 pin verified by `scripts/mozjs-fetch.sh`); the HEAD binary is the main-tree release build.
- Judge output for networkin-4 is `llm_boolean` only (0/1 or 1/1 per run); jmespath-only tasks show `llm 0/0`. No `judge_unavailable` rows.

## Reproduce

```
MANUK_CHROME_PIN=145.0.7632.116 bash docs/sprint/rg/S1e-run.sh        # as-specified pair
MANUK_CHROME_PIN=145.0.7632.116 bash docs/sprint/rg/S1e-control-run.sh # HEAD forced to full
python3 -I bench/agent-tasks/rg_s1e_tally.py --pin 145.0.7632.116 --judge openai/gpt-oss-120b \
  --head docs/sprint/rg/S1e-real-head.tsv --pre docs/sprint/rg/S1e-real-pre.tsv
```

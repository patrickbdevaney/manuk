# Agent mode runs SpiderMonkey (baseline JIT only; --jitless = none) and the process landlocked

> Landed R1.6.

## Mechanism

- `manuk_js::hardening::enable_jitless()` is a process-wide switch (like `determinism::enable`). `install_host_hooks` (both the page path
  and bare `SpiderMonkeyRuntime`) then sets the global JIT options off: Ion, Baseline, Baseline interpreter, native regexp, both wasm JIT
  tiers. `JS::DisableJitBackend()` itself is not bound by mozjs and must precede `JS_Init`, so the option route is used.
- `manuk-mcp` calls it in `main`, and then `confine::confine` (landlock v1, raw syscalls via libc): read-only on system roots, cwd and the
  files it was handed; write only on the cache dir (`MANUK_CACHE_DIR` / `$XDG_CACHE_HOME/manuk` / `~/.cache/manuk`), `--profile`,
  `MANUK_ACTLOG_DIR` and `--allow-write <dir>`; `execve` is handled and never granted; `$HOME` is not readable. It runs before any thread
  exists, because v1 has no TSYNC and a domain is inherited only by threads created afterwards.
- `--no-confine` opts out. A kernel without landlock gets a stderr warning, not a refusal.
- Consequence: `storage_state export <path>` outside those dirs now fails; pass `--allow-write`.

## Gates

`engine/js/tests/hardening.rs` (child process per mode; `MANUK_TEST_BREAK=1` skips the switch and it goes red) and
`mcp/tests/confine.rs` (control run with `--no-confine` can write outside, exec and read `$HOME`).

## Update (JIT.BASE, 2026-10-29): baseline tiers are the agent default
`hardening` now has a `JitMode` (Full/Baseline/None). Agent binaries call `confine::set_jit_mode`, which selects Baseline (Baseline
interpreter + Baseline compiler on; Ion, native regexp, both wasm JIT tiers off) unless `--jitless` is passed (None). The selftest prints
`jit=baseline|none|full`. Measured on a 10M-iteration loop: full 30 ms, baseline 394 ms, jitless 3620 ms. Residual risk: the baseline
compiler still emits machine code; landlock bounds the blast radius.

## Update (FL.J2, 2026-12-18): the tier is a policy function of the execution context
`hardening::tier_for(ExecContext) -> JsTier` is the one place that says which engine+tier a context runs: agent-untrusted and human-browse
= SpiderMonkey baseline, agent `--jitless` = none, local page = full, reader = no script. `apply_context` sets it; `shell_mode`,
`confine::set_jit_mode` and `manuk-renderer` route through it (test: `policy_tests`). Measured cost per tier, the settle table and the
exposure table are in `docs/sprint/fl/JS-POLICY.md`: baseline vs full is indistinguishable on page settle (8 sites), 1.1x-8x on hot kernels;
jitless adds 1.9x-9.6x on kernels and ~1.5x on ebay/fdown settle; MB/realm and one-shot call cost do not depend on the tier.

## Update (FL.J2.d, 2026-12-31): the policy is engine-neutral, and OwnJs is a tier nobody gets
`tier_for`, `ExecContext`, `JsTier` and `JitMode` live in `engine/js/src/policy.rs` (builds without SpiderMonkey); `sm::hardening` re-exports
them and keeps only the SpiderMonkey JIT switch. `JsTier::engine()` returns the `JsEngine` behind a tier. `JsTier::OwnJs` is mapped to no
`ExecContext` and leaves SpiderMonkey jitless if applied. Test: `cargo test -p manuk-js --features spidermonkey --lib policy`.

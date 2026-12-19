# FL.D1.3: rmcp replaced by our own MCP stdio JSON-RPC loop

chrome_ver=145.0.7632.116

What changed: `mcp/src/server.rs` now serves JSON-RPC 2.0 over stdin/stdout itself (`initialize`, `ping`, `tools/list`,
`tools/call`, notifications, `notifications/tools/list_changed`). `rmcp` is gone from the workspace.

## Supply chain (cargo tree / Cargo.lock)
- `cargo tree -p manuk-mcp | grep -E 'rmcp|chrono|schemars'` -> nothing (was: all three).
- Cargo.lock: 801 -> 781 packages (-20, incl. rmcp, rmcp-macros, chrono, schemars, schemars_derive); chrono is out of the
  whole lock, so the `RUSTSEC-2026-0543` ignore in deny.toml is deleted (one fewer ignored advisory). Not run: `cargo deny`
  (not installed on this box).

## Wire transcript (the gate)
`bench/mcp-wire/check.sh` records 18 exchanges (initialize x4 versions, ping, tools/list x2, tools/call: unknown tool,
missing arg, no page, navigate, observe, screenshot, unknown webmcp tool, no params; unknown methods) and diffs them against
`docs/sprint/fl/d1-3/rmcp-baseline.json`, recorded from the rmcp build. Result: 0 differing. Declared allowlist in diff.py:
random page ids; serverInfo name/version (`rmcp 3.11.0` -> `manuk-mcp <crate version>`); `tools/call` with no params
(rmcp: -32601 "tools/call", ours: -32602, the correct code).
Mutation: navigate's `url` property renamed `uri` -> 2 entries differ (tools/list x2), rc=1. Source restored.
Behaviours kept: protocol version echoed for 2024-11-05/2025-03-26/2025-06-18/2025-11-25, newest otherwise; non-JSON lines
skipped; a ping is answered while a tools/call is in flight; list_changed notification precedes the call's response.
Streamable-HTTP: the build never served it (stdio only), so there is nothing to keep.

## Size and N=5 MB/agent (bench/conc/fl_d1_3_ab.py, engine-proc-full, /heavy, 3 interleaved reps, same box)
| metric | rmcp | own |
|---|---|---|
| release manuk-mcp bytes | 56,062,272 | 54,941,088 (-1.99%) |
| MB/agent N=5 (PSS) | 43.361 [43.350-43.373] | 43.041 [43.020-43.062] |
| navigate p50 ms (tiny page, N=200) | 0.828 [0.823-0.837] | 0.809 [0.803-0.816] |
Bands are disjoint but the memory effect is 0.32 MB/agent (0.7%): A3 barely moves, as the node expected. The point of the
node is S1 (surface), not memory. Unit/integration: `cargo test -p manuk-mcp` all green (74 result lines, rc 0).

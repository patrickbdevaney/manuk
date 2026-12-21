# FL.P1.4.a — loopback fetch / load_async of a tiny navigate: no lever found yet (no code changed)

chrome_ver = 145.0.7632.116. `python3 -I bench/conc/w7_p1ba_attrib.py 1 30` (release manuk-mcp, engine backend): fetch_join_total p50 0.419 ms, load_async 0.357 ms, finish_loading 0.015, settled 0.001, client wall 1.381 ms, sum-check PASS (gap 0.193 ms).

Findings (read from source, one measurement run):
- The fetch already goes through the process-global pooled hyper client (`engine/net/src/lib.rs` `client()`), so keep-alive reuse exists. The bench's Python `BaseHTTPRequestHandler` speaks HTTP/1.0 and closes every response, so each timed navigate pays a fresh loopback TCP connect + hyper connection task. A fold/reuse change cannot be shown against that server without changing the bench (which would be tuning the task to the result).
- Setting `MANUK_NET_TRACE=<file>` produced no file for the engine backend (3 attempts), so the connect/ttfb/body split of the 0.42 ms is NOT yet measured. Without it, any change to `send_raw` (taint check, ledger gate, botauth sign, cookie jar lock, http_cache) would be a guess against a 0.2 ms bar, and each release rebuild is hours.
- Node gate (>= 0.2 ms fall, bands disjoint, arm-off mutant) not attempted: no arm exists and no candidate cost has been attributed.

Follow-up: FL.P1.4.a.a — find out why MANUK_NET_TRACE is silent under manuk-mcp --backend engine and split fetch_join_total into connect / ttfb / body / pre-send checks.

## 2026-12-21 update: why MANUK_NET_TRACE was silent, and the split (5 navigates, `--no-confine`, chrome_ver 145.0.7632.116)

Cause: manuk-mcp applies landlock confinement in `main` (`agent/src/confine.rs`): it may write only the cache and profile dirs, so
`nettrace::sink()` got EACCES opening `MANUK_NET_TRACE=/tmp/...` (strace: `openat("/tmp/nt.trace", O_APPEND|O_CREAT) = -1 EACCES`) and
silently disabled itself. Passing `--no-confine` (or pointing the file into the cache dir) makes it write. Not a code bug.

Steady-state navigates p1..p4 (p0 is cold): the new loopback TCP `connect` takes 0.19-0.36 ms, `req` ttfb (which includes the connect)
0.36-0.71 ms, `body` lands ~0.05 ms after ttfb. So roughly half of fetch_join_total is the fresh connect that the bench's HTTP/1.0
close-per-response server forces; the rest is the Python server's response time. No engine-side stage is large enough to attribute a 0.2 ms
cut, and a keep-alive win cannot be shown without changing the bench server (tuning the task to the result). Node stays BLOCKED; the
split above is the evidence. Five samples only: not a p50 table (FL.P1.4.a.a still owns that).

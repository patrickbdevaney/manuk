# W7.S6 — per-site sandboxed renderer processes (Linux, phase 1)

Crate `isolation/` (`manuk-isolation`): broker library + `manuk-renderer` binary. Implements the design in
`SM-CONTAINMENT.md` §4 as a working, tested mechanism. **Not yet wired into the GUI shell or the agent host**
(follow-up W7.S6.a) — today it is a mechanism with a gate, not a shipped default.

## What exists
- One renderer process per site (`site_of` = registrable domain, the same function the cookie partition uses). The
  renderer holds the engine (Page + SpiderMonkey, Baseline JIT) and exactly one inherited fd, the broker socket.
- Broker owns fetches. The renderer sends `Fetch{url, initiator}`; the broker refuses it unless `initiator` is the
  renderer's own site (I6: the renderer is untrusted). Wire: 4-byte length + serde_json over a stream socket (design said
  SEQPACKET; bodies exceed a packet, the length prefix gives the same framing, frames capped at 64 MiB).
- Sandbox (`sandbox.rs`), entered before any thread: Landlock (reads only `/usr /lib* /bin /sbin`, a few `/proc` and
  `/sys` leaves, `/etc/fonts`, `ld.so.cache`, tz; no `$HOME`, `/tmp`, `/run`, `/etc` at large; no writes anywhere;
  no exec; ABI>=4 TCP bind/connect denied) + seccomp-bpf **denylist** (socket/connect/bind/exec/ptrace/io_uring/bpf/
  userfaultfd/mount/setns/…, EPERM). A renderer that cannot enter the sandbox exits 78 instead of running unconfined.
- Crash semantics: a dead renderer is reported as `Dead{signal}` for that site; the broker respawns it on the next
  navigation; other sites' renderers keep their pids and keep answering.

## Gates (`isolation/tests/gate.rs`, `cargo test --release -p manuk-isolation`)
| gate | test | how it goes red |
|---|---|---|
| abort one renderer, others keep working | `aborting_one_sites_renderer_leaves_the_other_tabs_working` | 3 sites -> 3 pids; b.example aborts (SIGSEGV via SM's allocator abort); a/c answer Ping with unchanged pids; b respawns with a new pid. Fails if the death is not observed or any peer changes. |
| renderer cannot open a file / socket outside the broker | `a_sandboxed_renderer_cannot_open_files_or_sockets_but_the_control_can` | Control run `--no-sandbox` MUST succeed at open/write/TCP socket/connect/UDP/exec (else the test fails), then the sandboxed renderer must fail all of them on a file under `$HOME` and one under `/tmp`, with the broker socket still working. |
| each half is load-bearing | `each_half_of_the_sandbox_is_load_bearing` | `--only=seccomp`: file still readable; `--only=landlock`: `socket()` still succeeds. Removing either half turns a gate assertion red. |
| MB per renderer | `mb_per_renderer_with_band` | prints/records `ISOLATION.tsv` |

## MB per tab (ISOLATION.tsv, chrome_ver=145.0.7632.116)
PSS per renderer after loading a 3000-node script-built fixture page, min/mean/max over 3 runs: **N=1 35.2 / 37.0 / 39.5 MB;
N=3 33.1 / 34.3 / 36.6; N=5 33.9 (all three runs)**. ms per navigation including process spawn: 138–154.
**What this does and does not say:** it is the per-renderer cost for a synthetic page, measured on this box. It is *not* a
comparison against the in-process 95 MB/tab (HUMAN-SCORECARD) or 117 MB/context (W7.A0), which are real-site numbers
taken with a different harness; no "leaner" or "faster" claim is made. The real-corpus before/after table the design
required is W7.S6.a. PSS excludes the broker; shared SM/Stylo code pages are counted proportionally, so the sum over N
renderers is the honest memory total only because PSS divides shared pages.

## Not done / honest limits
- Denylist, not allowlist: syscalls not named stay allowed (engine compatibility); a stricter allowlist is W7.S6.b.
- Cross-site iframes still render inside the parent's renderer (phase 1, as designed). No CORB/ORB in the broker.
- Linux only. Landlock ABI<4 kernels lose the TCP rule (seccomp still blocks socket creation).
- `SM_CVE`-style fault containment is shown with an abort, not with a real SpiderMonkey exploit.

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

## In-process vs isolated, six paired sites (W7.S6.a.d, `isolation/tests/scorecard.rs`, chrome_ver=145.0.7632.116)
Same six loopback sites as `seam.rs` (one IP each, one HTTP server, identical bytes in both modes; every tab runs its
subresource script, and a11y node counts agree within 2% per site in every run, or the test fails). Rows are in
ISOLATION.tsv (the `mode` table). 3 runs, min/mean/max:

| mode | MB/tab (PSS) | warm ms/nav | cold ms/nav |
|---|---|---|---|
| in-process (one process, six tabs) | 8.8 / 8.9 / 9.0 | 29.9 / 30.2 / 30.5 | 32 / 32.0 / 32 (no spawn) |
| isolated (one renderer per site) | 14.9 / 15.0 / 15.0 | 30.0 / 30.4 / 31.0 | 57 / 57.3 / 58 (incl. spawn) |

**What the bands say:** MB/tab separates (isolated ~6 MB/tab more on these pages; the cause is not measured here, the likely
reason is that each renderer holds its own engine state). Warm navigation does **not** separate (the bands overlap), so no speed difference is
claimed. Cold navigation is ~25 ms more when isolated, but that figure includes renderer spawn, which the in-process
arm does not pay, so it is the design's spawn cost, not a like-for-like speed comparison. No "leaner" or "faster"
claim is made beyond the MB/tab band.
**Limits:** these are small loopback pages (46–246 a11y nodes), not live sites; the 33.9 MB/renderer row above is a
3000-node page and is not comparable to these. A live-site run is a separate follow-up. MB/tab for in-process counts
the test process once across six tabs; for isolated it sums six renderer PSS values (the broker excluded).
Gate red-control: `MANUK_SC_BREAK=1` serves the pages without their script; the test then fails with
`in-process site 0 did not run its script: "start"`.

## Not done / honest limits
- Denylist, not allowlist: syscalls not named stay allowed (engine compatibility); a stricter allowlist is W7.S6.b.
- Cross-site iframes still render inside the parent's renderer (phase 1, as designed). No CORB/ORB in the broker.
- Linux only. Landlock ABI<4 kernels lose the TCP rule (seccomp still blocks socket creation).
- `SM_CVE`-style fault containment is shown with an abort, not with a real SpiderMonkey exploit.

## Live sites (W7.S6.a.d.a, `isolation/tests/scorecard_live.rs`, chrome_ver=145.0.7632.116, 2026-12-12)
Run: `MANUK_LIVE_SCORECARD=1 MANUK_CHROME_PIN=145.0.7632.116 cargo test --release -p manuk-isolation --test scorecard_live -- --nocapture`.
Six sites over the real network: example.com, en.wikipedia.org/wiki/Main_Page, news.ycombinator.com, www.python.org,
httpbin.org/html, www.rust-lang.org. Each arm of each run is a fresh process, so the HTTP cache starts empty in both.
A run is rejected if any site fails in either mode or the two modes' a11y node counts differ by more than 2%. All 3
runs were accepted on the first 3 attempts, with identical node counts per site. Per-site rows are in ISOLATION.tsv.

| mode | MB/tab (PSS), min/mean/max | warm ms/nav | cold ms/nav |
|---|---|---|---|
| in-process (one process, six tabs) | 32.3 / 33.0 / 33.5 | 325.4 / 339.3 / 356.2 | 839 / 881 / 935 (no spawn) |
| isolated (one renderer per site) | 41.8 / 41.9 / 42.0 | 304.4 / 314.9 / 320.3 | 1328 / 1409 / 1552 (incl. spawn) |

**What the bands say.**
- MB/tab separates: isolated is about 9 MB/tab higher. That figure sums renderers only. The broker process added
  another 26.1-26.9 MB of PSS in total (about 4.4 MB/tab), which the in-process figure already contains.
- Cold navigation separates: isolated is slower (it includes renderer spawn). Per site, Wikipedia is 2929-3013 ms
  isolated against 844-990 ms in-process. The cause is not measured. One candidate is that the seam carries one request
  at a time, so subresources cannot load in parallel (follow-up W7.S6.a.d.a.a).
- The warm means barely separate, and **no speed claim is made**: the difference comes from python.org alone (about
  1.2-1.5 s per load). Without it the mean is higher isolated in all 3 runs (120-124 ms against 112-118 ms).
- Wikipedia warm is higher isolated (283.8-289.7 ms against 240.2-254.0 ms).

**Changes made while measuring.**
- `www.gnu.org` was in the first site list. It was unreachable from this box (TCP 443 timeout, IPv4 and IPv6, while
  other hosts answered), so it was removed from both arms and replaced by www.python.org before any row was recorded.
- python.org then failed the 2% check every time (420 nodes isolated against 494). The broker was refusing every
  cross-site script and stylesheet (jQuery from ajax.googleapis.com), because the engine sends no initiator for them.
  The renderer now names its own site as the initiator
  (`seam.rs::a_sandboxed_page_runs_its_cross_site_script` is red without it).
- The first harness kept the broker in the long-lived test process, so its cache was warm from run 2. Those numbers
  were discarded and both arms now run in fresh processes.

**Limits.** Three runs on one box; live pages and network vary. Two of the six pages are tiny (5 and 9 nodes). Prefix
probes and streaming fetches do not cross the seam yet (W7.S6.a.a.a.a), so an isolated page may fetch less than an
in-process one. An earlier
attempt once saw Wikipedia at 2203 nodes isolated against 888; it was not seen in these runs and its cause is unknown.
Mutation: `MANUK_LIVE_BREAK_SITE=1` points site 6 at `unreachable.invalid`; all 6 attempts were rejected, each naming it.

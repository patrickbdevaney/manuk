# FL.D1 — dependency census (finish-line row D1)

Census re-run **2026-12-29** (FL.D1.4) on HEAD `46fdd07cc`, after the rmcp removal (FL.D1.3, `f7f58270c`) and with the SpiderMonkey CVE history joined in.
chrome_ver = 145.0.7632.116 (`MANUK_CHROME_PIN`; no browser runs for the census, the pin is carried for the diff rule).
Raw rows: `docs/sprint/fl/DEPS.tsv` (**529 rows** = every crate in the `cargo tree -e normal` of `manuk-mcp` (agent path, 359 crates) and `manuk-shell` (GUI, +170 shell-only)). Live probe: `docs/sprint/fl/DEPS-live.tsv` (measured 2026-12-18, not re-run by FL.D1.4).
Reproduce: `python3 -I bench/dep-census/census.py docs/sprint/fl/DEPS.tsv` · `python3 -I bench/dep-census/live_probe.py docs/sprint/fl/DEPS-live.tsv` (needs release `manuk-mcp`) · gate `python3 -I bench/dep-census/check.py`.

Changes since the 2026-12-18 census (diffed, not asserted): rmcp, chrono, schemars, ref-cast, dyn-clone, futures(-executor), unicode-normalization and unicode-general-category left the tree (FL.D1.3). Added: the libcrux / ML-DSA / ML-KEM / SLH-DSA / SHA-3 crates from PQC.4 (`fa75362f5`, hybrid signatures in `engine/net`, our own choice, crypto so excluded from replacement). The symbol total grew 67.3 -> 70.9 MB, so every share below is on the new denominator. `mozjs_sys`'s bytes did not change (12.99 MB); its own share went 19.3% -> 18.3%, and the SpiderMonkey group (with ICU/glue) is 19.4% on the new total.

## What each column is, and how good it is
| column | method | limits (stated, not hidden) |
|---|---|---|
| `rust_loc`, `c_cpp_loc` | line count of the crate's source dir, tests/benches/examples skipped | first-found version dir when several versions exist |
| `unsafe_sites` | regex count of `unsafe {`, `unsafe fn/impl/trait/extern` in the crate source; `forbid_unsafe` = a `forbid(unsafe_code)` appears | a count of sites, not of risk; macro-generated unsafe is invisible |
| `advisories_ever` | Rust crates: RustSec advisory-db checkout (`~/.cargo/advisory-db/crates/<name>`, 2026-12-11), advisories ever filed against the crate name. **SpiderMonkey (`mozjs_sys`, `mozjs`): the JS-engine CVEs since 2020** from `docs/sprint/fl/JS-POLICY-CVE.tsv` (FL.J2.a: 529 Mozilla MFSA advisory pages, mozilla.org) | RustSec includes long-patched advisories; the current lock passes the repo's `deny.toml` gate. The SpiderMonkey count is a **lower bound**: 97 more memory-safety CVEs have no public component (`UNLABELLED-memory-safety`) and are not counted. ICU and glue crates (`mozjs_icu_*`) are not joined. Source per row: `advisory_source` |
| `sym_bytes` / `sym_share_pct` | `nm -S -C` over `target/debug/manuk-mcp` (70.9 MB of symbols), owner = first demangled path segment matching a crate's lib name; SpiderMonkey/ICU C++ namespaces (`js::`, `JS::`, `mozilla::`, `icu_78::`) -> `mozjs_sys`; versions of one crate are merged | **relative size only**. The debug build inflates Rust crates (opt-level 0) but SpiderMonkey C++ is built optimised, so its share is, if anything, an under-estimate of its share in the release binary. 4.8 MB `std/core/alloc` and 2.7 MB unnamed are not attributed. The release binary is stripped, so a release split needs an unstripped release build (not made) |
| `agent_path_time`, `agent_path_mem` | joined from measurements that already exist (`fl/p1/attrib-now.tsv`, `LIGHTPANDA-GAP.md`, W7.P2) plus the live probe below; `n/m` = no per-crate agent-path measurement exists | most crates are `n/m`: the agent path is dominated by 3 components, the rest cannot be split further without a sampling profile per crate |

## Live agent, measured 2026-12-18 (3 runs, release `manuk-mcp --backend engine`, 2 navigates of a 90-byte page, N=1; `DEPS-live.tsv`; not re-run)
| | run 1 | run 2 | run 3 |
|---|---|---|---|
| PSS total (kB) | 34,435 | 34,435 | 34,215 |
| threads | 15 | 15 | 15 (8 `JS Helper`, 4 `tokio-rt-worker`, main, session, js-watchd) |
| binary r-xp (kB) | 18,194 | 18,066 | 18,022 |
| binary r-- (kB) | 6,166 | 6,242 | 6,074 |
| js-gc-heap (kB) | 3,828 | 3,852 | 3,828 |
| other anon: arenas, thread stacks (kB) | 5,244 | 5,256 | 5,244 |

Reading: at N=1 **70% of a tiny-page agent's PSS is the mapped binary** (24.2 of 34.4 MB); that is file-backed and shared across agents, which is why N=5 costs ~5.9 MB/agent for it (FL.P1 s3). Which crates' pages are resident inside it is **not measured** (FL.P1.7 owns that). JS heap + JS exec memory = 4.0 MB; 15 threads carry part of the 5.2 MB anonymous remainder.

## Ranking by group (symbol share on the 70.9 MB denominator, unsafe, advisories, C/C++, and the row a replacement could move)
| # | group | sym share | unsafe sites | advisories ever | C/C++ LoC | agent-path time / memory (measured) | replace with own code? |
|---|---|---|---|---|---|---|---|
| 1 | **SpiderMonkey** (`mozjs_sys`, `mozjs`, ICU/glue) | 19.4% | 449 | **308 JS-engine CVEs since 2020** (+97 unlabelled; source `JS-POLICY-CVE.tsv`) | 2,220,200 | **9.0 of 13.9 ms (65%) of a tiny navigate = realm build**; js heap 3.8 MB, 8 helper threads | **YES — moves A2, A3, J1, S1**: the only lever that clears the A2 bar (FL.P1 s4). Candidate 1 |
| 2 | stylo + servo_arc + cssparser | 8.2% | 520 | 0 (RustSec) | 0 | cascade+layout of a 15-node page 0.06-0.18 ms (<= 1.3%); styles ~1 MB at /heavy | **NO**: moves no row (time and memory are already <= 1.3% / 1 MB). Not a candidate; recorded so nobody re-opens it |
| 3 | font stack (read-fonts, skrifa, harfrust, fontdb, swash, zeno) | 8.9% | 58 | 0 | 0 | n/m | not now: all `forbid`/near-zero unsafe, 0 advisories; the duplicate read-fonts/skrifa versions are a dedupe (not own code), size only, folded into FL.P1.7 |
| 4 | net + TLS (tokio, hyper, h2, rustls, ring, http, brotli, tungstenite...) | 5.5% | 1,545 | 39 IDs across 13 crates (tokio 7, hyper 7, rustls 7, h2 4, ring 3, http 2) | 151,039 (ring) | fetch_join_total 0.5 ms (4%); tokio 3.6 MB live at /heavy, 4 workers | **crypto is excluded** (rule 4). hyper/h2/tokio: no row-moving replacement beyond FL.P1.6 (runtime sizing). Not a candidate |
| 5 | images/media (image, png, zune-jpeg, image-webp, usvg, tiny-skia, re_mp4, zstd-sys) | 4.5% | 257 | 3 | 80,814 (zstd-sys) | decoded images 0 MB at the N=5 peak (W7.P2) | **codecs excluded**; no row moves |
| 6 | MCP protocol (serde, serde_json) | 1.1% | 16 | 3 | 0 | stdio round trip 0.04 ms (<1%) | **done**: rmcp and its exclusive crates left the tree (FL.D1.3, S1 supply chain). No candidate left here |
| 7 | containers (hashbrown x3 versions, smallvec, indexmap) | 3.4% | 1,200 | 6 | 0 | n/m | no: std-quality code, replacement is a regression risk with no row |
| 8 | regex + aho-corasick + memchr | 2.7% | 618 | 1 | 0 | n/m | no row |
| 9 | psl (public suffix list) | 3.4% | 0 | 0 | 0 | rodata only; resident share not measured | no row moves (cold rodata); a candidate only if FL.P1.7 shows it resident |
| 10 | redb (pagestore) | 2.0% | 42 | 0 | 0 | n/m | no row |
| 11 | own `manuk-*` crates | 14.6% | 757 | n/a | 0 | the remainder of every ms/MB above | ours already |
| — | the other 454 crates (libcrux/ML-DSA from PQC.4, taffy, encoding_rs, adblock, futures, font-types, ...) | 15.7% | — | — | — | n/m | none moves a row on its own |

Shell-only (GUI, 170 crates, not linked into `manuk-mcp`): the top unsafe surfaces are `ash` 8,795, `linux-raw-sys` 8,704, `rustix` 3,093, `glow` 2,635, `alsa-sys` 2,490, `wgpu-hal` 2,359, `winit` 927. They carry no agent-path time or memory (not in the `manuk-mcp` tree). Totals: 49,631 unsafe sites across all 529 crates, 14,031 in the 359 agent-path crates; 82 crates `forbid(unsafe_code)`; 73 crates have >= 1 RustSec advisory ever (SpiderMonkey's 308 are counted separately, not in that 73).

## Top 3 replacement candidates (opened as graph rows; each names the row it moves)
1. **FL.D1.1 — SpiderMonkey -> our own engine for the agent realm** (moves A2, A3, J1, S1). Evidence: 65% of navigate time, 19.4% of symbol bytes, 2.2 M C/C++ lines, 449 unsafe sites, 8 helper threads, the JS gc heap (3.8 MB), 308 JS-engine CVEs since 2020. **Status: gate FAILED, shortfall published** (0 of 19 preludes run on ownjs, `docs/sprint/fl/D1-1-PRELUDE.md`); the chain FL.D1.1.a.* is the follow-up (a.a–a.e DONE, a.f open). J1's first slice costs 0.03 ms / 0.05 MB per bare realm vs SM 0.08 ms / 0.22 MB (`OWN-JS.md`), but runs none of the real prelude yet.
2. **FL.D1.2 — cap the 8 SpiderMonkey helper threads** (moves A3; configuration of a dependency, not own code). Evidence: 15 threads per agent at N=1, `DEPS-live.tsv`. **Status: PARKED.** The safety run FL.D1.2.a (40 tasks x3 per arm) passed with the cap on (40/40 vs 39/40 stock, 0 crashes), but the default was not flipped and the memory band did not move (see FL.D1.2 notes).
3. **FL.D1.3 — drop rmcp for a minimal own stdio MCP server** (moves S1 supply chain). **Status: DONE** (`f7f58270c`); rmcp, chrono, schemars and their exclusive crates are out of the tree (verified by this census: no `rmcp` row resolves to the tree, no `rmcp::` symbol in `target/debug/manuk-mcp` or `target/release/manuk-mcp`).

Not candidates (and why): stylo (row-neutral), TLS/crypto and codecs (excluded by rule), tokio/hyper (FL.P1.6 sizes tokio; replacing it moves no row), fonts/regex/containers (no measured cost on any row).
Honest limits: sizes are debug-build symbol bytes (relative); no per-crate resident-memory or CPU split exists beyond the rows quoted. The SpiderMonkey CVE count is a lower bound (97 unlabelled memory-safety CVEs are not counted) and covers Mozilla advisories only, not SpiderMonkey bugs fixed without an advisory.

## The gate can go red (shown)
`bench/dep-census/check.py` (FL.D1.4 version: also fails on stale rows, an empty SpiderMonkey CVE cell or source, and any unmeasured-cell markers in this file). Unmutated on the 2026-12-29 TSV: `529 rows, 529 runtime deps, 4 candidates PASS`, exit 0.
Mutations, run on copies in a scratch directory (the repo files were not touched):
1. `mozjs_sys` row with its `advisory_source` cell blanked -> `FAIL mozjs_sys: advisory_source empty`, exit 1.
2. An `rmcp` row appended (a crate no longer in the tree) -> `FAIL 1 rows for crates no longer in the tree, e.g. ['rmcp']`, exit 1.
3. unmeasured-cell marker line inserted into a copy of this file -> `FAIL unmeasured-cell marker left in .../DEPS.md`, exit 1.
Earlier (2026-12-18) mutations still apply: a deleted `tokio` row -> `FAIL 1 runtime deps without a row`; `mozjs_sys` `unsafe_sites` = `x` -> `FAIL`.

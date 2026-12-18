# FL.D1 — dependency census (finish-line row D1)

chrome_ver = 145.0.7632.116 (`MANUK_CHROME_PIN`; no browser runs here, the pin is carried for the diff rule).
Raw rows: `docs/sprint/fl/DEPS.tsv` (523 rows = every crate in the `cargo tree -e normal` of `manuk-mcp` (agent path, 345 crates) and `manuk-shell` (GUI, +178 shell-only)). Live probe: `docs/sprint/fl/DEPS-live.tsv`.
Reproduce: `python3 -I bench/dep-census/census.py docs/sprint/fl/DEPS.tsv` · `python3 -I bench/dep-census/live_probe.py docs/sprint/fl/DEPS-live.tsv` (needs release `manuk-mcp`) · gate `python3 -I bench/dep-census/check.py`.

## What each column is, and how good it is
| column | method | limits (stated, not hidden) |
|---|---|---|
| `rust_loc`, `c_cpp_loc` | line count of the crate's source dir, tests/benches/examples skipped | first-found version dir when several versions exist |
| `unsafe_sites` | regex count of `unsafe {`, `unsafe fn/impl/trait/extern` in the crate source; `forbid_unsafe` = a `forbid(unsafe_code)` appears | a count of sites, not of risk; macro-generated unsafe is invisible |
| `advisories_ever` | RustSec advisory-db checkout (`~/.cargo/advisory-db/crates/<name>`): advisories ever filed against the crate name | includes long-patched ones; the current lock passes the repo's `deny.toml` gate. C/C++ code (SpiderMonkey, ring's C) is **not covered by RustSec**: its CVE history is not measured here |
| `sym_bytes` / `sym_share_pct` | `nm -S -C` over `target/debug/manuk-mcp` (67.3 MB of symbols), owner = first demangled path segment matching a crate's lib name; SpiderMonkey/ICU C++ namespaces (`js::`, `JS::`, `mozilla::`, `icu_78::`) -> `mozjs_sys`; versions of one crate are merged | **relative size only**. The debug build inflates Rust crates (opt-level 0) but SpiderMonkey C++ is built optimised, so its 19.4% is, if anything, an under-estimate of its share in the 56 MB release binary. 4.6 MB `std/core/alloc` and 2.7 MB unnamed are not attributed. The release binary is stripped, so a release split needs an unstripped release build (not made: the build outlasts the sprint node limit) |
| `agent_path_time`, `agent_path_mem` | joined from measurements that already exist (`fl/p1/attrib-now.tsv`, `LIGHTPANDA-GAP.md`, W7.P2) plus the live probe below; `n/m` = no per-crate agent-path measurement exists | most crates are `n/m`: the agent path is dominated by 3 components, the rest cannot be split further without a sampling profile per crate |

## Live agent, measured (3 runs, release `manuk-mcp --backend engine`, 2 navigates of a 90-byte page, N=1; `DEPS-live.tsv`)
| | run 1 | run 2 | run 3 |
|---|---|---|---|
| PSS total (kB) | 34,435 | 34,435 | 34,215 |
| threads | 15 | 15 | 15 (8 `JS Helper`, 4 `tokio-rt-worker`, main, session, js-watchd) |
| binary r-xp (kB) | 18,194 | 18,066 | 18,022 |
| binary r-- (kB) | 6,166 | 6,242 | 6,074 |
| js-gc-heap (kB) | 3,828 | 3,852 | 3,828 |
| other anon: arenas, thread stacks (kB) | 5,244 | 5,256 | 5,244 |

Reading: at N=1 **70% of a tiny-page agent's PSS is the mapped binary** (24.2 of 34.4 MB); that is file-backed and shared across agents, which is why N=5 costs ~5.9 MB/agent for it (FL.P1 s3). Which crates' pages are resident inside it is **not measured** (FL.P1.7 owns that). JS heap + JS exec memory = 4.0 MB; 15 threads carry part of the 5.2 MB anonymous remainder.

## Ranking by group (symbol share, unsafe, advisories, C/C++, and the row a replacement could move)
| # | group | sym share | unsafe sites | advisories ever | C/C++ LoC | agent-path time / memory (measured) | replace with own code? |
|---|---|---|---|---|---|---|---|
| 1 | **SpiderMonkey** (`mozjs_sys`, `mozjs`) | 19.4% | 449 | n/c (C++) | 2,220,200 | **9.0 of 13.9 ms (65%) of a tiny navigate = realm build**; js heap 3.8 MB, 8 helper threads | **YES — moves A2, A3, J1, S1**: the only lever that clears the A2 bar (FL.P1 s4). Candidate 1 |
| 2 | stylo + servo_arc + cssparser | 9.2% | 580 | 0 | 0 | cascade+layout of a 15-node page 0.06-0.18 ms (<= 1.3%); styles ~1 MB at /heavy | **NO**: moves no row (time and memory are already <= 1.3% / 1 MB). Not a candidate; recorded so nobody re-opens it |
| 3 | font stack (read-fonts x2 versions, skrifa x2, harfrust, fontdb, swash, zeno) | 9.3% | 58 | 0 | 0 | n/m | not now: all `forbid`/near-zero unsafe, 0 advisories; the duplicate read-fonts/skrifa versions are a dedupe (not own code), size only, folded into FL.P1.7 |
| 4 | net + TLS (tokio, hyper, h2, rustls, ring, http, brotli, tungstenite...) | 6.7% | 1,956 | 42 (tokio 7, hyper 7, rustls 7, h2 4, webpki 6) | 151,039 (ring) | fetch_join_total 0.5 ms (4%); tokio 3.6 MB live at /heavy, 4 workers | **crypto is excluded** (rule 4). hyper/h2/tokio: no row-moving replacement beyond FL.P1.6 (runtime sizing). Not a candidate |
| 5 | images/media (image, png, zune-jpeg, image-webp, usvg, tiny-skia, re_mp4) | 5.3% | 758 | 2 | 80,578 (zstd-sys etc.) | decoded images 0 MB at the N=5 peak (W7.P2) | **codecs excluded**; no row moves |
| 6 | MCP protocol (rmcp, serde, serde_json, chrono) | 3.5% | 28 | 9 (rmcp 4) | 0 | stdio round trip 0.04 ms (<1%) | **YES for S1**: 21 crates exist only for rmcp (`chrono` is an `ignore` in `deny.toml`). Candidate 3 |
| 7 | containers (hashbrown x3 versions, smallvec, indexmap) | 3.6% | 1,337 | 6 | 0 | n/m | no: std-quality code, replacement is a regression risk with no row |
| 8 | regex + aho-corasick + memchr | 3.5% | 618 | 1 | 0 | n/m | no row |
| 9 | psl (public suffix list) | 3.6% | 0 | 0 | 0 | rodata only; resident share not measured | no row moves (cold rodata); a candidate only if FL.P1.7 shows it resident |
| 10 | redb (pagestore) | 2.1% | 42 | 0 | 0 | n/m | no row |
| 11 | own `manuk-*` crates | 12.8% | 735 | n/a | 0 | the remainder of every ms/MB above | ours already |

Shell-only (GUI, 178 crates, not linked into `manuk-mcp`): the top unsafe surfaces are `ash` 8,795, `linux-raw-sys` 8,704, `rustix` 3,093, `glow` 2,635, `alsa-sys` 2,490, `wgpu-hal` 2,359, `winit` 927. They carry no agent-path time or memory (not in the `manuk-mcp` tree). Totals: 49,385 unsafe sites across all 523 crates, 13,376 in the 345 agent-path crates; 80 crates `forbid(unsafe_code)`; 68 crates have >= 1 RustSec advisory ever.

## Top 3 replacement candidates (opened as graph rows; each names the row it moves)
1. **FL.D1.1 — SpiderMonkey -> our own engine for the agent realm** (moves A2, A3, J1, S1). Evidence: 65% of navigate time, 19.4% of symbol bytes, 2.2 M C/C++ lines, 449 unsafe sites, 8 helper threads, the JS gc heap (3.8 MB). J1's first slice already costs 0.03 ms / 0.05 MB per bare realm vs SM 0.08 ms / 0.22 MB (`OWN-JS.md`), but runs none of the real prelude yet; the node measures the real thing and may fail its bar.
2. **FL.D1.2 — cap the 8 SpiderMonkey helper threads** (moves A3; configuration of a dependency, not own code, listed because the census found it). Evidence: 15 threads per agent at N=1, `DEPS-live.tsv`. Cheap, measurable, reversible.
3. **FL.D1.3 — drop rmcp for a minimal own stdio MCP server** (moves S1 supply chain; A3 only if the pages are resident). Evidence: 21 crates exclusive to rmcp, 4 advisories ever, `chrono` unmaintained-ignore in `deny.toml`, 1.9% of symbol bytes.

Not candidates (and why): stylo (row-neutral), TLS/crypto and codecs (excluded by rule), tokio/hyper (FL.P1.6 sizes tokio; replacing it moves no row), fonts/regex/containers (no measured cost on any row).
Honest limits: sizes are debug-build symbol bytes (relative); no per-crate resident-memory or CPU split exists beyond the rows quoted; SpiderMonkey's CVE history is not in RustSec and was not measured.

## The gate can go red (shown)
`bench/dep-census/check.py`: (1) a copy of DEPS.tsv with the `tokio` row deleted -> `FAIL 1 runtime deps without a row, e.g. ['tokio']`, exit 1; (2) `mozjs_sys` `unsafe_sites` set to `x` -> `FAIL mozjs_sys: unsafe_sites='x'`, exit 1; (3) before the FL.D1.<n> rows were added -> `FAIL only 0 FL.D1.<n> candidate rows`. Unmutated: `523 rows, 523 runtime deps, 3 candidates PASS`.

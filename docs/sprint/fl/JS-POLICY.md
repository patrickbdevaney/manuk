# FL.J2 — JS execution policy seam: which engine and tier per context

Finish-line rows touched: **A1/H3** (agent turnaround, daily-driver feel) against the security axis. chrome_ver=145.0.7632.116 (MANUK_CHROME_PIN).
Raw rows: `docs/sprint/fl/JS-POLICY.tsv` (kernels, call, realm; 3 runs) and `docs/sprint/fl/JS-POLICY-settle.tsv` (200 live sites x 3 tiers x 3 runs = 1800 rows; FL.J2.c).
Reproduce: `cargo build --release --bin a11y-dump && python3 -I bench/js-policy/run.py --runs 3 --out X.tsv` (settle: `--only settle --sites 200 --timeout 30`; ~7 h at this network speed, run it in its own `systemd-run --user --unit=... --slice=backseat.slice` service).
Arms: SpiderMonkey (mozjs_sys 153.9) through `a11y-dump` with `MANUK_JIT_MODE=full|baseline|none`; "full" = every tier, "baseline" = baseline interpreter+compiler only (Ion, native regexp, wasm JIT off), "none" = no JIT tier (jitless).

## Policy table (the code is `tier_for` in `engine/js/src/policy.rs`; one function, tested)
| context | tier | why (numbers below) | measured cost vs the alternative |
|---|---|---|---|
| agent on an untrusted page (default) | SpiderMonkey **baseline** | Ion, wasm-JIT and native regexp off removes 82 of 308 JS-engine CVEs since 2020 (Ion 16, wasm 64, regexp 2); up to 63 more are baseline-or-Ion; page settle costs little (see below) | CPU-bound kernels 1.1x-8x slower than full (fib27 9.0 vs 2.6 ms); settle over 200 sites: +5% sum of per-site medians vs full (2097 vs 1998 s) on the 3-run FL.J2.c pass; re-measured on the 26 flagged sites with 5 interleaved runs per tier (FL.J2.c.a, `docs/sprint/fl/JS-POLICY-settle-recheck.tsv`): **0 of 26 disjoint-band slower under baseline** (0 faster, 26 overlap), sum +1.5% (256930 vs 260794 ms): the baseline settle cost is within noise |
| agent, operator `--jitless` | SpiderMonkey **none** | no generated machine code at all | 1.9x-9.6x slower than baseline on kernels (fib27 86 vs 9.0 ms); settle over 200 sites: +12.5% vs baseline (2360 vs 2097 s) on the 3-run pass, 44 sites disjoint-slower vs 10 faster. Re-measured on those 44 sites with 5 interleaved runs per tier (FL.J2.c.b, `docs/sprint/fl/JS-POLICY-none-recheck.tsv`, chrome_ver=145.0.7632.116): **5 of 44 disjoint-slower under none, 0 faster, 39 overlap**; the falsifier (fewer than 10) fired, so the per-site claim is withdrawn: the cost is within noise on 39 of 44 sites; the 5 that held (basescan.org, phone.uslowcosthousing.com, toyhou.se, jazzguitar.be, woolworths.com.au; 1.5x-1.8x in median) are reported as per-site slowdowns, not a population effect. Sum over the 44 sites: +3.6% (408055 vs 422759 ms), not the +12.5% of the 190-site pass |
| human browsing (address bar, any site) | SpiderMonkey **baseline** | any URL is untrusted; same exposure argument as the agent | same as row 1; a heavy web app that is CPU-bound pays the kernel ratios (Speedometer is unscoreable, see below) |
| local page (loopback/file/about, operator-controlled) | SpiderMonkey **full** | no untrusted code; fastest tier | none (this is the fastest) |
| reader / extraction | **no script** | page script is not needed to read; I6 | zero script cost; pages that render only via JS read as empty |
| (no context) | **OwnJs** (`engine/ownjs`, FL.J2.d) | selectable through `JsTier::OwnJs.engine()`, assigned to nothing: no DOM bindings, and its FL.J1.1 bars are unmet (below) | not a page tier, so no settle, Speedometer or agent-call number exists; see "The OwnJs tier" |

## The OwnJs tier (FL.J2.d, measured 2026-12-31; chrome_ver=145.0.7632.116)

`JsTier::OwnJs` is built behind the `JsEngine` trait and **no `ExecContext` maps to it**. It has no DOM bindings, so it cannot load a page: settle, Speedometer, agent ms/call and MB/realm are **not measurable** for it and none is quoted. What can be compared is pure script. 3 runs, min-max (median); ownjs and the three SpiderMonkey tiers alternate inside each run; every arm returned the same checksum (`bench/js-policy/run.py --only kernels --arms full,baseline,none,ownjs`, raw rows `docs/sprint/fl/JS-POLICY-ownjs.tsv`). One shared box at 1-min load average 57-60 on 24 cores, so read these against each other, not against the older table below.

| in-page kernel | SM full | SM baseline | SM none | OwnJs |
|---|---|---|---|---|
| fib(27) ms | 3.3-3.8 (3.7) | 13.9-14.8 (14.3) | 139.8-146.5 (143.2) | 22.5-27.3 (24.5) |
| prop loop 1M ms | 3.1-4.7 (3.6) | 38.6-40.5 (39.5) | 228.4-233.0 (229.2) | 58.1-66.7 (60.6) |
| string build 20k ms | 5.5-6.8 (5.8) | 5.9-6.5 (6.0) | 10.8-12.1 (11.2) | 10.6-11.8 (11.3) |
| array push+sum 200k ms | 4.4-4.9 (4.8) | 10.5-11.4 (10.7) | 55.3-56.1 (55.7) | 31.4-38.4 (35.6) |
| closure calls 1M ms | 5.5-7.0 (5.9) | 46.1-48.3 (46.7) | 361.0-466.0 (461.0) | 73.6-118.1 (106.2) |

SM runs inside a manuk page and ownjs in its own process, each timing only the evaluated expression. Against **baseline** (today's untrusted tier) OwnJs is slower on all five (medians 1.5x-3.3x, bands disjoint). Against **none** (jitless) it is faster on four (1.6x-5.8x) and ties string build (bands overlap).

Realm build (`realm_bench`: fresh global plus parse, compile and run of the host stubs and every prelude, no DOM bindings on either side, 3 x 20, arms alternating; load 50-100): OwnJs **117.9 [101.8-119.6] ms**, SpiderMonkey (default tiers) 32.1 [26.5-34.9] ms.

**Why no context gets it.** The FL.J1.1 bars are unmet: realm build <= 4.5 ms (117.9 ms here) and every ES5-core test262 file passing (6,927 of 8,088 at FL.J1.1, `docs/sprint/fl/j1/J1-1.md`), and it has no DOM bindings. Its case for later is the surface: `forbid(unsafe_code)` and no generated machine code. That is a property of the source, not a CVE record: it has had no adversarial testing comparable to SpiderMonkey's.

**Boa 0.22** is not a tier: test262 95.09% but 13-140x slower than SM on first-call kernels, no DOM bindings (JS-SCORECARD W7.T2). A JIT for our engine is not worth starting before the interpreter meets the bars above.

## Measured cost per tier (3 runs, min-max (median); in-page ms from `bench/own-js/page.html` kernels; SM through a11y-dump)
| metric | full | baseline | none (jitless) |
|---|---|---|---|
| fib(27) ms | 2.5-2.9 (2.6) | 7.9-9.9 (9.0) | 84.7-89.6 (86.0) |
| prop loop 1M ms | 2.9-2.9 (2.9) | 23.1-26.6 (23.7) | 176.8-180.0 (178.1) |
| string build 20k ms | 3.2-3.5 (3.2) | 3.4-3.8 (3.5) | 6.4-6.6 (6.5) |
| array push+sum 200k ms | 2.4-2.9 (2.4) | 6.1-6.2 (6.1) | 37.5-39.5 (38.2) |
| agent call, empty page, wall ms (one-shot process) | 52.5-55.8 (53.5) | 52.3-56.0 (54.0) | 55.1-59.9 (55.6) |
| agent call RSS MB | 34.5-35.6 (35.2) | 34.9-35.0 (35.0) | 34.3-35.4 (34.6) |
| MB per realm (50 iframes) | 0.338-0.348 (0.342) | 0.330-0.364 (0.350) | 0.320-0.325 (0.325) |

Reading: the tier does not change memory per realm or per-call fixed cost (bands overlap; ~0.33 MB/realm, ~35 MB RSS, ~54 ms one-shot call) — the entire cost of a tier is JS throughput on hot loops. Matches the earlier JIT.BASE microbench (full 30 / baseline 394 / jitless 3620 ms on a 10M loop; ratios 13x and 9.2x).

### Settle time, live web (FL.J2.c: a11y-dump wall ms per page, 200 sites = `docs/bench/corpus-crux-trend.txt`, 3 runs per tier, 1800 rows, chrome_ver=145.0.7632.116)
Per site, the 3-run median is taken; the paired comparison uses the 190 sites that returned a number in all 9 rows (10 sites had at least one 120 s TIMEOUT: 7 full / 16 baseline / 21 none rows in total, kept as TIMEOUT in the TSV and excluded here).

| tier | sum of per-site medians (190 sites) | median per-site ratio vs full | sites disjoint-band slower / faster than full |
|---|---|---|---|
| full | 1998 s | 1.00 | - |
| baseline | 2097 s (+5.0%) | 1.013 | 26 / 5 |
| none | 2360 s (+18.1% vs full, +12.5% vs baseline) | 1.043 | 44 / 10 (vs baseline) |

Paired median ratios: baseline/full 1.013, none/baseline 1.047, none/full 1.043.
Reading: the baseline tier's settle cost is small in aggregate (+5% on the 3-run pass). The 3-run pass flagged 26 sites as disjoint-band slower under baseline (and 5 faster). The FL.J2.c.a recheck (5 interleaved runs per tier on those 26) found none disjoint: all 26 bands overlap, sum +1.5%. Falsification bar was fewer than 10 sites disjoint-slower, so the claim that baseline is slower on specific sites is withdrawn: the cost is within noise on these sites, and the +5% sum is a 3-run figure that the recheck did not reproduce as a per-site effect. Caveat: the 26 were selected on the same first-pass data, so the recheck is a fresh sample of a pre-selected set, not an independent corpus. Jitless is the costly arm in the 3-run sum (+12.5% vs baseline; bands disjoint and slower on 44 sites), but the FL.J2.c.b recheck of those 44 sites (5 interleaved runs per tier) found only 5 disjoint-slower, 0 faster, 39 overlapping, sum +3.6%: the falsifier (fewer than 10) fired, so the 44-site claim is withdrawn to 5 per-site slowdowns (1.5x-1.8x). Per-site single examples (3-run median, ms): ebay full 14708 / baseline 17009 / none 26421; fdown.net 771 / 858 / 1551; bill.pitc.com.pk 3437 / 4948 / 3581; agoda full 21110 / baseline 31680 / none 18929 (agoda's bands span 12-33 s on every tier: network noise, read as no tier effect). Sites are network-bound; one box, one time window; the rows are not a controlled network. The policy decision (baseline for untrusted pages) was taken on the security axis; this table is the price, now measured, and the re-measure on the 26 flagged sites (FL.J2.c.a, above) found no disjoint-band slowdown.

## Security exposure per tier (from the repo's evidence; not re-derived)
| tier | JIT code pages | SpiderMonkey CVE exposure | unsafe surface |
|---|---|---|---|
| full | RWX-transition JIT pages, Ion + baseline + wasm JIT | the 12 CVEs fixed since ESR 140.12 (MFSA 2026-70 .. 2026-99, incl. critical CVE-2026-15718, wasm) were wasm/JIT bugs, 0 in the frontend (SYNTHESIS.md, LEDGER W1B03); **the full table counts 26 JS-engine CVEs in that window, 5 of them GC or other-runtime, so the 12-sample is not the window** | C++ engine + our embedding (616 `unsafe` sites, JS-SCORECARD) |
| baseline | baseline-compiler pages only; Ion and wasm JIT off | removes the Ion, wasm and regexp classes (82 CVEs); baseline tier keeps 4 confirmed CacheIR CVEs, up to 63 with JIT-unspecified | same |
| none | no generated code | removes the JIT class entirely (145 of 308 JS-engine CVEs since 2020); 163 remain (GC 55, runtime 98, frontend 5, builtins 5) (Microsoft 2021: ~45% of V8 CVEs were JIT, the rest are not removed by jitless) | same |
| OwnJs / Boa | none (interpreters) | no CVE history (not the same as no bugs) | 0 (ownjs, forbid) / ~566 mentions (Boa) |
CVE history **by tier since 2020** is measured in the section "CVE history by tier since 2020" below (MFSA titles plus Bugzilla; 97 CVEs stay unclassified).

## CVE history by tier since 2020 (FL.J2.a, measured 2026-12-19; chrome_ver=145.0.7632.116)

**Method.** 529 Mozilla advisory pages (`mfsa2020-01` .. `mfsa2026-142`, fetched from mozilla.org). 2023-16 was missing on the first pass and was re-fetched; 2021-46 returns 404 upstream, so it is not an advisory. Every `<h4 id="CVE-...">` entry was parsed; a CVE listed in several advisories is counted once (first advisory id shown). Tier comes from the component label in the advisory title (`JavaScript Engine: JIT component`, `JavaScript: WebAssembly component`, `JavaScript: GC component`, `JavaScript Engine component`, `JavaScript: Standard Library component`). Where the title names no component, the Bugzilla component of the linked bug decides (1533 bug ids were visible to anonymous REST; security-restricted bugs are not). Inside `JavaScript Engine: JIT`, the bug summary splits Ion (MIR/LIR node or codegen names such as `MObjectKeysLength`, `CodeGenerator`, `IonAnalysis`) from baseline/CacheIR (`baseline`, `CacheIR`, `IC`); a JIT CVE with neither is `JIT-unspecified`. Inside `JavaScript Engine component` the summary splits `frontend` (parser/bytecode words), `regexp`, `GC`, else `other-runtime`. Scripts: `/tmp/fl-j2a-parse/` (not committed); raw rows: `docs/sprint/fl/JS-POLICY-CVE.tsv` (all 2299 CVEs, one row each, with class and basis).

**Totals.** 2299 distinct CVEs in advisories dated 2020+. **308 are JS-engine CVEs** (table below; 214 tiered from advisory title or bug in FL.J2.a, +94 rollup CVEs tiered in FL.J2.a.a). 50 mention JavaScript in a title but are web content, XSLT, IMAP, Reader View or devtools (`excluded-not-engine`, in the TSV). 1759 carry a non-JS component. **97 cannot be tiered** (`UNLABELLED-memory-safety`, all listed in the TSV, each with the source that failed in its `basis` column). FL.J2.a.a found that the first pass had missed the per-CVE Bugzilla links on the rollup advisories ("Memory safety bugs fixed in Firefox N"): 274 of the 276 then-unlabelled CVEs link 1 to 65 bugs on their MFSA page, 1672 of 1778 distinct bug ids are visible to anonymous REST. Result for the 276: 94 contain at least one JavaScript-component bug (now JS-engine rows, basis `rollup-bug-component`), 85 have every bug visible and none JavaScript (`excluded-other-component`), 95 have security-restricted bugs and no visible JS bug, and 2 link no bug. The remaining 97 are the open bound. A rollup CVE is tiered by its **most persistent** visible JS bug (hardest to remove by turning JIT off: runtime > GC > frontend > builtins > baseline > JIT-unspecified > regexp > Ion > wasm), so no removal count is inflated by a rollup that also has a non-JIT bug. Red Hat's hydra API and the Debian tracker were checked for CVE-2024-9403: they carry only the rollup text, no component, so they cannot resolve restricted bugs. Reproduce: `scripts/js-policy-cve/rollup.py <mfsa-pages-dir> <bugzilla-json>`.

### Counts per tier (308 JS-engine CVEs)

| tier | CVEs | full | baseline | none |
|---|---|---|---|---|
| Ion (MIR/LIR/codegen named) | 16 | yes | no | no |
| wasm-JIT (`JavaScript: WebAssembly`) | 64 | yes | no | no |
| regexp (native regexp, 2 CVEs) | 2 | yes | no | no |
| JIT-unspecified (no tier in title or bug) | 59 | yes | **maybe** | no |
| baseline/CacheIR (named) | 4 | yes | yes | no |
| GC (`JavaScript: GC`) | 55 | yes | yes | yes |
| frontend (parser/bytecode) | 5 | yes | yes | yes |
| other-runtime (`JavaScript Engine component`, no JIT/GC/parser words) | 98 | yes | yes | yes |
| other-builtins (`JavaScript: Standard Library`) | 5 | yes | yes | yes |
| **sure reachable** | | **308** | **167** | **163** |

Baseline and none assumptions: manuk's `baseline` turns Ion, native regexp and wasm JIT off; `none` turns every JIT tier off (`tier_for` in `engine/js/src/policy.rs`). Under `none` the wasm and regexp rows are also off.

### The baseline-vs-none exposure delta, as a number

- **Baseline-tier CVEs that `none` removes: 4 confirmed, up to 63.** The confirmed ones are CVE-2023-23606, CVE-2023-4585, CVE-2024-1553 and CVE-2026-8389 (CacheIR named). The upper bound adds the 59 JIT-unspecified CVEs, which may be baseline or Ion. Sure reachable: 167 under baseline, 163 under none.
- **Full-vs-baseline delta: 82 confirmed removed by baseline** (Ion 16, wasm 64, regexp 2), **up to 141** if every JIT-unspecified CVE is Ion.
- **Full-vs-none delta: 145 of 308 (47%)** removed by none. The 163 left under none are GC (55), other-runtime (98), frontend (5) and builtins (5).
- Unknown: the 97 still-unlabelled CVEs (all have security-restricted bugs or no linked bug). Their tiers would move every figure above by up to 97 in either direction. Before FL.J2.a.a the same bound was 276 and the none share was 52% of 214; the share moved because rollup CVEs are mostly non-JIT bugs.

### Correction to the 12-CVE sample

SYNTHESIS.md and the security table above say the 12 CVEs fixed since ESR 140.12 (MFSA 2026-70..99) were all wasm/JIT and none frontend. The advisory table does not support the "all wasm/JIT" part. In MFSA 2026-70..2026-99 (a CVE counted if any of its advisories falls in the range) there are **34 JS-engine CVEs** after FL.J2.a.a: wasm-JIT 13, other-runtime 7, JIT-unspecified 7, GC 4, Ion 1, regexp 1, **frontend 1**. The first pass (26 CVEs, frontend 0) predates the rollup tiering; the "0 frontend" claim no longer holds (one rollup CVE has a parser/bytecode bug). The sample and the window do not agree, so the sample cannot stand in for the window; the CVEs in the TSV are the reference.

### Table: every JS-engine CVE since 2020 (308 rows; the other 1991 are in the TSV)

| CVE | first MFSA | tier | basis | advisory title (component) |
|---|---|---|---|---|
| CVE-2020-26950 | 2020-49 | Ion (MIR/LIR/codegen named) | bug-component | Write side effects in MCallGetProperty opcode not accounted for |
| CVE-2022-0511 | 2022-04 | Ion (MIR/LIR/codegen named) | rollup-bug-component (2 JS of 28 bugs, 28 visible) | Memory safety bugs fixed in Firefox 97 |
| CVE-2022-28285 | 2022-13 | Ion (MIR/LIR/codegen named) | bug-component | Incorrect AliasSet used in JIT Codegen |
| CVE-2022-38475 | 2022-33 | Ion (MIR/LIR/codegen named) | bug-component | Attacker could write a value to a zero-length array |
| CVE-2023-25751 | 2023-09 | Ion (MIR/LIR/codegen named) | bug-component | Incorrect code generation during JIT compilation |
| CVE-2023-29548 | 2023-13 | Ion (MIR/LIR/codegen named) | bug-component | Incorrect optimization result on ARM64 |
| CVE-2023-5172 | 2023-41 | Ion (MIR/LIR/codegen named) | bug-component | Memory Corruption in Ion Hints |
| CVE-2024-29943 | 2024-15 | Ion (MIR/LIR/codegen named) | bug-component | Out-of-bounds access via Range Analysis bypass |
| CVE-2024-3854 | 2024-18 | Ion (MIR/LIR/codegen named) | bug-component | Out-of-bounds-read after mis-optimized switch statement |
| CVE-2024-9400 | 2024-46 | Ion (MIR/LIR/codegen named) | bug-component | Potential memory corruption during JIT compilation |
| CVE-2026-100813 | 2026-101 | Ion (MIR/LIR/codegen named) | title-label+bug-summary | Invalid pointer in the JavaScript Engine: JIT component |
| CVE-2026-10702 | 2026-54 | Ion (MIR/LIR/codegen named) | title-label+bug-summary | JIT miscompilation in the JavaScript Engine: JIT component |
| CVE-2026-109721 | 2026-106 | Ion (MIR/LIR/codegen named) | title-label+bug-summary | Incorrect boundary conditions in the JavaScript Engine: JIT component |
| CVE-2026-109722 | 2026-106 | Ion (MIR/LIR/codegen named) | title-label+bug-summary | JIT miscompilation in the JavaScript Engine: JIT component |
| CVE-2026-2783 | 2026-13 | Ion (MIR/LIR/codegen named) | title-label+bug-summary | Information disclosure due to JIT miscompilation in the JavaScript Engine: JIT component |
| CVE-2026-8388 | 2026-45 | Ion (MIR/LIR/codegen named) | title-label+bug-summary | Incorrect boundary conditions in the JavaScript Engine: JIT component |
| CVE-2020-15681 | 2020-45 | wasm-JIT | bug-component | Multiple WASM threads may have overwritten each others' stub table entries |
| CVE-2020-15683 | 2020-45 | wasm-JIT | rollup-bug-component (1 JS of 6 bugs, 6 visible) | Memory safety bugs fixed in Firefox 82 and Firefox ESR 78.4 |
| CVE-2020-35113 | 2020-54 | wasm-JIT | rollup-bug-component (1 JS of 2 bugs, 2 visible) | Memory safety bugs fixed in Firefox 84 and Firefox ESR 78.6 |
| CVE-2021-23970 | 2021-07 | wasm-JIT | bug-component | Multithreaded WASM triggered assertions validating separation of script domains |
| CVE-2021-29945 | 2021-14 | wasm-JIT | bug-component | Incorrect size computation in WebAssembly JIT could lead to null-reads |
| CVE-2021-38494 | 2021-38 | wasm-JIT | rollup-bug-component (1 JS of 2 bugs, 2 visible) | Memory safety bugs fixed in Firefox 92 |
| CVE-2021-43539 | 2021-52 | wasm-JIT | bug-component | GC rooting failure when calling wasm instance methods |
| CVE-2022-31740 | 2022-20 | wasm-JIT | bug-component | Register allocation problem in WASM on arm64 |
| CVE-2022-40957 | 2022-40 | wasm-JIT | bug-component | Incoherent instruction cache when building WASM on ARM64 |
| CVE-2022-46878 | 2022-51 | wasm-JIT | rollup-bug-component (1 JS of 6 bugs, 6 visible) | Memory safety bugs fixed in Firefox 108 and Firefox ESR 102.6 |
| CVE-2023-32211 | 2023-16 | wasm-JIT | bug-component | Content process crash due to invalid wasm code |
| CVE-2023-34416 | 2023-19 | wasm-JIT | rollup-bug-component (1 JS of 10 bugs, 10 visible) | Memory safety bugs fixed in Firefox 114 and Firefox ESR 102.12 |
| CVE-2023-4046 | 2023-29 | wasm-JIT | bug-component | Incorrect value used during WASM compilation |
| CVE-2023-5731 | 2023-45 | wasm-JIT | rollup-bug-component (1 JS of 4 bugs, 4 visible) | Memory safety bugs fixed in Firefox 119 |
| CVE-2023-6864 | 2023-54 | wasm-JIT | rollup-bug-component (1 JS of 9 bugs, 9 visible) | Memory safety bugs fixed in Firefox 121, Firefox ESR 115.6, and Thunderbird 115.6 |
| CVE-2023-6873 | 2023-56 | wasm-JIT | rollup-bug-component (1 JS of 3 bugs, 3 visible) | Memory safety bugs fixed in Firefox 121 |
| CVE-2024-0754 | 2024-01 | wasm-JIT | bug-component | Crash when using some WASM files in devtools |
| CVE-2024-1557 | 2024-05 | wasm-JIT | rollup-bug-component (1 JS of 7 bugs, 7 visible) | Memory safety bugs fixed in Firefox 123 |
| CVE-2024-2606 | 2024-12 | wasm-JIT | bug-component | Mishandling of WASM register values |
| CVE-2024-3856 | 2024-18 | wasm-JIT | bug-component | Use-after-free in WASM garbage collection |
| CVE-2024-3857 | 2024-18 | wasm-JIT | bug-component | Incorrect JITting of arguments led to use-after-free during garbage collection |
| CVE-2024-4775 | 2024-21 | wasm-JIT | bug-component | Invalid memory access in the built-in profiler |
| CVE-2024-7520 | 2024-33 | wasm-JIT | bug-component | Type confusion in WebAssembly |
| CVE-2024-7521 | 2024-33 | wasm-JIT | bug-component | Incomplete WebAssembly exception handing |
| CVE-2024-8385 | 2024-39 | wasm-JIT | bug-component | WASM type confusion involving ArrayTypes |
| CVE-2024-9403 | 2024-46 | wasm-JIT | bug-component | Memory safety bugs fixed in Firefox 131 and Thunderbird 131 |
| CVE-2025-1011 | 2025-07 | wasm-JIT | bug-component | A bug in WebAssembly code generation could result in a crash |
| CVE-2025-11715 | 2025-81 | wasm-JIT | rollup-bug-component (1 JS of 7 bugs, 6 visible) | Memory safety bugs fixed in Firefox ESR 140.4, Thunderbird ESR 140.4, Firefox 144 and Thunderbird 144 |
| CVE-2025-13016 | 2025-87 | wasm-JIT | title-label | Incorrect boundary conditions in the JavaScript: WebAssembly component |
| CVE-2025-1933 | 2025-14 | wasm-JIT | bug-component | JIT corruption of WASM i32 return values on 64-bit CPUs |
| CVE-2025-3034 | 2025-20 | wasm-JIT | rollup-bug-component (1 JS of 3 bugs, 3 visible) | Memory safety bugs fixed in Firefox 137 and Thunderbird 137 |
| CVE-2025-5268 | 2025-42 | wasm-JIT | rollup-bug-component (1 JS of 4 bugs, 4 visible) | Memory safety bugs fixed in Firefox 139, Thunderbird 139, Firefox ESR 128.11, and Thunderbird 128.11 |
| CVE-2025-8027 | 2025-56 | wasm-JIT | bug-component | JavaScript engine only wrote partial return value to stack |
| CVE-2025-8028 | 2025-56 | wasm-JIT | bug-component | Large branch table could lead to truncated instruction |
| CVE-2026-100765 | 2026-100 | wasm-JIT | title-label | Use-after-free in the JavaScript: WebAssembly component |
| CVE-2026-100769 | 2026-100 | wasm-JIT | title-label | Use-after-free in the JavaScript: WebAssembly component |
| CVE-2026-100776 | 2026-100 | wasm-JIT | title-label | Use-after-free in the JavaScript: WebAssembly component |
| CVE-2026-100788 | 2026-100 | wasm-JIT | title-label | Invalid pointer in the JavaScript: WebAssembly component |
| CVE-2026-100792 | 2026-100 | wasm-JIT | title-label | JIT miscompilation in the JavaScript: WebAssembly component |
| CVE-2026-100796 | 2026-101 | wasm-JIT | title-label | Use-after-free in the JavaScript: WebAssembly component |
| CVE-2026-100817 | 2026-101 | wasm-JIT | title-label | Other issue in the JavaScript: WebAssembly component |
| CVE-2026-109720 | 2026-106 | wasm-JIT | title-label | JIT miscompilation in the JavaScript: WebAssembly component |
| CVE-2026-109748 | 2026-106 | wasm-JIT | title-label | Use-after-free in the JavaScript: WebAssembly component |
| CVE-2026-109749 | 2026-106 | wasm-JIT | title-label | Use-after-free in the JavaScript: WebAssembly component |
| CVE-2026-109761 | 2026-106 | wasm-JIT | title-label | Use-after-free in the JavaScript: WebAssembly component |
| CVE-2026-117955 | 2026-118 | wasm-JIT | title-label | JIT miscompilation in the JavaScript: WebAssembly component |
| CVE-2026-12321 | 2026-57 | wasm-JIT | title-label | JIT miscompilation in the JavaScript: WebAssembly component |
| CVE-2026-135580 | 2026-131 | wasm-JIT | title-label | Use-after-free in the JavaScript: WebAssembly component |
| CVE-2026-15718 | 2026-67 | wasm-JIT | title-label | Invalid pointer in the JavaScript: WebAssembly component |
| CVE-2026-16363 | 2026-68 | wasm-JIT | title-label | JIT miscompilation in the JavaScript: WebAssembly component |
| CVE-2026-16368 | 2026-68 | wasm-JIT | title-label | Incorrect boundary conditions in the JavaScript: WebAssembly component |
| CVE-2026-16369 | 2026-68 | wasm-JIT | title-label | Integer overflow in the JavaScript: WebAssembly component |
| CVE-2026-2767 | 2026-13 | wasm-JIT | title-label | Use-after-free in the JavaScript: WebAssembly component |
| CVE-2026-2792 | 2026-13 | wasm-JIT | rollup-bug-component (1 JS of 4 bugs, 3 visible) | Memory safety bugs fixed in Firefox ESR 140.8, Thunderbird ESR 140.8, Firefox 148 and Thunderbird 148 |
| CVE-2026-2796 | 2026-13 | wasm-JIT | title-label | JIT miscompilation in the JavaScript: WebAssembly component |
| CVE-2026-2801 | 2026-13 | wasm-JIT | title-label | Incorrect boundary conditions in the JavaScript: WebAssembly component |
| CVE-2026-2804 | 2026-13 | wasm-JIT | title-label | Use-after-free in the JavaScript: WebAssembly component |
| CVE-2026-5731 | 2026-25 | wasm-JIT | rollup-bug-component (1 JS of 28 bugs, 28 visible) | Memory safety bugs fixed in Firefox ESR 115.34.1, Firefox ESR 140.9.1, Thunderbird ESR 140.9.1, Firefox 149.0.2 and Thunderbird 149.0.2 |
| CVE-2026-6757 | 2026-30 | wasm-JIT | title-label | Invalid pointer in the JavaScript: WebAssembly component |
| CVE-2026-6758 | 2026-30 | wasm-JIT | title-label | Use-after-free in the JavaScript: WebAssembly component |
| CVE-2026-7323 | 2026-35 | wasm-JIT | rollup-bug-component (1 JS of 4 bugs, 4 visible) | Memory safety bugs fixed in Firefox ESR 140.10.1 and Firefox 150.0.1 |
| CVE-2026-74936 | 2026-74 | wasm-JIT | title-label | Use-after-free in the JavaScript: WebAssembly component |
| CVE-2026-8390 | 2026-45 | wasm-JIT | title-label | Use-after-free in the JavaScript: WebAssembly component |
| CVE-2026-92040 | 2026-90 | wasm-JIT | title-label | Use-after-free in the JavaScript: WebAssembly component |
| CVE-2025-1934 | 2025-14 | regexp | bug-component | Unexpected GC during RegExp bailout processing |
| CVE-2026-74990 | 2026-74 | regexp | rollup-bug-component (2 JS of 36 bugs, 36 visible) | Internally found bugs fixed in Firefox ESR 115.39, Firefox ESR 140.14, Firefox ESR 153.1 and Firefox 154 |
| CVE-2019-17026 | 2020-03 | JIT-unspecified | bug-component | IonMonkey type confusion with StoreElementHole and FallibleStoreElement |
| CVE-2020-12395 | 2020-16 | JIT-unspecified | rollup-bug-component (2 JS of 8 bugs, 8 visible) | Memory safety bugs fixed in Firefox 76 and Firefox ESR 68.8 |
| CVE-2020-12417 | 2020-24 | JIT-unspecified | bug-component | Memory corruption due to missing sign-extension for ValueTags on ARM64 |
| CVE-2020-15656 | 2020-30 | JIT-unspecified | bug-component | Type confusion for special arguments in IonMonkey |
| CVE-2021-23988 | 2021-10 | JIT-unspecified | rollup-bug-component (1 JS of 2 bugs, 2 visible) | Memory safety bugs fixed in Firefox 87 |
| CVE-2021-29955 | 2021-10 | JIT-unspecified | bug-component | Transient Execution Vulnerability allowed leaking arbitrary memory address |
| CVE-2021-29981 | 2021-33 | JIT-unspecified | bug-component | Live range splitting could have led to conflicting assignments in the JIT |
| CVE-2021-29982 | 2021-33 | JIT-unspecified | bug-component | Single bit data leak due to incorrect JIT optimization and type confusion |
| CVE-2021-29984 | 2021-33 | JIT-unspecified | bug-component | Incorrect instruction reordering during JIT optimization |
| CVE-2022-2505 | 2022-28 | JIT-unspecified | rollup-bug-component (1 JS of 2 bugs, 2 visible) | Memory safety bugs fixed in Firefox 103 and 102.1 |
| CVE-2022-28289 | 2022-13 | JIT-unspecified | rollup-bug-component (1 JS of 7 bugs, 7 visible) | Memory safety bugs fixed in Firefox 99 and Firefox ESR 91.8 |
| CVE-2023-28176 | 2023-09 | JIT-unspecified | rollup-bug-component (1 JS of 5 bugs, 5 visible) | Memory safety bugs fixed in Firefox 111 and Firefox ESR 102.9 |
| CVE-2023-29550 | 2023-13 | JIT-unspecified | rollup-bug-component (1 JS of 12 bugs, 12 visible) | Memory safety bugs fixed in Firefox 112 and Firefox ESR 102.10 |
| CVE-2023-29551 | 2023-13 | JIT-unspecified | rollup-bug-component (1 JS of 14 bugs, 14 visible) | Memory safety bugs fixed in Firefox 112 |
| CVE-2024-2607 | 2024-12 | JIT-unspecified | bug-component | JIT code failed to save return registers on Armv7-A |
| CVE-2024-3855 | 2024-18 | JIT-unspecified | bug-component | Incorrect JIT optimization of MSubstr leads to out-of-bounds reads |
| CVE-2024-3858 | 2024-18 | JIT-unspecified | bug-component | Corrupt pointer dereference in js::CheckTracedThing<js::Shape> |
| CVE-2024-3860 | 2024-18 | JIT-unspecified | bug-component | Crash when tracing empty shape lists |
| CVE-2024-8387 | 2024-39 | JIT-unspecified | rollup-bug-component (2 JS of 3 bugs, 3 visible) | Memory safety bugs fixed in Firefox 130, Firefox ESR 128.2, and Thunderbird 128.2 |
| CVE-2024-9401 | 2024-46 | JIT-unspecified | rollup-bug-component (1 JS of 4 bugs, 4 visible) | Memory safety bugs fixed in Firefox 131, Firefox ESR 115.16, Firefox ESR 128.3, Thunderbird 131, and Thunderbird 128.3 |
| CVE-2024-9402 | 2024-46 | JIT-unspecified | rollup-bug-component (4 JS of 9 bugs, 9 visible) | Memory safety bugs fixed in Firefox 131, Firefox ESR 128.3, Thunderbird 131, and Thunderbird 128.3 |
| CVE-2025-0247 | 2025-01 | JIT-unspecified | rollup-bug-component (1 JS of 6 bugs, 6 visible) | Memory safety bugs fixed in Firefox 134 and Thunderbird 134 |
| CVE-2025-11153 | 2025-80 | JIT-unspecified | title-label+bug-summary | JIT miscompilation in the JavaScript Engine: JIT component |
| CVE-2025-13024 | 2025-87 | JIT-unspecified | title-label+bug-summary | JIT miscompilation in the JavaScript Engine: JIT component |
| CVE-2025-14324 | 2025-92 | JIT-unspecified | title-label+bug-summary | JIT miscompilation in the JavaScript Engine: JIT component |
| CVE-2025-14325 | 2025-92 | JIT-unspecified | title-label+bug-summary | JIT miscompilation in the JavaScript Engine: JIT component |
| CVE-2025-14330 | 2025-92 | JIT-unspecified | title-label+bug-summary | JIT miscompilation in the JavaScript Engine: JIT component |
| CVE-2025-1937 | 2025-14 | JIT-unspecified | rollup-bug-component (1 JS of 2 bugs, 2 visible) | Memory safety bugs fixed in Firefox 136, Thunderbird 136, Firefox ESR 115.21, Firefox ESR 128.8, and Thunderbird 128.8 |
| CVE-2025-3031 | 2025-20 | JIT-unspecified | bug-component | JIT optimization bug with different stack slot sizes |
| CVE-2025-4919 | 2025-36 | JIT-unspecified | bug-component | Out-of-bounds access when optimizing linear sums |
| CVE-2025-9187 | 2025-64 | JIT-unspecified | rollup-bug-component (1 JS of 4 bugs, 4 visible) | Memory safety bugs fixed in Firefox 142 and Thunderbird 142 |
| CVE-2026-100814 | 2026-100 | JIT-unspecified | title-label+bug-summary | Incorrect boundary conditions in the JavaScript Engine: JIT component |
| CVE-2026-100825 | 2026-100 | JIT-unspecified | title-label+bug-summary | Use-after-free in the JavaScript Engine: JIT component |
| CVE-2026-109729 | 2026-106 | JIT-unspecified | title-label+bug-summary | Use-after-free in the JavaScript Engine: JIT component |
| CVE-2026-109733 | 2026-106 | JIT-unspecified | title-label+bug-summary | JIT miscompilation in the JavaScript Engine: JIT component |
| CVE-2026-117890 | 2026-118 | JIT-unspecified | title-label+no-bug-text | JIT miscompilation in the JavaScript Engine: JIT component |
| CVE-2026-117891 | 2026-118 | JIT-unspecified | title-label+no-bug-text | Use-after-free in the JavaScript Engine: JIT component |
| CVE-2026-117898 | 2026-118 | JIT-unspecified | title-label+no-bug-text | Use-after-free in the JavaScript Engine: JIT component |
| CVE-2026-117942 | 2026-118 | JIT-unspecified | title-label+no-bug-text | Incorrect boundary conditions in the JavaScript Engine: JIT component |
| CVE-2026-117969 | 2026-118 | JIT-unspecified | title-label+no-bug-text | Invalid pointer in the JavaScript Engine: JIT component |
| CVE-2026-117982 | 2026-118 | JIT-unspecified | title-label+no-bug-text | Invalid pointer in the JavaScript Engine: JIT component |
| CVE-2026-118014 | 2026-118 | JIT-unspecified | title-label+no-bug-text | Use-after-free in the JavaScript Engine: JIT component |
| CVE-2026-124939 | 2026-125 | JIT-unspecified | title-label+no-bug-text | JIT miscompilation in the JavaScript Engine: JIT component |
| CVE-2026-124946 | 2026-125 | JIT-unspecified | title-label+no-bug-text | Invalid pointer in the JavaScript Engine: JIT component |
| CVE-2026-135540 | 2026-131 | JIT-unspecified | title-label+no-bug-text | Incorrect boundary conditions in the JavaScript Engine: JIT component |
| CVE-2026-135556 | 2026-131 | JIT-unspecified | title-label+no-bug-text | Invalid pointer in the JavaScript Engine: JIT component |
| CVE-2026-135566 | 2026-131 | JIT-unspecified | title-label+no-bug-text | Use-after-free in the JavaScript Engine: JIT component |
| CVE-2026-147057 | 2026-136 | JIT-unspecified | title-label+no-bug-text | Incorrect boundary conditions in the JavaScript Engine: JIT component |
| CVE-2026-147058 | 2026-136 | JIT-unspecified | title-label+no-bug-text | Undefined behavior in the JavaScript Engine: JIT component |
| CVE-2026-147108 | 2026-136 | JIT-unspecified | title-label+no-bug-text | Incorrect boundary conditions in the JavaScript Engine: JIT component |
| CVE-2026-147110 | 2026-136 | JIT-unspecified | title-label+no-bug-text | Incorrect boundary conditions in the JavaScript Engine: JIT component |
| CVE-2026-16355 | 2026-68 | JIT-unspecified | title-label+bug-summary | JIT miscompilation in the JavaScript Engine: JIT component |
| CVE-2026-16392 | 2026-68 | JIT-unspecified | title-label+bug-summary | JIT miscompilation in the JavaScript Engine: JIT component |
| CVE-2026-16410 | 2026-68 | JIT-unspecified | title-label+bug-summary | JIT miscompilation in the JavaScript Engine: JIT component |
| CVE-2026-2764 | 2026-13 | JIT-unspecified | title-label+no-bug-text | JIT miscompilation, use-after-free in the JavaScript Engine: JIT component |
| CVE-2026-2766 | 2026-13 | JIT-unspecified | title-label+bug-summary | Use-after-free in the JavaScript Engine: JIT component |
| CVE-2026-4698 | 2026-20 | JIT-unspecified | title-label+bug-summary | JIT miscompilation in the JavaScript Engine: JIT component |
| CVE-2026-74976 | 2026-74 | JIT-unspecified | title-label+bug-summary | JIT miscompilation in the JavaScript Engine: JIT component |
| CVE-2026-92021 | 2026-92 | JIT-unspecified | title-label+no-bug-text | Use-after-free in the JavaScript Engine: JIT component |
| CVE-2023-23606 | 2023-01 | baseline/CacheIR | rollup-bug-component (2 JS of 10 bugs, 10 visible) | Memory safety bugs fixed in Firefox 109 |
| CVE-2023-4585 | 2023-34 | baseline/CacheIR | rollup-bug-component (1 JS of 5 bugs, 5 visible) | Memory safety bugs fixed in Firefox 117, Firefox ESR 115.2, and Thunderbird 115.2 |
| CVE-2024-1553 | 2024-05 | baseline/CacheIR | rollup-bug-component (2 JS of 15 bugs, 15 visible) | Memory safety bugs fixed in Firefox 123, Firefox ESR 115.8, and Thunderbird 115.8 |
| CVE-2026-8389 | 2026-45 | baseline/CacheIR | title-label+bug-summary | JIT miscompilation in the JavaScript Engine: JIT component |
| CVE-2019-17025 | 2020-01 | GC | rollup-bug-component (1 JS of 7 bugs, 7 visible) | Memory safety bugs fixed in Firefox 72 |
| CVE-2020-12426 | 2020-24 | GC | rollup-bug-component (2 JS of 4 bugs, 4 visible) | Memory safety bugs fixed in Firefox 78 |
| CVE-2020-15670 | 2020-36 | GC | rollup-bug-component (1 JS of 4 bugs, 4 visible) | Memory safety bugs fixed in Firefox 80 and Firefox ESR 78.2 |
| CVE-2020-15674 | 2020-42 | GC | rollup-bug-component (1 JS of 4 bugs, 4 visible) | Memory safety bugs fixed in Firefox 81 |
| CVE-2020-26960 | 2020-50 | GC | bug-component | Potential use-after-free in uses of nsTArray |
| CVE-2020-26968 | 2020-50 | GC | rollup-bug-component (1 JS of 8 bugs, 8 visible) | Memory safety bugs fixed in Firefox 83 and Firefox ESR 78.5 |
| CVE-2021-23960 | 2021-03 | GC | bug-component | Use-after-poison for incorrectly redeclared JavaScript variables during GC |
| CVE-2021-23979 | 2021-07 | GC | rollup-bug-component (3 JS of 11 bugs, 11 visible) | Memory safety bugs fixed in Firefox 86 |
| CVE-2021-29947 | 2021-16 | GC | rollup-bug-component (2 JS of 5 bugs, 5 visible) | Memory safety bugs fixed in Firefox 88 |
| CVE-2021-29977 | 2021-28 | GC | rollup-bug-component (2 JS of 8 bugs, 8 visible) | Memory safety bugs fixed in Firefox 90 |
| CVE-2022-31745 | 2022-20 | GC | bug-component | Incorrect Assertion caused by unoptimized array shift operations |
| CVE-2022-42932 | 2022-44 | GC | rollup-bug-component (1 JS of 3 bugs, 3 visible) | Memory safety bugs fixed in Firefox 106 and Firefox ESR 102.4 |
| CVE-2022-45409 | 2022-47 | GC | bug-component | Use-after-free in Garbage Collection |
| CVE-2022-46885 | 2022-44 | GC | rollup-bug-component (1 JS of 4 bugs, 4 visible) | Memory safety bugs fixed in Firefox 106 |
| CVE-2023-29535 | 2023-13 | GC | bug-component | Potential Memory Corruption following Garbage Collector compaction |
| CVE-2023-29544 | 2023-13 | GC | bug-component | Memory Corruption in garbage collector |
| CVE-2023-37212 | 2023-22 | GC | rollup-bug-component (2 JS of 8 bugs, 8 visible) | Memory safety bugs fixed in Firefox 115 |
| CVE-2023-4057 | 2023-29 | GC | bug-component | Memory safety bugs fixed in Firefox 116, Firefox ESR 115.1, and Thunderbird 115.1 |
| CVE-2023-4058 | 2023-29 | GC | rollup-bug-component (1 JS of 2 bugs, 2 visible) | Memory safety bugs fixed in Firefox 116 |
| CVE-2023-4577 | 2023-34 | GC | bug-component | Memory corruption in JIT UpdateRegExpStatics |
| CVE-2023-5728 | 2023-45 | GC | bug-component | Improper object tracking during GC in the JavaScript engine could have led to a crash. |
| CVE-2024-3853 | 2024-18 | GC | bug-component | Use-after-free if garbage collection runs during realm initialization |
| CVE-2024-3862 | 2024-18 | GC | bug-component | Potential use of uninitialized memory in MarkStack assignment operator on self-assignment |
| CVE-2024-5688 | 2024-25 | GC | bug-component | Use-after-free in JavaScript object transplant |
| CVE-2024-5700 | 2024-25 | GC | rollup-bug-component (2 JS of 4 bugs, 4 visible) | Memory safety bugs fixed in Firefox 127, Firefox ESR 115.12, and Thunderbird 115.12 |
| CVE-2024-7527 | 2024-33 | GC | bug-component | Use-after-free in JavaScript garbage collection |
| CVE-2024-7530 | 2024-33 | GC | bug-component | Use-after-free in JavaScript code coverage collection |
| CVE-2024-8384 | 2024-39 | GC | bug-component | Garbage collection could mis-color cross-compartment objects in OOM conditions |
| CVE-2025-10532 | 2025-73 | GC | title-label | Incorrect boundary conditions in the JavaScript: GC component |
| CVE-2025-6436 | 2025-51 | GC | rollup-bug-component (1 JS of 6 bugs, 6 visible) | Memory safety bugs fixed in Firefox 140 and Thunderbird 140 |
| CVE-2026-0885 | 2026-01 | GC | title-label | Use-after-free in the JavaScript: GC component |
| CVE-2026-117865 | 2026-118 | GC | title-label | Use-after-free in the JavaScript: GC component |
| CVE-2026-117904 | 2026-118 | GC | title-label | Use-after-free in the JavaScript: GC component |
| CVE-2026-117909 | 2026-118 | GC | title-label | Use-after-free in the JavaScript: GC component |
| CVE-2026-117994 | 2026-118 | GC | title-label | Use-after-free in the JavaScript: GC component |
| CVE-2026-118007 | 2026-118 | GC | title-label | Use-after-free in the JavaScript: GC component |
| CVE-2026-118026 | 2026-118 | GC | title-label | Invalid pointer in the JavaScript: GC component |
| CVE-2026-124870 | 2026-125 | GC | title-label | Incorrect boundary conditions in the JavaScript: GC component |
| CVE-2026-124884 | 2026-125 | GC | title-label | Use-after-free in the JavaScript: GC component |
| CVE-2026-124892 | 2026-125 | GC | title-label | Use-after-free in the JavaScript: GC component |
| CVE-2026-124897 | 2026-125 | GC | title-label | Use-after-free in the JavaScript: GC component |
| CVE-2026-147067 | 2026-136 | GC | title-label | Use-after-free in the JavaScript: GC component |
| CVE-2026-147072 | 2026-136 | GC | title-label | Use-after-free in the JavaScript: GC component |
| CVE-2026-147085 | 2026-136 | GC | title-label | Use-after-free in the JavaScript: GC component |
| CVE-2026-2758 | 2026-13 | GC | title-label | Use-after-free in the JavaScript: GC component |
| CVE-2026-2795 | 2026-13 | GC | title-label | Use-after-free in the JavaScript: GC component |
| CVE-2026-2797 | 2026-13 | GC | title-label | Use-after-free in the JavaScript: GC component |
| CVE-2026-2802 | 2026-13 | GC | title-label | Race condition in the JavaScript: GC component |
| CVE-2026-3847 | 2026-19 | GC | rollup-bug-component (1 JS of 3 bugs, 3 visible) | Memory safety bugs fixed in Firefox 148.0.2 |
| CVE-2026-7322 | 2026-35 | GC | rollup-bug-component (1 JS of 19 bugs, 18 visible) | Memory safety bugs fixed in Firefox ESR 115.35.1, Firefox ESR 140.10.1 and Firefox 150.0.1 |
| CVE-2026-7324 | 2026-35 | GC | rollup-bug-component (1 JS of 4 bugs, 4 visible) | Memory safety bugs fixed in Firefox 150.0.1 |
| CVE-2026-74937 | 2026-74 | GC | title-label | Use-after-free in the JavaScript: GC component |
| CVE-2026-74938 | 2026-74 | GC | title-label | Mitigation bypass in the JavaScript: GC component |
| CVE-2026-84118 | 2026-82 | GC | title-label | Use-after-free in the JavaScript: GC component |
| CVE-2026-84144 | 2026-82 | GC | rollup-bug-component (2 JS of 34 bugs, 33 visible) | Internally found bugs fixed in Firefox 155 and Firefox ESR 153.2 |
| CVE-2024-5694 | 2024-25 | frontend | bug-component | Use-after-free in JavaScript Strings |
| CVE-2025-0240 | 2025-01 | frontend | bug-component | Compartment mismatch when parsing JavaScript JSON module |
| CVE-2025-13027 | 2025-87 | frontend | rollup-bug-component (2 JS of 4 bugs, 4 visible) | Memory safety bugs fixed in Firefox 145 and Thunderbird 145 |
| CVE-2026-12328 | 2026-57 | frontend | rollup-bug-component (1 JS of 11 bugs, 11 visible) | Memory safety bugs fixed in Firefox ESR 115.37, Firefox ESR 140.12, Thunderbird ESR 140.12, Firefox 152 and Thunderbird 152 |
| CVE-2026-84142 | 2026-82 | frontend | rollup-bug-component (5 JS of 10 bugs, 10 visible) | Internally found bugs fixed in Firefox 155 |
| CVE-2020-12406 | 2020-20 | other-runtime | bug-component | JavaScript type confusion with NativeTypes |
| CVE-2020-12425 | 2020-24 | other-runtime | bug-component | Out of bound read in Date.parse() |
| CVE-2020-15659 | 2020-30 | other-runtime | rollup-bug-component (3 JS of 12 bugs, 12 visible) | Memory safety bugs fixed in Firefox 79 |
| CVE-2020-16042 | 2020-54 | other-runtime | bug-component | Operations on a BigInt could have caused uninitialized memory to be exposed |
| CVE-2020-26952 | 2020-50 | other-runtime | bug-component | Out of memory handling of JITed, inlined functions could lead to a memory corruption |
| CVE-2020-35114 | 2020-54 | other-runtime | rollup-bug-component (2 JS of 5 bugs, 5 visible) | Memory safety bugs fixed in Firefox 84 |
| CVE-2020-6800 | 2020-05 | other-runtime | rollup-bug-component (2 JS of 7 bugs, 7 visible) | Memory safety bugs fixed in Firefox 73 and Firefox ESR 68.5 |
| CVE-2020-6814 | 2020-08 | other-runtime | rollup-bug-component (2 JS of 5 bugs, 5 visible) | Memory safety bugs fixed in Firefox 74 and Firefox ESR 68.6 |
| CVE-2020-6825 | 2020-12 | other-runtime | rollup-bug-component (2 JS of 3 bugs, 3 visible) | Memory safety bugs fixed in Firefox 75 and Firefox ESR 68.7 |
| CVE-2021-23954 | 2021-03 | other-runtime | bug-component | Type confusion when using logical assignment operators in JavaScript switch statements |
| CVE-2021-23964 | 2021-03 | other-runtime | rollup-bug-component (4 JS of 17 bugs, 17 visible) | Memory safety bugs fixed in Firefox 85 and Firefox ESR 78.7 |
| CVE-2021-23965 | 2021-03 | other-runtime | rollup-bug-component (3 JS of 5 bugs, 5 visible) | Memory safety bugs fixed in Firefox 85 |
| CVE-2021-29966 | 2021-23 | other-runtime | rollup-bug-component (2 JS of 4 bugs, 4 visible) | Memory safety bugs fixed in Firefox 89 |
| CVE-2021-29967 | 2021-23 | other-runtime | rollup-bug-component (2 JS of 5 bugs, 5 visible) | Memory safety bugs fixed in Firefox 89 and Firefox ESR 78.11 |
| CVE-2021-38499 | 2021-43 | other-runtime | rollup-bug-component (1 JS of 3 bugs, 3 visible) | Memory safety bugs fixed in Firefox 93 |
| CVE-2022-1529 | 2022-19 | other-runtime | bug-component | Untrusted input used in JavaScript object indexing, leading to prototype pollution |
| CVE-2022-22751 | 2022-01 | other-runtime | rollup-bug-component (1 JS of 11 bugs, 11 visible) | Memory safety bugs fixed in Firefox 96 and Firefox ESR 91.5 |
| CVE-2022-31747 | 2022-20 | other-runtime | rollup-bug-component (1 JS of 6 bugs, 6 visible) | Memory safety bugs fixed in Firefox 101 and Firefox ESR 91.10 |
| CVE-2022-31748 | 2022-20 | other-runtime | rollup-bug-component (4 JS of 13 bugs, 13 visible) | Memory safety bugs fixed in Firefox 101 |
| CVE-2022-42928 | 2022-44 | other-runtime | bug-component | Memory Corruption in JS Engine |
| CVE-2022-45406 | 2022-47 | other-runtime | bug-component | Use-after-free of a JavaScript Realm |
| CVE-2022-46879 | 2022-51 | other-runtime | rollup-bug-component (2 JS of 8 bugs, 8 visible) | Memory safety bugs fixed in Firefox 108 |
| CVE-2023-25735 | 2023-05 | other-runtime | bug-component | Potential use-after-free from compartment mismatch in SpiderMonkey |
| CVE-2023-29536 | 2023-13 | other-runtime | bug-component | Invalid free from JavaScript code |
| CVE-2023-29543 | 2023-13 | other-runtime | bug-component | Use-after-free in debugging APIs |
| CVE-2023-29549 | 2023-13 | other-runtime | bug-component | Javascript's bind function may have failed |
| CVE-2023-32215 | 2023-16 | other-runtime | rollup-bug-component (1 JS of 10 bugs, 10 visible) | Memory safety bugs fixed in Firefox 113 and Firefox ESR 102.11 |
| CVE-2023-37202 | 2023-22 | other-runtime | bug-component | Potential use-after-free from compartment mismatch in SpiderMonkey |
| CVE-2023-37211 | 2023-22 | other-runtime | rollup-bug-component (1 JS of 5 bugs, 5 visible) | Memory safety bugs fixed in Firefox 115, Firefox ESR 102.13, and Thunderbird 102.13 |
| CVE-2023-4578 | 2023-34 | other-runtime | bug-component | Error reporting methods in SpiderMonkey could have triggered an Out of Memory Exception |
| CVE-2023-5171 | 2023-41 | other-runtime | bug-component | Use-after-free in Ion Compiler |
| CVE-2023-5176 | 2023-41 | other-runtime | rollup-bug-component (1 JS of 8 bugs, 8 visible) | Memory safety bugs fixed in Firefox 118, Firefox ESR 115.3, and Thunderbird 115.3 |
| CVE-2024-0744 | 2024-01 | other-runtime | bug-component | Wild pointer dereference in JavaScript |
| CVE-2024-1552 | 2024-05 | other-runtime | bug-component | Incorrect code generation on 32-bit ARM devices |
| CVE-2024-3852 | 2024-18 | other-runtime | bug-component | GetBoundName in the JIT returned the wrong object |
| CVE-2024-3865 | 2024-18 | other-runtime | rollup-bug-component (2 JS of 4 bugs, 4 visible) | Memory safety bugs fixed in Firefox 125 |
| CVE-2024-5701 | 2024-25 | other-runtime | rollup-bug-component (3 JS of 5 bugs, 5 visible) | Memory safety bugs fixed in Firefox 127 |
| CVE-2024-6613 | 2024-29 | other-runtime | bug-component | Incorrect listing of stack frames |
| CVE-2024-6614 | 2024-29 | other-runtime | bug-component | Incorrect listing of stack frames |
| CVE-2024-7652 | 2024-29 | other-runtime | bug-component | Type Confusion in Async Generators in Javascript Engine |
| CVE-2024-8381 | 2024-39 | other-runtime | bug-component | Type confusion when looking up a property name in a "with" block |
| CVE-2024-8389 | 2024-39 | other-runtime | rollup-bug-component (1 JS of 2 bugs, 2 visible) | Memory safety bugs fixed in Firefox 130 |
| CVE-2024-9396 | 2024-46 | other-runtime | bug-component | Potential memory corruption may occur when cloning certain objects |
| CVE-2025-0241 | 2025-01 | other-runtime | title-keyword | Memory corruption when using JavaScript Text Segmentation |
| CVE-2025-1012 | 2025-07 | other-runtime | bug-component | Use-after-free during concurrent delazification |
| CVE-2025-10537 | 2025-73 | other-runtime | rollup-bug-component (2 JS of 6 bugs, 6 visible) | Memory safety bugs fixed in Firefox ESR 140.3, Thunderbird ESR 140.3, Firefox 143 and Thunderbird 143 |
| CVE-2025-11711 | 2025-81 | other-runtime | bug-component | Some non-writable Object properties could be modified |
| CVE-2025-14332 | 2025-92 | other-runtime | rollup-bug-component (2 JS of 4 bugs, 4 visible) | Memory safety bugs fixed in Firefox 146 and Thunderbird 146 |
| CVE-2025-1942 | 2025-14 | other-runtime | bug-component | Disclosure of uninitialized memory when .toUpperCase() causes string to get longer |
| CVE-2025-4918 | 2025-36 | other-runtime | bug-component | Out-of-bounds access when resolving Promise objects |
| CVE-2025-49710 | 2025-47 | other-runtime | bug-component | Integer overflow in OrderedHashTable |
| CVE-2025-8033 | 2025-56 | other-runtime | bug-component | Incorrect JavaScript state machine for generators |
| CVE-2025-9181 | 2025-64 | other-runtime | title-label | Uninitialized memory in the JavaScript Engine component |
| CVE-2026-0884 | 2026-01 | other-runtime | title-label | Use-after-free in the JavaScript Engine component |
| CVE-2026-0891 | 2026-01 | other-runtime | rollup-bug-component (1 JS of 4 bugs, 3 visible) | Memory safety bugs fixed in Firefox ESR 140.7, Thunderbird ESR 140.7, Firefox 147 and Thunderbird 147 |
| CVE-2026-0892 | 2026-01 | other-runtime | rollup-bug-component (3 JS of 5 bugs, 5 visible) | Memory safety bugs fixed in Firefox 147 and Thunderbird 147 |
| CVE-2026-100793 | 2026-101 | other-runtime | title-label | JIT miscompilation in the JavaScript Engine component |
| CVE-2026-109715 | 2026-106 | other-runtime | title-label | Incorrect boundary conditions in the JavaScript Engine component |
| CVE-2026-109716 | 2026-106 | other-runtime | title-label | Incorrect boundary conditions in the JavaScript Engine component |
| CVE-2026-117870 | 2026-118 | other-runtime | title-label | Use-after-free in the JavaScript Engine component |
| CVE-2026-117889 | 2026-118 | other-runtime | title-label | Incorrect boundary conditions in the JavaScript Engine component |
| CVE-2026-117910 | 2026-118 | other-runtime | title-label | Invalid pointer in the JavaScript Engine component |
| CVE-2026-117937 | 2026-118 | other-runtime | title-label | Invalid pointer in the JavaScript Engine component |
| CVE-2026-117946 | 2026-118 | other-runtime | title-label | Incorrect boundary conditions in the JavaScript Engine component |
| CVE-2026-12326 | 2026-57 | other-runtime | rollup-bug-component (10 JS of 50 bugs, 50 visible) | Memory safety bugs fixed in Firefox 152 and Thunderbird 152 |
| CVE-2026-12327 | 2026-57 | other-runtime | rollup-bug-component (2 JS of 12 bugs, 12 visible) | Memory safety bugs fixed in Firefox ESR 140.12, Thunderbird ESR 140.12, Firefox 152 and Thunderbird 152 |
| CVE-2026-135524 | 2026-131 | other-runtime | title-label | Use-after-free in the JavaScript Engine component |
| CVE-2026-135557 | 2026-131 | other-runtime | title-label | Use-after-free in the JavaScript Engine component |
| CVE-2026-135574 | 2026-131 | other-runtime | title-label | Incorrect boundary conditions in the JavaScript Engine component |
| CVE-2026-135600 | 2026-131 | other-runtime | title-label | Use-after-free in the JavaScript Engine component |
| CVE-2026-147033 | 2026-136 | other-runtime | title-label | Use-after-free in the JavaScript Engine component |
| CVE-2026-147077 | 2026-136 | other-runtime | title-label | Invalid pointer in the JavaScript Engine component |
| CVE-2026-147082 | 2026-136 | other-runtime | title-label | Incorrect boundary conditions in the JavaScript Engine component |
| CVE-2026-147116 | 2026-136 | other-runtime | title-label | Use-after-free in the JavaScript Engine component |
| CVE-2026-147119 | 2026-136 | other-runtime | title-label | Invalid pointer in the JavaScript Engine component |
| CVE-2026-16360 | 2026-68 | other-runtime | rollup-bug-component (3 JS of 71 bugs, 71 visible) | Memory safety bugs fixed in Firefox ESR 115.38, Firefox ESR 140.13 and Firefox 153 |
| CVE-2026-16411 | 2026-68 | other-runtime | rollup-bug-component (5 JS of 45 bugs, 45 visible) | Memory safety bugs fixed in Firefox 153 |
| CVE-2026-16412 | 2026-68 | other-runtime | rollup-bug-component (5 JS of 40 bugs, 40 visible) | Memory safety bugs fixed in Firefox ESR 140.13 and Firefox 153 |
| CVE-2026-2763 | 2026-13 | other-runtime | title-label | Use-after-free in the JavaScript Engine component |
| CVE-2026-2765 | 2026-13 | other-runtime | title-label | Use-after-free in the JavaScript Engine component |
| CVE-2026-2785 | 2026-13 | other-runtime | title-label | Invalid pointer in the JavaScript Engine component |
| CVE-2026-2786 | 2026-13 | other-runtime | title-label | Use-after-free in the JavaScript Engine component |
| CVE-2026-4701 | 2026-20 | other-runtime | title-label | Use-after-free in the JavaScript Engine component |
| CVE-2026-4702 | 2026-20 | other-runtime | title-label | JIT miscompilation in the JavaScript Engine component |
| CVE-2026-4716 | 2026-20 | other-runtime | title-label | Incorrect boundary conditions, uninitialized memory in the JavaScript Engine component |
| CVE-2026-4723 | 2026-20 | other-runtime | title-label | Use-after-free in the JavaScript Engine component |
| CVE-2026-6754 | 2026-30 | other-runtime | title-label | Use-after-free in the JavaScript Engine component |
| CVE-2026-6779 | 2026-30 | other-runtime | title-label | Other issue in the JavaScript Engine component |
| CVE-2026-6784 | 2026-30 | other-runtime | rollup-bug-component (7 JS of 53 bugs, 50 visible) | Memory safety bugs fixed in Firefox 150 and Thunderbird 150 |
| CVE-2026-6785 | 2026-30 | other-runtime | rollup-bug-component (2 JS of 154 bugs, 154 visible) | Memory safety bugs fixed in Firefox ESR 115.35, Firefox ESR 140.10, Thunderbird ESR 140.10, Firefox 150 and Thunderbird 150 |
| CVE-2026-6786 | 2026-30 | other-runtime | rollup-bug-component (9 JS of 107 bugs, 107 visible) | Memory safety bugs fixed in Firefox ESR 140.10, Thunderbird ESR 140.10, Firefox 150 and Thunderbird 150 |
| CVE-2026-74984 | 2026-74 | other-runtime | title-label | Race condition in the JavaScript Engine component |
| CVE-2026-74988 | 2026-74 | other-runtime | rollup-bug-component (6 JS of 35 bugs, 34 visible) | Internally found bugs fixed in Firefox ESR 153.1 and Firefox 154 |
| CVE-2026-74989 | 2026-74 | other-runtime | rollup-bug-component (2 JS of 11 bugs, 11 visible) | Internally found bugs fixed in Firefox 154 |
| CVE-2026-8093 | 2026-40 | other-runtime | rollup-bug-component (2 JS of 9 bugs, 9 visible) | Memory safety bugs fixed in Firefox 150.0.2 |
| CVE-2026-8391 | 2026-45 | other-runtime | title-label | Other issue in the JavaScript Engine component |
| CVE-2026-8973 | 2026-46 | other-runtime | rollup-bug-component (12 JS of 65 bugs, 65 visible) | Memory safety bugs fixed in Firefox 151 |
| CVE-2026-8974 | 2026-46 | other-runtime | rollup-bug-component (5 JS of 54 bugs, 53 visible) | Memory safety bugs fixed in Firefox ESR 140.11 and Firefox 151 |
| CVE-2024-2616 | 2024-13 | other-builtins | rollup-bug-component (1 JS of 1 bugs, 1 visible) | Improve handling of out-of-memory conditions in ICU |
| CVE-2024-6615 | 2024-29 | other-builtins | rollup-bug-component (1 JS of 3 bugs, 3 visible) | Memory safety bugs fixed in Firefox 128 and Thunderbird 128 |
| CVE-2026-117872 | 2026-118 | other-builtins | title-label | Use-after-free in the JavaScript: Standard Library component |
| CVE-2026-2762 | 2026-13 | other-builtins | title-label | Integer overflow in the JavaScript: Standard Library component |
| CVE-2026-5734 | 2026-25 | other-builtins | rollup-bug-component (1 JS of 9 bugs, 9 visible) | Memory safety bugs fixed in Firefox ESR 140.9.1, Thunderbird ESR 140.9.1, Firefox 149.0.2 and Thunderbird 149.0.2 |


## Not measured (no number invented)
- **Speedometer 3.1 per tier** (FL.J2.b; `scripts/speedometer-manuk.py` via `manuk-mcp --jit-tier full|baseline|none`, 3 interleaved runs each, engine backend, iterationCount=3, rows in `docs/sprint/w7/SPEEDOMETER.tsv`, chrome_ver=145.0.7632.116):

  | tier | runs/min (3 runs) | band | wall s |
  |---|---|---|---|
  | full | 4.78 / 4.74 / 4.76 | 4.74-4.78 | 68 |
  | baseline (agent/human default) | 4.20 / 4.21 / 4.19 | 4.19-4.21 | 70-71 |
  | none (`--jitless`) | 2.171 / 2.171 / 2.17 | 2.17 | 95-96 |

  Baseline costs 12% against full; jitless costs 55% against full (48% against baseline). Chrome pin on the same box: 20.0-21.0, so even full is ~4.2x slower; the tier choice moves a heavy web app by at most 2.2x, the engine gap is mostly not the JIT. Gate: a mutant server answering 404 for the workload `.js`/`.css` scores `none` (0), steps 1/174. Earlier rows in that file without a `jit=` column ran before `--jit-tier` existed (the `MANUK_JIT_MODE` env is ignored by shipping binaries) and are all baseline.
- 200-site settle: measured above (FL.J2.c). Settle on a non-network-bound page set is still not measured.
- Agent ms/call under a multi-step task (only the one-shot empty-page call and the settle wall).

## Wiring and the gate
`ExecContext` -> `tier_for` -> `JsTier::{SpiderMonkey(JitMode) | OwnJs | NoScript}` -> `JsTier::engine()` (`Box<dyn JsEngine>`) in `engine/js/src/policy.rs`, which builds without SpiderMonkey. `sm::hardening` keeps the SpiderMonkey part: `apply_context` sets the process JIT switch (a non-SpiderMonkey tier fails closed to jitless) and `shell_mode` (shell), `confine::set_jit_mode` (agent) and `manuk-renderer` (broker `--jitless`) route through it. Those callers set only the SpiderMonkey tier; page script still runs on SpiderMonkey and nothing in a shipping binary calls `engine()` yet. Process-wide today (a per-realm tier needs `JS::DisableJitBackend`-style per-runtime control, not bound by mozjs). Test: `cargo test -p manuk-js --features spidermonkey --lib policy` (4 tests). Red proof (FL.J2.d): `AgentUntrusted => JsTier::OwnJs` in `tier_for` failed 3 of the 4; restored.

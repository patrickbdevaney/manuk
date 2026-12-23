# FL.J2 — JS execution policy seam: which engine and tier per context

Finish-line rows touched: **A1/H3** (agent turnaround, daily-driver feel) against the security axis. chrome_ver=145.0.7632.116 (MANUK_CHROME_PIN).
Raw rows: `docs/sprint/fl/JS-POLICY.tsv` (kernels, call, realm; 3 runs) and `docs/sprint/fl/JS-POLICY-settle.tsv` (200 live sites x 3 tiers x 3 runs = 1800 rows; FL.J2.c).
Reproduce: `cargo build --release --bin a11y-dump && python3 -I bench/js-policy/run.py --runs 3 --out X.tsv` (settle: `--only settle --sites 200 --timeout 30`; ~7 h at this network speed, run it in its own `systemd-run --user --unit=... --slice=backseat.slice` service).
Arms: SpiderMonkey (mozjs_sys 153.9) through `a11y-dump` with `MANUK_JIT_MODE=full|baseline|none`; "full" = every tier, "baseline" = baseline interpreter+compiler only (Ion, native regexp, wasm JIT off), "none" = no JIT tier (jitless).

## Policy table (the code is `tier_for` in `engine/js/src/sm/hardening.rs`; one function, tested)
| context | tier | why (numbers below) | measured cost vs the alternative |
|---|---|---|---|
| agent on an untrusted page (default) | SpiderMonkey **baseline** | Ion, wasm-JIT and native regexp off removes 65 of 214 JS-engine CVEs since 2020 (Ion 15, wasm 49, regexp 1); up to 47 more are baseline-or-Ion; page settle costs little (see below) | CPU-bound kernels 1.1x-8x slower than full (fib27 9.0 vs 2.6 ms); settle over 200 sites: +5% sum of per-site medians vs full (2097 vs 1998 s) on the 3-run FL.J2.c pass; re-measured on the 26 flagged sites with 5 interleaved runs per tier (FL.J2.c.a, `docs/sprint/fl/JS-POLICY-settle-recheck.tsv`): **0 of 26 disjoint-band slower under baseline** (0 faster, 26 overlap), sum +1.5% (256930 vs 260794 ms): the baseline settle cost is within noise |
| agent, operator `--jitless` | SpiderMonkey **none** | no generated machine code at all | 1.9x-9.6x slower than baseline on kernels (fib27 86 vs 9.0 ms); settle over 200 sites: +12.5% vs baseline (2360 vs 2097 s), 44 sites disjoint-slower vs 10 faster |
| human browsing (address bar, any site) | SpiderMonkey **baseline** | any URL is untrusted; same exposure argument as the agent | same as row 1; a heavy web app that is CPU-bound pays the kernel ratios (Speedometer is unscoreable, see below) |
| local page (loopback/file/about, operator-controlled) | SpiderMonkey **full** | no untrusted code; fastest tier | none (this is the fastest) |
| reader / extraction | **no script** | page script is not needed to read; I6 | zero script cost; pages that render only via JS read as empty |

Engines not selectable today (stated, not hidden): **own engine (`engine/ownjs`)** — an interpreter spike with no closures, `new`, try/catch, regexp (`docs/sprint/fl/OWN-JS.md`); 2.9-4.0x faster than SM's *interpreter* on 3 kernels but 1.9x-2.5x slower than SM baseline, so even complete it would not beat the baseline tier on speed; its case is the unsafe surface (0 `unsafe`, `forbid(unsafe_code)`). **Boa 0.22** — test262 95.09% (meets the reader bar by 0.09 pt) but 13-140x slower than SM on first-call kernels, no DOM bindings, 566 `unsafe` mentions (JS-SCORECARD W7.T2). Both stay behind the `JsEngine` trait; the table gets a row when one clears its bar. Own-engine JIT: the Pareto above says the prize is the gap between baseline (9.0 ms) and full (2.6 ms) on fib27, a 3.5x ceiling for a JIT, bought with exactly the JIT-page exposure the untrusted rows exist to avoid; a JIT for our engine pays only for the local/trusted row, which is the smallest use. Not worth starting before the interpreter passes test262.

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
Reading: the baseline tier's settle cost is small in aggregate (+5% on the 3-run pass). The 3-run pass flagged 26 sites as disjoint-band slower under baseline (and 5 faster). The FL.J2.c.a recheck (5 interleaved runs per tier on those 26) found none disjoint: all 26 bands overlap, sum +1.5%. Falsification bar was fewer than 10 sites disjoint-slower, so the claim that baseline is slower on specific sites is withdrawn: the cost is within noise on these sites, and the +5% sum is a 3-run figure that the recheck did not reproduce as a per-site effect. Caveat: the 26 were selected on the same first-pass data, so the recheck is a fresh sample of a pre-selected set, not an independent corpus. Jitless is the costly arm (+12.5% vs baseline in the sum; bands disjoint and slower on 44 sites). Per-site single examples (3-run median, ms): ebay full 14708 / baseline 17009 / none 26421; fdown.net 771 / 858 / 1551; bill.pitc.com.pk 3437 / 4948 / 3581; agoda full 21110 / baseline 31680 / none 18929 (agoda's bands span 12-33 s on every tier: network noise, read as no tier effect). Sites are network-bound; one box, one time window; the rows are not a controlled network. The policy decision (baseline for untrusted pages) was taken on the security axis; this table is the price, now measured, and the re-measure on the 26 flagged sites (FL.J2.c.a, above) found no disjoint-band slowdown.

## Security exposure per tier (from the repo's evidence; not re-derived)
| tier | JIT code pages | SpiderMonkey CVE exposure | unsafe surface |
|---|---|---|---|
| full | RWX-transition JIT pages, Ion + baseline + wasm JIT | the 12 CVEs fixed since ESR 140.12 (MFSA 2026-70 .. 2026-99, incl. critical CVE-2026-15718, wasm) were wasm/JIT bugs, 0 in the frontend (SYNTHESIS.md, LEDGER W1B03); **the full table counts 26 JS-engine CVEs in that window, 5 of them GC or other-runtime, so the 12-sample is not the window** | C++ engine + our embedding (616 `unsafe` sites, JS-SCORECARD) |
| baseline | baseline-compiler pages only; Ion and wasm JIT off | removes the Ion, wasm and regexp classes (65 CVEs); baseline tier keeps 1 confirmed CacheIR CVE, up to 47 with JIT-unspecified | same |
| none | no generated code | removes the JIT class entirely (112 of 214 JS-engine CVEs since 2020); 102 remain (GC 37, runtime 61, frontend 2, builtins 2) (Microsoft 2021: ~45% of V8 CVEs were JIT, the rest are not removed by jitless) | same |
| own engine / Boa | none (interpreters) | n/a; both re-import their own bug classes | 0 (ownjs, forbid) / ~566 mentions (Boa) |
CVE history **by tier since 2020** is measured in the section "CVE history by tier since 2020" below (MFSA titles plus Bugzilla; 276 CVEs stay unclassified).

## CVE history by tier since 2020 (FL.J2.a, measured 2026-12-19; chrome_ver=145.0.7632.116)

**Method.** 529 Mozilla advisory pages (`mfsa2020-01` .. `mfsa2026-142`, fetched from mozilla.org). 2023-16 was missing on the first pass and was re-fetched; 2021-46 returns 404 upstream, so it is not an advisory. Every `<h4 id="CVE-...">` entry was parsed; a CVE listed in several advisories is counted once (first advisory id shown). Tier comes from the component label in the advisory title (`JavaScript Engine: JIT component`, `JavaScript: WebAssembly component`, `JavaScript: GC component`, `JavaScript Engine component`, `JavaScript: Standard Library component`). Where the title names no component, the Bugzilla component of the linked bug decides (1533 bug ids were visible to anonymous REST; security-restricted bugs are not). Inside `JavaScript Engine: JIT`, the bug summary splits Ion (MIR/LIR node or codegen names such as `MObjectKeysLength`, `CodeGenerator`, `IonAnalysis`) from baseline/CacheIR (`baseline`, `CacheIR`, `IC`); a JIT CVE with neither is `JIT-unspecified`. Inside `JavaScript Engine component` the summary splits `frontend` (parser/bytecode words), `regexp`, `GC`, else `other-runtime`. Scripts: `/tmp/fl-j2a-parse/` (not committed); raw rows: `docs/sprint/fl/JS-POLICY-CVE.tsv` (all 2299 CVEs, one row each, with class and basis).

**Totals.** 2299 distinct CVEs in advisories dated 2020+. **214 are JS-engine CVEs** (table below). 50 mention JavaScript in a title but are web content, XSLT, IMAP, Reader View or devtools (`excluded-not-engine`, in the TSV). 1759 carry a non-JS component. **276 cannot be tiered**: no component label and no visible JS bug (`UNLABELLED-memory-safety`, all listed in the TSV). Nothing is dropped; the 276 are the open bound on every JS number below.

### Counts per tier (214 JS-engine CVEs)

| tier | CVEs | full | baseline | none |
|---|---|---|---|---|
| Ion (MIR/LIR/codegen named) | 15 | yes | no | no |
| wasm-JIT (`JavaScript: WebAssembly`) | 49 | yes | no | no |
| regexp (native regexp, 1 CVE) | 1 | yes | no | no |
| JIT-unspecified (no tier in title or bug) | 46 | yes | **maybe** | no |
| baseline/CacheIR (named) | 1 | yes | yes | no |
| GC (`JavaScript: GC`) | 37 | yes | yes | yes |
| frontend (parser/bytecode) | 2 | yes | yes | yes |
| other-runtime (`JavaScript Engine component`, no JIT/GC/parser words) | 61 | yes | yes | yes |
| other-builtins (`JavaScript: Standard Library`) | 2 | yes | yes | yes |
| **sure reachable** | | **214** | **103** | **102** |

Baseline and none assumptions: manuk's `baseline` turns Ion, native regexp and wasm JIT off; `none` turns every JIT tier off (`tier_for` in `engine/js/src/sm/hardening.rs`). Under `none` the wasm and regexp rows are also off.

### The baseline-vs-none exposure delta, as a number

- **Baseline-tier CVEs that `none` removes: 1 confirmed, up to 47.** The confirmed one is CVE-2026-8389 (JIT miscompilation, CacheIR named). The upper bound adds the 46 JIT-unspecified CVEs, which may be baseline or Ion. Sure reachable: 103 under baseline, 102 under none.
- **Full-vs-baseline delta: 65 confirmed removed by baseline** (Ion 15, wasm 49, regexp 1), **up to 111** if every JIT-unspecified CVE is Ion.
- **Full-vs-none delta: 112 of 214 (52%)** removed by none. The 102 left under none are GC (37), other-runtime (61), frontend (2) and builtins (2).
- Unknown: the 276 unlabelled CVEs. Their tiers would move every figure above by up to 276 in either direction.

### Correction to the 12-CVE sample

SYNTHESIS.md and the security table above say the 12 CVEs fixed since ESR 140.12 (MFSA 2026-70..99) were all wasm/JIT and none frontend. The advisory table does not support the "all wasm/JIT" part. In MFSA 2026-70..2026-99 there are **26 JS-engine CVEs**: wasm-JIT 13, JIT-unspecified 7, Ion 1, **GC 3** (CVE-2026-74937, -74938, -84118), **other-runtime 2** (CVE-2026-74984, -100793). Frontend is 0 in that window, so the "0 frontend" part holds. The sample and the window do not agree, so the sample cannot stand in for the window; the 26 CVEs in the TSV are the reference.

### Table: every JS-engine CVE since 2020 (214 rows; the other 2085 are in the TSV)

| CVE | first MFSA | tier | basis | advisory title (component) |
|---|---|---|---|---|
| CVE-2020-26950 | 2020-49 | Ion (MIR/LIR/codegen named) | bug-component | Write side effects in MCallGetProperty opcode not accounted for |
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
| CVE-2026-8389 | 2026-45 | baseline/CacheIR | title-label+bug-summary | JIT miscompilation in the JavaScript Engine: JIT component |
| CVE-2019-17026 | 2020-03 | JIT-unspecified | bug-component | IonMonkey type confusion with StoreElementHole and FallibleStoreElement |
| CVE-2020-12417 | 2020-24 | JIT-unspecified | bug-component | Memory corruption due to missing sign-extension for ValueTags on ARM64 |
| CVE-2020-15656 | 2020-30 | JIT-unspecified | bug-component | Type confusion for special arguments in IonMonkey |
| CVE-2021-29955 | 2021-10 | JIT-unspecified | bug-component | Transient Execution Vulnerability allowed leaking arbitrary memory address |
| CVE-2021-29981 | 2021-33 | JIT-unspecified | bug-component | Live range splitting could have led to conflicting assignments in the JIT |
| CVE-2021-29982 | 2021-33 | JIT-unspecified | bug-component | Single bit data leak due to incorrect JIT optimization and type confusion |
| CVE-2021-29984 | 2021-33 | JIT-unspecified | bug-component | Incorrect instruction reordering during JIT optimization |
| CVE-2024-2607 | 2024-12 | JIT-unspecified | bug-component | JIT code failed to save return registers on Armv7-A |
| CVE-2024-3855 | 2024-18 | JIT-unspecified | bug-component | Incorrect JIT optimization of MSubstr leads to out-of-bounds reads |
| CVE-2024-3858 | 2024-18 | JIT-unspecified | bug-component | Corrupt pointer dereference in js::CheckTracedThing<js::Shape> |
| CVE-2024-3860 | 2024-18 | JIT-unspecified | bug-component | Crash when tracing empty shape lists |
| CVE-2025-11153 | 2025-80 | JIT-unspecified | title-label+bug-summary | JIT miscompilation in the JavaScript Engine: JIT component |
| CVE-2025-13024 | 2025-87 | JIT-unspecified | title-label+bug-summary | JIT miscompilation in the JavaScript Engine: JIT component |
| CVE-2025-14324 | 2025-92 | JIT-unspecified | title-label+bug-summary | JIT miscompilation in the JavaScript Engine: JIT component |
| CVE-2025-14325 | 2025-92 | JIT-unspecified | title-label+bug-summary | JIT miscompilation in the JavaScript Engine: JIT component |
| CVE-2025-14330 | 2025-92 | JIT-unspecified | title-label+bug-summary | JIT miscompilation in the JavaScript Engine: JIT component |
| CVE-2025-3031 | 2025-20 | JIT-unspecified | bug-component | JIT optimization bug with different stack slot sizes |
| CVE-2025-4919 | 2025-36 | JIT-unspecified | bug-component | Out-of-bounds access when optimizing linear sums |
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
| CVE-2020-15681 | 2020-45 | wasm-JIT | bug-component | Multiple WASM threads may have overwritten each others' stub table entries |
| CVE-2021-23970 | 2021-07 | wasm-JIT | bug-component | Multithreaded WASM triggered assertions validating separation of script domains |
| CVE-2021-29945 | 2021-14 | wasm-JIT | bug-component | Incorrect size computation in WebAssembly JIT could lead to null-reads |
| CVE-2021-43539 | 2021-52 | wasm-JIT | bug-component | GC rooting failure when calling wasm instance methods |
| CVE-2022-31740 | 2022-20 | wasm-JIT | bug-component | Register allocation problem in WASM on arm64 |
| CVE-2022-40957 | 2022-40 | wasm-JIT | bug-component | Incoherent instruction cache when building WASM on ARM64 |
| CVE-2023-32211 | 2023-16 | wasm-JIT | bug-component | Content process crash due to invalid wasm code |
| CVE-2023-4046 | 2023-29 | wasm-JIT | bug-component | Incorrect value used during WASM compilation |
| CVE-2024-0754 | 2024-01 | wasm-JIT | bug-component | Crash when using some WASM files in devtools |
| CVE-2024-2606 | 2024-12 | wasm-JIT | bug-component | Mishandling of WASM register values |
| CVE-2024-3856 | 2024-18 | wasm-JIT | bug-component | Use-after-free in WASM garbage collection |
| CVE-2024-3857 | 2024-18 | wasm-JIT | bug-component | Incorrect JITting of arguments led to use-after-free during garbage collection |
| CVE-2024-4775 | 2024-21 | wasm-JIT | bug-component | Invalid memory access in the built-in profiler |
| CVE-2024-7520 | 2024-33 | wasm-JIT | bug-component | Type confusion in WebAssembly |
| CVE-2024-7521 | 2024-33 | wasm-JIT | bug-component | Incomplete WebAssembly exception handing |
| CVE-2024-8385 | 2024-39 | wasm-JIT | bug-component | WASM type confusion involving ArrayTypes |
| CVE-2024-9403 | 2024-46 | wasm-JIT | bug-component | Memory safety bugs fixed in Firefox 131 and Thunderbird 131 |
| CVE-2025-1011 | 2025-07 | wasm-JIT | bug-component | A bug in WebAssembly code generation could result in a crash |
| CVE-2025-13016 | 2025-87 | wasm-JIT | title-label | Incorrect boundary conditions in the JavaScript: WebAssembly component |
| CVE-2025-1933 | 2025-14 | wasm-JIT | bug-component | JIT corruption of WASM i32 return values on 64-bit CPUs |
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
| CVE-2026-2796 | 2026-13 | wasm-JIT | title-label | JIT miscompilation in the JavaScript: WebAssembly component |
| CVE-2026-2801 | 2026-13 | wasm-JIT | title-label | Incorrect boundary conditions in the JavaScript: WebAssembly component |
| CVE-2026-2804 | 2026-13 | wasm-JIT | title-label | Use-after-free in the JavaScript: WebAssembly component |
| CVE-2026-6757 | 2026-30 | wasm-JIT | title-label | Invalid pointer in the JavaScript: WebAssembly component |
| CVE-2026-6758 | 2026-30 | wasm-JIT | title-label | Use-after-free in the JavaScript: WebAssembly component |
| CVE-2026-74936 | 2026-74 | wasm-JIT | title-label | Use-after-free in the JavaScript: WebAssembly component |
| CVE-2026-8390 | 2026-45 | wasm-JIT | title-label | Use-after-free in the JavaScript: WebAssembly component |
| CVE-2026-92040 | 2026-90 | wasm-JIT | title-label | Use-after-free in the JavaScript: WebAssembly component |
| CVE-2025-1934 | 2025-14 | regexp | bug-component | Unexpected GC during RegExp bailout processing |
| CVE-2020-26960 | 2020-50 | GC | bug-component | Potential use-after-free in uses of nsTArray |
| CVE-2021-23960 | 2021-03 | GC | bug-component | Use-after-poison for incorrectly redeclared JavaScript variables during GC |
| CVE-2022-31745 | 2022-20 | GC | bug-component | Incorrect Assertion caused by unoptimized array shift operations |
| CVE-2022-45409 | 2022-47 | GC | bug-component | Use-after-free in Garbage Collection |
| CVE-2023-29535 | 2023-13 | GC | bug-component | Potential Memory Corruption following Garbage Collector compaction |
| CVE-2023-29544 | 2023-13 | GC | bug-component | Memory Corruption in garbage collector |
| CVE-2023-4057 | 2023-29 | GC | bug-component | Memory safety bugs fixed in Firefox 116, Firefox ESR 115.1, and Thunderbird 115.1 |
| CVE-2023-4577 | 2023-34 | GC | bug-component | Memory corruption in JIT UpdateRegExpStatics |
| CVE-2023-5728 | 2023-45 | GC | bug-component | Improper object tracking during GC in the JavaScript engine could have led to a crash. |
| CVE-2024-3853 | 2024-18 | GC | bug-component | Use-after-free if garbage collection runs during realm initialization |
| CVE-2024-3862 | 2024-18 | GC | bug-component | Potential use of uninitialized memory in MarkStack assignment operator on self-assignment |
| CVE-2024-5688 | 2024-25 | GC | bug-component | Use-after-free in JavaScript object transplant |
| CVE-2024-7527 | 2024-33 | GC | bug-component | Use-after-free in JavaScript garbage collection |
| CVE-2024-7530 | 2024-33 | GC | bug-component | Use-after-free in JavaScript code coverage collection |
| CVE-2024-8384 | 2024-39 | GC | bug-component | Garbage collection could mis-color cross-compartment objects in OOM conditions |
| CVE-2025-10532 | 2025-73 | GC | title-label | Incorrect boundary conditions in the JavaScript: GC component |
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
| CVE-2026-74937 | 2026-74 | GC | title-label | Use-after-free in the JavaScript: GC component |
| CVE-2026-74938 | 2026-74 | GC | title-label | Mitigation bypass in the JavaScript: GC component |
| CVE-2026-84118 | 2026-82 | GC | title-label | Use-after-free in the JavaScript: GC component |
| CVE-2024-5694 | 2024-25 | frontend | bug-component | Use-after-free in JavaScript Strings |
| CVE-2025-0240 | 2025-01 | frontend | bug-component | Compartment mismatch when parsing JavaScript JSON module |
| CVE-2020-12406 | 2020-20 | other-runtime | bug-component | JavaScript type confusion with NativeTypes |
| CVE-2020-12425 | 2020-24 | other-runtime | bug-component | Out of bound read in Date.parse() |
| CVE-2020-16042 | 2020-54 | other-runtime | bug-component | Operations on a BigInt could have caused uninitialized memory to be exposed |
| CVE-2020-26952 | 2020-50 | other-runtime | bug-component | Out of memory handling of JITed, inlined functions could lead to a memory corruption |
| CVE-2021-23954 | 2021-03 | other-runtime | bug-component | Type confusion when using logical assignment operators in JavaScript switch statements |
| CVE-2022-1529 | 2022-19 | other-runtime | bug-component | Untrusted input used in JavaScript object indexing, leading to prototype pollution |
| CVE-2022-42928 | 2022-44 | other-runtime | bug-component | Memory Corruption in JS Engine |
| CVE-2022-45406 | 2022-47 | other-runtime | bug-component | Use-after-free of a JavaScript Realm |
| CVE-2023-25735 | 2023-05 | other-runtime | bug-component | Potential use-after-free from compartment mismatch in SpiderMonkey |
| CVE-2023-29536 | 2023-13 | other-runtime | bug-component | Invalid free from JavaScript code |
| CVE-2023-29543 | 2023-13 | other-runtime | bug-component | Use-after-free in debugging APIs |
| CVE-2023-29549 | 2023-13 | other-runtime | bug-component | Javascript's bind function may have failed |
| CVE-2023-37202 | 2023-22 | other-runtime | bug-component | Potential use-after-free from compartment mismatch in SpiderMonkey |
| CVE-2023-4578 | 2023-34 | other-runtime | bug-component | Error reporting methods in SpiderMonkey could have triggered an Out of Memory Exception |
| CVE-2023-5171 | 2023-41 | other-runtime | bug-component | Use-after-free in Ion Compiler |
| CVE-2024-0744 | 2024-01 | other-runtime | bug-component | Wild pointer dereference in JavaScript |
| CVE-2024-1552 | 2024-05 | other-runtime | bug-component | Incorrect code generation on 32-bit ARM devices |
| CVE-2024-3852 | 2024-18 | other-runtime | bug-component | GetBoundName in the JIT returned the wrong object |
| CVE-2024-6613 | 2024-29 | other-runtime | bug-component | Incorrect listing of stack frames |
| CVE-2024-6614 | 2024-29 | other-runtime | bug-component | Incorrect listing of stack frames |
| CVE-2024-7652 | 2024-29 | other-runtime | bug-component | Type Confusion in Async Generators in Javascript Engine |
| CVE-2024-8381 | 2024-39 | other-runtime | bug-component | Type confusion when looking up a property name in a "with" block |
| CVE-2024-9396 | 2024-46 | other-runtime | bug-component | Potential memory corruption may occur when cloning certain objects |
| CVE-2025-0241 | 2025-01 | other-runtime | title-keyword | Memory corruption when using JavaScript Text Segmentation |
| CVE-2025-1012 | 2025-07 | other-runtime | bug-component | Use-after-free during concurrent delazification |
| CVE-2025-11711 | 2025-81 | other-runtime | bug-component | Some non-writable Object properties could be modified |
| CVE-2025-1942 | 2025-14 | other-runtime | bug-component | Disclosure of uninitialized memory when .toUpperCase() causes string to get longer |
| CVE-2025-4918 | 2025-36 | other-runtime | bug-component | Out-of-bounds access when resolving Promise objects |
| CVE-2025-49710 | 2025-47 | other-runtime | bug-component | Integer overflow in OrderedHashTable |
| CVE-2025-8033 | 2025-56 | other-runtime | bug-component | Incorrect JavaScript state machine for generators |
| CVE-2025-9181 | 2025-64 | other-runtime | title-label | Uninitialized memory in the JavaScript Engine component |
| CVE-2026-0884 | 2026-01 | other-runtime | title-label | Use-after-free in the JavaScript Engine component |
| CVE-2026-100793 | 2026-101 | other-runtime | title-label | JIT miscompilation in the JavaScript Engine component |
| CVE-2026-109715 | 2026-106 | other-runtime | title-label | Incorrect boundary conditions in the JavaScript Engine component |
| CVE-2026-109716 | 2026-106 | other-runtime | title-label | Incorrect boundary conditions in the JavaScript Engine component |
| CVE-2026-117870 | 2026-118 | other-runtime | title-label | Use-after-free in the JavaScript Engine component |
| CVE-2026-117889 | 2026-118 | other-runtime | title-label | Incorrect boundary conditions in the JavaScript Engine component |
| CVE-2026-117910 | 2026-118 | other-runtime | title-label | Invalid pointer in the JavaScript Engine component |
| CVE-2026-117937 | 2026-118 | other-runtime | title-label | Invalid pointer in the JavaScript Engine component |
| CVE-2026-117946 | 2026-118 | other-runtime | title-label | Incorrect boundary conditions in the JavaScript Engine component |
| CVE-2026-135524 | 2026-131 | other-runtime | title-label | Use-after-free in the JavaScript Engine component |
| CVE-2026-135557 | 2026-131 | other-runtime | title-label | Use-after-free in the JavaScript Engine component |
| CVE-2026-135574 | 2026-131 | other-runtime | title-label | Incorrect boundary conditions in the JavaScript Engine component |
| CVE-2026-135600 | 2026-131 | other-runtime | title-label | Use-after-free in the JavaScript Engine component |
| CVE-2026-147033 | 2026-136 | other-runtime | title-label | Use-after-free in the JavaScript Engine component |
| CVE-2026-147077 | 2026-136 | other-runtime | title-label | Invalid pointer in the JavaScript Engine component |
| CVE-2026-147082 | 2026-136 | other-runtime | title-label | Incorrect boundary conditions in the JavaScript Engine component |
| CVE-2026-147116 | 2026-136 | other-runtime | title-label | Use-after-free in the JavaScript Engine component |
| CVE-2026-147119 | 2026-136 | other-runtime | title-label | Invalid pointer in the JavaScript Engine component |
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
| CVE-2026-74984 | 2026-74 | other-runtime | title-label | Race condition in the JavaScript Engine component |
| CVE-2026-8391 | 2026-45 | other-runtime | title-label | Other issue in the JavaScript Engine component |
| CVE-2026-117872 | 2026-118 | other-builtins | title-label | Use-after-free in the JavaScript: Standard Library component |
| CVE-2026-2762 | 2026-13 | other-builtins | title-label | Integer overflow in the JavaScript: Standard Library component |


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
`ExecContext` -> `tier_for` -> `JsTier::{SpiderMonkey(JitMode) | NoScript}` in `engine/js/src/sm/hardening.rs`; `apply_context` sets the process tier; `shell_mode` (shell), `confine::set_jit_mode` (agent) and `manuk-renderer` (broker `--jitless`) now all route through it. Process-wide today (a per-realm tier needs `JS::DisableJitBackend`-style per-runtime control, not bound by mozjs). Test: `cargo test -p manuk-js --features spidermonkey --lib policy_tests` (3 tests). Red proof: changing the agent/human tier to `Full` in `tier_for` failed all 3 tests; restored.

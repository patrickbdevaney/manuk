# FL.J1 — our own JS engine, first slice (`engine/ownjs`, crate `manuk-ownjs`)

Finish-line row moved: **J1** (own Rust JS engine; bar >= 5x Boa on the JS-SCORECARD cold kernels, >= SpiderMonkey's interpreter).
chrome_ver=145.0.7632.116 (MANUK_CHROME_PIN; no browser runs here, the pin is carried for the diff rule). Raw rows: `docs/sprint/w7/JS-SCORECARD.tsv`
(`ownjs-fl.j1`, `sm-interp-none`, `sm-baseline`, `sm-full`, `boa-0.22`, `v8-d8-14.5.201`, metric `coldk_*`), full run output: `docs/sprint/fl/J1-run.txt`.
Reproduce: `cargo build --release -p manuk-ownjs && python3 -I bench/own-js/run.py --runs 3` (exits 1 on a checksum mismatch or a missed bar).

## Design (what is built, 1,300 lines, no dependencies, `#![forbid(unsafe_code)]`)
- **Values**: NaN-boxed `u64` (`value.rs`). Doubles stored as-is; int32, undefined/null/bool, string handle and object handle live in the negative-NaN space. Integral doubles are normalised to int32 so integer loops stay on the int path.
- **Bytecode**: register machine (`compiler.rs`, `Op` enum, 8 bytes/op). Frame = `r0 = this`, params, hoisted locals, temporaries. A call lays out `[callee, this, args…]` in consecutive temporaries and the callee's frame *starts at the `this` slot*, so arguments are never copied. Loop inversion and fused compare-and-jump (`JLt/JLe/JNLt/JNLe`), `AddI/SubI` immediates.
- **Hidden classes + inline caches** (`vm.rs`): objects hold `(shape, slots)`; shapes form a transition tree. Every `GetProp/SetProp/GetGlobal/SetGlobal` site owns an inline cache `(shape, slot, new_shape)`; a hit is one shape compare. Add-property transitions are cached too; array methods hit a proto IC. Objects past 128 properties go to a dictionary.
- **GC** (`gc.rs`): precise stop-the-world mark-sweep over an index-addressed cell heap. Collection only happens at instruction boundaries where every live value is in a register, so natives never protect temporaries. Strings are ropes (`s += x` is O(1)); flattening and marking are iterative (left-deep ropes 20k tall). **Zero `unsafe` in the whole crate** (handles are indices, bounds-checked), which is stronger than the bar "zero unsafe outside the GC module"; the price is bounds checks on every register access.
- **No JIT** (this arc).

## Subset implemented (honest scope: a spike, not a conforming engine)
Numbers, strings, booleans, null, undefined, arrays, plain objects, global functions and function expressions, `var/let/const` (function-scoped: **no block scope, no TDZ**), if/for/while/do, break/continue, all arithmetic/bitwise/logical/comparison operators, `typeof`, `throw` (terminates; **no try/catch**), calls, `this` for method calls, `Array.prototype.{push,pop,join}`, `String.prototype.{charCodeAt,charAt,indexOf,split(string)}`, `Math.{floor,sqrt,abs,max,min}`.
**Closures (FL.J1.a)**: function-scoped `var`/params/function declarations captured by a nested function live in a heap environment (an array cell, slot 0 = parent env); the compiler's capture analysis (`analyze`) decides per function which declarations are captured and whether it reads an enclosing variable, and only such functions are instantiated as closures (`MkClosure`; others stay shared function constants). A callee finds its environment in the callee register just below its frame. Verified against node by `engine/ownjs/tests/closures.tsv` (24 cases: counters, nested depth 3, shared env between siblings, mutual recursion, loop-var sharing, IIFE per-iteration capture, params captured and reassigned) and a GC test with 200 live closures.

**Not implemented**: `let`/`const`/block scope, `new`/prototypes/classes, `delete`/`in`/`for-in`, try/catch, regexp (all landed later, FL.D1.1.a.*; see the wiki page), template literals, arrow functions, getters/setters, Symbol/Map/Set/Promise/JSON/Date, Unicode strings (string length and indexing are **UTF-8 byte** based, correct for ASCII only), modules, property enumeration order beyond insertion. **test262 was not run; no conformance claim is made** (the J1 ship bar is >= 97% before GUI use; this slice is nowhere near it).

## Results (3 runs each, min-max (median), ms; same `bench/own-js/kernels.js` source in every arm; checksums equal SpiderMonkey's and V8's in every run)
| kernel | ownjs | Boa 0.22 | SM interp-only (`none`) | SM baseline | SM full | V8 d8 14.5.201 | own vs Boa (median / worst-band) |
|---|---|---|---|---|---|---|---|
| fib(27) | 20.6-22.1 (21.0) | 134.9-144.1 (135.5) | 81.6-82.8 (82.3) | 8.1-8.9 (8.3) | 2.5-2.6 (2.6) | 2.5-3.3 (2.8) | **6.5x / 6.1x** |
| prop loop 1M | 44.7-45.4 (44.8) | 262.6-274.1 (265.2) | 177.8-184.7 (178.1) | 23.1-23.5 (23.4) | 2.8-2.9 (2.8) | 3.2-4.1 (3.2) | **5.9x / 5.8x** |
| string build 20k | 5.7-7.0 (6.0) | 287.4-307.4 (298.9) | 6.4-6.5 (6.5) | 3.4 (3.4) | 3.1-3.3 (3.1) | 3.6-4.4 (3.6) | **49.8x / 41.1x** |
| array push+sum 200k | 12.9-13.6 (13.5) | 114.6-117.5 (115.2) | 37.7-40.2 (39.0) | 6.2-6.3 (6.2) | 2.4 (2.4) | 3.9-4.4 (3.9) | **8.6x / 8.5x** |

- **Bar "(>= 5x Boa on at least 3 of 4 kernels)": MET on 4 of 4**, even on the conservative ratio (Boa's fastest run over ours slowest). The `prop` margin is the thinnest (5.8x worst case).
- **"Beats SpiderMonkey's interpreter" (finish-line J1)**: ownjs is 2.9x-4.0x faster than SM interpreter-only on fib, prop and array-sum; on string-build it is a **tie** (own 5.7-7.0 vs SM 6.4-6.5, bands overlap). So: wins 3 of 4, ties 1; not a clean sweep.
- **We lose to everything with a JIT**: SM baseline is 1.9x-2.5x faster than ownjs on the three compute kernels, SM full / V8 are 5.6x-16x faster on fib/prop/asum. This is stated, not hidden: this slice is an interpreter, and the JS-SCORECARD rule for warm throughput was "loss expected".
- SM arms run in a manuk page (`a11y-dump`, `MANUK_JIT_MODE=none|baseline|full`), so they include the page host and a 0.1 ms-quantised `performance.now()` (about +-0.1 ms on the 2-6 ms rows). manuk-mcp pins baseline/none, which is why the full arm uses `a11y-dump`. ownjs/Boa timings are in-process around the evaluated expression only (no startup).
- **Realm cold start / memory (bare engine, no DOM)**: 50 fresh `Vm::new()` + `1+1`: 1.34-1.63 ms (0.03 ms/realm) and +2.28-2.49 MB (0.05 MB/realm), vs Boa 0.54 ms / 0.30 MB and SM 0.08 ms / 0.22 MB per realm (JS-SCORECARD baselines). **Not a claim of beating SM**: our realm has 12 builtins and no DOM, SM's number is a full manuk page realm. It becomes a claim only after the builtin surface is comparable.
- Not measured: test262, realm snapshot/fork, real-page behaviour, settle time. Warm throughput beyond these kernels.

## The gate can go red (shown)
1. Mutation: `AddI` result xor 1 in `vm.rs` -> `run.py` printed `FAIL CHECKSUM prop1m: ownjs=1000007000000 v8-d8-14.5.201={'500006500000'}` and exited 1; reverted. (An earlier mutation of `%` did not trip the strb checksum, because that kernel returns only a length: so `strb_content_hash_matches_node` hashes the bytes against node's value.)
2. `run.py --bar 50` -> `BAR ... 0/4`, `FAIL bar not met: 0/4`, exit 1.
3. `cargo test -p manuk-ownjs`: 84 semantic cases whose expected column was produced by running the same strings through node (the file's list was diffed against node; two wrong expectations of mine were found that way), error-path tests (ReferenceError/TypeError/stack overflow/closure rejection are errors, never panics), GC tests (4M allocations, collector ran > 3 times, live data intact, heap stayed < 1.5M cells; rope-heavy + 5000-deep recursion).

## Where the time goes / what the next slice should do
- fib: ~25 ns per call; the remaining cost is the `Rc<Func>` swap per call, `Vec` bounds checks on registers, and the `GetGlobal` IC on `fib` itself. Candidates: cache the callee `Rc<Func>` per call-site, a register window slice instead of `self.regs[base + i]`, super-instructions for `n<2 ? ...`.
- The cheap wins already taken: boxed `Obj` cells (string build 7.2 -> 6.0 ms), no heap allocation for temporary number->string operands.
- Continuing is justified by the pre-registered bar (>= 5x Boa on >= 3 of 4). Open risks, in order: (1) closures (every real page needs them; capture analysis + heap-allocated environments), (2) correctness breadth (test262 >= 97% is a long road: Boa needed years), (3) the 5.8x `prop` margin is thin and one more feature on the hot path can eat it. J2 (policy table behind `JsEngine`) is unaffected.

## FL.J1.b result: test262 against ownjs (measured 2026-12-18, chrome_ver=145.0.7632.116 carried for the diff rule; no browser runs)
Harness `python3 -I bench/own-js/t262.py --root <test262 rev 380d42b7> --out docs/sprint/w7/t262-ownjs.txt --runs 3` runs `target/release/ownjs` once per test and mode (sloppy+strict per flags), 10 s and 4 GB cap per process. Corpus rule is the W7.T2 pre-registration unchanged: test262 rev 380d42b7 (the same 43102-file list as `t262-boa-0.22.txt`, checked identical), `test/built-ins` + `test/language`, minus Temporal, intl402, `*_FIXTURE*`; `flags:[module]` = SKIP; bare `$262` (no createRealm/agent/detach). Negative tests pass only if the error text contains the expected type. A Rust panic (exit 101/signal) is reported separately as PANIC and is not a pass.

| engine | pass | fail | panic | skip | pass % (of 42272 executed) |
|---|---|---|---|---|---|
| **ownjs (FL.J1.a)** | **0** | 42266 | **6** | 830 | **0.00%** |
| Boa 0.22 (W7.T2, same corpus) | 40195 | 2077 | 14 | 830 | 95.09% |

3 runs, byte-identical per-file output (sha256 3f65a7ee6cd5 each). **Ship bar (>= 97%) is NOT met, by 97 points; the number is 0, not "low".** This is the expected outcome for the declared subset and it is stated plainly: every test262 test (except `raw` ones) is prefixed by `harness/assert.js` + `sta.js`, and those two files do not even parse on ownjs today, so no non-raw test reaches its own code.

**Top failing clusters (first blocker per file, from `t262-ownjs.txt`):**
| count | first error | what is missing |
|---|---|---|
| 32166 (+3028 negative-SyntaxError tests) | `expected ';' found {` | the harness's first construct (try/catch, `new`, or a block-scoped form: `sta.js` fails here; `assert.js` fails on `instanceof`) |
| 3495 (+730) | `unexpected character '#'` | private names / hashbang in tests |
| 1058 (+31) | `unexpected character '` + "`" + `'` | template literals |
| 853 (+599) | `unexpected character '\'` | unicode escapes in identifiers/strings |
| ~120 | bad number / number too large / invalid digit | numeric literal forms (bigint, separators, legacy octal) |
Largest directories (all fail): language/expressions 11087, language/statements 9379, built-ins/Object 3411, Array 3083, RegExp 1879, TypedArray 1453, String 1223, TypedArrayConstructors 744, Promise 732, Iterator 684, Date 610, DataView 560.
**Panics (6, counted separately, all `language/literals/string/` line-continuation and `S7.8.4_A4.2_T5..8` cases)**: a page-reachable crash in the lexer's string handling; follow-up FL.J1.b.b.

**Reading the number.** Because the harness blocks first, this run cannot rank *feature* gaps beyond "the parser and the language core"; the cluster table is the honest ceiling of what is visible. After the harness parses (FL.J1.b.a) the next run exposes the real feature clusters. No conformance or speed-vs-conformance claim should cite ownjs: its 5x-Boa kernel rows (above) are for a subset that passes 0% of test262.

**The gate can go red (shown):** `python3 -I bench/own-js/t262.py --selfcheck` runs 5 canaries (pass, throw, failed assert, a negative test that matches, a negative test that does not) through the real harness and through an always-pass mutant: real = PASS,FAIL,FAIL,PASS,FAIL; mutant = PASS x5 -> "mutant detected", exit 0 (it exits 1 if the mutant is indistinguishable). An earlier selfcheck run exited 1 because the canary used `new`, which ownjs rejects: the harness reports engine gaps rather than hiding them.

## FL.J1.b.c result: test262 at HEAD on the corpus SM/V8 were scored on (measured 2026-12-29, chrome_ver=145.0.7632.116; no browser runs)
Corpus: `~/wpt-full-705f393/third_party/test262`, pinned by its `vendored.toml` to rev `2e58f87d8350ad51224617a041c6e041d52f8444`. Same rule as FL.J1.b (`test/built-ins` + `test/language`, minus Temporal, intl402, `*_FIXTURE*`; `flags:[module]` = SKIP; bare `$262`). Binary: `target/release/ownjs` rebuilt from HEAD (`cargo build --release -p manuk-ownjs`, engine/ownjs last changed `de6525778`). Raw per-file output: `docs/sprint/fl/j1/t262-ownjs-2e58f87d.txt`.
Command: `python3 -I bench/own-js/t262.py --root ~/wpt-full-705f393/third_party/test262 --out docs/sprint/fl/j1/t262-ownjs-2e58f87d.txt --runs 3 --jobs 4`.
Reproducibility: 3 runs, **byte-identical** per-file output (sha256 prefix `9e4ada5ac9e0` each run), `IDENTICAL 43095 files`.
Selfcheck: `python3 -I bench/own-js/t262.py --selfcheck` -> real `PASS,FAIL,FAIL,PASS,FAIL`, always-pass mutant `PASS x5`, `SELFCHECK ok`, exit 0.

| denominator | count |
|---|---|
| defined (corpus files) | 43095 |
| skipped (`flags:[module]`) | 830 |
| executed (pass + fail + panic) | 42265 |
| pass | 5776 |
| fail | 36482 |
| panic (counted separately, not a pass) | 7 |

**Pass rate: 13.67% of executed (5776/42265); 13.40% of defined.** The FL.J1.b figure of 0.00% (0/42266 executed) was taken at rev 380d42b7 with a harness that could not parse `assert.js`; it is superseded, not comparable. Boa 0.22 (95.09%) was measured on the old corpus only and is not re-measured here, so no ownjs-vs-Boa claim is made on this rev. Ship bar (>= 97%) still NOT met.

**First-blocker clusters** (first error per failing file, from the output file; counts include the negative-test variants where noted):
| count | first error | reading |
|---|---|---|
| 3921 | `Uncaught [object Object]` | a thrown object the harness cannot print a message for; not triaged yet (FL.J1.b.c.b) |
| 3498 (+729 negative) | `unexpected character '#'` | private names / hashbang (not separated yet) |
| 1733 | `expected ';' found {` | not triaged |
| 1696 | `expected ';' found function` | not triaged |
| 1638 | `ReferenceError: arguments is not defined` | no `arguments` object |
| 1481 | `expected ';' found Ident("C")` | not triaged |
| 1461 | `ReferenceError: Float64Array is not defined` | typed arrays absent |
| 1059 | `unexpected character '`'` | template literals |
| 940 | `expected '(' but found *` | generator syntax |
| 680 / 514 / 404 / 363 / 355 / 183 | `Date` / `ArrayBuffer` / `Promise` / `eval` / `Proxy` / `Iterator` not defined | missing globals |

Largest directories with failing files: `language/expressions` 11087, `language/statements` 9379, `built-ins/Object` 3411, `built-ins/Array` 3082, `built-ins/RegExp` 1879.

**Panics (7, counted separately):** the six line-continuation/`S7.8.4_A4.2` lexer cases (FL.J1.b.b, unchanged), plus `built-ins/Array/length/S15.4.2.2_A2.1_T1.js`. That seventh is not a lexer bug: `new Array(4294967295)` eagerly allocates a 2^32-slot array (34,359,738,360 bytes); under the harness's 4 GB address-space cap the allocator aborts (`memory allocation of 34359738360 bytes failed`, exit 134 when run under `ulimit -v 4194304`). An abort on page-reachable input is a crash (CONSTITUTION I6). Follow-up FL.J1.b.c.a.

**The gate can go red (shown):** `--selfcheck` above exits 0 only because the real harness and the always-pass mutant disagree; the 3-run identity check fails if output is nondeterministic (it was not).

## FL.J1.b.d: the ownjs ratchet (2026-12-29, chrome_ver=145.0.7632.116; no browser runs)
`scripts/ownjs-ratchet` is the gate every ownjs feature node lands against; `scripts/verify.sh` runs it (`--bank`) in the OWNJS section.
- Slice: `docs/sprint/fl/j1/ratchet-slice.txt`, 2136 non-module test262 files (rev `2e58f87d`), sampled per directory (first four path components, at least one each, order by sha256 of the path).
- PASS list: `ratchet-pass.txt`, 302 files at selection. A listed file that stops passing turns the gate red. `--bank` appends new passes (only those finishing under 3 s) when the run is green; nothing removes a line.
- Also red: a kernel checksum different from V8's, or fewer than 3 of 4 kernels at >= 5x Boa (best of 5 interleaved runs each; a smoke, not the FL.J1 bar, which stays `bench/own-js/run.py`).
- Needs the corpus (`MANUK_TEST262_ROOT`) and the Boa bench binary (`MANUK_BOA_BENCH`); a missing one is red, not a skip. CI does not run it.
- Shown red: with `instanceof` forced to false in `vm.rs`, 46 listed files fail and it exits 1; with a stand-in Boa that reports 1 ms, the smoke reads 0/4 and it exits 1.

When a feature node turns new files green, commit the grown `ratchet-pass.txt` with it.

## FL.J1.d.a: ES5 syntax completeness (2026-12-30, chrome_ver=145.0.7632.116; no browser runs)
Added: comma operator, `void`, `debugger`, labelled statements with `break`/`continue` to a label, the string escapes (octal, `\x`, `\u` pairs, line continuation), `0o`/`0b`/legacy octal literals, numeric separators, the other ES5 white space and line terminators, and an unmapped `arguments` object (`propertyHelper.js`'s `verifyProperty` reads it).
test262, same corpus (rev `2e58f87d`) and rule as FL.J1.b.c, 3 runs byte-identical (sha256 prefix `b1992fd574f3`), raw `docs/sprint/fl/j1/t262-ownjs-d-a.txt`:

| | pass | fail | panic | skip | pass % of 42265 executed |
|---|---|---|---|---|---|
| FL.J1.b.c | 5776 | 36482 | 7 | 830 | 13.67% |
| FL.J1.d.a | 6972 | 35292 | 1 | 830 | 16.50% |

1196 files gained, 0 lost. Of files including `propertyHelper.js`, 619 pass (2 before) and none now stops at `arguments is not defined` (1339 before). The one remaining panic is the eager `new Array(2**32-1)` (FL.J1.b.c.a). Ship bar (>= 97%) NOT met.
Not covered: non-ASCII `length`/`charCodeAt` (FL.J1.d.b), `with`, array elisions, strict-mode early errors (FL.J1.d.a.a).

## FL.J1.d.b: strings are UTF-16 code units (2026-12-30, chrome_ver=145.0.7632.116; no browser runs)
`src/jsstr.rs`: `JsString` is `Latin1(Vec<u8>)` when every code unit is below 256, else `Wide(Vec<u16>)`; the form is canonical, so equality and atom hashing are string equality. Ropes are unchanged (`Flat(JsString)` or `Rope(l, r, units)`). `length`, indexing, `charCodeAt`, `codePointAt`, `fromCodePoint`, comparison, the String methods, `JSON.stringify`/`parse`, property keys and RegExp sources keep lone surrogates; `\u{...}` in strings; non-ASCII and escaped identifiers (an escaped reserved word is a property name only). Iterating a string (`Array.from`, `new Set`) goes by code point. Also fixed on the way: `'x'.hasOwnProperty` (strings now inherit `Object.prototype`), `new` on a builtin method is a TypeError.
Limits: ID_Start/ID_Continue are approximated from the Unicode properties Rust std exposes plus the main combining-mark blocks, not the full tables. Rust-side text (error messages, `to_string` for tests) turns a lone surrogate into U+FFFD.

test262, same corpus (rev `2e58f87d`) and rule as FL.J1.b.c, 3 runs byte-identical (sha256 prefix `88c64a537317`), raw `docs/sprint/fl/j1/t262-ownjs-d-b.txt`:

| | pass | fail | panic | skip | `built-ins/String` pass | `language/identifiers` pass |
|---|---|---|---|---|---|---|
| FL.J1.d.a | 6972 | 35292 | 1 | 830 | 397 / 1223 | 8 / 268 |
| FL.J1.d.b | 7320 | 34944 | 1 | 830 | 446 / 1223 | 65 / 268 |

348 files gained, 0 lost. Ship bar (>= 97%) NOT met.

`strb` kernel (`strb(20000)`) against the FL.J1.d.a build, 200 interleaved runs each on a loaded machine (load average 57): 6.91 vs 6.36 ms minimum (1.087), 9.91 vs 9.27 ms median (1.068). Within the 10% the node allows; it is a small slowdown, not a speedup.

Gate: `cargo test -p manuk-ownjs` (`tests/utf16.tsv`, expected column printed by node). With the lexer mutated to push UTF-8 bytes for literal characters, 66 of 99 cases fail.

## FL.J1.d.c: spec-shaped intrinsics (2026-12-31, chrome_ver=145.0.7632.116; no browser runs)
`src/intrinsics.rs` replaces the `prelude.js` shims for Array, Object and friends with natives: generic (array-like, hole aware) Array methods; property descriptors, `length` and `name` on builtins and user functions; ToPrimitive (`valueOf`/`toString`) in operators and builtins (folds FL.J1.c.a.a); array elisions and index accessors; `freeze`/`seal`/`preventExtensions`; primitive wrapper objects; `Function(...)`; JSON replacer and reviver; missing Math, Number and String methods; sloppy-mode `this` becomes the global object. `prelude.js` keeps RegExp, Symbol, Map/Set/WeakMap/WeakSet and Reflect.

test262, same corpus (rev `2e58f87d`) and rule as FL.J1.b.c, 3 runs byte-identical (sha256 prefix `3880fefada69`), raw `docs/sprint/fl/j1/t262-ownjs-d-c.txt`: 11977 pass, 30288 fail, 0 panic, 830 skip (28.34% of 42265 executed; FL.J1.d.b had 7320). 4668 files gained, 11 lost against FL.J1.d.b; the 11 passed only because a missing feature happened to satisfy them (FL.J1.d.c.a; two are string-backed Symbol, FL.J1.d.d). Ship bar (>= 97%) NOT met.

| built-ins area | Object | Function | Array | String | Number | Math | JSON | Error | NativeErrors |
|---|---|---|---|---|---|---|---|---|---|
| FL.J1.b.c | 1381 | 69 | 971 | 372 | 129 | 97 | 33 | 17 | 30 |
| FL.J1.d.c | 2844 | 372 | 2411 | 951 | 305 | 270 | 111 | 33 | 79 |

Gate: `python3 -I docs/sprint/fl/j1/area-gate.py <FL.J1.b.c results> t262-ownjs-d-c.txt` (on the FL.J1.d.b results it exits 1: Error and NativeErrors flat). `tests/intrinsics.tsv` (85 cases, expected column printed by node); with the walkers no longer skipping holes, 2 fail. Prelude census: 7 preludes run on ownjs before and after.

Cost, against the FL.J1.d.b binary, 5 interleaved runs on a loaded machine (load average 60-130, so read minima as rough): fib(27) 13.6 vs 15.1 ms, asum(200000) 17.9 vs 16.6, prop(1000000) 34.0 vs 37.2 (within noise); realm build 1.71 vs 1.50 ms per realm and about 0.12 MB more per realm (slower and larger).
Limits: array-likes longer than 2^24 that must be walked in full, and `new Array(n > 2^24)`, throw RangeError; `localeCompare` is code-unit order; no Symbol.species, iterators, Date or Proxy.

## FL.J1.d.d: Symbol and the iteration protocol (2026-12-31, chrome_ver=145.0.7632.116; no browser runs)
`src/symbol.rs`. `typeof Symbol()` is `'symbol'`: a symbol is a unique property-key atom (`Value::sym`), so it cannot collide with a string key, is skipped by `Object.keys`, `for-in` and `JSON.stringify`, and implicit conversion to string or number throws. `Symbol.for`/`keyFor`, `description`, the well-known symbols; `Symbol.iterator`, `toPrimitive`, `hasInstance`, `toStringTag` and `isConcatSpreadable` change behaviour. Iteration: `for-of` (with IteratorClose on `break`, `return`, outer `continue` and `throw`), array/call/`new` spread, object spread, rest parameters, live Array/String/Map/Set iterators (also `arguments`); `Array.from`, `Object.fromEntries` and the Map/Set/WeakMap/WeakSet constructors take any iterable.

test262, same corpus (rev `2e58f87d`) and rule as FL.J1.b.c, 3 runs byte-identical (sha256 prefix `86b53673eab4`), raw `docs/sprint/fl/j1/t262-ownjs-d-d.txt`: 12536 pass, 29729 fail, 0 panic, 830 skip. FL.J1.d.c had 11977 pass. 559 files gained, 0 lost. Ship bar (>= 97%) NOT met.

| area | built-ins/Symbol | iterator prototypes | expressions/array | expressions/call | statements/for-of | built-ins/Map | built-ins/Set |
|---|---|---|---|---|---|---|---|
| FL.J1.d.c | 24 / 98 | 0 / 56 | 11 / 52 | 31 / 92 | 0 / 751 | 118 / 204 | 166 / 383 |
| FL.J1.d.d | 69 / 98 | 44 / 56 | 49 / 52 | 70 / 92 | 54 / 751 | 140 / 204 | 181 / 383 |

Most of what still fails under `for-of` needs destructuring (FL.J1.d.f), `let`/`const` per-iteration bindings or generators (FL.J1.d.e, FL.J1.d.h).

Gate: `cargo test -p manuk-ownjs` (`tests/iteration.tsv`, expected column printed by node). With `typeof` answering `'string'` for symbols 3 of 113 cases fail; with IteratorClose removed 8 fail. All suites except the timing-bounded regex one were also run with the collector forced every few hundred allocations.

Cost against the FL.J1.d.c build, best of 15 interleaved runs, loaded machine (load average 40-80, so read as rough): fib(27) 25.0 vs 23.9 ms, prop(1000000) 60.5 vs 60.7, strb(20000) 10.1 vs 10.5, asum(200000) 29.5 vs 31.0, clos(1000000) 91.7 vs 100.9. Realm build over 200 realms +3% time and about 16 kB more per realm (slower and larger). A first version that merged spread calls into the `Call` opcode arm was 10-20% slower and was replaced by a separate `SpreadArgs` op.
Limits: symbol atoms are never freed (`Symbol()` in a loop grows memory); `Symbol.species`, `match`/`replace`/`search`/`split` and `unscopables` exist but are not consulted; no computed keys in literals yet (FL.J1.d.e); `matchAll` iterates precomputed rows.

## FL.J1.d.e: ES2015 syntax tier 1 (2026-12-31, chrome_ver=145.0.7632.116; no browser runs)
Added: `let`/`const` with the temporal dead zone, per-iteration bindings in `for`, `for-in` and `for-of`, arrow functions (lexical `this` and `arguments`, not constructible), template literals and tagged templates, parameter defaults, shorthand and computed keys, and name inference for anonymous functions. `src/scope.rs` renames block-scoped names and lowers arrow `this`/`arguments`. Also fixed: `typeof undeclared` was a ReferenceError.

test262, same corpus (rev `2e58f87d`) and rule as FL.J1.b.c, raw `docs/sprint/fl/j1/t262-ownjs-d-e.txt`: 13190 pass, 29075 fail, 0 panic, 830 skip. FL.J1.d.d had 12536 pass. 654 files gained, 0 lost. Runs 1 and 2 were byte-identical (sha256 prefix `fe62d6378b5c`); run 3 differed in one line, `built-ins/RegExp/character-class-escape-non-whitespace.js` hitting the 10 s timeout on a loaded machine (1.4 s alone on both this and the FL.J1.d.d build). Ship bar (>= 97%) NOT met.

| test/language | statements/let | statements/const | statements/for-of | expressions/arrow-function | expressions/template-literal | expressions/tagged-template | expressions/object |
|---|---|---|---|---|---|---|---|
| files | 145 | 136 | 751 | 343 | 57 | 27 | 1170 |
| FL.J1.d.d | 4 | 2 | 54 | 0 | 0 | 0 | 177 |
| FL.J1.d.e | 39 | 37 | 63 | 51 | 56 | 19 | 245 |

Much of what still fails in these directories uses destructuring (FL.J1.d.f), classes or generators.

Gate: `cargo test -p manuk-ownjs` (`tests/es2015.tsv`, 131 cases, expected column printed by node; `es2015_errors.tsv`, 32 sources node rejects). With the per-iteration environment copy removed 13 cases fail; with the TDZ check disabled 15 fail.

Cost against the FL.J1.d.d build, best of 15 interleaved runs, load average 100-145 (read as rough): fib(27) 25.5 vs 25.8 ms, prop(1000000) 69.0 vs 67.1, strb(20000) 10.5 vs 10.0, asum(200000) 35.1 vs 32.8, clos(1000000) 123.6 vs 118.8 (0.99x to 1.07x). Ratchet slice: 0 lost, 3/4 kernels >= 5x Boa.

Limits (FL.J1.d.e.a): a named function expression cannot call itself; the `catch` parameter is function-scoped; parameter defaults have no dead zone over later parameters; a script's top-level `let`/`const` are also properties of the global object.

## FL.J1.d.f: destructuring (2026-12-31, chrome_ver=145.0.7632.116; no browser runs)
Added: array and object patterns in `var`/`let`/`const`, assignment expressions, parameters (also arrow, method, setter and rest), `catch`, and `for`/`for-in`/`for-of` heads, with defaults, holes, array and object rest, computed keys, and IteratorClose. Object rest and spread now read a Proxy through its traps (they copied nothing before).

test262, same corpus (rev `2e58f87d`) and rule as FL.J1.b.c, 3 runs byte-identical (sha256 prefix `d3bf8418700b`), raw `docs/sprint/fl/j1/t262-ownjs-d-f.txt`: 17157 pass, 25108 fail, 0 panic, 830 skip. FL.J1.1 had 15198 pass. 1959 files gained, 0 lost. Ship bar (>= 97%) NOT met.

`dstr/` files: 1894 of 7565 pass (0 before).

| test/language | statements/for-of | expressions/assignment | statements/for | expressions/arrow-function | expressions/function | statements/function | statements/variable, let, const, try | expressions/object |
|---|---|---|---|---|---|---|---|---|
| `dstr/` files | 569 | 368 | 285 | 231 | 186 | 186 | 97, 93, 93, 93 | 561 |
| pass | 458 | 266 | 231 | 154 | 154 | 154 | 77 each | 157 |

The class, generator and async `dstr/` files stay at 0 (FL.J1.d.g, FL.J1.d.h). Other failures seen in the list: negative tests for reserved words and strict-mode early errors (FL.J1.d.a.a, FL.J1.d.b.a), strict assignment to an undeclared name (FL.J1.d.f.a), class expressions as defaults.

Gate: `cargo test -p manuk-ownjs` (`tests/destructuring.tsv`, 104 cases, expected column printed by node, collector forced; `destructuring_errors.tsv`, 35 sources node rejects). Mutants: no IteratorClose after an array pattern, 2 cases fail; defaults ignored, 17 fail; object rest keeps the keys already read, 7 fail.

## FL.J1.d.g: classes (2026-12-31, chrome_ver=145.0.7632.116; no browser runs)
Added: class declarations and expressions, constructors, methods, getters and setters, static members and static blocks, computed keys, `extends` (user classes, `null`, and built-ins such as `Array`, `Error`, `Map`, `Promise`), `super(...)` and `super.x` (also in object-literal methods), `new.target`, public and `#private` fields, private methods and accessors, and `#x in o`.

test262, same corpus (rev `2e58f87d`) and rule as FL.J1.b.c, 3 runs byte-identical (sha256 prefix `2db4a9a6a29f`), raw `docs/sprint/fl/j1/t262-ownjs-d-g.txt`: 21466 pass, 20799 fail, 0 panic, 830 skip. FL.J1.d.f had 17157 pass. 4309 files gained, 0 lost. Ship bar (>= 97%) NOT met.

| test/language | statements/class | expressions/class | expressions/super | class `dstr/` | class `elements/` | class `subclass*` |
|---|---|---|---|---|---|---|
| files run | 4413 | 4102 | 94 | 3840 | 3062 | 181 |
| pass before | 10 | 10 | 1 | 0 | 20 | 0 |
| pass now | 2063 | 1810 | 80 | 1272 | 1717 | 149 |

Most of what still fails in the class directories is generator and async methods, which are rejected at parse time (FL.J1.d.h); also `eval`, and parse errors without a `SyntaxError` prefix (FL.J1.d.b.a).

Gate: `cargo test -p manuk-ownjs` (`tests/classes.tsv`, 119 cases, expected column printed by node, collector forced; `classes_errors.tsv`, 29 sources node rejects). Mutants: class constructors callable without `new`, 1 case fails; `super()` twice allowed, 1 fails; no private brand check, 3 fail; `super.x` getter given the wrong receiver, 1 fails; undeclared private name accepted, 2 error cases fail.

Cost against the FL.J1.d.f build (both built standalone, best of 40 interleaved runs, load average about 55, so read as rough): fib(27) 1.01x, prop(1000000) 1.09x, strb(20000) 0.85x, asum(200000) 0.66x, clos(1000000) 1.05x. An earlier best-of-15 pass with differently built binaries read strb 1.30x and asum 1.10x, so these two are noise-dominated; prop was 1.08x to 1.09x in both. Ratchet slice: 0 lost, 3/4 kernels >= 5x Boa.

## FL.J1.d.h: generators, async functions, async generators (2026-12-31, chrome_ver=145.0.7632.116; no browser runs)
Added: `function*`, `yield` and `yield*`, `async` functions, arrows and methods, `await`, async generators, `for await`, and generator and async methods in classes and object literals. A suspended activation is the function's register frame and `try` handlers moved into a heap cell (`src/generator.rs`); `yield` and `await` are the same op. The async drivers are in `src/promise.js`. `await` of a native promise takes one microtask, as in Chrome. The `ownjs` binary gained `print`, which test262's async harness reports through.

test262, same corpus (rev `2e58f87d`) and rule as FL.J1.b.c, 3 runs byte-identical (sha256 prefix `b5b416a0aee7`), raw `docs/sprint/fl/j1/t262-ownjs-d-h.txt`: 30367 pass, 11898 fail, 0 panic, 830 skip. FL.J1.d.g had 21466 pass. 8901 files gained, 0 lost. Ship bar (>= 97%) NOT met.

Files with the `async` flag: 4654 of 5557 pass (0 before). Files that include `asyncHelpers.js`: 29 of 328 pass. Most of the rest test features ownjs lacks (`Array.fromAsync`, `await using`, dynamic `import`, `AsyncDisposableStack`, `Promise.allKeyed`); the remaining ones need `Promise.try`, `?.`, or a named function expression that can call itself.

| test/language | statements/generators | expressions/generators | statements/async-function | statements/async-generator | expressions/async-generator | statements/for-await-of | statements/class | expressions/class |
|---|---|---|---|---|---|---|---|---|
| files run | 266 | 290 | 74 | 301 | 623 | 1234 | 4419 | 4109 |
| pass before | 0 | 0 | 1 | 0 | 0 | 0 | 2063 | 1810 |
| pass now | 249 | 263 | 65 | 292 | 593 | 1225 | 4169 | 3896 |

`built-ins/GeneratorPrototype` 61 of 61, `AsyncGeneratorPrototype` 48 of 48, `AsyncFromSyncIteratorPrototype` 38 of 38, `built-ins/Promise` 202 -> 537 of 732.

Gate: `cargo test -p manuk-ownjs` (`tests/generators.tsv`, 82 cases, expected column printed by node once the microtasks ran, collector forced; `generators_errors.tsv`, sources node rejects). Mutants, each 4 to 10 of 82 cases failing: `throw` on resume ignored 7, one extra tick per `await` 4, `try` handlers dropped at suspension 8, `return` skipping `finally` 10.

Cost against the FL.J1.d.g build (both built from one tree, best of 40 interleaved runs, load average about 103, so read as rough): fib(27) 1.09x, prop(1000000) 1.02x, strb(20000) 1.00x, asum(200000) 1.08x, clos(1000000) 0.99x.

Limits: at most 400 nested resumes (a generator stepping a generator, an async function calling one), then a `RangeError`, because each is a nested interpreter run on the Rust stack (FL.J1.d.h.a); no dynamic `GeneratorFunction` / `AsyncFunction` constructors; no top-level `await`.

## FL.J1.1.c: direct and indirect `eval` (2027-01-01, chrome_ver=145.0.7632.116; no browser runs)
A direct call compiles its code as a function nested at the call site, through the scope snapshot lazy compilation
already takes (`compiler::EvalSite`). A function that contains `eval`, and every function around it, keeps all its
bindings in heap environments, so functions without one pay nothing. An indirect call runs at the global scope. The
completion value comes from an AST rewrite (`eval.rs`). Strict code now also throws `ReferenceError` when it assigns
an undeclared name (three ES5-core files had passed only because `eval` was missing or this check was).

Deviations, all in `engine/ownjs`:
- (the two deviations first listed here, names declared by `eval` staying local to it and `eval(...args)` / `eval`
  inside `with`, are fixed: FL.J1.1.c.a below.)
- `eval` nested more than 64 deep throws `RangeError` (each level nests the interpreter on the native stack).

Gate: `cargo test -p manuk-ownjs --test eval` (119 node 20 completion values, 13 SyntaxErrors, runaway recursion).
Mutants: `(0, eval)` compiled as direct fails 4 cases; dropping the completion-value reset fails 6.

Measured (test262 rev 2e58f87d, `t262-ownjs-j11c.txt`, `es5core-ownjs-j11c.txt`):

| | HEAD 4528a5a05 | with `eval` |
|---|---|---|
| ES5-core (`es5id`) files passing, of 8,088 | 6,927 (`es5core-ownjs-j11.txt`, FL.J1.1) | 7,541 (547 fail) |
| whole corpus pass | 30,906 (FL.J1.1.a) | 31,707 in runs 1 and 2; 31,706 in run 3, the saved file |
| panics | 0 | 0 |

The run 3 difference is one RegExp file that hit the 10 s cap and passes when rerun. No file that passes on a HEAD
binary fails: every file failing here was rerun on it, and the only pass was that same RegExp file.

## FL.J1.1.c.a: names declared by sloppy `eval` join the function (2027-01-01, chrome_ver=145.0.7632.116; no browser runs)
A sloppy function that mentions `eval` gets a hidden prototype-less object per activation. It is put around the
function's code the way a `with` object is (`scope.rs`, `%withBase`), below the function's own declarations. A `var` or
function declared by a direct `eval` for a name the function does not have becomes a property of that object, so the
function and its closures read it, `delete` removes it and nothing outside sees it. Names the function already has
are assigned in place. A direct call also records the `with` objects around it, and `eval(...list)` is a direct call
(the spec and test262 `eval-spread.js`; V8 treats it as indirect).

Cost: in such a function and the functions inside it, every name that is not a local of the function or of one inside
it is looked up through `%withBase` first. Other functions are unchanged. Not measured.

Deviations (FL.J1.1.c.a.a): names declared by a destructuring `var` or by a function in a block stay local to the
`eval` code; a destructuring assignment writes past the object; a parameter default's `eval` does not get its own
environment.

Gate: `cargo test -p manuk-ownjs --release --test eval`, `eval_vars.tsv` (80 cases: node's output except the two
`eval(...list)` lines). Mutant: binding kept local to the `eval` code fails 38 of the 80.

Measured (test262 rev 2e58f87d, 3 identical runs, `t262-ownjs-j11ca.txt`, `es5core-ownjs-j11ca.txt`; base is HEAD
b4f96df8e, one run):

| | HEAD | with this change |
|---|---|---|
| whole corpus pass | 31,739 | 31,791 (+52, 0 lost, 0 panic) |
| ES5-core (`es5id`) files passing, of 8,088 | 7,553 | 7,570 (+17, 0 lost) |

Prelude census 19/19.

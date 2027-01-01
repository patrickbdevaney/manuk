# Our own JS engine, first slice (`engine/ownjs`): shapes + inline caches on a register VM, no unsafe

> Landed FL.J1. Gate: `python3 -I bench/own-js/run.py --runs 3` (chrome_ver=145.0.7632.116): >= 5x Boa 0.22 on 4 of 4 cold kernels
> (worst-band 5.8x-41x), checksums equal SpiderMonkey's and V8's. Not wired into any front-end; no test262 number. Full write-up: `docs/sprint/fl/OWN-JS.md`.

## The mechanism
- `Value` is a NaN-boxed `u64` (doubles verbatim; int32, specials, string and object handles in the negative-NaN space). Integral doubles are
  normalised to int32 (`Value::num`) so integer loops never leave the int path.
- Compiler (`compiler.rs`) emits a register bytecode. A call places `[callee, this, args…]` in consecutive temporaries and the callee frame starts at
  the `this` slot: no argument copy. Loops are inverted and compare+branch is fused.
- Objects are `(shape, slots)`; shapes form a transition tree keyed by interned property atoms. Each property-access instruction owns an inline cache
  `(shape, slot, new_shape)` (add-property transitions included); arrays get a prototype IC for `push/pop/join`. Past 128 properties an object becomes a dictionary.
- The heap is an index-addressed cell vector with a precise mark-sweep collector (`gc.rs`). Collection happens only at instruction boundaries where every live value is in a
  register, so natives never need to root temporaries. Strings are ropes (`s += x` is O(1)); flatten and mark are iterative because `+=` loops build left-deep ropes 20k tall.
- The whole crate is `#![forbid(unsafe_code)]`: handles are indices. The price is a bounds check per register access.

## Limits that matter to the next person
Closures landed in FL.J1.a: `analyze` (compiler.rs) finds, per function, the declarations captured by nested functions; those live in a heap environment (array cell, slot 0 = parent env, `MkEnv`/`GetEnv`/`SetEnv`/`ParentEnv`), a function that reads an enclosing variable is instantiated with `MkClosure` (`Kind::Closure(fid, env)`, GC-traced), and the callee finds its env in the callee register just below its frame base. Cost: fib27 call path ~9% slower (A/B 20.2 -> 22.0 ms). No `let`/`const`, arrows; no try/catch, `new`, prototypes, regexp, Unicode strings (length is UTF-8 bytes).
Loses to every JIT tier (SM baseline 1.9x-2.5x faster on the compute kernels, V8/SM full 5.6x-16x). Ties SM interpreter-only on string build, beats it 2.9x-4.0x on the other three.

## ES5 object model (FL.D1.1.a.a)
- `Obj.proto` (a handle, `NIL` = none) is the prototype link; property reads that miss the own shape walk it (`get_prop_slow`). Inline caches only ever cache *own* slots, so they stay
  proto-independent. `Object.prototype` exists (empty); arrays resolve to `array_proto` through `proto_of`. `__proto__` reads/writes are intercepted before the shape code (cycles throw).
- `new F(args)` (`Op::New`): the callee's `prototype` is created lazily on first read, the fresh object is placed in the `this` slot, and the pushed `Frame` carries `construct` so a
  non-object return yields `this`. `instanceof` walks `proto_of`; `in` uses `has_property`; `delete` converts the object to dictionary mode and removes the key.
- `for (k in o)` compiles to `ForInKeys` (own keys, integer keys ascending then insertion order, then the chain, shadowed names once) plus a hidden keys/index/length register triple
  (the compiler raises `base` over them so `reset_temps` keeps them). `switch` is a compare chain followed by fall-through bodies; `continue` skips switch entries on the loop stack.
- Known gaps: no non-enumerable flag yet, so `F.prototype.constructor` is not created (needs the property-attribute work of FL.D1.1.a.c); keys deleted mid-iteration are still visited.

## try/catch/finally and Error (FL.D1.1.a.b)
- `Stmt::Try` compiles to `TryEnter{r,t}` / `TryLeave`: `TryEnter` pushes a `Handler` (frame-stack depth, function, base, resume pc, exception register) on `Vm::handlers`. Any `Err` out of `exec`
  (a `throw`, or an engine error such as `TypeError: ...`) is caught in `run`: pop the newest handler, truncate `frames` to its depth, store the exception in its register, resume `exec` at its pc.
  `Ret` pops handlers whose frame returned. `throw` parks the JS value in `Vm::thrown`; engine error strings become Error objects (`exception_value`) with the matching prototype.
- `finally` is compiled by duplication: inline after the normal path, after the catch body, in an exceptional path that re-`Throw`s, and before every `return`/`break`/`continue` that leaves the
  try (`unwind_tries`; a returned value is copied to a temp first so `finally{x=..}` cannot change it). A `return` in `finally` overrides, as in JS.
- Error, TypeError, RangeError, ReferenceError, SyntaxError, EvalError, URIError are natives (callable with or without `new`), prototypes carry `name`/`message`, and `Error.prototype.toString` / string
  conversion give `Name: message`. No `stack`.
- Known gap: the catch parameter is function-scoped (hoisted like `var`), so it overwrites an outer `var` of the same name instead of shadowing it.

## Accessors and property attributes (FL.D1.1.a.c)
- Attribute bits (`F_RO`, `F_NOENUM`, `F_NOCFG`, `F_ACC`) live in `Dict.flags`, so an object with any non-default property is moved to dictionary mode (`define_own`); the shape/inline-cache fast paths therefore never see a flagged or accessor property. A default data property (`{value, writable, enumerable, configurable: true}`) stays on the shape path.
- An accessor property's slot holds an Array-kind cell `[getter, setter]` (GC needs no new case). `Vm::special` flips on with the first flagged property; only then do `get_prop_slow` / `set_prop_slow` / `delete_prop` / `for-in` consult flags, so programs without them pay nothing. A setter or read-only property found on the prototype chain is honoured on assignment; defining one invalidates every inline cache for that atom.
- Natives re-enter the interpreter through `call_value`: a `stop` frame is pushed at `Vm::cur_top` (kept equal to the running frame's top at entry, call, return) and `run_from(.., init=false)` runs it, so try/catch inside a getter and GC during a getter work. Uncaught getter errors propagate as ordinary exceptions.
- `Object.defineProperty/defineProperties/getOwnPropertyDescriptor/create/keys/getOwnPropertyNames/getPrototypeOf/setPrototypeOf` exist; object literals take `get x(){}` / `set x(v){}` (`Op::DefAcc`). Sloppy-mode only: writes to read-only properties and deletes of non-configurable ones are silently ignored; redefining a non-configurable property throws TypeError as in V8.
- Gaps: no accessors on array indices, `F.prototype.constructor` is still not created for user functions (it would flip `special` for every program that touches a function prototype).
- Builtins (FL.D1.1.a.e): natives live in `src/builtins.rs` (Function.prototype call/apply/bind, Object.prototype/statics, Array/String/Number/Math/JSON, parseInt/parseFloat, `globalThis`), the rest in `src/prelude.js` evaluated by `Vm::new` (Array iteration helpers, Symbol, Map/Set/WeakMap/WeakSet, Reflect, Array.from, Object.fromEntries). A native now finds its callee at `regs[b-2]` (`call_value` lays out callee, this, args like the `Call` op): `bind` returns a Native with hidden `__bt/__bthis/__bargs` props. Functions get a real `Function.prototype`, numbers/booleans a prototype. Natives that hold a Rust-side value across a callback (`reduce`, JSON) push it on `vm.roots`; sort needs no root because its elements stay in the array.
- Honest approximations: Symbol is a unique string (`typeof` is `'string'`); Map/Set iteration returns arrays, not iterators, and object keys are found by linear scan (primitive keys are hashed by `typeof:value`); WeakMap/WeakSet hold strongly; `Object.freeze` makes existing properties read-only but does not stop new ones; No `arguments`, `Date`, `Proxy`, or `new.target` yet (regex: next section).

## Regular expressions (FL.D1.1.a.d)
- `regex.rs`: own backtracking matcher over UTF-16 units, explicit stack (no recursion on input length), flags `gimsuy`. A quantified single-unit atom costs one stack entry however long the run. A literal is desugared in the parser to `new %RegExp(src, flags)` (fresh object per evaluation; a bad pattern is an early SyntaxError). The lexer decides `/` from the previous token.
- Page text is untrusted: each JS-level operation (exec, or a whole global replace/split/match) has 10M + 30 x length steps, a 2M-entry backtrack stack, 200 group nesting and 100k instructions; over that it is a catchable RangeError or SyntaxError. This is a divergence from V8, which would keep running (e.g. `/[^!]*$/` over 1 MB ending in `!` is quadratic in both).
- Recorded-vs-node cases: `engine/ownjs/tests/regex.tsv` (118). A one-off random differential (3 seeds x 20k patterns x exec/replace/split/match) against node 20 had 0 differences after one fix (split ignores `y`).
- Not supported (SyntaxError): named groups, lookbehind, `d`/`v`, `\p{..}`. `matchAll` returns an array. Regex match indices, `length`, `indexOf` and `charCodeAt` all count UTF-16 code units (FL.J1.d.b).

## Dispatch and call path (FL.J1.c.a)
- All bytecode lives in one append-only `Vm::code: Vec<Op>`; `Func::start` is a function's offset (set by `Vm::add_func`). `pc` is absolute, jump operands stay function-relative (`pc = cb + t`, `cb` = running function's start), `Handler::pc` is relative and `exec(fid, base, pc0)` adds the start. Frames and handlers hold a function id (`u32`), not an `Rc<Func>`.
- Why: a ptrace PC sampler (perf is blocked on the dev host) showed the `Rc` inc/dec on every call/return as serial read-modify-write chains on one counter in recursive code (~12% of fib), and `cur.code[pc]` (Func -> code pointer per dispatch) cost prop ~6%. A flat vector keeps one load from `self` per dispatch and no refcount traffic.
- `Op` must stay 8 bytes (const assert in compiler.rs). `Call { u: true }` sets `this` (a+1) to undefined itself, so a receiver-less call has no `LoadUndef`. `JLtI/JLeI/JNLtI/JNLeI` compare a register with an i16 literal (only literal-on-the-right `<`/`<=`; -0 and non-i16 literals use the register form). `return c ? a : b` outside a try returns from each arm.
- `Value::num` range-checks before the saturating f64->i32 cast: doubles outside i32 (sums that overflow) skip it.
- Effect (run.py --runs 5 --no-sm, 2026-12-21): fib27 14.46-15.29 ms, prop1m 35.40-39.34 vs FL.J1 baseline 20.57-22.07 / 44.66-45.41. Details: docs/sprint/fl/j1/fl_j1_c_a.md.

## ES5 syntax completeness (FL.J1.d.a)
- Comma: only `Parser::expr` builds `Expr::Seq`; argument, element, property and initialiser positions call `assign`. `(0, o.f)()` is a `Seq` callee, so `this` is undefined.
- Labels: the compiler's `loops` stack holds every break target. A labelled loop or `switch` takes `pending_labels` in `push_loop`; any other labelled statement pushes a `block` entry that unlabelled `break`/`continue` skip. Labelled jumps reuse `unwind_to_loop`, so `finally` blocks run on the way out.
- Literals are lexed by `lex_number` / `lex_string` (radix prefixes, legacy octal, `_` separators, octal and `\x`/`\u` escapes, line continuations, U+2028/2029). String literals are code units, so a lone `\u` surrogate survives (FL.J1.d.b).
- `arguments` (`Op::Arguments`) is built only by functions that name it, and must be the function's first op: surplus arguments sit in registers that locals and temporaries reuse. It is unmapped (writes do not alias parameters) and an ordinary object, so `Array.prototype` methods that require a real array will not accept it. The attributes are written into the fresh object's dictionary directly: `define_own` would sweep every inline cache on each call.
- Tests: `engine/ownjs/tests/es5_syntax.tsv` (node's `String(eval(src))`), `es5_syntax_errors.tsv` (node raises SyntaxError). `bench/own-js/t262.py` now survives a worktree (`.git` is a file there).
- Not done: `with`, array elisions (`[1,,3]`), strict-mode early errors (octal literals and escapes are accepted in strict code).

## Strings are UTF-16 code units (FL.J1.d.b)
- `jsstr.rs`: `JsString::Latin1(Vec<u8>)` or `Wide(Vec<u16>)`, canonical (`Wide` only if some unit >= 256), so derived `Eq`/`Hash` are string equality. Build through `from_units` / `push_str` / `push_unit` / `slice`; a hand-built `Wide` breaks atom lookup.
- Property keys (atoms) are `JsString`, so two lone surrogates are two different keys. Rust `String` (`Vm::to_string`) is for messages and number parsing only, it replaces lone surrogates; language-visible conversions use `to_jsstr`.
- `concat` of <= 32 units copies; longer makes a rope whose length is in code units.
- Iterating a string in `prelude.js` must go by code point (`codePoints`), not `split('')`.
- ID_Start / ID_Continue are approximated from std's Unicode properties.
- A builtin method's native id is in `Vm::methods`; `new` on it is a TypeError. Register constructors with `native`, methods with `method`.

## Spec-shaped intrinsics (FL.J1.d.c)
- `intrinsics.rs` holds the generic Array methods, Object statics and descriptors, JSON, Function, the primitive wrappers and the final attribute pass (`finalize_intrinsics`: builtin functions non-enumerable with `length`/`name`, constants and constructor `prototype`s fixed). `prelude.js` keeps only RegExp, Symbol, Map/Set/WeakMap/WeakSet and Reflect. A prelude function assigned over a native silently wins: delete the shim when a native replaces it.
- A user function gets `length`, `name` and `prototype` lazily (`Vm::fn_meta`, `Obj::meta`): every path that observes or writes a property of a function object must call it first.
- Array holes are `value::HOLE`, which script never sees: every element read maps it away (`GetElem` falls to the slow path, which finds the property table or the prototype). An element with non-default attributes (accessor, read-only, frozen) is HOLE in the vector and lives in the object's dictionary, so the vector fast paths need no flag checks.
- `to_primitive` runs user `valueOf`/`toString`, so any `*_r` conversion can re-enter the interpreter: natives holding a fresh value across it push it on `vm.roots`. `call_value` advances `cur_top` for native callees so nested natives do not overwrite each other's arguments.
- A walk over a large sparse array must not intern an atom per index (`index_atom`).
- Known gaps: no strict `arguments` thrower; `o[k]++` converts the key twice; object-literal methods still get a `prototype`; array-likes longer than 2^24 and `new Array(n > 2^24)` throw RangeError instead of being sparse; Symbol is still a string.

## Symbols and iteration (FL.J1.d.d)
- A symbol is an atom that is not in `atom_map` (`Value::sym`), so every property path works unchanged and the GC ignores symbols. The price: atoms are never freed. String-key listings (`own_keys`) skip symbol atoms; anything that must see them uses `own_sym_atoms` / `own_atoms`.
- `for-of` is a try-like context in the compiler: `IterNext` clears the saved `next` register when the iterator finishes or throws, and `IterClose` does nothing once it is cleared. That one rule covers break, return, outer continue and throw.
- Spread calls emit `SpreadArgs` before an ordinary `Call`/`New` with `argc = SPREAD`. Do not fold this into the `Call` arm: restructuring that arm made every kernel 10-20% slower.

## Block scope and arrows (FL.J1.d.e)
- `scope.rs` runs inside `parser::parse`: every block-scoped name becomes `name\u{1}N`, so the compiler treats a function's bindings as one flat set. The script's own top-level `let`/`const` keep their names and are global properties (`Vm::lex_globals` remembers them for later scripts).
- Captured block names live in a per-block environment (`BlockEnv`), so `place()` counts `Fs::depth` block environments when it computes hops. `for (let ...)` copies that environment (`CopyEnv`) before the first test and before each update; `for-in`/`for-of` with `let` are desugared to a body block, which gives a fresh binding per iteration.
- TDZ checks (`CheckTdz`) are emitted only where the declaration has not yet been compiled in code order, and always after a `switch` case (a case can jump over a declaration). A closure compiled before the declaration checks on every read.
- Arrow `this` / `arguments` are hidden `var`s in the enclosing function; the VM has no notion of lexical `this`.

## Host seam (FL.D1.1.c)
- `Vm::define_host_fn` registers a Rust closure as a global function. All of them share one `Native` trampoline, which finds its callee at `regs[b-2]` (every call path places callee, this, args contiguously) and looks the closure up by the function object's handle; the object is rooted so the handle is never reused.
- `manuk_js::ownjs_engine::OwnJsEngine` implements `JsEngine`/`JsRuntime` over boundary values, with a fresh `Vm` per `eval` (the SpiderMonkey runtime's isolation contract). `new_runtime()` does not select it, and it has no DOM bindings.
- `bench/prelude-census/census.py` runs each prelude after `host_stubs.js` (`ownjs --pre`). Two traps: a prelude that returns at its first `typeof` guard looks like a pass (now `ownjs_bails`: `collections.js` and `attrs.js` silently skip without `Proxy`), and a missing stub method surfaces as a nameless `TypeError: undefined is not a function` (classed `unknown`, which fails the run). Errors a prelude catches itself are still invisible.

## FL.J1.1: Proxy, `new.target`, Date, Promise, typed arrays (all 19 preludes run)
- A proxy cell is an empty dictionary-mode object, so no inline cache can match or write it; each slow path (`get_prop_slow`, `set_prop_slow`, `in`, `delete`, call, `new`, own-keys/descriptor natives) checks `Kind::Proxy` itself (`proxy.rs`). Trap invariants and the `getPrototypeOf`/`preventExtensions` traps are not implemented. This supersedes the "no Proxy / Date / new.target" line above.
- `Reflect.construct` is native (`%construct`): a JS shim that `apply`s the function leaves `new.target` undefined, and the determinism prelude's `Date` wrapper then recurses.
- Date (`date.js`, UTC only, as the deterministic browser pins TZ) and Promise (`promise.js`, microtasks drained at the end of `Vm::eval`, no async/await) are JS compiled into every realm. Typed arrays store bytes natively (`typed.rs`); constructors are `typed.js`. No DataView or BigInt kinds.
- The preludes need typed arrays at load (`Object.getPrototypeOf(Uint8Array.prototype)`), not only Proxy and Date: the census's first error hides the next one, so budget for a chain.
- Cost to know: realm build is eager parse + compile of all source, and time is linear in size (~1.15 MB of stubs + preludes). See `docs/sprint/fl/j1/J1-1.md`.
- Gap found by running the same realm on SpiderMonkey: ownjs lets `Object.defineProperty` redefine a top-level `var` (it must be non-configurable).

## FL.J1.d.f: destructuring
- A pattern is the literal it was written as (`Expr::Arr`/`Expr::Obj`), converted and checked by `to_pattern` in `parser.rs` (cover grammar). Two things a literal loses are kept as markers: `{a = 1}` (prop kind 4; the compiler rejects a literal that still has one) and a comma after a final spread (`Expr::TrailingComma`, prop kind 5), which a pattern must reject.
- Parameter patterns become a hidden parameter plus a leading statement in `body`, interleaved with the defaults, so `FuncDef.defaults` counts both.
- A pattern target's object and key are evaluated before the value is fetched (`pattern_ref`).
- `IterStep`/`IterRest` mark a finished iterator by clearing the iterator register, so `next` is not called again and `IterClose` is skipped.

## FL.J1.d.g: classes
- A class is lowered, not compiled: `classes::lower`, run by `scope::resolve`, rewrites it to an arrow function called in place. The arrow gives computed keys and `extends` the outer `this`; the hidden consts `%ctor`, `%home`, `%fields` are what `super`, `new.target` and field initializers refer to, so arrows and nested classes capture them like any variable.
- The `%`-named natives it calls (`class_rt.rs`) are global but unreachable from source. `%mkClass` and `%method` allocate a fresh function object: a function that captures nothing is otherwise one shared object per source site (still true of ordinary functions).
- Private members live in `Obj.privates`, outside the property table, so no reflective operation, `freeze` or proxy sees them. A private name is a counter value in a hidden const, new per class evaluation: that is the brand check.
- `super(...)` is its own op (`SuperNew`) and pushes a frame, so class chains do not recurse in Rust; built-in parents go through `construct`. A derived constructor's `this` is the variable `%this`, checked on every read, and `return e` leaves a labelled block so that `finally` and IteratorClose run before the result is checked.
- Two inline-cache rules changed because subclasses expose them: an array with a non-default prototype must not use the `Array.prototype` slot cache, and adding a property whose name is an accessor somewhere is never cached (a prototype setter would be skipped).
- An object literal whose method uses `super` is wrapped the same way (`%objhome`).
- Not supported: generator and async methods (FL.J1.d.h).

## FL.J1.d.h: generators and async functions
- A suspended activation is the function's register frame (callee slot included) plus its `try` handlers, moved into `Kind::Generator`. `gen_resume` copies both back above the live registers and runs a nested `exec`. Captured variables already live in heap environments, so copying registers is safe.
- `yield`, `await` and the stop after parameter initializers are one op (`Op::Yield` with a kind). On resume it writes the sent value and the completion (next, return, throw) into two registers; `return` is then ordinary compiled `return` code, which is what runs `finally` blocks and closes iterators.
- Generators run their parameter initializers when called (errors throw to the caller); async functions run them inside the first resume (errors reject).
- The async drivers are JS in `promise.js`, using an internal `PerformPromiseThen` that never looks up `then`, so `await` of a native promise costs one microtask, as in Chrome.
- New work in the interpreter loop must be `#[inline(never)]`: with the generator call path inline in `exec`, fib(27) measured 1.18x and clos 1.22x slower; out of line, 1.09x and 0.99x (best of 40, loaded host).
- Each nested resume is a few KB of Rust stack, so resumes are capped at 400 (`MAX_RESUMES`).

## FL.J1.d.a.a: `with` and strict-mode early errors
- `with` is lowered by `scope::resolve`, not compiled: every use of a name not declared inside the body becomes a lookup through `%withBase`, then the property or the ordinary binding. The right-hand side or argument list is emitted once, so nesting does not double code.
- Known deviations: no second `HasProperty` between the lookup and the get or set (a proxy sees one `has`, the spec two), and destructuring into a name that a `with` object may provide is refused with a SyntaxError.
- Strictness is decided in the parser by peeking the directive prologue before the body, so errors apply to earlier directives too. Legacy octal is a token flag, scanned over the whole strict body, template substitutions included.
- test262's runner puts a host line before `raw` files, so their directive is not first: the `*gs.js` directive-prologue failures are the runner's.

## Compiled on first call (FL.J1.1.a)
A function is parsed, scope-resolved and capture-analysed at load and compiled when first called: `Func::start`
is `LAZY` until then, and every path that runs code or reads `nregs` goes through `Vm::ready` first. The stub
shares the enclosing functions' name maps (`Rc`, copy on write) so the deferred bytecode is what eager compilation
would have emitted. Anything the compiler used to reject as an early error must now be rejected by `scope.rs`.
Measurements and the unmet realm-build bar: `docs/sprint/fl/j1/J1-1a.md`.

## `eval` (FL.J1.1.c)
- Direct `eval` is the lazy-compile mechanism reused: the call site records `EvalSite` (the enclosing functions' name maps and the environment register), and the code compiles as a function nested there. `analyze` propagates a `%eval` marker like a free name, so every function around the call keeps its bindings in environments.
- Block bindings are renamed by `scope::resolve`, so the call also records which renamings are visible (`DirectEval::visible`). The compiler's `lex` maps cannot answer that: they keep closed sibling blocks.
- Anything that re-resolves `eval` code has to treat `new.target` as the caller's variable; `arguments` and `this` come from the site.
- A function cannot grow a binding at run time, so a new `var` from sloppy `eval` inside a function stays in the `eval` code (FL.J1.1.c.a).
- Every nested `eval` re-enters the interpreter natively, hence the depth cap of 64.

## Global bindings (FL.J1.1.d)
- A script's `var`s and functions are declared by `Vm::declare_globals` before it runs, as non-configurable data properties; `eval`'s go through the same check but stay deletable. A later script's `var` keeps the value.
- The name set is `scope::var_names` (it includes `with` bodies and omits `catch` parameters, which are still stored as configurable globals).
- `delete name` is `false` for a declared local or `let`/`const`, and a real `[[Delete]]` on the global object otherwise. It was a constant `true` before.
- The global read cache accepts any data property, so a non-configurable `var` is as fast as before; redefining it as an accessor resets the cache sites.
- The `generators` deep-recursion test overflows the native stack in a debug build (also before this change); release passes.

## `eval` declarations (FL.J1.1.c.a)
- A function cannot grow a register or environment slot after it is compiled. Names that sloppy `eval` adds therefore live in a per-activation object handled like a `with` object: the resolver rewrites the function's free names to look there first.
- The object is not a `with` object in two ways: a function found in it is called with `this` undefined, and destructuring targets are not rewritten.
- `eval` code must know which `with` and `eval` objects surround its call and which names declared in between hide them (`ast::EvalScope`), because its scopes are resolved separately.

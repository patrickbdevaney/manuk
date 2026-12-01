# Track R seam audit (W7.T0) — own JS engine, bounded and oracle-gated

Track F (independence). Scorecard row moved: none directly — this is the audit that lets W7.T1 (JS-SCORECARD) and W7.T2
(first own-engine arm) be priced. SpiderMonkey (mozjs 0.27.0) stays the shipping engine. No engine is written here.

## 0. Switch criteria (copied unchanged from docs/ENGINEERING-SYNTHESIS.md §Track R and docs/foundation/ENGINEERING.MD:87)

**Switch criteria (all three):** ≥97% test262 · Speedometer within 2× of mozjs · zero P0 correctness diffs on the oracle top-100.

These are the bar for replacing mozjs on the *human GUI* path. They are NOT the bar for the narrower headless
untrusted-reader context (§5); that arm may ship earlier behind its own flag, but nothing here lowers or edits the three
numbers above.

## 1. Touchpoint counts (measured on this tree, 2026-11-30; commands in §6)

mozjs is confined to one crate, `engine/js`. Outside it there are zero `mozjs::` imports (only comments in
`shell/src/media.rs`, `tests/wpt/src/{main,fidelity}.rs`, `engine/page/src/lib.rs` about teardown order).

| file (engine/js/src) | lines | `mozjs::` refs | raw `JS_*`/`JS::`/`CallArgs` refs | `unsafe` | `extern "C"` |
|---|---:|---:|---:|---:|---:|
| dom_bindings.rs | 24704 | 163 | 193 | 466 | 39 |
| event_loop.rs | 9669 | 51 | 9 | 20 | 0 |
| stencil_cache.rs | 300 | 22 | 11 | 19 | 4 |
| job_queue.rs | 330 | 21 | 14 | 22 | 4 |
| spidermonkey.rs | 498 | 17 | 13 | 6 | 1 |
| history_bindings.rs | 629 | 17 | 19 | 30 | 13 |
| lib.rs | 2217 | 8 | 7 | 29 | 4 |
| bindings_prototype.rs | 221 | 8 | 16 | 6 | 1 |
| forkpool.rs | 259 | 6 | 8 | 6 | 3 |
| hardening.rs | 153 | 5 | 4 | 2 | 0 |
| watchdog.rs | 250 | 1 | 10 | 5 | 1 |
| determinism.rs | 219 | 0 | 1 | 3 | 3 |
| canvas.rs | 929 | 0 | 1 | 0 | 0 |
| 15 other files (xpath_js, collections_js, mse_js, range_js, reflect_js, iframe_js, traversal_js, mutation_js, attrs_js, history_host, inline_handlers_js, import_scan, document_url_js, animatable_js, reflect_table) | ~5.5k | 0 | 0 | 1 | 0 |
| **crate total** | 45495 | **319** | — | **615** | — |

Reading the table:
- **Coupling is concentrated.** 11 files touch mozjs; one file (dom_bindings.rs, 54% of the crate's lines) holds 51% of
  `mozjs::` refs and 76% of `unsafe`. Everything else is a small number of seams.
- **~12% of the crate is already engine-agnostic**: 15 files are JS *source* installed as a prelude or pure Rust host
  logic with zero mozjs refs. They port to any engine that runs ES2023 unchanged.
- 34 distinct raw `JS_*` entry points are used; the hot ones: `JS_DefineFunction` 43, `JS_NewGlobalObject` 24,
  `JS_GetProperty` 24, `JS_NewObject` 17, `JS_SetProperty` 16, `JS_SetReservedSlot` 15 (+8 Get), `JS_NewObjectWithGivenProto` 12,
  `JS_SetElement` 10(+3), `JS_ClearPendingException` 10, `JS_GetRuntime` 10.
- Engine-semantics hooks that have no cheap equivalent elsewhere: `JSClass` 15 sites (native-backed objects with
  finalizers), `SetJobQueue` 5 (microtask/job queue — event_loop.rs and job_queue.rs own the HTML event-loop model),
  `SetModuleLoadHook`/`SetModuleMetadataHook` 5 each (ESM graph), `SetPromiseRejectionTrackerCallback` 2,
  `JS_AddInterruptCallback`/`JS_RequestInterruptCallback` 7+7 (watchdog.rs script preemption), and **Stencil** 22
  (stencil_cache.rs: cross-realm compiled-script cache and the fork pool — SpiderMonkey-specific, see §3).
- A `JsRuntime` trait already exists (lib.rs:48) but is only `eval`/`engine_name`/`gc`. It is a test-harness seam,
  NOT the page seam: the page path calls free functions (`run_document_scripts`, `dispatch_event`, `register_dom`, ...)
  that are `#[cfg(feature = "spidermonkey")]` and reach straight into thread-locals. Callers outside the crate use
  those free functions (top by count: `take_clipboard_writes` 20, `dispatch_event` 12, `shutdown` 11), never mozjs.
  So the crate's *public* surface is already a usable boundary; the work is inside it.

## 2. Trait sketch — `JsEngine` (realm-level) + Web-IDL binding layer

Two layers, because the 24.7k-line dom_bindings.rs is mostly hand-written per-interface glue that must stop naming
engine types.

```rust
/// Realm-level engine boundary. One thread-affine instance per process thread (mozjs, Boa and QuickJS all are).
pub trait JsEngine {
    type Realm: JsRealm;
    fn init(cfg: EngineConfig) -> Self;               // determinism seeds, jit off/on, memory cap, interrupt hook
    fn new_realm(&mut self, host: Rc<dyn HostHooks>) -> Self::Realm;
    fn shutdown(self);                                // owns the teardown-order rule (ADR-009) so callers cannot forget
    fn name(&self) -> &'static str;
}

pub trait JsRealm {
    fn eval_script(&mut self, src: &str, name: &str) -> Result<JsValue, JsError>;
    fn eval_module(&mut self, specifier: &str) -> Result<(), JsError>;   // via HostHooks::resolve/load
    fn compile(&mut self, src: &str, name: &str) -> Result<Compiled, JsError>;   // opaque; engines MAY cache
    fn run_compiled(&mut self, c: &Compiled) -> Result<JsValue, JsError>;
    fn call(&mut self, f: ObjHandle, this: JsValue, args: &[JsValue]) -> Result<JsValue, JsError>;
    fn define_class(&mut self, c: &ClassSpec) -> ClassId;                // see binding layer
    fn install_global(&mut self, name: &str, v: JsValue);
    fn run_jobs(&mut self) -> usize;                                     // drain microtasks; host owns macrotasks
    fn gc(&mut self);
    fn snapshot(&mut self) -> Option<Snapshot>;                          // None = unsupported; feeds fork/checkpoint
    fn interrupt_handle(&self) -> InterruptHandle;                       // Send; watchdog.rs calls .request()
    fn mem_bytes(&self) -> usize;                                        // JS-SCORECARD MB per realm
}

pub trait HostHooks {                       // everything SpiderMonkey asks the embedder for, made explicit
    fn enqueue_job(&self, job: Job);                                    // SetJobQueue
    fn resolve_module(&self, spec: &str, referrer: &str) -> Result<String, JsError>;   // SetModuleLoadHook
    fn module_meta(&self, url: &str) -> ModuleMeta;                     // SetModuleMetadataHook
    fn promise_rejected(&self, p: ObjHandle, handled: bool);            // SetPromiseRejectionTracker
    fn now_ms(&self) -> f64;  fn random(&self) -> u64;                  // determinism: the ONLY clock/entropy sources
}
```

Binding layer (the part that removes dom_bindings.rs's 466 `unsafe`s from the engine-specific side): a data-driven
Web-IDL description, so each interface is declared once and each engine implements ONE generic installer.

```rust
pub struct ClassSpec { name: &'static str, parent: Option<ClassId>, ctor: Option<NativeFn>,
                       methods: &'static [MethodSpec], accessors: &'static [AccessorSpec],
                       slots: u8 /* reserved native slots */, finalize: Option<fn(NativePtr)> }
pub type NativeFn = fn(&mut dyn CallCx) -> Result<JsValue, JsError>;     // args, this, native-slot get/set, throw
pub trait CallCx { fn arg(&self, i: usize) -> JsValue; fn this_native<T>(&self) -> Option<&T>;
                   fn to_string(&mut self, v: &JsValue) -> Result<String, JsError>; fn new_object(&mut self, c: ClassId) -> ObjHandle; /* ... */ }
```

Design rules (each is a falsifiable review check, not a hope):
1. `JsValue` crossing the boundary stays the existing 5-variant enum plus an opaque `ObjHandle(u32)` — no engine pointer type
   leaks into engine/page, shell, or tests (already true today; keep it true).
2. Handles are realm-scoped generational ids, never raw pointers: that removes the rooting class
   (`g_dom_mutation_rooting`) from the binding authors' view and is what lets an engine with a different GC (Boa's, a
   custom arena) slot in.
3. All time/entropy comes from `HostHooks` — whole-engine determinism (north star) is a trait property, not a per-engine patch.
4. Interrupt is a `Send` handle, so the watchdog keeps working for an engine with no `JS_RequestInterruptCallback`.
5. `snapshot()` is optional; engines without it fall back to re-eval and the fork-ms row reports that honestly.

## 3. Migration plan and what does NOT port

Order (each step lands green on mozjs alone — the seam is added with mozjs as the only impl, no behaviour change):
1. Move the 11 mozjs-touching files behind `trait JsEngine` with `SpiderMonkeyEngine` as sole impl (lib.rs, spidermonkey.rs,
   job_queue.rs, watchdog.rs, hardening.rs, forkpool.rs first — ~3.7k lines, 58 `mozjs::` refs: small).
2. Introduce `ClassSpec`/`CallCx` and port the small binding files (history_bindings, bindings_prototype) as the pilot.
3. Port dom_bindings.rs interface-by-interface (35 `JS_DefineFunction`-style groups, 34 `extern "C"` natives): the bulk.
   Gate per interface: differential oracle output unchanged.
4. event_loop.rs (9.7k lines, 51 refs) last: it owns the HTML event-loop model and is where the job-queue contract is subtle.

Does NOT port, must be re-done or dropped per engine: **stencil_cache.rs + forkpool.rs** (SpiderMonkey Stencil/XDR
cross-realm sharing — 22 `Stencil` refs). These become the optional `compile`/`snapshot` methods; an engine without
them loses the cold-start win, which is precisely the row W7.T1 measures.

## 4. Costed choice: fork Boa / fork Nova / agent-built interpreter

Costs are ESTIMATES in agent-months of this loop's throughput (ENGINEERING.MD prices a full engine at ~18–36
agent-compute-months for the human-GUI switch bar). Test262 figures are the repo's own cited reference numbers
(ENGINEERING-SYNTHESIS.md: QuickJS ~99% interpreter-only, Boa ~95.5%); they are not re-measured here, and per rule 5 no
speed claim is made — W7.T1 measures. Nova is not in the repo's reference set; its status must be re-checked in W7.T1
before any number is attributed to it.

| option | starting test262 | seam cost (same for all) | engine-work cost | dependency/safety | main risk |
|---|---|---|---|---|---|
| **A. Fork Boa** (Rust, interpreter) | ~95.5% (cited) | ~2–4 mo (ENGINEERING.MD:87) | low: close the last ~1.5 pts to 97%, add HostHooks, interrupt, snapshot | Rust, but I2 says never patch a sanctioned dep internally -> a *fork* is a new owned crate, needs an explicit constitution note; Boa uses `unsafe` GC internals | upstream drift after fork; peak speed unknown (W7.T1) |
| **B. Fork Nova** (Rust, data-oriented) | unknown here | same | medium-high: younger, coverage must be measured first | same as A | maturity; cannot price until measured |
| **C. Agent-built bytecode interpreter** | 0% | same | highest: parser+bytecode+GC+Intl+RegExp+Temporal-adjacent; 2026 agent-built-engine evidence says feasible, test262 is the oracle | fully owned, `#![forbid(unsafe_code)]` outside one arena module is a design option | long tail past ~90% (RegExp, Date/Intl, Annex B) is where such builds stall |

**Choice:** A first, as the W7.T2 arm, headless untrusted-reader contexts only; B measured in parallel by W7.T1 as a free
comparison; C deferred** until A's measured gap (test262 tail + realm cost) shows what a from-scratch design could win.
Why A: it is the only option whose starting point is already near the 97% bar, so the experiment is bounded by seam
cost + the last-points tail, and the oracle (test262 + mozjs differential + DOM/a11y output equality) can falsify it
quickly. This is a pricing recommendation, to be confirmed or overturned by the W7.T1 numbers, not a commitment.

## 5. Where an own engine is allowed to ship before the switch bar

Headless untrusted-reader / agent contexts only (north star: hardened reader; "more secure: winnable outright"; "faster on
cold start/MB per realm/fork; not winnable on peak throughput"). Gate to enable per-context: test262 >= the number
W7.T2 pre-registers *before* measuring, zero oracle diffs on the reader corpus, no user-visible fallback loss, and the GUI
path stays on mozjs until the three §0 criteria are all met. Speedometer is reported as the row we expect to lose.

## 6. Reproduce the counts

```
cd engine/js/src
for f in *.rs; do echo $f $(grep -c 'mozjs::' $f) $(grep -cE '\bunsafe\b' $f) \
  $(grep -cE 'JS_[A-Za-z]+|JS::|CallArgs|JSNative' $f) $(grep -c 'extern "C"' $f) $(wc -l <$f); done
grep -rhoE '\bJS_[A-Za-z0-9_]+' . | sort | uniq -c | sort -nr
grep -rl 'mozjs' --include=*.rs /home/patrickd/manuk/{engine,shell,tests,crates} | grep -v engine/js/   # comments only
```
(Raw-API column counts regex matches per line, so it over-counts lines containing `JS::` in comments; it is a coupling
indicator, not an API-call census. `unsafe` counts lines containing the word, including `unsafe extern`, comments excluded
only where they don't match.)

## 7. Follow-ups

W7.T0.a — land step 1 of §3 (trait + SpiderMonkeyEngine sole impl, no behaviour change; gate: full tick wall green and
`grep -rn 'mozjs::' engine/js/src` shows hits only under `engine/js/src/sm/`).

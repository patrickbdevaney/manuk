//! Agent-mode engine hardening (R1.6, JIT.BASE): a tier set per mode. Default for agents is
//! `Baseline` (baseline interpreter + baseline compiler on; Ion/Warp, native regexp and both wasm JIT
//! tiers off); `--jitless` selects `None` (no JIT tier at all).
//!
//! The 12 recent SpiderMonkey CVEs in the sprint's evidence base were all JIT or wasm-JIT bugs, and
//! wasm is on ~0.35% of pages. `JS::DisableJitBackend()` is not bound by mozjs and must run before
//! `JS_Init`, so this uses the bound, runtime-settable equivalent: the global JIT compiler options
//! (Baseline interpreter, Baseline, Ion, native regexp and both wasm JIT tiers off). What remains is
//! the C++ interpreter and the portable baseline *interpreter*, which generate no machine code.
//!
//! A process-wide switch, like [`crate::determinism`]: the binary calls [`enable_jitless`] once, and
//! every runtime built afterwards (page path and bare `SpiderMonkeyRuntime`) applies it.

use std::sync::atomic::{AtomicU8, Ordering};

use mozjs::jsapi::JSJitCompilerOption as O;

// FL.J2.d: the policy itself (context -> engine and tier) is engine-neutral and lives in `crate::policy`.
pub use crate::policy::{is_local_target, tier_for, ExecContext, JitMode, JsTier};

/// 255 = never set: `mode()` then reads `MANUK_JIT_MODE` (full|baseline|none) once, so measurement
/// instruments that never call `set_mode` (manuk-wpt, drive-probe) can be run per tier (W7.S4). Every
/// shipping binary calls `set_mode` explicitly, which wins over the env.
static MODE: AtomicU8 = AtomicU8::new(255);

pub fn set_mode(m: JitMode) {
    MODE.store(m as u8, Ordering::Relaxed);
}

pub fn mode() -> JitMode {
    let mut v = MODE.load(Ordering::Relaxed);
    if v == 255 {
        v = match std::env::var("MANUK_JIT_MODE").as_deref() {
            Ok("baseline") => 1,
            Ok("none") | Ok("jitless") => 2,
            _ => 0,
        };
        MODE.store(v, Ordering::Relaxed);
    }
    match v {
        1 => JitMode::Baseline,
        2 => JitMode::None,
        _ => JitMode::Full,
    }
}

pub fn enable_jitless() {
    set_mode(JitMode::None);
}

pub fn enable_baseline_only() {
    set_mode(JitMode::Baseline);
}

/// Set the process SpiderMonkey tier for `ctx`; returns what was chosen. A tier that is not
/// SpiderMonkey leaves any stray SpiderMonkey runtime jitless (see [`JsTier::jit_mode`]).
pub fn apply_context(ctx: ExecContext) -> JsTier {
    let t = tier_for(ctx);
    set_mode(t.jit_mode());
    t
}

/// SEC.DID.9: the shell binary's tier set. Untrusted (non-local) pages get the same set as agent
/// mode (baseline tiers on, Ion/wasm-JIT off); only a local target runs every tier. `browse` can
/// navigate anywhere from its address bar, so it is baseline unless the user passes
/// `--jit-mode=full`; `override_mode` is that explicit choice.
pub fn shell_mode(browse: bool, target: Option<&str>, override_mode: Option<JitMode>) -> JitMode {
    if let Some(m) = override_mode {
        return m;
    }
    let ctx = match target {
        Some(t) if !browse && is_local_target(t) => ExecContext::LocalPage,
        _ if browse => ExecContext::HumanBrowse,
        _ => ExecContext::AgentUntrusted,
    };
    tier_for(ctx).jit_mode()
}

#[cfg(test)]
mod policy_tests {
    use super::*;
    #[test]
    fn shell_routes_through_the_policy() {
        assert_eq!(
            shell_mode(false, Some("http://127.0.0.1:1/"), None),
            JitMode::Full
        );
        assert_eq!(
            shell_mode(false, Some("https://example.com/"), None),
            JitMode::Baseline
        );
        assert_eq!(
            shell_mode(true, Some("http://127.0.0.1:1/"), None),
            JitMode::Baseline
        );
        assert_eq!(shell_mode(true, None, Some(JitMode::None)), JitMode::None);
    }
}

pub fn jitless() -> bool {
    mode() == JitMode::None
}

const TIERS: [O; 6] = [
    O::JSJITCOMPILER_ION_ENABLE,
    O::JSJITCOMPILER_BASELINE_ENABLE,
    O::JSJITCOMPILER_BASELINE_INTERPRETER_ENABLE,
    O::JSJITCOMPILER_NATIVE_REGEXP_ENABLE,
    O::JSJITCOMPILER_WASM_JIT_BASELINE,
    O::JSJITCOMPILER_WASM_JIT_OPTIMIZING,
];

/// Whether `t` is on in `m`. Only the two baseline tiers survive `Baseline`.
fn wanted(m: JitMode, t: O) -> u32 {
    match m {
        JitMode::Baseline => matches!(
            t,
            O::JSJITCOMPILER_BASELINE_ENABLE | O::JSJITCOMPILER_BASELINE_INTERPRETER_ENABLE
        ) as u32,
        _ => 0,
    }
}

/// Apply the mode to a fresh runtime. No-op in `Full`.
pub(crate) fn apply(cx: &mozjs::context::JSContext) {
    let m = mode();
    if m == JitMode::Full {
        return;
    }
    for t in TIERS {
        unsafe { mozjs::rust::wrappers2::JS_SetGlobalJitCompilerOption(cx, t, wanted(m, t)) };
    }
}

/// Read back whether any JIT tier is on (used by the gate test).
pub fn jit_tiers_on(cx: &mozjs::context::JSContext) -> Vec<u32> {
    TIERS
        .iter()
        .map(|t| {
            let mut v = 0u32;
            unsafe { mozjs::rust::wrappers2::JS_GetGlobalJitCompilerOption(cx, *t, &mut v) };
            v
        })
        .collect()
}

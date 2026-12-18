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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum JitMode {
    /// Engine defaults: every tier on (shell, tests).
    Full = 0,
    /// Baseline interpreter + baseline compiler only; the optimizing tiers stay off.
    Baseline = 1,
    /// No JIT tier at all.
    None = 2,
}

impl JitMode {
    pub fn name(self) -> &'static str {
        match self {
            JitMode::Full => "full",
            JitMode::Baseline => "baseline",
            JitMode::None => "none",
        }
    }
}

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

/// SEC.DID.9: whether `target` (a URL, `file:` URL or path as typed) is a local page.
pub fn is_local_target(target: &str) -> bool {
    let t = target.trim();
    if t.starts_with("about:") || t.starts_with("file:") || t.starts_with("data:") {
        return true;
    }
    let Some((scheme, rest)) = t.split_once("://") else {
        return !t.contains('.') || t.starts_with('/') || t.starts_with('.');
    };
    if scheme != "http" && scheme != "https" {
        return true;
    }
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or("");
    let host = if host.starts_with('[') {
        host.split(']').next().unwrap_or("").trim_start_matches('[')
    } else {
        host.split(':').next().unwrap_or("")
    };
    host == "localhost" || host == "::1" || host.starts_with("127.")
}

/// FL.J2: where script runs. The policy table (docs/sprint/fl/JS-POLICY.md) is `tier_for`; every binary
/// that picks a tier goes through it, so "which context gets which tier" is one reviewed function.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ExecContext {
    /// Agent driving an untrusted (non-local) page. The default agent context.
    AgentUntrusted,
    /// Agent with the operator's `--jitless`: no machine code at all.
    AgentStrict,
    /// Agent or shell on a loopback/file/about page the operator controls.
    LocalPage,
    /// Human at the address bar: any site, so untrusted, but a heavy web app is the usual load.
    HumanBrowse,
    /// Reader / extraction view: page script is not run at all.
    Reader,
}

/// The engine+tier a context runs. SpiderMonkey is the only engine that passes the conformance floor
/// (own engine: no closures/try/new; Boa: 5.8x-49.8x slower on the cold kernels), so the choice is a tier.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum JsTier {
    SpiderMonkey(JitMode),
    NoScript,
}

pub fn tier_for(ctx: ExecContext) -> JsTier {
    match ctx {
        ExecContext::AgentUntrusted | ExecContext::HumanBrowse => {
            JsTier::SpiderMonkey(JitMode::Baseline)
        }
        ExecContext::AgentStrict => JsTier::SpiderMonkey(JitMode::None),
        ExecContext::LocalPage => JsTier::SpiderMonkey(JitMode::Full),
        ExecContext::Reader => JsTier::NoScript,
    }
}

/// Set the process tier for `ctx`. A `Reader` context keeps the baseline set for any stray runtime
/// (callers build `NoScriptRuntime` for it); returns what was chosen.
pub fn apply_context(ctx: ExecContext) -> JsTier {
    let t = tier_for(ctx);
    set_mode(match t {
        JsTier::SpiderMonkey(m) => m,
        JsTier::NoScript => JitMode::None,
    });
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
    match tier_for(ctx) {
        JsTier::SpiderMonkey(m) => m,
        JsTier::NoScript => JitMode::None,
    }
}

#[cfg(test)]
mod policy_tests {
    use super::*;
    #[test]
    fn each_context_gets_its_tier() {
        use ExecContext::*;
        assert_eq!(
            tier_for(AgentUntrusted),
            JsTier::SpiderMonkey(JitMode::Baseline)
        );
        assert_eq!(tier_for(AgentStrict), JsTier::SpiderMonkey(JitMode::None));
        assert_eq!(tier_for(LocalPage), JsTier::SpiderMonkey(JitMode::Full));
        assert_eq!(
            tier_for(HumanBrowse),
            JsTier::SpiderMonkey(JitMode::Baseline)
        );
        assert_eq!(tier_for(Reader), JsTier::NoScript);
    }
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
    #[test]
    fn untrusted_contexts_never_get_ion() {
        for c in [
            ExecContext::AgentUntrusted,
            ExecContext::HumanBrowse,
            ExecContext::AgentStrict,
        ] {
            assert_ne!(tier_for(c), JsTier::SpiderMonkey(JitMode::Full), "{c:?}");
        }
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

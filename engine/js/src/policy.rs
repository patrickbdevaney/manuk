//! FL.J2: the execution policy, i.e. which JS engine and tier each context gets
//! (`docs/sprint/fl/JS-POLICY.md`). Engine-neutral: it builds with or without SpiderMonkey. Every binary
//! that picks a tier goes through [`tier_for`], so "which context gets what" is one reviewed function.

use crate::ownjs_engine::OwnJsEngine;
use crate::JsEngine;

/// SpiderMonkey's JIT setting (applied by `hardening`, which only exists with SpiderMonkey).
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

/// Where script runs.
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

/// The engine and tier a context runs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum JsTier {
    SpiderMonkey(JitMode),
    /// Our own interpreter (`engine/ownjs`): no JIT, `forbid(unsafe_code)`. [`tier_for`] gives it to
    /// **no context**: it has no DOM bindings and has not cleared its conformance or realm-build bars
    /// (FL.J1.1; numbers in JS-POLICY.md). A caller can still build it through [`JsTier::engine`].
    OwnJs,
    NoScript,
}

impl JsTier {
    /// The engine behind this tier: `None` for no script, and for SpiderMonkey in a build without it.
    pub fn engine(self) -> Option<Box<dyn JsEngine>> {
        match self {
            #[cfg(feature = "_sm")]
            JsTier::SpiderMonkey(_) => Some(Box::new(crate::SpiderMonkeyEngine)),
            #[cfg(not(feature = "_sm"))]
            JsTier::SpiderMonkey(_) => None,
            JsTier::OwnJs => Some(Box::new(OwnJsEngine::new())),
            JsTier::NoScript => None,
        }
    }

    /// What SpiderMonkey's process-wide JIT switch is set to under this tier. A tier that runs no
    /// SpiderMonkey fails closed: any stray runtime is jitless.
    pub fn jit_mode(self) -> JitMode {
        match self {
            JsTier::SpiderMonkey(m) => m,
            JsTier::OwnJs | JsTier::NoScript => JitMode::None,
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use ExecContext::*;

    #[test]
    fn each_context_gets_its_tier_and_engine() {
        let sm = cfg!(feature = "_sm").then_some("spidermonkey");
        for (ctx, tier, engine) in [
            (AgentUntrusted, JsTier::SpiderMonkey(JitMode::Baseline), sm),
            (AgentStrict, JsTier::SpiderMonkey(JitMode::None), sm),
            (LocalPage, JsTier::SpiderMonkey(JitMode::Full), sm),
            (HumanBrowse, JsTier::SpiderMonkey(JitMode::Baseline), sm),
            (Reader, JsTier::NoScript, None),
        ] {
            assert_eq!(tier_for(ctx), tier, "{ctx:?}");
            let got = tier_for(ctx).engine().map(|e| e.name());
            assert_eq!(got, engine, "{ctx:?}");
        }
    }

    #[test]
    fn untrusted_contexts_get_neither_ion_nor_ownjs() {
        for c in [AgentUntrusted, HumanBrowse, AgentStrict] {
            assert_ne!(tier_for(c), JsTier::SpiderMonkey(JitMode::Full), "{c:?}");
            assert_ne!(tier_for(c), JsTier::OwnJs, "{c:?}");
        }
    }

    #[test]
    fn the_ownjs_tier_runs_script_on_ownjs() {
        let e = JsTier::OwnJs.engine().expect("ownjs is always built");
        assert_eq!(e.name(), "ownjs");
        let mut rt = e.new_runtime().unwrap();
        assert_eq!(
            rt.eval("6 * 7", "t.js").unwrap(),
            crate::JsValue::Number(42.0)
        );
        assert_eq!(JsTier::OwnJs.jit_mode(), JitMode::None);
    }
}

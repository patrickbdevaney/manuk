//! D3 **Step 0 prototype**, ported to the engine-agnostic binding layer (W7.T0.b pilot): an `Element` reflector
//! whose native slot holds `(NodeId, *const Dom)`, and a `textContentOf(element)` global that reads it back.
//! No engine type appears here; `sm/binding_glue.rs` supplies SpiderMonkey's [`BindingHost`]/[`CallCx`].

use std::ffi::c_void;

use manuk_dom::{Dom, NodeId};

use crate::binding::{js_string_literal, BindingHost, CallCx, ClassSpec, JsThrow, Val};

/// What an `Element` reflector's native slot points at.
pub struct ElementNative {
    pub node: NodeId,
    pub dom: *const Dom,
}

pub static ELEMENT_CLASS: ClassSpec = ClassSpec {
    name: c"Element",
    methods: &[],
    accessors: &[],
};

/// `textContentOf(element)` — the backing DOM node's text content, or `undefined` for a non-reflector.
fn text_content_of(cx: &mut dyn CallCx) -> Result<Val, JsThrow> {
    // SAFETY: `run_on` stores a pointer to a stack `ElementNative` that outlives the evaluation.
    let Some(el) = (unsafe { cx.arg_as::<ElementNative>(0) }) else {
        return Ok(Val::Undefined);
    };
    if el.dom.is_null() {
        return Ok(Val::Undefined);
    }
    // SAFETY: non-null, and `run_on` borrows the Dom for the whole call.
    Ok(Val::Str(unsafe { &*el.dom }.text_content(el.node)))
}

/// Install `element` + `textContentOf` into `host`'s realm and evaluate `textContentOf(element) === <dom text>`.
/// Returns whether JS agreed (comparison is JS-side so no string is read back through engine glue).
pub fn run_on(host: &mut dyn BindingHost, dom: &Dom, node: NodeId) -> Result<bool, String> {
    let mut native = ElementNative { node, dom };
    host.install_instance(
        &ELEMENT_CLASS,
        &mut native as *mut _ as *mut c_void,
        c"element",
    )?;
    host.define_global_fn(c"textContentOf", 1, text_content_of)?;
    let script = format!(
        "textContentOf(element) === {}",
        js_string_literal(&dom.text_content(node))
    );
    match host.eval(&script, c"proto.js")? {
        Val::Bool(b) => Ok(b),
        _ => Err("result was not a boolean".into()),
    }
}

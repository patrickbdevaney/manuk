//! W7.T0.b — the engine-agnostic **binding layer** (TRACK-R §2/§3 step 2): `ClassSpec` + `CallCx`.
//!
//! A host interface is *declared once* here as data (a [`ClassSpec`] of [`MethodSpec`]/[`AccessorSpec`]) and its
//! natives are plain `fn(&mut dyn CallCx) -> Result<Val, JsThrow>` that never name an engine type. Each engine
//! implements ONE generic installer ([`BindingHost`]) and ONE [`CallCx`]; SpiderMonkey's lives in
//! `sm/binding_glue.rs`, the only place that names the engine crate. A Boa/other engine adds its own glue and every
//! ported interface works unchanged.
//!
//! Pilot users: [`crate::history_bindings`] and [`crate::bindings_prototype`]. `dom_bindings.rs` ports next (§3 step 3).
//!
//! Design rules kept: no engine pointer crosses this boundary except the host's own *native* pointer (a `*mut c_void`
//! the embedder handed in), values are the small [`Val`] enum, and every throw is data ([`JsThrow`]).
use std::ffi::{c_void, CStr};
use std::ptr::NonNull;

/// A value crossing the engine boundary. Objects are deliberately opaque (rule 1: no engine type leaks).
#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    Undefined,
    Null,
    Bool(bool),
    Int(i32),
    Num(f64),
    Str(String),
    /// Some JS object (arguments only; use [`CallCx::arg_native`] to reach its host data).
    Object,
    /// Return-only: the call's result was already placed by [`CallCx::eval_return`]; leave it.
    AlreadySet,
}

/// A JS exception to raise (`new Error(message)`).
#[derive(Debug, Clone, PartialEq)]
pub struct JsThrow(pub String);

pub type NativeFn = fn(&mut dyn CallCx) -> Result<Val, JsThrow>;

/// What a native sees of one call. Object-safe so natives are plain `fn` pointers.
pub trait CallCx {
    fn argc(&self) -> usize;
    /// Argument `i` (missing → `Undefined`). Strings are copied out; objects are `Val::Object`.
    fn arg(&mut self, i: usize) -> Val;
    /// The host pointer stored in `this`'s native slot, or `None` when `this` is not one of our reflectors
    /// (never a segfault — the engine checks the class).
    fn this_native(&self) -> Option<NonNull<c_void>>;
    /// Same, for argument `i`.
    fn arg_native(&self, i: usize) -> Option<NonNull<c_void>>;
    /// `JSON.stringify(arg i)` (`"null"` for undefined/null/unserialisable).
    fn json_arg(&mut self, i: usize) -> String;
    /// Evaluate `src` in the current global; `None` on failure. Primitive results only.
    fn eval(&mut self, src: &str) -> Option<Val>;
    /// Evaluate `src` in the current global and make its result (any JS value) the call's return value.
    /// The native must then return `Ok(Val::AlreadySet)`.
    fn eval_return(&mut self, src: &str) -> bool;
}

impl dyn CallCx + '_ {
    /// `this`'s native pointer as `&mut T`.
    ///
    /// # Safety
    /// The class's installer must have stored a live `*mut T` (the embedder keeps it alive for the realm).
    pub unsafe fn this_as<'a, T>(&self) -> Option<&'a mut T> {
        self.this_native().map(|p| &mut *(p.as_ptr() as *mut T))
    }
    /// # Safety
    /// As [`Self::this_as`], for argument `i`.
    pub unsafe fn arg_as<'a, T>(&self, i: usize) -> Option<&'a mut T> {
        self.arg_native(i).map(|p| &mut *(p.as_ptr() as *mut T))
    }
}

pub struct MethodSpec {
    pub name: &'static CStr,
    pub nargs: u32,
    pub f: NativeFn,
}
pub struct AccessorSpec {
    pub name: &'static CStr,
    pub getter: NativeFn,
}
/// One host interface: its name, methods and read-only accessors, plus one native-pointer slot per instance.
pub struct ClassSpec {
    pub name: &'static CStr,
    pub methods: &'static [MethodSpec],
    pub accessors: &'static [AccessorSpec],
}

/// The per-realm installer each engine implements once.
pub trait BindingHost {
    /// Create an instance of `class` holding `native` and expose it as global `global_name`.
    fn install_instance(
        &mut self,
        class: &'static ClassSpec,
        native: *mut c_void,
        global_name: &CStr,
    ) -> Result<(), String>;
    /// Define a global function.
    fn define_global_fn(&mut self, name: &CStr, nargs: u32, f: NativeFn) -> Result<(), String>;
    /// Evaluate a script in the realm's global; the result must be a primitive (or `Err`).
    fn eval(&mut self, src: &str, name: &CStr) -> Result<Val, String>;
}

/// Escape a Rust string as a double-quoted JS string literal (pure; shared by every binding file).
pub fn js_string_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

//! SpiderMonkey implementation of the engine-agnostic binding layer ([`crate::binding`]) — W7.T0.b.
//! The ONLY place the pilot interfaces ([`crate::history_bindings`], [`crate::bindings_prototype`]) reach mozjs.
//!
//! A `JSNative` is a bare `extern "C" fn` with no closure data, so each distinct [`NativeFn`] is given one of a
//! fixed pool of monomorphic trampolines (`tramp::<N>` looks `N` up in a thread-local table). The pool is sized
//! for the pilot; porting `dom_bindings` (step 3) should switch to extended functions' reserved slots.
use std::cell::RefCell;
use std::ffi::{c_void, CStr};
use std::ptr::{self, NonNull};

use mozjs::context::JSContext;
use mozjs::conversions::{ConversionResult, FromJSValConvertible, ToJSValConvertible};
use mozjs::glue::JS_GetReservedSlot;
use mozjs::jsapi::{
    JSClass, JSContext as RawJSContext, JSObject, JS_SetReservedSlot, Value, JSPROP_ENUMERATE,
};
use mozjs::jsval::{
    BooleanValue, DoubleValue, Int32Value, NullValue, ObjectValue, PrivateValue, UndefinedValue,
};
use mozjs::rooted;
use mozjs::rust::wrappers2::{
    CurrentGlobalOrNull, JS_DefineFunction, JS_DefineProperty1, JS_NewObject, JS_SetProperty,
};

use crate::binding::{BindingHost, CallCx, ClassSpec, NativeFn, Val};

const NUM_SLOTS: u32 = 1;
const RESERVED_SLOTS_SHIFT: u32 = 8;
const POOL: usize = 96;

thread_local! {
    /// Registered natives; a trampoline's const index points here.
    static NATIVES: RefCell<Vec<NativeFn>> = const { RefCell::new(Vec::new()) };
    /// One leaked `JSClass` per `ClassSpec` (keyed by spec address).
    static CLASSES: RefCell<Vec<(usize, &'static JSClass)>> = const { RefCell::new(Vec::new()) };
}

unsafe fn wrap_cx(cx: *mut RawJSContext) -> JSContext {
    JSContext::from_ptr(NonNull::new(cx).expect("native cx is non-null"))
}

fn class_for(spec: &'static ClassSpec) -> &'static JSClass {
    let key = spec as *const ClassSpec as usize;
    CLASSES.with(|c| {
        if let Some((_, k)) = c.borrow().iter().find(|(a, _)| *a == key) {
            return *k;
        }
        let k: &'static JSClass = Box::leak(Box::new(JSClass {
            name: spec.name.as_ptr(),
            flags: NUM_SLOTS << RESERVED_SLOTS_SHIFT,
            cOps: ptr::null(),
            spec: ptr::null(),
            ext: ptr::null(),
            oOps: ptr::null(),
        }));
        c.borrow_mut().push((key, k));
        k
    })
}

fn is_ours(obj: *mut JSObject) -> bool {
    if obj.is_null() {
        return false;
    }
    let cls = unsafe { mozjs::rust::get_object_class(obj) } as usize;
    CLASSES.with(|c| {
        c.borrow()
            .iter()
            .any(|(_, k)| *k as *const JSClass as usize == cls)
    })
}

unsafe fn native_of(obj: *mut JSObject) -> Option<NonNull<c_void>> {
    if !is_ours(obj) {
        return None;
    }
    let mut slot = UndefinedValue();
    JS_GetReservedSlot(obj, 0, &mut slot);
    if slot.is_undefined() {
        return None;
    }
    NonNull::new(slot.to_private() as *mut c_void)
}

struct SmCall {
    cx: *mut RawJSContext,
    argc: u32,
    vp: *mut Value,
}

impl SmCall {
    unsafe fn raw_arg(&self, i: usize) -> Value {
        if (i as u32) < self.argc {
            *self.vp.add(2 + i)
        } else {
            UndefinedValue()
        }
    }
    unsafe fn string_of(&self, v: Value) -> String {
        rooted!(in(self.cx) let rv = v);
        let mut c = wrap_cx(self.cx);
        match String::from_jsval(&mut c, rv.handle(), ()) {
            Ok(ConversionResult::Success(s)) => s,
            _ => String::new(),
        }
    }
    unsafe fn eval_raw(&self, script: &str) -> Option<Value> {
        use mozjs::rust::{evaluate_script, CompileOptionsWrapper};
        let global = CurrentGlobalOrNull(&wrap_cx(self.cx));
        if global.is_null() {
            return None;
        }
        rooted!(in(self.cx) let g = global);
        rooted!(in(self.cx) let mut rval = UndefinedValue());
        let opts = CompileOptionsWrapper::new(&wrap_cx(self.cx), c"binding.js".to_owned(), 1);
        evaluate_script(
            &mut wrap_cx(self.cx),
            g.handle(),
            script,
            rval.handle_mut(),
            opts,
        )
        .ok()?;
        Some(rval.get())
    }
    unsafe fn to_val(&self, v: Value) -> Val {
        if v.is_undefined() {
            Val::Undefined
        } else if v.is_null() {
            Val::Null
        } else if v.is_boolean() {
            Val::Bool(v.to_boolean())
        } else if v.is_int32() {
            Val::Int(v.to_int32())
        } else if v.is_double() {
            Val::Num(v.to_double())
        } else if v.is_string() {
            Val::Str(self.string_of(v))
        } else {
            Val::Object
        }
    }
}

impl CallCx for SmCall {
    fn argc(&self) -> usize {
        self.argc as usize
    }
    fn arg(&mut self, i: usize) -> Val {
        unsafe { self.to_val(self.raw_arg(i)) }
    }
    fn this_native(&self) -> Option<NonNull<c_void>> {
        unsafe {
            let this = *self.vp.offset(1);
            if this.is_object() {
                native_of(this.to_object())
            } else {
                None
            }
        }
    }
    fn arg_native(&self, i: usize) -> Option<NonNull<c_void>> {
        unsafe {
            let v = self.raw_arg(i);
            if v.is_object() {
                native_of(v.to_object())
            } else {
                None
            }
        }
    }
    fn json_arg(&mut self, i: usize) -> String {
        unsafe {
            let v = self.raw_arg(i);
            if v.is_undefined() || v.is_null() {
                return "null".to_string();
            }
            let cx = self.cx;
            rooted!(in(cx) let slot = v);
            let global = CurrentGlobalOrNull(&wrap_cx(cx));
            if global.is_null() {
                return "null".to_string();
            }
            rooted!(in(cx) let g = global);
            if !JS_SetProperty(
                &mut wrap_cx(cx),
                g.handle(),
                c"__histTmp".as_ptr(),
                slot.handle(),
            ) {
                return "null".to_string();
            }
            match self.eval_raw("JSON.stringify(globalThis.__histTmp) ?? 'null'") {
                Some(rv) if rv.is_string() => self.string_of(rv),
                _ => "null".to_string(),
            }
        }
    }
    fn eval(&mut self, src: &str) -> Option<Val> {
        unsafe { self.eval_raw(src).map(|v| self.to_val(v)) }
    }
    fn eval_return(&mut self, src: &str) -> bool {
        unsafe {
            match self.eval_raw(src) {
                Some(v) => {
                    *self.vp = v;
                    true
                }
                None => false,
            }
        }
    }
}

unsafe fn set_ret(call: &SmCall, v: Val) {
    let cx = call.cx;
    *call.vp = match v {
        Val::Undefined | Val::Object | Val::AlreadySet => UndefinedValue(),
        Val::Null => NullValue(),
        Val::Bool(b) => BooleanValue(b),
        Val::Int(n) => Int32Value(n),
        Val::Num(d) => DoubleValue(d),
        Val::Str(s) => {
            rooted!(in(cx) let mut out = UndefinedValue());
            s.to_jsval(&mut wrap_cx(cx), out.handle_mut());
            out.get()
        }
    };
}

unsafe extern "C" fn tramp<const N: usize>(
    cx: *mut RawJSContext,
    argc: u32,
    vp: *mut Value,
) -> bool {
    let f = NATIVES.with(|n| n.borrow()[N]);
    let mut call = SmCall { cx, argc, vp };
    match f(&mut call) {
        Ok(Val::AlreadySet) => true,
        Ok(v) => {
            set_ret(&call, v);
            true
        }
        Err(e) => {
            // Same mechanism the hand-written natives used: evaluate a throwing script, report failure.
            let script = format!(
                "(function(){{ throw new Error({}); }})()",
                crate::binding::js_string_literal(&e.0)
            );
            call.eval_raw(&script);
            false
        }
    }
}

type RawNative = unsafe extern "C" fn(*mut RawJSContext, u32, *mut Value) -> bool;

macro_rules! pick {
    ($i:expr; $($n:literal)*) => { match $i { $( $n => Some(tramp::<$n> as RawNative), )* _ => None } };
}

fn trampoline(f: NativeFn) -> Result<RawNative, String> {
    let idx = NATIVES.with(|n| {
        let mut n = n.borrow_mut();
        if let Some(i) = n.iter().position(|g| *g as usize == f as usize) {
            return i;
        }
        n.push(f);
        n.len() - 1
    });
    if idx >= POOL {
        return Err(format!("binding trampoline pool ({POOL}) exhausted"));
    }
    pick!(idx; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95).ok_or_else(|| "trampoline index out of range".to_string())
}

/// A realm's installer: `cx` + the (rooted-by-caller) global.
pub struct SmBindingHost {
    cx: *mut RawJSContext,
    global: mozjs::rust::HandleObject<'static>,
}

impl SmBindingHost {
    /// # Safety
    /// `cx` must be the current context with `global`'s realm entered, and `global` rooted for `'static`-ish
    /// use for the host's lifetime (the host is a short-lived stack value).
    pub unsafe fn new(cx: *mut RawJSContext, global: mozjs::rust::HandleObject) -> Self {
        SmBindingHost {
            cx,
            global: std::mem::transmute(global),
        }
    }
}

impl BindingHost for SmBindingHost {
    fn install_instance(
        &mut self,
        class: &'static ClassSpec,
        native: *mut c_void,
        global_name: &CStr,
    ) -> Result<(), String> {
        unsafe {
            let cx = self.cx;
            let cls = class_for(class);
            rooted!(in(cx) let obj = JS_NewObject(&mut wrap_cx(cx), cls));
            if obj.get().is_null() {
                return Err(format!("JS_NewObject({:?}) failed", class.name));
            }
            JS_SetReservedSlot(obj.get(), 0, &PrivateValue(native as *const _));
            for m in class.methods {
                let t = trampoline(m.f)?;
                JS_DefineFunction(
                    &mut wrap_cx(cx),
                    obj.handle(),
                    m.name.as_ptr(),
                    Some(t),
                    m.nargs,
                    0,
                );
            }
            for a in class.accessors {
                let t = trampoline(a.getter)?;
                JS_DefineProperty1(
                    &mut wrap_cx(cx),
                    obj.handle(),
                    a.name.as_ptr(),
                    Some(t),
                    None,
                    JSPROP_ENUMERATE as u32,
                );
            }
            rooted!(in(cx) let val = ObjectValue(obj.get()));
            if !JS_SetProperty(
                &mut wrap_cx(cx),
                self.global,
                global_name.as_ptr(),
                val.handle(),
            ) {
                return Err(format!("defining globalThis.{global_name:?} failed"));
            }
            Ok(())
        }
    }

    fn define_global_fn(&mut self, name: &CStr, nargs: u32, f: NativeFn) -> Result<(), String> {
        unsafe {
            let t = trampoline(f)?;
            JS_DefineFunction(
                &mut wrap_cx(self.cx),
                self.global,
                name.as_ptr(),
                Some(t),
                nargs,
                0,
            );
            Ok(())
        }
    }

    fn eval(&mut self, src: &str, name: &CStr) -> Result<Val, String> {
        use mozjs::rust::{evaluate_script, CompileOptionsWrapper};
        unsafe {
            let cx = self.cx;
            rooted!(in(cx) let mut rval = UndefinedValue());
            let opts = CompileOptionsWrapper::new(&wrap_cx(cx), name.to_owned(), 1);
            evaluate_script(&mut wrap_cx(cx), self.global, src, rval.handle_mut(), opts)
                .map_err(|()| format!("evaluate_script failed for {name:?}"))?;
            let call = SmCall {
                cx,
                argc: 0,
                vp: ptr::null_mut(),
            };
            Ok(call.to_val(rval.get()))
        }
    }
}

#[cfg(test)]
mod tests {
    //! One Runtime per process (SpiderMonkey teardown), so run isolated:
    //!   cargo test -p manuk-js --features spidermonkey binding_glue -- --ignored --test-threads=1
    use super::*;
    use crate::history_bindings::HistoryHost;
    use mozjs::jsapi::OnNewGlobalHookOption;
    use mozjs::rust::wrappers2::JS_NewGlobalObject;
    use mozjs::rust::{RealmOptions, Runtime, SIMPLE_GLOBAL_CLASS};

    fn with_realm<R>(f: impl FnOnce(&mut SmBindingHost) -> R) -> R {
        let handle = crate::spidermonkey::engine_handle().unwrap();
        let mut runtime = Runtime::new(handle);
        let options = RealmOptions::default();
        rooted!(&in(runtime.cx()) let global = unsafe {
            JS_NewGlobalObject(runtime.cx(), &SIMPLE_GLOBAL_CLASS, ptr::null_mut(),
                OnNewGlobalHookOption::FireOnNewGlobalHook, &*options)
        });
        let raw_cx = unsafe { runtime.cx().raw_cx() };
        let _ar = mozjs::jsapi::JSAutoRealm::new(raw_cx, global.get());
        let mut h = unsafe { SmBindingHost::new(raw_cx, global.handle()) };
        f(&mut h)
    }

    fn truthy(h: &mut SmBindingHost, src: &str) -> bool {
        matches!(BindingHost::eval(h, src, c"t.js"), Ok(Val::Bool(true)))
    }

    #[test]
    #[ignore = "SpiderMonkey multi-Runtime-per-process teardown; run in isolation"]
    fn pilot_bindings_over_the_binding_layer() {
        use manuk_dom::Dom;
        let mut dom = Dom::new();
        let p = dom.create_element("p");
        let t1 = dom.create_text("hello ");
        let b = dom.create_element("b");
        let t2 = dom.create_text("world");
        dom.append_child(dom.root(), p);
        dom.append_child(p, t1);
        dom.append_child(p, b);
        dom.append_child(b, t2);
        with_realm(|h| {
            // bindings_prototype: reflector slot -> arena DOM.
            assert!(
                crate::bindings_prototype::run_on(h, &dom, p).unwrap(),
                "textContent mismatch"
            );
            // A plain object (not our class) must be rejected, not dereferenced.
            assert!(truthy(h, "textContentOf({}) === undefined"));

            // history_bindings: the N2 behaviour acceptance, through real JS.
            let mut host = HistoryHost::new("https://ex.test/start").unwrap();
            let host_ptr: *mut HistoryHost = &mut host;
            unsafe { crate::history_bindings::install(h, host_ptr) }.unwrap();
            h.eval(
                "globalThis.pops = 0; globalThis.hashes = 0; globalThis.lastState = undefined;
                 addEventListener('popstate', function (e) { pops++; lastState = e.state; });
                 addEventListener('hashchange', function () { hashes++; });",
                c"s.js",
            )
            .unwrap();
            assert!(
                truthy(
                    h,
                    "history.pushState({page: 1}, '', '/one');
                (location.pathname === '/one' && pops === 0 && history.length === 2)"
                ),
                "pushState"
            );
            assert_eq!(
                unsafe { (*host_ptr).fetches() },
                0,
                "pushState must not fetch"
            );
            assert!(truthy(h, "history.back();
                (pops === 1 && lastState === null && location.pathname === '/start' && hashes === 0)"), "back");
            assert!(
                truthy(
                    h,
                    "history.forward();
                (pops === 2 && lastState && lastState.page === 1 && history.state.page === 1)"
                ),
                "forward"
            );
            assert!(
                truthy(
                    h,
                    "var before = history.length;
                history.replaceState({page: 9}, '', '/one-b');
                (history.length === before && pops === 2 && location.pathname === '/one-b'
                 && history.state.page === 9)"
                ),
                "replaceState"
            );
            assert!(truthy(h, "var threw = false;
                try { history.pushState({}, '', 'https://evil.test/x'); } catch (e) { threw = true; }
                (threw && location.pathname === '/one-b')"), "cross-origin throws");
            assert!(
                truthy(
                    h,
                    "var p = pops; history.go(99); (pops === p && location.pathname === '/one-b')"
                ),
                "go(99)"
            );
            assert!(
                truthy(
                    h,
                    "history.pushState({}, '', '#frag');
                var p = pops, h = hashes; history.back(); (pops === p + 1 && hashes === h + 1)"
                ),
                "hashchange"
            );
        });
    }
}

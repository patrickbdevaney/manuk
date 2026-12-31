//! FL.D1.1.c: the `ownjs` engine behind the [`JsEngine`]/[`JsRuntime`] boundary, with embedder-supplied
//! native host functions. It is not selected by [`new_runtime`](crate::new_runtime): a caller has to ask
//! for [`OwnJsEngine`], and it has no DOM bindings.

use crate::{JsEngine, JsError, JsRuntime, JsValue};
use ownjs::value::{Value, FALSE, NULL, TRUE, UNDEF};
use ownjs::Vm;
use std::rc::Rc;

/// A host function over boundary values. Objects and functions arrive as `JsValue::Str("[object]")`.
pub type HostFunction = Rc<dyn Fn(&[JsValue]) -> Result<JsValue, JsError>>;

/// The engine: the list of host functions every new runtime starts with.
#[derive(Clone, Default)]
pub struct OwnJsEngine {
    hosts: Vec<(String, HostFunction)>,
}

impl OwnJsEngine {
    pub fn new() -> Self {
        Self::default()
    }
    /// Expose `name` as a global function in every runtime built afterwards.
    pub fn with_host_fn(
        mut self,
        name: &str,
        f: impl Fn(&[JsValue]) -> Result<JsValue, JsError> + 'static,
    ) -> Self {
        self.hosts.push((name.to_string(), Rc::new(f)));
        self
    }
}

impl JsEngine for OwnJsEngine {
    fn name(&self) -> &'static str {
        "ownjs"
    }
    fn available(&self) -> bool {
        true
    }
    fn new_runtime(&self) -> Result<Box<dyn JsRuntime>, JsError> {
        Ok(Box::new(OwnJsRuntime {
            hosts: self.hosts.clone(),
        }))
    }
    fn shutdown(&self) {}
}

/// As in the SpiderMonkey runtime, every `eval` gets a fresh global: nothing a script sets survives it.
struct OwnJsRuntime {
    hosts: Vec<(String, HostFunction)>,
}

impl JsRuntime for OwnJsRuntime {
    fn eval(&mut self, source: &str, filename: &str) -> Result<JsValue, JsError> {
        let mut vm = Vm::new();
        for (name, f) in &self.hosts {
            let f = Rc::clone(f);
            vm.define_host_fn(name, move |vm, _this, args| {
                let args: Vec<JsValue> = args.iter().map(|a| to_host(vm, *a)).collect();
                let out = f(&args).map_err(|e| e.message)?;
                Ok(to_script(vm, out))
            });
        }
        vm.eval(source)
            .map(|v| to_host(&mut vm, v))
            .map_err(|e| JsError {
                message: format!("{filename}: {e}"),
            })
    }
    fn engine_name(&self) -> &'static str {
        "ownjs"
    }
}

fn to_host(vm: &mut Vm, v: Value) -> JsValue {
    if v == UNDEF {
        JsValue::Undefined
    } else if v == NULL {
        JsValue::Null
    } else if v == TRUE || v == FALSE {
        JsValue::Bool(v == TRUE)
    } else if v.is_num() {
        JsValue::Number(v.as_f64())
    } else if v.is_str() {
        JsValue::Str(vm.to_string(v))
    } else {
        JsValue::Str("[object]".to_string())
    }
}

fn to_script(vm: &mut Vm, v: JsValue) -> Value {
    match v {
        JsValue::Undefined => UNDEF,
        JsValue::Null => NULL,
        JsValue::Bool(b) => Value::bool(b),
        JsValue::Number(n) => Value::num(n),
        JsValue::Str(s) => vm.new_string(s),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn evaluates_through_the_js_runtime_boundary() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&seen);
        let engine = OwnJsEngine::new()
            .with_host_fn("__log", move |a| {
                log.borrow_mut().extend_from_slice(a);
                Ok(JsValue::Number(a.len() as f64))
            })
            .with_host_fn("__name", |_| Ok(JsValue::Str("ownjs".into())))
            .with_host_fn("__fail", |_| {
                Err(JsError {
                    message: "TypeError: host said no".into(),
                })
            });
        assert!(engine.available());
        let mut rt = engine.new_runtime().unwrap();
        let mut run = |src: &str| rt.eval(src, "t.js");

        assert_eq!(run("40 + 2").unwrap(), JsValue::Number(42.0));
        assert_eq!(run("2 > 5").unwrap(), JsValue::Bool(false));
        assert_eq!(run("null").unwrap(), JsValue::Null);
        assert_eq!(run("({})").unwrap(), JsValue::Str("[object]".into()));
        assert_eq!(
            run("__name() + '!'").unwrap(),
            JsValue::Str("ownjs!".into())
        );
        // arguments cross the boundary, through a plain call, `call`, `apply`, `bind` and a spread
        assert_eq!(
            run(
                "__log(1, 'a') + __log.call(null, true) + __log.apply(null, [null]) \
                 + __log.bind(null, 2)() + __log(...[3, 4])"
            )
            .unwrap(),
            JsValue::Number(7.0)
        );
        assert_eq!(seen.borrow().len(), 7);
        assert_eq!(seen.borrow()[1], JsValue::Str("a".into()));
        assert_eq!(
            run("var m; try { __fail(); } catch (e) { m = e.name + '|' + e.message; } m").unwrap(),
            JsValue::Str("TypeError|host said no".into())
        );
        assert!(run("__fail()")
            .unwrap_err()
            .message
            .contains("host said no"));
        // host functions survive collections
        assert_eq!(
            run("for (var i = 0; i < 200000; i++) { var o = { s: 'x' + i }; } __name()").unwrap(),
            JsValue::Str("ownjs".into())
        );
        // every eval is a fresh global
        run("var leaked = 1").unwrap();
        assert_eq!(
            run("typeof leaked").unwrap(),
            JsValue::Str("undefined".into())
        );
    }
}

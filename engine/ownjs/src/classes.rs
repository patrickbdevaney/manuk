//! FL.J1.d.g: classes, lowered to an arrow function that is called in place:
//!
//! ```text
//! (() => { "use strict";
//!   const %heritage = H;  const #x = %privName("#x");
//!   const %ctor = %mkClass(function C() {...}, %heritage);  const %home = %ctor.prototype;
//!   %method(%home, "m", function () {...}, 0);  ...  const C = %ctor;
//!   const %fields = function () { %field(this, "f", v) };  %init(<static initializer>, %ctor);
//!   return %ctor; })()
//! ```
//!
//! `super`, `this` of a derived constructor and private names are settled by `scope::resolve`, which calls
//! this first and then walks the result like any other code. The `%` natives are in `class_rt.rs`.
use crate::ast::*;
use crate::jsstr::JsString;
use std::rc::Rc;

fn id(n: &str) -> Expr {
    Expr::Ident(n.to_string())
}
fn text(s: &str) -> Expr {
    Expr::Str(JsString::from(s))
}
fn call(f: &str, args: Vec<Expr>) -> Expr {
    Expr::Call(Box::new(id(f)), args)
}
fn konst(name: &str, value: Expr) -> Stmt {
    Stmt::Lexical(true, vec![(Binding::Name(name.to_string()), Some(value))])
}
fn directive() -> Stmt {
    Stmt::Expr(text("use strict"))
}
fn function(
    name: Option<String>,
    body: Vec<Stmt>,
    kind: FnKind,
    home: Option<&'static str>,
) -> FuncDef {
    FuncDef {
        name,
        params: vec![],
        rest: None,
        body,
        arrow: false,
        length: 0,
        defaults: 0,
        kind,
        home,
        no_args: false,
        is_gen: false,
        is_async: false,
    }
}
/// a field initializer or static block: a method whose body may not say `arguments`
fn initializer(body: Vec<Stmt>, home: &'static str) -> Expr {
    let mut f = function(None, body, FnKind::Method, Some(home));
    f.body.insert(0, directive());
    f.no_args = true;
    Expr::Func(Rc::new(f))
}
/// `%field(this, key, value)`
fn field(key: Expr, value: &Option<Expr>) -> Stmt {
    let value = value
        .clone()
        .unwrap_or_else(|| Expr::Unary("void", Box::new(Expr::Num(0.0))));
    Stmt::Expr(call("%field", vec![Expr::This, key, value]))
}

pub fn lower(class: ClassDef) -> Expr {
    let derived = class.heritage.is_some();
    let mut body = vec![directive()];
    if let Some(h) = class.heritage {
        body.push(konst("%heritage", h));
    }
    let mut privates: Vec<&String> = vec![];
    for e in &class.elements {
        if let ElemKey::Private(n) = &e.key {
            if !privates.contains(&n) {
                privates.push(n);
                body.push(konst(n, call("%privName", vec![text(n)])));
            }
        }
    }
    let has_fields = class.elements.iter().any(|e| {
        !e.is_static
            && (matches!(e.kind, ElemKind::Field(_)) || matches!(e.key, ElemKey::Private(_)))
    });
    let ctor = constructor(class.ctor, class.name.clone(), derived, has_fields);
    let mut args = vec![Expr::Func(Rc::new(ctor))];
    if derived {
        args.push(id("%heritage"));
    }
    body.push(konst("%ctor", call("%mkClass", args)));
    body.push(konst(
        "%home",
        Expr::Member(Box::new(id("%ctor")), "prototype".into()),
    ));

    // instance elements: private methods are installed before any field initializer runs
    let (mut methods, mut fields, mut statics) = (vec![], vec![], vec![]);
    for (i, e) in class.elements.into_iter().enumerate() {
        let target = if e.is_static { "%ctor" } else { "%home" };
        let private = match &e.key {
            ElemKey::Private(n) => Some(n.clone()),
            _ => None,
        };
        if let ElemKind::Block(b) = e.kind {
            statics.push(Stmt::Expr(call(
                "%init",
                vec![initializer(b, "%ctor"), id("%ctor")],
            )));
            continue;
        }
        let key = match e.key {
            ElemKey::Name(k) => Expr::Str(k),
            ElemKey::Private(n) => id(&n),
            ElemKey::Computed(k) => {
                // evaluated once, in element order
                let name = format!("%key{}", i);
                body.push(konst(&name, call("%toKey", vec![k])));
                id(&name)
            }
        };
        match e.kind {
            ElemKind::Method(kind, f) => {
                let f = Expr::Func(f);
                let kind_arg = Expr::Num(kind as f64);
                let Some(source) = &private else {
                    let args = vec![id(target), key, f, kind_arg];
                    body.push(Stmt::Expr(call("%method", args)));
                    continue;
                };
                // one function object per class evaluation, shared by every instance
                let name = format!("%private{}", i);
                body.push(konst(
                    &name,
                    call("%privFn", vec![text(source), f, kind_arg]),
                ));
                let kind = Expr::Num(kind as f64 + 1.0);
                let this = if e.is_static { id("%ctor") } else { Expr::This };
                let add = Stmt::Expr(call("%privAdd", vec![this, key, id(&name), kind]));
                if e.is_static {
                    body.push(add);
                } else {
                    methods.push(add);
                }
            }
            ElemKind::Field(value) => {
                let st = if private.is_some() {
                    let this = Expr::This;
                    let value =
                        value.unwrap_or_else(|| Expr::Unary("void", Box::new(Expr::Num(0.0))));
                    Stmt::Expr(call("%privAdd", vec![this, key, value, Expr::Num(0.0)]))
                } else {
                    field(key, &value)
                };
                if e.is_static {
                    statics.push(Stmt::Expr(call(
                        "%init",
                        vec![initializer(vec![st], "%ctor"), id("%ctor")],
                    )));
                } else {
                    fields.push(st);
                }
            }
            ElemKind::Block(_) => {}
        }
    }
    if let Some(n) = &class.binding {
        body.push(konst(n, id("%ctor")));
    }
    let init = if has_fields {
        methods.extend(fields);
        initializer(methods, "%home")
    } else {
        Expr::Unary("void", Box::new(Expr::Num(0.0)))
    };
    body.push(konst("%fields", init));
    body.extend(statics);
    body.push(Stmt::Return(Some(id("%ctor"))));
    let mut scope = function(None, body, FnKind::Plain, None);
    scope.arrow = true;
    Expr::Call(Box::new(Expr::Func(Rc::new(scope))), vec![])
}

fn constructor(
    ctor: Option<Rc<FuncDef>>,
    name: Option<String>,
    derived: bool,
    has_fields: bool,
) -> FuncDef {
    let mut f = match ctor {
        Some(f) => (*f).clone(),
        None if derived => {
            let mut f = function(None, vec![directive()], FnKind::Derived, Some("%home"));
            f.rest = Some("%args".into());
            let args = vec![Expr::Spread(Box::new(id("%args")))];
            f.body.push(Stmt::Expr(Expr::SuperCall(args)));
            f
        }
        None => function(None, vec![directive()], FnKind::Ctor, Some("%home")),
    };
    f.name = name;
    // after the "use strict" that `class_func` / `directive` put first
    if derived {
        // the statements after the directive and the parameter initializers become one labelled block:
        // `return` leaves it (running finally blocks and closing iterators), then the result is checked
        let mut rest = f.body.split_off(1 + f.defaults);
        rest.iter_mut().for_each(returns);
        let this = Binding::Name("%this".into());
        let result = Binding::Name("%result".into());
        f.body.insert(
            1,
            Stmt::Var(vec![(this, Some(Expr::Uninit)), (result, None)]),
        );
        f.defaults += 1;
        f.body
            .push(Stmt::Label("%derived".into(), Box::new(Stmt::Block(rest))));
        let end = call("%derivedReturn", vec![id("%result"), id("%this")]);
        f.body.push(Stmt::Return(Some(end)));
    } else if has_fields {
        let init = call("%init", vec![id("%fields"), Expr::This]);
        f.body.insert(1, Stmt::Expr(init));
        f.defaults += 1;
    }
    f
}
/// in a derived constructor, `return e` stores `e` and leaves the body block
fn returns(s: &mut Stmt) {
    let each = |v: &mut Vec<Stmt>| v.iter_mut().for_each(returns);
    match s {
        Stmt::Return(e) => {
            let leave = Stmt::Break(Some("%derived".into()));
            *s = match e.take() {
                Some(e) => {
                    let store = Expr::Assign("=", Box::new(id("%result")), Box::new(e));
                    Stmt::Block(vec![Stmt::Expr(store), leave])
                }
                None => leave,
            };
        }
        Stmt::If(_, a, b) => {
            returns(a);
            if let Some(b) = b {
                returns(b);
            }
        }
        Stmt::For(_, _, _, b)
        | Stmt::While(_, b)
        | Stmt::DoWhile(b, _)
        | Stmt::Label(_, b)
        | Stmt::ForIn(_, _, _, b)
        | Stmt::ForOf(_, _, _, b) => returns(b),
        Stmt::Block(b) => each(b),
        Stmt::Switch(_, cases) => cases.iter_mut().for_each(|c| each(&mut c.1)),
        Stmt::Try(b, c, f) => {
            each(b);
            if let Some(c) = c {
                each(&mut c.1);
            }
            if let Some(f) = f {
                each(f);
            }
        }
        _ => {}
    }
}

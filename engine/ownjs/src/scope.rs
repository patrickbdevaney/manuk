//! The pass between parser and compiler that settles scoping (FL.J1.d.e):
//! - every block-scoped `let`/`const` name is renamed to `name\u{1}N`, unique in the program, so the compiler
//!   can treat a function's bindings as one flat set (the script's own top-level ones keep their names);
//! - redeclarations are early SyntaxErrors;
//! - `this` and `arguments` inside an arrow function become ordinary variables of the enclosing function.
use crate::ast::*;
use crate::hash::{HashMap, HashSet};
use std::rc::Rc;

const MARK: char = '\u{1}';

pub fn is_block_name(n: &str) -> bool {
    n.contains(MARK)
}
/// the name as written
pub fn source_name(n: &str) -> &str {
    n.split(MARK).next().unwrap_or(n)
}
/// how many statements form the directive prologue
pub fn directives(body: &[Stmt]) -> usize {
    body.iter()
        .take_while(|s| matches!(s, Stmt::Expr(Expr::Str(_))))
        .count()
}

/// is `use strict` in the directive prologue of `body`
pub fn is_strict(body: &[Stmt]) -> bool {
    body[..directives(body)]
        .iter()
        .any(|s| matches!(s, Stmt::Expr(Expr::Str(t)) if t.to_lossy() == "use strict"))
}

struct Fun {
    arrow: bool,
    /// `scopes.len()` when the function was entered
    scopes: usize,
    uses_this: bool,
    uses_args: bool,
    uses_nt: bool,
    /// a derived class constructor: `this` is checked, `super()` is allowed
    derived: bool,
    home: Option<&'static str>,
    no_args: bool,
    strict: bool,
    /// `EvalScope::target`
    evars: Option<(String, Rc<HashSet<String>>)>,
    /// hidden variables the `with` lowering needs in this function
    temps: Vec<String>,
}
struct Resolver {
    /// name -> new name (`None`: keeps its name)
    scopes: Vec<HashMap<String, Option<String>>>,
    fns: Vec<Fun>,
    next: u64,
    /// resolving `eval` code: is the call inside a function (so that `new.target` means its caller's)
    eval_in_function: Option<bool>,
    /// enclosing object environments: those of `with` statements and of functions sloppy `eval` can extend
    withs: Vec<With>,
    /// the source mentions `eval`
    may_eval: bool,
    /// resolving `eval` code: names its wrapper function does not declare itself
    outside: HashSet<String>,
    /// the `break` / `continue` targets around the statement being visited, in this function
    jumps: Vec<Target>,
    /// labels of the loop or `switch` about to be visited
    labels: Vec<String>,
}
#[derive(Clone)]
struct With {
    name: String,
    /// names declared in a scope from this index on hide the object's
    depth: usize,
    eval_object: bool,
    shadow: Option<Rc<HashSet<String>>>,
}
struct Target {
    labels: Vec<String>,
    sw: bool,
    /// a labelled statement that is neither a loop nor a `switch`
    block: bool,
}
type R = Result<(), String>;

/// `may_eval`: the source mentions `eval`
pub fn resolve(body: &mut Vec<Stmt>, may_eval: bool) -> R {
    let strict = is_strict(body);
    run(
        resolver(HashMap::default(), 0, None, may_eval, strict),
        body,
    )
}
/// `resolve` for `eval` code: `seen` are the renamed names visible at the call, and new renamings are
/// numbered from `next` so that they cannot collide with the caller's
pub fn resolve_in(
    body: &mut Vec<Stmt>,
    seen: HashMap<String, String>,
    next: u64,
    eval_in_function: bool,
    strict: bool,
    may_eval: bool,
    around: &EvalScope,
    outside: HashSet<String>,
) -> R {
    let mut r = resolver(seen, next, Some(eval_in_function), may_eval, strict);
    r.fns[0].evars = around.target.clone();
    r.withs = around
        .withs
        .iter()
        .map(|w| With {
            name: w.name.clone(),
            depth: 1,
            eval_object: w.eval_object,
            shadow: Some(w.shadow.clone()),
        })
        .collect();
    r.outside = outside;
    run(r, body)
}
fn resolver(
    seen: HashMap<String, String>,
    next: u64,
    eval_in_function: Option<bool>,
    may_eval: bool,
    strict: bool,
) -> Resolver {
    let seen = seen.into_iter().map(|(n, new)| (n, Some(new))).collect();
    Resolver {
        scopes: vec![seen],
        fns: vec![Fun {
            arrow: false,
            scopes: 0,
            uses_this: false,
            uses_args: false,
            uses_nt: false,
            derived: false,
            home: None,
            no_args: false,
            strict,
            evars: None,
            temps: vec![],
        }],
        next,
        eval_in_function,
        withs: vec![],
        jumps: vec![],
        labels: vec![],
        may_eval,
        outside: HashSet::default(),
    }
}
fn run(mut r: Resolver, body: &mut Vec<Stmt>) -> R {
    r.declare(body, &[], false)?;
    for s in body.iter_mut() {
        r.stmt(s)?;
    }
    let temps = std::mem::take(&mut r.fns[0].temps);
    declare_temps(body, temps);
    if r.fns[0].uses_this {
        let at = directives(body);
        body.insert(at, hidden("%this", Expr::This));
    }
    Ok(())
}
fn hidden(name: &str, value: Expr) -> Stmt {
    Stmt::Var(vec![(Binding::Name(name.to_string()), Some(value))])
}
fn declare_temps(body: &mut Vec<Stmt>, temps: Vec<String>) {
    if !temps.is_empty() {
        let v = temps
            .into_iter()
            .map(|n| (Binding::Name(n), None))
            .collect();
        body.insert(directives(body), Stmt::Var(v));
    }
}
fn ident(n: &str) -> Expr {
    Expr::Ident(n.to_string())
}
fn assign(target: Expr, value: Expr) -> Expr {
    Expr::Assign("=", Box::new(target), Box::new(value))
}
fn cond(c: Expr, a: Expr, b: Expr) -> Expr {
    Expr::Cond(Box::new(c), Box::new(a), Box::new(b))
}
fn member(o: &str, n: &str) -> Expr {
    Expr::Member(Box::new(ident(o)), n.to_string())
}
fn call(f: &str, args: Vec<Expr>) -> Expr {
    Expr::Call(Box::new(ident(f)), args)
}
/// names a `var` or a function declaration binds anywhere under `s` (not inside nested functions)
pub(crate) fn var_names(s: &Stmt, out: &mut HashSet<String>) {
    let each = |v: &[Stmt], out: &mut HashSet<String>| v.iter().for_each(|s| var_names(s, out));
    match s {
        Stmt::Var(v) => out.extend(v.iter().flat_map(|d| d.0.names()).cloned()),
        Stmt::FuncDecl(f) => out.extend(f.name.clone()),
        Stmt::If(_, a, b) => {
            var_names(a, out);
            b.iter().for_each(|b| var_names(b, out));
        }
        Stmt::For(i, _, _, b) => {
            i.iter().for_each(|i| var_names(i, out));
            var_names(b, out);
        }
        Stmt::ForIn(v, _, _, b) | Stmt::ForOf(v, _, _, b) => {
            out.extend(v.clone());
            var_names(b, out);
        }
        Stmt::While(_, b) | Stmt::DoWhile(b, _) | Stmt::Label(_, b) | Stmt::With(_, b) => {
            var_names(b, out)
        }
        Stmt::Block(b) => each(b, out),
        Stmt::Switch(_, cases) => cases.iter().for_each(|c| each(&c.1, out)),
        Stmt::Try(b, c, f) => {
            each(b, out);
            c.iter().for_each(|c| each(&c.1, out));
            f.iter().for_each(|f| each(f, out));
        }
        _ => {}
    }
}

impl Resolver {
    /// open the scope of the statements `b`: the `let`/`const` declared directly in them
    fn declare(&mut self, b: &[Stmt], params: &[String], rename: bool) -> R {
        self.declare_in(b.iter(), params, rename)
    }
    fn declare_in<'a>(
        &mut self,
        b: impl Iterator<Item = &'a Stmt> + Clone,
        params: &[String],
        rename: bool,
    ) -> R {
        let mut scope = HashMap::default();
        let mut taken: Option<HashSet<String>> = None;
        for s in b.clone() {
            let Stmt::Lexical(_, v) = s else { continue };
            let taken = taken.get_or_insert_with(|| {
                let mut t: HashSet<String> = params.iter().cloned().collect();
                b.clone().for_each(|s| var_names(s, &mut t));
                t
            });
            for n in v.iter().flat_map(|d| d.0.names()) {
                let new = rename.then(|| {
                    self.next += 1;
                    format!("{}{}{}", n, MARK, self.next)
                });
                if taken.contains(n) || scope.insert(n.clone(), new).is_some() {
                    return Err(format!(
                        "SyntaxError: Identifier '{}' has already been declared",
                        n
                    ));
                }
            }
        }
        self.scopes.push(scope);
        Ok(())
    }
    fn block(&mut self, b: &mut [Stmt]) -> R {
        self.declare(b, &[], true)?;
        for s in b {
            self.stmt(s)?;
        }
        self.scopes.pop();
        Ok(())
    }
    /// the innermost renaming of `n`
    fn rename(&self, n: &mut String) {
        if let Some(Some(new)) = self.scopes.iter().rev().find_map(|s| s.get(n.as_str())) {
            *n = new.clone();
        }
    }
    /// a private name must be declared by an enclosing class
    fn private(&self, n: &str) -> R {
        if self.scopes.iter().any(|s| s.contains_key(n)) {
            return Ok(());
        }
        Err(format!(
            "SyntaxError: Private field '{}' must be declared in an enclosing class",
            n
        ))
    }
    /// inside an arrow: mark the function whose `this` / `arguments` it sees, and return its index
    fn outer(&self) -> usize {
        self.fns.iter().rposition(|f| !f.arrow).unwrap_or(0)
    }
    /// the `with` objects that may provide the name `n`, innermost first
    fn with_objects(&self, n: &str) -> Vec<Expr> {
        if self.withs.is_empty() || n.starts_with('%') {
            return vec![];
        }
        let declared = self.scopes.iter().rposition(|s| s.contains_key(n));
        self.withs
            .iter()
            .rev()
            .filter(|w| declared.map_or(true, |d| d < w.depth))
            .filter(|w| !w.shadow.as_ref().map_or(false, |s| s.contains(n)))
            .map(|w| ident(&w.name))
            .collect()
    }
    /// what `eval` code compiled for a call here sees
    fn eval_scope(&self) -> EvalScope {
        let withs = self
            .withs
            .iter()
            .map(|w| {
                let mut shadow: HashSet<String> = w
                    .shadow
                    .as_ref()
                    .map_or_else(HashSet::default, |s| (**s).clone());
                let inner = self.scopes.iter().skip(w.depth);
                shadow.extend(inner.flat_map(|s| s.keys().cloned()));
                EvalWith {
                    name: w.name.clone(),
                    eval_object: w.eval_object,
                    shadow: Rc::new(shadow),
                }
            })
            .collect();
        EvalScope {
            withs,
            target: self.fns.last().and_then(|f| f.evars.clone()),
        }
    }
    fn temp(&mut self) -> String {
        self.next += 1;
        let t = format!("%wt{}", self.next);
        self.fns.last_mut().expect("function").temps.push(t.clone());
        t
    }
    /// the binding `n` as it resolves with no `with` object around
    fn plain(&mut self, n: &str) -> Result<Expr, String> {
        let withs = std::mem::take(&mut self.withs);
        let mut e = ident(n);
        let r = self.expr(&mut e);
        self.withs = withs;
        r.map(|()| e)
    }
    /// an assignment or declaration target: the names a destructuring one binds are written past any eval
    /// object; its defaults and computed keys read through it as usual
    fn pattern(&mut self, p: &mut Expr) -> R {
        let pattern = matches!(p, Expr::Arr(_) | Expr::Obj(_));
        if !pattern || !self.withs.iter().any(|w| w.eval_object) {
            return self.expr(p);
        }
        self.element(p)
    }
    fn element(&mut self, p: &mut Expr) -> R {
        match p {
            Expr::Ident(_) => {
                let real = self
                    .withs
                    .iter()
                    .filter(|w| !w.eval_object)
                    .cloned()
                    .collect();
                let all = std::mem::replace(&mut self.withs, real);
                let r = self.expr(p);
                self.withs = all;
                r
            }
            Expr::Arr(v) => v.iter_mut().try_for_each(|x| self.element(x)),
            Expr::Obj(v) => v.iter_mut().try_for_each(|x| {
                if let Key::Computed(k) = &mut x.key {
                    self.expr(k)?;
                }
                self.element(&mut x.val)
            }),
            Expr::Spread(x) => self.element(x),
            Expr::Assign("=", t, d) => {
                self.element(t)?;
                self.expr(d)
            }
            _ => self.expr(p),
        }
    }
    fn no_with_pattern(&self, p: &Expr) -> R {
        let mut names = vec![];
        if !matches!(p, Expr::Ident(_)) {
            pattern_names(p, &mut names);
        }
        // (a pattern writes past an eval object; only a real `with` is refused)
        let real = self.withs.iter().any(|w| !w.eval_object);
        match real && names.iter().any(|n| !self.with_objects(n).is_empty()) {
            true => {
                Err("SyntaxError: destructuring into a name inside 'with' is not supported".into())
            }
            false => Ok(()),
        }
    }
    /// Rewrite a use of a name that a `with` object may provide. The object is looked up once, before the
    /// right-hand side or the arguments, and those appear once in the result (so the code stays linear).
    fn with_use(&mut self, e: &mut Expr) -> Result<bool, String> {
        let name = match e {
            Expr::Ident(n) => n,
            Expr::Unary("typeof", a) | Expr::Delete(a) => match &mut **a {
                Expr::Ident(n) => n,
                _ => return Ok(false),
            },
            Expr::Call(a, _) if matches!(&**a, Expr::Ident(n) if n == "eval") => return Ok(false),
            Expr::Call(a, _) | Expr::Assign(_, a, _) | Expr::Update { target: a, .. } => {
                match &mut **a {
                    Expr::Ident(n) => n,
                    _ => return Ok(false),
                }
            }
            _ => return Ok(false),
        };
        let objects = self.with_objects(name);
        if objects.is_empty() {
            return Ok(false);
        }
        let name = name.clone();
        // a function found in an eval object is called like a variable, not like a `with` object's method
        let eval_objects: Vec<Expr> = objects
            .iter()
            .filter(|o| {
                let Expr::Ident(o) = o else { return false };
                self.withs.iter().any(|w| w.eval_object && w.name == *o)
            })
            .cloned()
            .collect();
        let only_eval = eval_objects.len() == objects.len();
        let mut args = vec![Expr::Str(name.as_str().into())];
        args.extend(objects);
        let (b, x) = (self.temp(), self.plain(&name)?);
        let find = assign(ident(&b), call("%withBase", args));
        let prop = || member(&b, &name);
        let read = |x: Expr| cond(ident(&b), prop(), x);
        let write =
            |x: Expr, v: &str| cond(ident(&b), assign(prop(), ident(v)), assign(x, ident(v)));
        *e = match std::mem::replace(e, Expr::Null) {
            Expr::Ident(_) => cond(find, prop(), x),
            Expr::Unary(op, _) => cond(
                find,
                Expr::Unary(op, Box::new(prop())),
                Expr::Unary(op, Box::new(x)),
            ),
            Expr::Delete(_) => cond(
                find,
                Expr::Delete(Box::new(prop())),
                Expr::Delete(Box::new(x)),
            ),
            Expr::Call(_, a) if only_eval => {
                let mut a = a;
                for arg in &mut a {
                    self.expr(arg)?;
                }
                let f = self.temp();
                let get = assign(ident(&f), read(x));
                Expr::Seq(vec![find, get, call(&f, a)])
            }
            Expr::Call(_, mut a) => {
                for arg in &mut a {
                    self.expr(arg)?;
                }
                let f = self.temp();
                let get = assign(ident(&f), read(x));
                let mut this = ident(&b);
                for o in eval_objects {
                    let is = Expr::Bin("===", Box::new(ident(&b)), Box::new(o));
                    this = cond(is, ident("undefined"), this);
                }
                let run = call("%withCall", vec![ident(&f), this, Expr::Arr(a)]);
                Expr::Seq(vec![find, get, run])
            }
            Expr::Assign(op, _, mut rhs) => {
                self.expr(&mut rhs)?;
                let v = self.temp();
                let set = if op == "=" {
                    vec![assign(ident(&v), *rhs)]
                } else {
                    vec![
                        assign(ident(&v), read(x.clone())),
                        Expr::Assign(op, Box::new(ident(&v)), rhs),
                    ]
                };
                let mut seq = vec![find];
                seq.extend(set);
                seq.push(write(x, &v));
                Expr::Seq(seq)
            }
            Expr::Update { prefix, delta, .. } => {
                let (v, out) = (self.temp(), self.temp());
                let get = assign(ident(&v), read(x.clone()));
                let step = Expr::Update {
                    prefix,
                    delta,
                    target: Box::new(ident(&v)),
                };
                let step = assign(ident(&out), step);
                Expr::Seq(vec![find, get, step, write(x, &v), ident(&out)])
            }
            _ => unreachable!("matched above"),
        };
        Ok(true)
    }
    fn expr(&mut self, e: &mut Expr) -> R {
        if !self.withs.is_empty() {
            if self.with_use(e)? {
                return Ok(());
            }
            if let Expr::Assign(_, t, _) = e {
                self.no_with_pattern(t)?;
            }
        }
        match e {
            Expr::Ident(n) => {
                if n == "arguments" && self.fns[self.outer()].no_args {
                    return Err(
                        "SyntaxError: 'arguments' is not allowed in a class field initializer"
                            .into(),
                    );
                }
                let f = self.fns.last().expect("function");
                if f.arrow && n == "arguments" {
                    let o = self.outer();
                    // unless a binding of that name sits between the arrow and its function
                    let from = self.fns[o + 1].scopes;
                    if o > 0
                        && !self.scopes[from..]
                            .iter()
                            .any(|s| s.contains_key("arguments"))
                    {
                        self.fns[o].uses_args = true;
                        *n = "%args".into();
                    }
                }
                self.rename(n);
            }
            Expr::This => {
                let o = self.outer();
                if self.fns[o].derived {
                    let mut this = Expr::Ident("%this".into());
                    self.expr(&mut this)?;
                    *e = Expr::CheckedThis(Box::new(this));
                } else if self.fns.last().expect("function").arrow {
                    self.fns[o].uses_this = true;
                    *e = Expr::Ident("%this".into());
                }
            }
            Expr::Func(f) => self.func(f)?,
            Expr::Class(_) => {
                let Expr::Class(class) = std::mem::replace(e, Expr::Null) else {
                    unreachable!()
                };
                *e = crate::classes::lower(*class);
                self.expr(e)?;
            }
            Expr::SuperMember(key) => {
                let home = self.fns[self.outer()]
                    .home
                    .ok_or("SyntaxError: 'super' keyword unexpected here")?;
                let key = std::mem::replace(&mut **key, Expr::Null);
                *e = Expr::SuperRef(
                    Box::new(Expr::Ident(home.into())),
                    Box::new(Expr::This),
                    Box::new(key),
                );
                self.expr(e)?;
            }
            Expr::SuperCall(args) => {
                let o = self.outer();
                if !self.fns[o].derived {
                    return Err("SyntaxError: 'super' keyword unexpected here".into());
                }
                let args = std::mem::take(args);
                *e = Expr::SuperConstruct(Box::new(SuperCtor {
                    class: Expr::Ident("%ctor".into()),
                    new_target: Expr::NewTarget,
                    args,
                    this: "%this".into(),
                    fields: Some(Expr::Ident("%fields".into())),
                }));
                self.expr(e)?;
            }
            Expr::SuperConstruct(s) => {
                self.expr(&mut s.class)?;
                self.expr(&mut s.new_target)?;
                for x in &mut s.args {
                    self.expr(x)?;
                }
                self.rename(&mut s.this);
                if let Some(f) = &mut s.fields {
                    self.expr(f)?;
                }
            }
            Expr::PrivMember(o, name) => {
                self.private(name)?;
                let name = Expr::Ident(std::mem::take(name));
                let o = std::mem::replace(&mut **o, Expr::Null);
                *e = Expr::PrivGet(Box::new(o), Box::new(name));
                self.expr(e)?;
            }
            Expr::PrivIn(name, o) => {
                self.private(name)?;
                let name = Expr::Ident(std::mem::take(name));
                let o = std::mem::replace(&mut **o, Expr::Null);
                *e = Expr::Call(Box::new(Expr::Ident("%privHas".into())), vec![o, name]);
                self.expr(e)?;
            }
            Expr::PrivGet(a, b) => {
                self.expr(a)?;
                self.expr(b)?;
            }
            Expr::SuperRef(a, b, c) => {
                self.expr(a)?;
                self.expr(b)?;
                self.expr(c)?;
            }
            Expr::CheckedThis(_) | Expr::Uninit => {}
            Expr::NewTarget => {
                let o = self.outer();
                // `eval` code sits in a wrapper function of its own (index 1), which has its caller's
                let code = self.eval_in_function.filter(|_| o == 1);
                if o == 0 || code == Some(false) {
                    return Err("SyntaxError: new.target expression is not allowed here".into());
                }
                if code.is_some() {
                    *e = Expr::Ident("%newtarget".into());
                    return Ok(());
                }
                if self.fns.last().expect("function").arrow {
                    self.fns[o].uses_nt = true;
                    *e = Expr::Ident("%newtarget".into());
                }
            }
            Expr::Arr(v) | Expr::Seq(v) => {
                for x in v {
                    self.expr(x)?;
                }
            }
            Expr::Obj(v) => {
                for p in v {
                    // only a pattern may have `a = 1`, and the parser turned those into ordinary elements
                    if p.kind == 4 {
                        return Err("SyntaxError: Invalid shorthand property initializer".into());
                    }
                    if let Key::Computed(k) = &mut p.key {
                        self.expr(k)?;
                    }
                    self.expr(&mut p.val)?;
                }
            }
            Expr::Spread(a) | Expr::Member(a, _) | Expr::Unary(_, a) | Expr::Delete(a) => {
                self.expr(a)?
            }
            Expr::Index(a, b) | Expr::Bin(_, a, b) | Expr::Logic(_, a, b) => {
                self.expr(a)?;
                self.expr(b)?;
            }
            Expr::Assign(_, a, b) => {
                self.pattern(a)?;
                self.expr(b)?;
            }
            Expr::Call(c, _) if matches!(&**c, Expr::Ident(n) if n == "eval") => {
                let Expr::Call(callee, args) = std::mem::replace(e, Expr::Null) else {
                    unreachable!()
                };
                let mut visible = HashMap::default();
                for (n, new) in self.scopes.iter().flatten() {
                    match new {
                        Some(new) => visible.insert(n.clone(), new.clone()),
                        None => visible.remove(n),
                    };
                }
                *e = Expr::DirectEval(Box::new(DirectEval {
                    callee: *callee,
                    args,
                    this: Expr::This,
                    visible: Rc::new(visible),
                    scope: Rc::default(),
                }));
                self.expr(e)?;
            }
            Expr::DirectEval(d) => {
                self.expr(&mut d.callee)?;
                for x in &mut d.args {
                    self.expr(x)?;
                }
                // the code may read `new.target`: keep it in a variable (the code's own wrapper has one already)
                let o = self.outer();
                if o > 0 && !(o == 1 && self.eval_in_function.is_some()) {
                    self.fns[o].uses_nt = true;
                }
                self.expr(&mut d.this)?;
                d.scope = Rc::new(self.eval_scope());
            }
            Expr::Call(c, args) | Expr::New(c, args) => {
                self.expr(c)?;
                for x in args {
                    self.expr(x)?;
                }
            }
            Expr::Cond(a, b, c) => {
                self.expr(a)?;
                self.expr(b)?;
                self.expr(c)?;
            }
            Expr::Update { target, .. } => self.expr(target)?,
            Expr::Yield(a, _) => {
                if let Some(a) = a {
                    self.expr(a)?;
                }
            }
            Expr::Await(a) => self.expr(a)?,
            Expr::Num(_)
            | Expr::Str(_)
            | Expr::Bool(_)
            | Expr::Null
            | Expr::Hole
            | Expr::TrailingComma
            | Expr::TemplateObj(..) => {}
        }
        Ok(())
    }
    fn opt(&mut self, e: &mut Option<Expr>) -> R {
        e.as_mut().map_or(Ok(()), |e| self.expr(e))
    }
    /// `with (o) body` becomes a block that holds `ToObject(o)` in a constant of its own
    fn with_stmt(&mut self, s: &mut Stmt) -> R {
        let Stmt::With(o, body) = std::mem::replace(s, Stmt::Empty) else {
            return Ok(());
        };
        self.next += 1;
        let name = format!("%with{}", self.next);
        let init = call("%withObj", vec![*o]);
        let mut decl = Stmt::Lexical(true, vec![(Binding::Name(name), Some(init))]);
        self.declare(std::slice::from_ref(&decl), &[], true)?;
        self.stmt(&mut decl)?;
        let Stmt::Lexical(_, v) = &decl else {
            unreachable!()
        };
        let name = v[0].0.names()[0].clone();
        self.withs.push(With {
            name,
            depth: self.scopes.len(),
            eval_object: false,
            shadow: None,
        });
        let mut body = *body;
        let r = self.stmt(&mut body);
        self.withs.pop();
        self.scopes.pop();
        *s = Stmt::Block(vec![decl, body]);
        r
    }
    /// inside `with`, `var x = v` and a `for (x in/of ...)` head assign through the object
    fn with_decl(&mut self, s: &mut Stmt) -> R {
        match s {
            Stmt::Var(v) => {
                let mut through = false;
                for (n, e) in v.iter() {
                    match n {
                        Binding::Name(n) => {
                            through |= e.is_some() && !self.with_objects(n).is_empty()
                        }
                        Binding::Pattern(p) => self.no_with_pattern(p)?,
                    }
                }
                if through {
                    let mut out = vec![];
                    for (n, e) in std::mem::take(v) {
                        match (n, e) {
                            (Binding::Name(n), Some(e)) => {
                                out.push(Stmt::Var(vec![(Binding::Name(n.clone()), None)]));
                                out.push(Stmt::Expr(assign(ident(&n), e)));
                            }
                            d => out.push(Stmt::Var(vec![d])),
                        }
                    }
                    *s = Stmt::Block(out);
                }
            }
            Stmt::ForIn(v, t, _, b) | Stmt::ForOf(v, t, _, b) => {
                self.no_with_pattern(t)?;
                let Expr::Ident(n) = t else {
                    return Ok(());
                };
                if self.with_objects(n).is_empty() {
                    return Ok(());
                }
                self.next += 1;
                let temp = format!("%wk{}", self.next);
                let n = std::mem::replace(n, temp.clone());
                let mut body = vec![];
                if v.is_some() {
                    body.push(Stmt::Var(vec![(Binding::Name(n.clone()), None)]));
                }
                body.push(Stmt::Expr(assign(ident(&n), ident(&temp))));
                body.push(std::mem::replace(&mut **b, Stmt::Empty));
                **b = Stmt::Block(body);
                *v = Some(temp);
            }
            _ => {}
        }
        Ok(())
    }
    fn stmt(&mut self, s: &mut Stmt) -> R {
        if matches!(s, Stmt::With(..)) {
            return self.with_stmt(s);
        }
        if !self.withs.is_empty() {
            self.with_decl(s)?;
        }
        self.check_jump(s)?;
        if matches!(s, Stmt::Label(..)) {
            return self.labelled(s);
        }
        let looping = matches!(
            s,
            Stmt::While(..)
                | Stmt::DoWhile(..)
                | Stmt::For(..)
                | Stmt::ForIn(..)
                | Stmt::ForOf(..)
                | Stmt::Switch(..)
        );
        if looping {
            let labels = std::mem::take(&mut self.labels);
            let sw = matches!(s, Stmt::Switch(..));
            self.jumps.push(Target {
                labels,
                sw,
                block: false,
            });
        }
        let r = self.stmt_inner(s);
        if looping {
            self.jumps.pop();
        }
        r
    }
    /// The early errors of `break` and `continue`. They are checked here, not by the compiler, because a
    /// function is only compiled when it is first called.
    fn check_jump(&self, s: &Stmt) -> R {
        let named = |l: &str| {
            self.jumps
                .iter()
                .rev()
                .find(|t| t.labels.iter().any(|x| x == l))
        };
        let (ok, what) = match s {
            Stmt::Break(None) => (self.jumps.iter().any(|t| !t.block), "break"),
            Stmt::Break(Some(l)) => (named(l).is_some(), "break"),
            Stmt::Continue(None) => (self.jumps.iter().any(|t| !t.sw && !t.block), "continue"),
            Stmt::Continue(Some(l)) => (named(l).map_or(false, |t| !t.sw && !t.block), "continue"),
            _ => return Ok(()),
        };
        match ok {
            true => Ok(()),
            false => Err(format!("SyntaxError: illegal {} statement", what)),
        }
    }
    fn labelled(&mut self, mut s: &mut Stmt) -> R {
        let mut labels: Vec<String> = vec![];
        while let Stmt::Label(name, inner) = s {
            if labels.contains(name) || self.jumps.iter().any(|t| t.labels.contains(name)) {
                return Err(format!(
                    "SyntaxError: label '{}' has already been declared",
                    name
                ));
            }
            labels.push(name.clone());
            s = inner;
        }
        if matches!(
            s,
            Stmt::While(..)
                | Stmt::DoWhile(..)
                | Stmt::For(..)
                | Stmt::ForIn(..)
                | Stmt::ForOf(..)
                | Stmt::Switch(..)
        ) {
            self.labels = labels;
            return self.stmt(s);
        }
        self.jumps.push(Target {
            labels,
            sw: false,
            block: true,
        });
        let r = self.stmt(s);
        self.jumps.pop();
        r
    }
    fn stmt_inner(&mut self, s: &mut Stmt) -> R {
        match s {
            Stmt::Var(v) | Stmt::Lexical(_, v) => {
                for (n, e) in v {
                    match n {
                        Binding::Name(n) => self.rename(n),
                        Binding::Pattern(p) => self.pattern(p)?,
                    }
                    self.opt(e)?;
                }
            }
            Stmt::Expr(e) | Stmt::Throw(e) => self.expr(e)?,
            Stmt::Return(e) => self.opt(e)?,
            Stmt::If(c, a, b) => {
                self.expr(c)?;
                self.stmt(a)?;
                if let Some(b) = b {
                    self.stmt(b)?;
                }
            }
            Stmt::For(i, c, u, b) => {
                self.declare_in(i.iter().map(|i| &**i), &[], true)?;
                if let Some(i) = i {
                    self.stmt(i)?;
                }
                self.opt(c)?;
                self.opt(u)?;
                self.stmt(b)?;
                self.scopes.pop();
            }
            Stmt::While(c, b) | Stmt::DoWhile(b, c) => {
                self.expr(c)?;
                self.stmt(b)?;
            }
            Stmt::ForIn(_, t, o, b) | Stmt::ForOf(_, t, o, b) => {
                self.pattern(t)?;
                self.expr(o)?;
                self.stmt(b)?;
            }
            Stmt::Block(b) => self.block(b)?,
            Stmt::FuncDecl(f) => self.func(f)?,
            Stmt::Try(b, c, f) => {
                self.block(b)?;
                if let Some((p, cb)) = c {
                    let scope = p.iter().map(|p| (p.clone(), None)).collect();
                    self.scopes.push(scope);
                    self.block(cb)?;
                    self.scopes.pop();
                }
                if let Some(f) = f {
                    self.block(f)?;
                }
            }
            Stmt::Switch(d, cases) => {
                self.expr(d)?;
                self.declare_in(cases.iter().flat_map(|c| c.1.iter()), &[], true)?;
                for (t, b) in cases {
                    self.opt(t)?;
                    for s in b {
                        self.stmt(s)?;
                    }
                }
                self.scopes.pop();
            }
            Stmt::Break(_) | Stmt::Continue(_) | Stmt::Empty | Stmt::With(..) => {}
            Stmt::Label(..) => unreachable!("handled by `labelled`"),
        }
        Ok(())
    }
    fn func(&mut self, f: &mut Rc<FuncDef>) -> R {
        let outer = std::mem::take(&mut self.jumps);
        let r = self.func_body(f);
        self.jumps = outer;
        r
    }
    fn func_body(&mut self, f: &mut Rc<FuncDef>) -> R {
        let f = Rc::make_mut(f);
        let params: Vec<String> = f.params.iter().chain(&f.rest).cloned().collect();
        let mut vars: HashSet<String> = params.iter().cloned().collect();
        f.body.iter().for_each(|s| var_names(s, &mut vars));
        let parent = self.fns.last().expect("function");
        let strict = parent.strict || is_strict(&f.body);
        // `eval` code's wrapper: its `var`s may be the caller's, and it has no eval object of its own
        let wrapper = self.fns.len() == 1 && self.eval_in_function.is_some();
        let mut evars = None;
        if wrapper {
            evars = parent.evars.clone();
            vars.retain(|n| !self.outside.contains(n));
        } else if self.may_eval && !strict && crate::compiler::mentions_eval(&f.body) {
            let mut declared = vars.clone();
            declared.extend(
                f.body
                    .iter()
                    .filter_map(|s| match s {
                        Stmt::Lexical(_, v) => Some(v),
                        _ => None,
                    })
                    .flatten()
                    .flat_map(|d| d.0.names())
                    .cloned(),
            );
            if !f.arrow {
                declared.insert("arguments".into());
            }
            self.next += 1;
            evars = Some((format!("%ev{}", self.next), Rc::new(declared)));
        }
        let object = evars.as_ref().filter(|_| !wrapper).map(|e| e.0.clone());
        if let Some(name) = &object {
            // names declared by this function or inside it are found first
            self.withs.push(With {
                name: name.clone(),
                depth: self.scopes.len(),
                eval_object: true,
                shadow: None,
            });
        }
        self.fns.push(Fun {
            arrow: f.arrow,
            scopes: self.scopes.len(),
            uses_this: false,
            uses_args: false,
            uses_nt: false,
            derived: f.kind == FnKind::Derived,
            home: f.home,
            no_args: f.no_args,
            strict,
            evars,
            temps: vec![],
        });
        self.scopes
            .push(vars.into_iter().map(|n| (n, None)).collect());
        // parameter defaults do not see the body's `let`/`const`
        let at = directives(&f.body);
        let end = at + f.defaults;
        for s in &mut f.body[at..end] {
            self.stmt(s)?;
        }
        self.declare(&f.body, &params, true)?;
        for (i, s) in f.body.iter_mut().enumerate() {
            if i < at || i >= end {
                self.stmt(s)?;
            }
        }
        self.scopes.truncate(self.scopes.len() - 2);
        let me = self.fns.pop().expect("function");
        if object.is_some() {
            self.withs.pop();
        }
        declare_temps(&mut f.body, me.temps);
        if me.uses_args {
            let args = Expr::Ident("arguments".into());
            f.body.insert(at, hidden("%args", args));
        }
        if me.uses_this {
            f.body.insert(at, hidden("%this", Expr::This));
        }
        if me.uses_nt {
            f.body.insert(at, hidden("%newtarget", Expr::NewTarget));
        }
        if let Some(name) = object {
            f.body
                .insert(at, hidden(&name, call("%evalObject", vec![])));
        }
        Ok(())
    }
}

//! The pass between parser and compiler that settles scoping (FL.J1.d.e):
//! - every block-scoped `let`/`const` name is renamed to `name\u{1}N`, unique in the program, so the compiler
//!   can treat a function's bindings as one flat set (the script's own top-level ones keep their names);
//! - redeclarations are early SyntaxErrors;
//! - `this` and `arguments` inside an arrow function become ordinary variables of the enclosing function.
use crate::ast::*;
use std::collections::{HashMap, HashSet};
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
}
struct Resolver {
    /// name -> new name (`None`: keeps its name)
    scopes: Vec<HashMap<String, Option<String>>>,
    fns: Vec<Fun>,
    next: u32,
}
type R = Result<(), String>;

pub fn resolve(body: &mut Vec<Stmt>) -> R {
    let mut r = Resolver {
        scopes: vec![],
        fns: vec![Fun {
            arrow: false,
            scopes: 0,
            uses_this: false,
            uses_args: false,
            uses_nt: false,
            derived: false,
            home: None,
            no_args: false,
        }],
        next: 0,
    };
    r.declare(body, &[], false)?;
    for s in body.iter_mut() {
        r.stmt(s)?;
    }
    if r.fns[0].uses_this {
        let at = directives(body);
        body.insert(at, hidden("%this", Expr::This));
    }
    Ok(())
}
fn hidden(name: &str, value: Expr) -> Stmt {
    Stmt::Var(vec![(Binding::Name(name.to_string()), Some(value))])
}
/// names a `var` or a function declaration binds anywhere under `s` (not inside nested functions)
fn var_names(s: &Stmt, out: &mut HashSet<String>) {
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
        Stmt::While(_, b) | Stmt::DoWhile(b, _) | Stmt::Label(_, b) => var_names(b, out),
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
        let mut scope = HashMap::new();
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
    fn expr(&mut self, e: &mut Expr) -> R {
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
                if o == 0 {
                    return Err("SyntaxError: new.target expression is not allowed here".into());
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
                    if let Key::Computed(k) = &mut p.key {
                        self.expr(k)?;
                    }
                    self.expr(&mut p.val)?;
                }
            }
            Expr::Spread(a) | Expr::Member(a, _) | Expr::Unary(_, a) | Expr::Delete(a) => {
                self.expr(a)?
            }
            Expr::Index(a, b)
            | Expr::Bin(_, a, b)
            | Expr::Logic(_, a, b)
            | Expr::Assign(_, a, b) => {
                self.expr(a)?;
                self.expr(b)?;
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
    fn stmt(&mut self, s: &mut Stmt) -> R {
        match s {
            Stmt::Var(v) | Stmt::Lexical(_, v) => {
                for (n, e) in v {
                    match n {
                        Binding::Name(n) => self.rename(n),
                        Binding::Pattern(p) => self.expr(p)?,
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
                self.expr(t)?;
                self.expr(o)?;
                self.stmt(b)?;
            }
            Stmt::Label(_, s) => self.stmt(s)?,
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
            Stmt::Break(_) | Stmt::Continue(_) | Stmt::Empty => {}
        }
        Ok(())
    }
    fn func(&mut self, f: &mut Rc<FuncDef>) -> R {
        let f = Rc::make_mut(f);
        let params: Vec<String> = f.params.iter().chain(&f.rest).cloned().collect();
        let mut vars: HashSet<String> = params.iter().cloned().collect();
        f.body.iter().for_each(|s| var_names(s, &mut vars));
        self.fns.push(Fun {
            arrow: f.arrow,
            scopes: self.scopes.len(),
            uses_this: false,
            uses_args: false,
            uses_nt: false,
            derived: f.kind == FnKind::Derived,
            home: f.home,
            no_args: f.no_args,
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
        Ok(())
    }
}

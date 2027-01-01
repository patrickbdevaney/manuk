//! `eval` (FL.J1.1.c). A direct call compiles its code as a function nested at the call site, through the same
//! scope snapshot a lazily compiled function uses; an indirect call does so at the global scope. The completion
//! value comes from an AST rewrite that stores every expression statement in a hidden local.
use crate::ast::*;
use crate::compiler::{compile_eval, EvalSite};
use crate::hash::HashSet;
use crate::value::{Value, UNDEF};
use crate::vm::Vm;
use std::rc::Rc;

type R<T> = Result<T, String>;
/// `eval` code ready to run, and the globals each run declares first
pub(crate) struct Compiled {
    fid: u32,
    funcs: Vec<String>,
    vars: Vec<String>,
}
const COMPLETION: &str = "%cv";
/// `eval` inside `eval`: far below what overflows a thread's native stack
const MAX_NESTING: u32 = 64;

fn set(value: Expr) -> Stmt {
    let target = Box::new(Expr::Ident(COMPLETION.into()));
    Stmt::Expr(Expr::Assign("=", target, Box::new(value)))
}
fn is_loop(s: &Stmt) -> bool {
    matches!(
        s,
        Stmt::While(..)
            | Stmt::DoWhile(..)
            | Stmt::For(..)
            | Stmt::ForIn(..)
            | Stmt::ForOf(..)
            | Stmt::Switch(..)
    )
}
/// the names `var_names` finds that an eval object cannot take: bound by a pattern, or by a function that is
/// not a statement of the code itself
fn local_only(s: &Stmt, top: bool, out: &mut HashSet<String>) {
    let mut each = |v: &[Stmt]| v.iter().for_each(|s| local_only(s, false, out));
    match s {
        Stmt::Var(v) => out.extend(
            v.iter()
                .filter(|d| !matches!(d.0, Binding::Name(_)))
                .flat_map(|d| d.0.names())
                .cloned(),
        ),
        Stmt::FuncDecl(f) if !top => out.extend(f.name.clone()),
        Stmt::If(_, a, b) => {
            local_only(a, false, out);
            b.iter().for_each(|b| local_only(b, false, out));
        }
        Stmt::For(i, _, _, b) => {
            i.iter().for_each(|i| local_only(i, false, out));
            local_only(b, false, out);
        }
        Stmt::ForIn(_, _, _, b)
        | Stmt::ForOf(_, _, _, b)
        | Stmt::While(_, b)
        | Stmt::DoWhile(b, _)
        | Stmt::Label(_, b)
        | Stmt::With(_, b) => local_only(b, false, out),
        Stmt::Block(b) => each(b),
        Stmt::Switch(_, cases) => cases.iter().for_each(|c| each(&c.1)),
        Stmt::Try(b, c, f) => {
            each(b);
            c.iter().for_each(|c| each(&c.1));
            f.iter().for_each(|f| each(f));
        }
        _ => {}
    }
}
/// statements whose completion is `undefined`, not empty, when nothing inside them produced a value
fn resets(s: &Stmt) -> bool {
    match s {
        Stmt::Label(_, s) => resets(s),
        s => is_loop(s) || matches!(s, Stmt::If(..) | Stmt::Try(..) | Stmt::With(..)),
    }
}
fn complete_all(b: &mut [Stmt]) {
    b.iter_mut().for_each(complete);
}
fn complete(s: &mut Stmt) {
    let reset = resets(s);
    inner(s);
    if reset {
        let s2 = std::mem::replace(s, Stmt::Empty);
        *s = Stmt::Block(vec![set(Expr::Ident("undefined".into())), s2]);
    }
}
/// rewrite the parts of `s`. A label and its loop stay together, so that `continue label` still finds it.
fn inner(s: &mut Stmt) {
    match s {
        Stmt::Expr(e) => {
            let e = std::mem::replace(e, Expr::Null);
            *s = set(e);
        }
        Stmt::If(_, a, b) => {
            complete(a);
            if let Some(b) = b {
                complete(b);
            }
        }
        Stmt::Label(_, b) => inner(b),
        Stmt::For(_, _, _, b)
        | Stmt::While(_, b)
        | Stmt::DoWhile(b, _)
        | Stmt::ForIn(_, _, _, b)
        | Stmt::ForOf(_, _, _, b)
        | Stmt::With(_, b) => complete(b),
        Stmt::Block(b) => complete_all(b),
        Stmt::Switch(_, cases) => cases.iter_mut().for_each(|c| complete_all(&mut c.1)),
        // a `finally` block that completes normally does not change the value
        Stmt::Try(b, c, _) => {
            complete_all(b);
            if let Some((_, cb)) = c {
                complete_all(cb);
                cb.insert(0, set(Expr::Ident("undefined".into())));
            }
        }
        _ => {}
    }
}
fn has_return(s: &Stmt) -> bool {
    let any = |b: &[Stmt]| b.iter().any(has_return);
    match s {
        Stmt::Return(_) => true,
        Stmt::If(_, a, b) => has_return(a) || b.as_ref().map_or(false, |b| has_return(b)),
        Stmt::For(_, _, _, b)
        | Stmt::While(_, b)
        | Stmt::DoWhile(b, _)
        | Stmt::ForIn(_, _, _, b)
        | Stmt::ForOf(_, _, _, b)
        | Stmt::With(_, b)
        | Stmt::Label(_, b) => has_return(b),
        Stmt::Block(b) => any(b),
        Stmt::Switch(_, cases) => cases.iter().any(|c| any(&c.1)),
        Stmt::Try(b, c, f) => {
            any(b)
                || c.as_ref().map_or(false, |c| any(&c.1))
                || f.as_ref().map_or(false, |f| any(f))
        }
        _ => false,
    }
}

impl Vm {
    pub(crate) fn add_eval_site(&mut self, site: EvalSite) -> R<u16> {
        let n = u16::try_from(self.eval_sites.len())
            .map_err(|_| "RangeError: program too large: too many eval sites")?;
        self.eval_sites.push(Rc::new(site));
        Ok(n)
    }
    /// `eval(src)` at `site` (`None`: indirect, in which case `at` is the global scope)
    pub(crate) fn run_eval(
        &mut self,
        site: Option<u16>,
        at: &EvalSite,
        src: Value,
        env: Value,
        this: Value,
    ) -> R<Value> {
        if !src.is_str() {
            return Ok(src);
        }
        let key = (site, self.to_string(src));
        let code = match self.eval_cache.get(&key) {
            Some(code) => code.clone(),
            None => {
                let (funcs, ics) = (self.funcs.len(), self.ics.len());
                let code = Rc::new(self.compile_source(at, &key.1)?);
                if self.ics.len() > 65535 {
                    self.ics.truncate(ics);
                    return Err(
                        "RangeError: program too large: more than 65535 property sites".into(),
                    );
                }
                // code with functions in it is compiled again: each evaluation makes new function objects
                if self.funcs.len() == funcs + 1 {
                    self.eval_cache.insert(key, code.clone());
                }
                code
            }
        };
        if self.eval_depth >= MAX_NESTING {
            return Err("RangeError: Maximum call stack size exceeded".into());
        }
        self.declare_globals(&code.funcs, &code.vars, true)?;
        let f = self.func_object(code.fid);
        let f = self.mk_closure(f, env);
        self.eval_depth += 1;
        let r = self.call_value(f, this, &[]);
        self.eval_depth -= 1;
        r
    }
    fn compile_source(&mut self, at: &EvalSite, src: &str) -> R<Compiled> {
        let syntax = |e: String| match e.starts_with("SyntaxError") {
            true => e,
            false => format!("SyntaxError: {}", e),
        };
        let mut body = crate::parser::parse_unresolved(src, at.strict).map_err(syntax)?;
        if body.iter().any(has_return) {
            return Err("SyntaxError: Illegal return statement".into());
        }
        let strict = at.strict || crate::scope::is_strict(&body);
        let prologue = crate::scope::directives(&body);
        let mut names = HashSet::default();
        body.iter()
            .for_each(|s| crate::scope::var_names(s, &mut names));
        if let Some(n) = names
            .iter()
            .filter(|n| at.visible.contains_key(*n) || (at.global && self.is_lex_global(n)))
            .min()
            .filter(|_| !strict)
        {
            return Err(format!(
                "SyntaxError: Identifier '{}' has already been declared",
                n
            ));
        }
        // sloppy code adds its `var`s to the caller's scope. A function cannot grow one here, so a name it
        // does not already have stays local to the `eval` code (FL.J1.1.c.a)
        // A function's own names are assigned where they are; others become properties of its eval object,
        // which the code around the call reads like the object of a `with`. Names declared by a pattern or
        // by a function in a block stay local to the `eval` code
        let mut own: Vec<String> = vec![];
        let external: HashSet<String> = match (strict, at.global, &at.scope.target) {
            (true, _, _) => HashSet::default(),
            (false, true, _) => names,
            (false, false, Some((_, declared))) => {
                let mut local = HashSet::default();
                body.iter().for_each(|s| local_only(s, true, &mut local));
                own.extend(
                    names
                        .iter()
                        .filter(|n| !declared.contains(*n) && !local.contains(*n))
                        .cloned(),
                );
                own.sort();
                names
                    .into_iter()
                    .filter(|n| match declared.contains(n) {
                        // (a name that is only a `let` of the body is not there for a parameter's `eval`)
                        true => at.outer.iter().any(|f| f.binds(n)),
                        false => !local.contains(n),
                    })
                    .collect()
            }
            (false, false, None) => HashSet::default(),
        };
        let (mut funcs, mut vars) = (vec![], vec![]);
        if at.global && !external.is_empty() {
            funcs.extend(body.iter().filter_map(|s| match s {
                Stmt::FuncDecl(f) => f.name.clone(),
                _ => None,
            }));
            vars.extend(external.iter().filter(|n| !funcs.contains(n)).cloned());
            vars.sort();
        }
        // the value of code with no expression statement after the directives is the last directive
        let first = match body[..prologue].last() {
            Some(Stmt::Expr(e)) => Some(e.clone()),
            _ => None,
        };
        body[prologue..].iter_mut().for_each(complete);
        let head = Stmt::Var(vec![(Binding::Name(COMPLETION.into()), first)]);
        // the object's properties exist, and its functions are made, before the code runs
        let mut start = vec![head];
        if let Some((object, _)) = at.scope.target.as_ref().filter(|_| !own.is_empty()) {
            let mut args = vec![Expr::Ident(object.clone())];
            args.extend(own.iter().map(|n| Expr::Str(n.as_str().into())));
            let declare = Expr::Call(Box::new(Expr::Ident("%evalDeclare".into())), args);
            start.push(Stmt::Expr(declare));
            body.retain(|s| {
                let Stmt::FuncDecl(f) = s else { return true };
                let Some(n) = f.name.as_ref().filter(|n| own.contains(n)) else {
                    return true;
                };
                let target = Box::new(Expr::Ident(n.clone()));
                let value = Box::new(Expr::Func(f.clone()));
                start.push(Stmt::Expr(Expr::Assign("=", target, value)));
                false
            });
        }
        body.splice(prologue..prologue, start);
        body.push(Stmt::Return(Some(Expr::Ident(COMPLETION.into()))));
        let def = FuncDef {
            name: Some("eval".into()),
            params: vec![],
            rest: None,
            body,
            arrow: false,
            length: 0,
            defaults: 0,
            kind: FnKind::Plain,
            home: None,
            no_args: false,
            is_gen: false,
            is_async: false,
        };
        let mut ast = vec![Stmt::Expr(Expr::Func(Rc::new(def)))];
        self.eval_seq += 1;
        let seen = (*at.visible).clone();
        let next = self.eval_seq << 32;
        crate::scope::resolve_in(
            &mut ast,
            seen,
            next,
            !at.global,
            strict,
            src.contains("eval"),
            &at.scope,
            external.clone(),
        )
        .map_err(syntax)?;
        let def = match ast.pop() {
            Some(Stmt::Expr(Expr::Func(def))) => def,
            _ => return Err("internal: eval wrapper".into()),
        };
        let (f, code) = compile_eval(self, at, &def, external)?;
        Ok(Compiled {
            fid: self.add_func(f, code),
            funcs,
            vars,
        })
    }
}
/// the global `eval`, reached by any call that is not a direct one
pub(crate) fn n_eval(vm: &mut Vm, _this: Value, b: usize, c: usize) -> R<Value> {
    let src = if c == 0 { UNDEF } else { vm.regs[b] };
    let at = EvalSite {
        global: true,
        ..EvalSite::default()
    };
    let global = vm.global;
    vm.run_eval(None, &at, src, UNDEF, global)
}

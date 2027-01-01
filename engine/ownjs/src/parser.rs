use crate::ast::*;
use crate::jsstr::JsString;
use crate::lexer::{lex, Tok, Token};
use std::rc::Rc;
pub struct Parser {
    t: Vec<Token>,
    p: usize,
    no_in: bool,
    /// for each `(` token, the index of its `)` (arrow-function lookahead)
    close: Vec<u32>,
    /// names for hidden loop variables
    hidden: u32,
    /// `super.x` / `super[x]` seen so far: an object method that uses one needs a home object
    supers: u32,
    /// inside a generator / async function: `yield` / `await` are operators
    in_gen: bool,
    in_async: bool,
    /// `yield`s and `await`s parsed so far: parameter lists may not add to it
    suspends: u32,
    /// strict code: a class, or inside a `"use strict"` prologue
    strict: bool,
}
type R<T> = Result<T, String>;
pub fn parse(src: &str) -> R<Vec<Stmt>> {
    let mut v = parse_unresolved(src, false)?;
    crate::scope::resolve(&mut v, src.contains("eval"))?;
    Ok(v)
}
/// the statements before `scope::resolve`; `strict`: the code is inside strict code (a direct `eval`)
pub fn parse_unresolved(src: &str, strict: bool) -> R<Vec<Stmt>> {
    let mut p = Parser::new(lex(src)?, 0);
    p.strict = strict || p.prologue_strict(0);
    let mut v = vec![];
    while p.peek() != &Tok::Eof {
        v.push(p.stmt()?);
    }
    if p.strict && has_legacy(&p.t) {
        return Err(legacy_error());
    }
    Ok(v)
}
fn legacy_error() -> String {
    "SyntaxError: Octal literals and escape sequences are not allowed in strict mode".into()
}
/// a legacy octal literal or escape anywhere in `t`, template substitutions included
fn has_legacy(t: &[Token]) -> bool {
    t.iter().any(|x| {
        x.legacy || matches!(&x.t, Tok::Template(t) if t.subs.iter().any(|s| has_legacy(s)))
    })
}
/// names that are reserved in strict code only
fn strict_reserved(s: &str) -> bool {
    matches!(
        s,
        "implements"
            | "interface"
            | "let"
            | "package"
            | "private"
            | "protected"
            | "public"
            | "static"
            | "yield"
    )
}
fn eval_or_args_error() -> String {
    "SyntaxError: Unexpected eval or arguments in strict mode".into()
}
fn bad_target() -> String {
    "SyntaxError: Invalid destructuring assignment target".into()
}
/// Turn an array or object literal into a destructuring pattern, or report why it is not one. `binding`: a
/// declaration or parameter, where the targets must be names.
fn to_pattern(e: Expr, binding: bool) -> R<Expr> {
    match e {
        Expr::Arr(v) => {
            let n = v.len();
            let v = v.into_iter().enumerate().map(|(i, x)| match x {
                Expr::Hole => Ok(Expr::Hole),
                Expr::Spread(t) if i + 1 == n && !matches!(*t, Expr::Assign(..)) => {
                    Ok(Expr::Spread(Box::new(target(*t, binding)?)))
                }
                Expr::Spread(_) | Expr::TrailingComma => {
                    Err("SyntaxError: Rest element must be last element".into())
                }
                x => element(x, binding),
            });
            Ok(Expr::Arr(v.collect::<R<_>>()?))
        }
        Expr::Obj(v) => {
            let n = v.len();
            let v = v.into_iter().enumerate().map(|(i, p)| {
                let Prop { key, val, kind } = p;
                let (val, kind) = match kind {
                    0 | 4 => (element(val, binding)?, 0),
                    3 if i + 1 == n && !matches!(val, Expr::Arr(_) | Expr::Obj(_)) => {
                        (target(val, binding)?, 3)
                    }
                    3 | 5 => return Err("SyntaxError: Rest element must be last element".into()),
                    _ => return Err(bad_target()),
                };
                Ok(Prop { key, val, kind })
            });
            Ok(Expr::Obj(v.collect::<R<_>>()?))
        }
        _ => Err(bad_target()),
    }
}
/// a pattern element: a target with an optional default
fn element(e: Expr, binding: bool) -> R<Expr> {
    match e {
        Expr::Assign("=", t, mut d) => {
            let t = target(*t, binding)?;
            if let Expr::Ident(n) = &t {
                name_fn(&mut d, n);
            }
            Ok(Expr::Assign("=", Box::new(t), d))
        }
        e => target(e, binding),
    }
}
fn target(e: Expr, binding: bool) -> R<Expr> {
    match e {
        Expr::Ident(_) => Ok(e),
        Expr::Arr(_) | Expr::Obj(_) => to_pattern(e, binding),
        e if !binding && is_ref(&e) => Ok(e),
        _ => Err(bad_target()),
    }
}
/// An object literal whose methods use `super` runs in an arrow that names the object for them.
fn object_literal(v: Vec<Prop>) -> Expr {
    let homed = v
        .iter()
        .any(|p| matches!(&p.val, Expr::Func(f) if f.home == Some("%objhome")));
    if !homed {
        return Expr::Obj(v);
    }
    let name = || "%objhome".to_string();
    let body = vec![
        Stmt::Lexical(true, vec![(Binding::Name(name()), Some(Expr::Obj(v)))]),
        Stmt::Return(Some(Expr::Ident(name()))),
    ];
    let mut f = Parser::func_def(None, vec![], None, vec![], 0, body, true);
    Rc::make_mut(&mut f).home = None;
    Expr::Call(Box::new(Expr::Func(f)), vec![])
}
/// an expression that names a place which can be assigned (other than a plain name)
fn is_ref(e: &Expr) -> bool {
    matches!(
        e,
        Expr::Member(..) | Expr::Index(..) | Expr::PrivMember(..) | Expr::SuperMember(..)
    )
}
/// an anonymous function takes the name of the binding or property it initializes
fn name_fn(e: &mut Expr, name: &str) {
    match e {
        Expr::Func(f) if f.name.is_none() => Rc::make_mut(f).name = Some(name.to_string()),
        Expr::Class(c) if c.name.is_none() => c.name = Some(name.to_string()),
        _ => {}
    }
}
fn unique_params(params: &[String], rest: &Option<String>) -> R<()> {
    let mut seen = std::collections::HashSet::new();
    match params.iter().chain(rest).find(|n| !seen.insert(n.as_str())) {
        Some(_) => Err("SyntaxError: Duplicate parameter name not allowed in this context".into()),
        None => Ok(()),
    }
}
impl Parser {
    fn new(t: Vec<Token>, hidden: u32) -> Parser {
        let mut close = vec![u32::MAX; t.len()];
        let mut open = vec![];
        for (i, x) in t.iter().enumerate() {
            match x.t {
                Tok::P("(") => open.push(i),
                Tok::P(")") => {
                    if let Some(o) = open.pop() {
                        close[o] = i as u32;
                    }
                }
                _ => {}
            }
        }
        Parser {
            t,
            p: 0,
            no_in: false,
            close,
            hidden,
            supers: 0,
            in_gen: false,
            in_async: false,
            suspends: 0,
            strict: false,
        }
    }
    fn peek(&self) -> &Tok {
        &self.t[self.p].t
    }
    fn next(&mut self) -> Tok {
        let t = self.t[self.p].t.clone();
        if self.p < self.t.len() - 1 {
            self.p += 1;
        }
        t
    }
    fn is_p(&self, s: &str) -> bool {
        matches!(self.peek(), Tok::P(x) if *x == s)
    }
    fn is_kw(&self, s: &str) -> bool {
        matches!(self.peek(), Tok::Kw(x) if *x == s)
    }
    fn eat_p(&mut self, s: &str) -> bool {
        if self.is_p(s) {
            self.p += 1;
            true
        } else {
            false
        }
    }
    fn eat_kw(&mut self, s: &str) -> bool {
        if self.is_kw(s) {
            self.p += 1;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, s: &str) -> R<()> {
        if self.eat_p(s) {
            Ok(())
        } else {
            Err(format!("expected '{}' but found {:?}", s, self.peek()))
        }
    }
    /// `yield` / `await` are not names inside a generator / async function
    fn reserved_here(&self, s: &str) -> R<()> {
        if (self.in_gen && s == "yield")
            || (self.strict && strict_reserved(s))
            || (self.in_async && s == "await")
        {
            return Err(format!(
                "SyntaxError: '{}' is not a valid identifier here",
                s
            ));
        }
        Ok(())
    }
    fn ident(&mut self) -> R<String> {
        match self.next() {
            Tok::Ident(s) => {
                self.reserved_here(&s)?;
                Ok(s)
            }
            t => Err(format!("expected identifier, found {:?}", t)),
        }
    }
    /// is there a `use strict` directive in the prologue that starts at token `at`
    fn prologue_strict(&self, mut at: usize) -> bool {
        while let Tok::Str(s) = &self.t[at].t {
            let next = &self.t[at + 1];
            // the string must be the whole statement
            let ends = match &next.t {
                Tok::P(";" | "}") | Tok::Eof => true,
                Tok::P("{" | "!" | "~" | "++" | "--") => next.nl,
                Tok::P(_) | Tok::Kw("in" | "instanceof") => false,
                _ => next.nl,
            };
            if !ends {
                return false;
            }
            if !self.t[at].esc && s.to_lossy() == "use strict" {
                return true;
            }
            at += 1 + usize::from(next.t == Tok::P(";"));
        }
        false
    }
    /// strict code cannot bind or assign `eval` or `arguments`
    fn strict_target(&self, e: &Expr) -> R<()> {
        if !self.strict {
            return Ok(());
        }
        let mut names = vec![];
        pattern_names(e, &mut names);
        match names.iter().any(|n| *n == "eval" || *n == "arguments") {
            true => Err(eval_or_args_error()),
            false => Ok(()),
        }
    }
    fn strict_name(&self, n: &str) -> R<()> {
        match self.strict && (n == "eval" || n == "arguments") {
            true => Err(eval_or_args_error()),
            false => Ok(()),
        }
    }
    /// a name or a destructuring pattern being declared
    fn binding(&mut self) -> R<Binding> {
        if self.is_p("[") || self.is_p("{") {
            let e = self.primary()?;
            let e = to_pattern(e, true)?;
            self.strict_target(&e)?;
            Ok(Binding::Pattern(Box::new(e)))
        } else {
            let n = self.ident()?;
            self.strict_name(&n)?;
            Ok(Binding::Name(n))
        }
    }
    fn fresh(&mut self, what: &str) -> String {
        self.hidden += 1;
        format!("%{}{}", what, self.hidden)
    }
    fn semi(&mut self) -> R<()> {
        if self.eat_p(";") || self.is_p("}") || self.peek() == &Tok::Eof || self.t[self.p].nl {
            Ok(())
        } else {
            Err(format!("expected ';' found {:?}", self.peek()))
        }
    }
    /// the optional label of `break` / `continue` (same line only) and the statement end
    fn jump_label(&mut self) -> R<Option<String>> {
        let label = match self.peek() {
            Tok::Ident(_) if !self.t[self.p].nl => Some(self.ident()?),
            _ => None,
        };
        self.semi()?;
        Ok(label)
    }
    fn block(&mut self) -> R<Vec<Stmt>> {
        self.expect("{")?;
        let mut v = vec![];
        while !self.is_p("}") {
            if self.peek() == &Tok::Eof {
                return Err("unterminated block".into());
            }
            v.push(self.stmt()?);
        }
        self.p += 1;
        Ok(v)
    }
    /// a function after `function`
    fn func(&mut self, need_name: bool, is_async: bool) -> R<Rc<FuncDef>> {
        let is_gen = self.eat_p("*");
        let name = match self.peek() {
            Tok::Ident(_) if need_name => Some(self.ident()?),
            Tok::Ident(_) => {
                // the name of a function expression follows its own rules, not the enclosing ones
                let saved = (self.in_gen, self.in_async);
                (self.in_gen, self.in_async) = (is_gen, is_async);
                let n = self.ident();
                (self.in_gen, self.in_async) = saved;
                Some(n?)
            }
            _ if need_name => return Err("function name expected".into()),
            _ => None,
        };
        self.func_rest(name, is_gen, is_async)
    }
    /// parameter list and body, from the `(`
    fn func_rest(&mut self, name: Option<String>, is_gen: bool, is_async: bool) -> R<Rc<FuncDef>> {
        let saved = (self.in_gen, self.in_async);
        (self.in_gen, self.in_async) = (is_gen, is_async);
        let out = (|p: &mut Parser| {
            let before = p.suspends;
            let (params, rest, inits, length) = p.params()?;
            if p.suspends != before {
                return Err("SyntaxError: yield/await is not allowed in formal parameters".into());
            }
            let body = p.func_body()?;
            p.param_errors(&params, &rest, &inits, &body, is_async)?;
            if let Some(n) = &name {
                let strict = p.strict || crate::scope::is_strict(&body);
                if strict && (n == "eval" || n == "arguments" || strict_reserved(n)) {
                    return Err(eval_or_args_error());
                }
            }
            let mut f = Self::func_def(name, params, rest, inits, length, body, false);
            let d = Rc::make_mut(&mut f);
            (d.is_gen, d.is_async) = (is_gen, is_async);
            Ok(f)
        })(self);
        (self.in_gen, self.in_async) = saved;
        out
    }
    /// the early errors that depend on the body or the kind of function; `unique`: duplicates are never allowed
    fn param_errors(
        &self,
        params: &[String],
        rest: &Option<String>,
        inits: &[Stmt],
        body: &[Stmt],
        unique: bool,
    ) -> R<()> {
        let simple = rest.is_none() && inits.is_empty();
        let use_strict = body[..crate::scope::directives(body)]
            .iter()
            .any(|s| matches!(s, Stmt::Expr(Expr::Str(t)) if t.to_lossy() == "use strict"));
        if use_strict && !simple {
            return Err(
                "SyntaxError: Illegal 'use strict' directive in function with non-simple parameter list"
                    .into(),
            );
        }
        if unique || use_strict || self.strict || !simple {
            unique_params(params, rest)?;
        }
        if (use_strict || self.strict)
            && params
                .iter()
                .chain(rest)
                .any(|n| n == "eval" || n == "arguments" || strict_reserved(n))
        {
            return Err(eval_or_args_error());
        }
        Ok(())
    }
    /// The parameter names (a pattern gets a hidden one), the rest name, the statements that apply defaults and
    /// destructure (in parameter order) and the `length`.
    #[allow(clippy::type_complexity)]
    fn params(&mut self) -> R<(Vec<String>, Option<String>, Vec<Stmt>, usize)> {
        self.expect("(")?;
        let mut params: Vec<String> = vec![];
        let mut rest = None;
        let mut inits = vec![];
        let mut length = None;
        let mut bound: Vec<String> = vec![];
        let mut destructures = false;
        while !self.is_p(")") {
            let is_rest = self.eat_p("...");
            let b = self.binding()?;
            bound.extend(b.names().into_iter().cloned());
            let (n, pattern) = match b {
                Binding::Name(n) => (n, None),
                p => {
                    destructures = true;
                    (self.fresh("param"), Some(p))
                }
            };
            if !is_rest && self.eat_p("=") {
                length.get_or_insert(params.len());
                let saved = std::mem::replace(&mut self.no_in, false);
                let e = self.assign();
                self.no_in = saved;
                let mut e = e?;
                if pattern.is_none() {
                    name_fn(&mut e, &n);
                }
                // `if (p === void 0) p = <default>`
                let undef = Expr::Unary("void", Box::new(Expr::Num(0.0)));
                let id = Box::new(Expr::Ident(n.clone()));
                inits.push(Stmt::If(
                    Expr::Bin("===", id.clone(), Box::new(undef)),
                    Box::new(Stmt::Expr(Expr::Assign("=", id, Box::new(e)))),
                    None,
                ));
            }
            if let Some(p) = pattern {
                inits.push(Stmt::Var(vec![(p, Some(Expr::Ident(n.clone())))]));
            }
            if is_rest {
                rest = Some(n);
                if !self.is_p(")") {
                    return Err("SyntaxError: Rest parameter must be last formal parameter".into());
                }
                break;
            }
            params.push(n);
            if !self.eat_p(",") {
                break;
            }
        }
        self.expect(")")?;
        if destructures {
            let mut seen = std::collections::HashSet::new();
            if let Some(n) = bound.iter().find(|n| !seen.insert(n.as_str())) {
                return Err(format!(
                    "SyntaxError: Identifier '{}' has already been declared",
                    n
                ));
            }
        }
        let length = length.unwrap_or(params.len());
        Ok((params, rest, inits, length))
    }
    fn func_body(&mut self) -> R<Vec<Stmt>> {
        let saved = std::mem::replace(&mut self.no_in, false);
        let (outer, start) = (self.strict, self.p);
        self.strict = outer || (self.is_p("{") && self.prologue_strict(self.p + 1));
        let mut body = self.block();
        if body.is_ok() && self.strict && has_legacy(&self.t[start..self.p]) {
            body = Err(legacy_error());
        }
        self.strict = outer;
        self.no_in = saved;
        body
    }
    fn func_def(
        name: Option<String>,
        params: Vec<String>,
        rest: Option<String>,
        inits: Vec<Stmt>,
        length: usize,
        mut body: Vec<Stmt>,
        arrow: bool,
    ) -> Rc<FuncDef> {
        // the parameter initializers go after the directive prologue
        let at = crate::scope::directives(&body);
        let n = inits.len();
        body.splice(at..at, inits);
        Rc::new(FuncDef {
            name,
            params,
            rest,
            body,
            arrow,
            length,
            defaults: n,
            kind: FnKind::Plain,
            home: None,
            no_args: false,
            is_gen: false,
            is_async: false,
        })
    }
    /// does an arrow function start at token `at`
    fn arrow_at(&self, at: usize) -> bool {
        let arrow = |i: usize| {
            self.t
                .get(i)
                .map_or(false, |x| x.t == Tok::P("=>") && !x.nl)
        };
        match self.t.get(at).map(|x| &x.t) {
            Some(Tok::Ident(_)) => arrow(at + 1),
            Some(Tok::P("(")) => {
                let c = self.close[at];
                c != u32::MAX && arrow(c as usize + 1)
            }
            _ => false,
        }
    }
    /// does an arrow function start here
    fn at_arrow(&self) -> bool {
        self.arrow_at(self.p)
    }
    /// `async x => ...` / `async (x) => ...`
    fn at_async_arrow(&self) -> bool {
        self.is_word("async")
            && self.t.get(self.p + 1).map_or(false, |x| !x.nl)
            && self.arrow_at(self.p + 1)
    }
    /// is the token here `async function`
    fn at_async_function(&self) -> bool {
        self.is_word("async")
            && self
                .t
                .get(self.p + 1)
                .map_or(false, |x| x.t == Tok::Kw("function") && !x.nl)
    }
    fn arrow(&mut self, is_async: bool) -> R<Expr> {
        let saved = (self.in_gen, self.in_async);
        (self.in_gen, self.in_async) = (false, is_async);
        let out = (|p: &mut Parser| {
            let before = p.suspends;
            let (params, rest, inits, length) = if p.is_p("(") {
                p.params()?
            } else {
                (vec![p.ident()?], None, vec![], 1)
            };
            if p.suspends != before {
                return Err("SyntaxError: await is not allowed in arrow parameters".into());
            }
            p.expect("=>")?;
            let body = if p.is_p("{") {
                p.func_body()?
            } else {
                vec![Stmt::Return(Some(p.assign()?))]
            };
            p.param_errors(&params, &rest, &inits, &body, true)?;
            let mut f = Self::func_def(None, params, rest, inits, length, body, true);
            Rc::make_mut(&mut f).is_async = is_async;
            Ok(Expr::Func(f))
        })(self);
        (self.in_gen, self.in_async) = saved;
        out
    }
    /// after `yield`
    fn yield_expr(&mut self) -> R<Expr> {
        self.suspends += 1;
        let bare = |p: &Parser| {
            matches!(
                p.peek(),
                Tok::Eof | Tok::P(")" | "]" | "}" | "," | ";" | ":" | "?")
            ) || p.is_kw("in")
        };
        if self.is_p("?") || (self.t[self.p].nl && self.is_p("*")) {
            return Err("SyntaxError: unexpected token after 'yield'".into());
        }
        if self.t[self.p].nl || bare(self) {
            return Ok(Expr::Yield(None, false));
        }
        let delegate = self.eat_p("*");
        Ok(Expr::Yield(Some(Box::new(self.assign()?)), delegate))
    }
    fn var_decl(&mut self) -> R<Stmt> {
        let mut v = vec![];
        loop {
            let n = self.binding()?;
            let init = if self.eat_p("=") {
                let mut e = self.assign()?;
                if let Binding::Name(n) = &n {
                    name_fn(&mut e, n);
                }
                Some(e)
            } else if let Binding::Pattern(_) = n {
                return Err("SyntaxError: Missing initializer in destructuring declaration".into());
            } else {
                None
            };
            v.push((n, init));
            if !self.eat_p(",") {
                break;
            }
        }
        Ok(Stmt::Var(v))
    }
    fn stmt(&mut self) -> R<Stmt> {
        match self.peek().clone() {
            Tok::P("{") => Ok(Stmt::Block(self.block()?)),
            Tok::P(";") => {
                self.p += 1;
                Ok(Stmt::Empty)
            }
            Tok::Kw(k @ ("var" | "let" | "const")) => {
                self.p += 1;
                let mut s = self.var_decl()?;
                if let (true, Stmt::Var(v)) = (k != "var", &mut s) {
                    if k == "const" && v.iter().any(|d| d.1.is_none()) {
                        return Err("SyntaxError: Missing initializer in const declaration".into());
                    }
                    s = Stmt::Lexical(k == "const", std::mem::take(v));
                }
                self.semi()?;
                Ok(s)
            }
            Tok::Kw("function") => {
                self.p += 1;
                Ok(Stmt::FuncDecl(self.func(true, false)?))
            }
            Tok::Ident(_) if self.at_async_function() => {
                self.p += 2;
                Ok(Stmt::FuncDecl(self.func(true, true)?))
            }
            Tok::Kw("class") => {
                self.p += 1;
                let name = self.ident()?;
                let class = self.class_rest(Some(name.clone()), Some(name.clone()))?;
                Ok(Stmt::Lexical(
                    false,
                    vec![(Binding::Name(name), Some(class))],
                ))
            }
            Tok::Kw("return") => {
                self.p += 1;
                if self.is_p(";") || self.is_p("}") || self.t[self.p].nl || self.peek() == &Tok::Eof
                {
                    self.eat_p(";");
                    return Ok(Stmt::Return(None));
                }
                let e = self.expr()?;
                self.semi()?;
                Ok(Stmt::Return(Some(e)))
            }
            Tok::Kw("throw") => {
                self.p += 1;
                let e = self.expr()?;
                self.semi()?;
                Ok(Stmt::Throw(e))
            }
            Tok::Kw("try") => {
                self.p += 1;
                let block = self.block()?;
                let catch = if self.eat_kw("catch") {
                    let mut pattern = None;
                    let param = if self.eat_p("(") {
                        let n = match self.binding()? {
                            Binding::Name(n) => n,
                            p => {
                                let n = self.fresh("catch");
                                pattern = Some((p, Some(Expr::Ident(n.clone()))));
                                n
                            }
                        };
                        self.expect(")")?;
                        Some(n)
                    } else {
                        None
                    };
                    let mut body = self.block()?;
                    if let Some(p) = pattern {
                        // the names the pattern binds share the handler block's scope
                        body.insert(0, Stmt::Lexical(false, vec![p]));
                    }
                    Some((param, body))
                } else {
                    None
                };
                let fin = if self.eat_kw("finally") {
                    Some(self.block()?)
                } else {
                    None
                };
                if catch.is_none() && fin.is_none() {
                    return Err("Missing catch or finally after try".into());
                }
                Ok(Stmt::Try(block, catch, fin))
            }
            Tok::Kw("break") => {
                self.p += 1;
                let label = self.jump_label()?;
                Ok(Stmt::Break(label))
            }
            Tok::Kw("continue") => {
                self.p += 1;
                let label = self.jump_label()?;
                Ok(Stmt::Continue(label))
            }
            Tok::Kw("with") => {
                if self.strict {
                    return Err(
                        "SyntaxError: Strict mode code may not include a with statement".into(),
                    );
                }
                self.p += 1;
                self.expect("(")?;
                let o = self.expr()?;
                self.expect(")")?;
                let body = self.body_stmt()?;
                let mut inner = &body;
                while let Stmt::Label(_, s) = inner {
                    inner = s;
                }
                if matches!(inner, Stmt::FuncDecl(_)) {
                    return Err(
                        "SyntaxError: a function cannot be the body of a with statement".into(),
                    );
                }
                Ok(Stmt::With(Box::new(o), Box::new(body)))
            }
            Tok::Kw("debugger") => {
                self.p += 1;
                self.semi()?;
                Ok(Stmt::Empty)
            }
            Tok::Ident(name) if self.t[self.p + 1].t == Tok::P(":") => {
                self.reserved_here(&name)?;
                self.p += 2;
                Ok(Stmt::Label(name, Box::new(self.body_stmt()?)))
            }
            Tok::Kw("if") => {
                self.p += 1;
                self.expect("(")?;
                let c = self.expr()?;
                self.expect(")")?;
                let a = Box::new(self.body_stmt()?);
                let b = if self.eat_kw("else") {
                    Some(Box::new(self.body_stmt()?))
                } else {
                    None
                };
                Ok(Stmt::If(c, a, b))
            }
            Tok::Kw("while") => {
                self.p += 1;
                self.expect("(")?;
                let c = self.expr()?;
                self.expect(")")?;
                Ok(Stmt::While(c, Box::new(self.body_stmt()?)))
            }
            Tok::Kw("do") => {
                self.p += 1;
                let b = Box::new(self.body_stmt()?);
                if !self.eat_kw("while") {
                    return Err("expected while".into());
                }
                self.expect("(")?;
                let c = self.expr()?;
                self.expect(")")?;
                self.eat_p(";");
                Ok(Stmt::DoWhile(b, c))
            }
            Tok::Kw("for") => {
                self.p += 1;
                let awaits = self.in_async && self.is_word("await");
                if awaits {
                    self.p += 1;
                }
                let s = self.for_rest()?;
                match (awaits, s) {
                    (false, s) => Ok(s),
                    (true, Stmt::ForOf(v, t, o, b)) => {
                        self.suspends += 1;
                        let o = Expr::Unary("forawait", Box::new(o));
                        Ok(Stmt::ForOf(v, t, o, b))
                    }
                    (true, _) => Err("SyntaxError: 'for await' needs an 'of' loop".into()),
                }
            }
            Tok::Kw("switch") => {
                self.p += 1;
                self.expect("(")?;
                let d = self.expr()?;
                self.expect(")")?;
                self.expect("{")?;
                let mut cases = vec![];
                while !self.is_p("}") {
                    let test = if self.eat_kw("case") {
                        Some(self.expr()?)
                    } else if self.eat_kw("default") {
                        None
                    } else {
                        return Err(format!("expected case, found {:?}", self.peek()));
                    };
                    self.expect(":")?;
                    let mut body = vec![];
                    while !self.is_p("}") && !self.is_kw("case") && !self.is_kw("default") {
                        if self.peek() == &Tok::Eof {
                            return Err("unterminated switch".into());
                        }
                        body.push(self.stmt()?);
                    }
                    cases.push((test, body));
                }
                self.p += 1;
                Ok(Stmt::Switch(d, cases))
            }
            _ => {
                let escaped = self.t[self.p].esc;
                let mut e = self.expr()?;
                self.semi()?;
                if escaped && matches!(&e, Expr::Str(s) if s.to_lossy() == "use strict") {
                    e = Expr::Seq(vec![e.clone(), e]);
                }
                Ok(Stmt::Expr(e))
            }
        }
    }
    /// a `for` statement, from the `(`
    fn for_rest(&mut self) -> R<Stmt> {
        self.expect("(")?;
        // for (var|let|const k in o / of iterable)
        if let Tok::Kw(k @ ("var" | "let" | "const")) = self.peek().clone() {
            let of =
                matches!(&self.t.get(self.p + 2).map(|x| &x.t), Some(Tok::Ident(w)) if w == "of");
            let is_in = self
                .t
                .get(self.p + 2)
                .map_or(false, |x| x.t == Tok::Kw("in"));
            if matches!(self.t[self.p + 1].t, Tok::Ident(_)) && (of || is_in) {
                self.p += 1;
                let n = self.ident()?;
                self.strict_name(&n)?;
                self.p += 1;
                return self.for_each(k, Binding::Name(n), of);
            }
            if matches!(self.t[self.p + 1].t, Tok::P("[" | "{")) {
                let start = self.p;
                self.p += 1;
                let b = self.binding()?;
                let of = matches!(self.peek(), Tok::Ident(w) if w == "of");
                if of || self.is_kw("in") {
                    self.p += 1;
                    return self.for_each(k, b, of);
                }
                // `for (;;)` with a destructuring declaration
                self.p = start;
            }
        }
        let saved = std::mem::replace(&mut self.no_in, true);
        let init = if self.is_p(";") {
            Ok(None)
        } else if self.eat_kw("var") {
            self.var_decl().map(|d| Some(Box::new(d)))
        } else if self.is_kw("let") || self.is_kw("const") {
            let konst = self.next() == Tok::Kw("const");
            self.var_decl().map(|d| match d {
                Stmt::Var(v) => Some(Box::new(Stmt::Lexical(konst, v))),
                d => Some(Box::new(d)),
            })
        } else {
            self.expr().map(|e| Some(Box::new(Stmt::Expr(e))))
        };
        self.no_in = saved;
        let init = init?;
        if matches!(self.peek(), Tok::Ident(w) if w == "of") {
            return match init.map(|b| *b) {
                Some(Stmt::Expr(t)) if matches!(t, Expr::Ident(_)) || is_ref(&t) => {
                    self.strict_target(&t)?;
                    self.for_of(None, t)
                }
                Some(Stmt::Expr(t @ (Expr::Arr(_) | Expr::Obj(_)))) => {
                    let t = to_pattern(t, false)?;
                    self.strict_target(&t)?;
                    self.for_of(None, t)
                }
                _ => Err("SyntaxError: invalid for-of target".into()),
            };
        }
        if self.is_kw("in") {
            if let Some(Stmt::Expr(t @ (Expr::Arr(_) | Expr::Obj(_)))) = init.as_deref() {
                let t = to_pattern(t.clone(), false)?;
                self.strict_target(&t)?;
                self.p += 1;
                let o = self.expr()?;
                self.expect(")")?;
                let b = Box::new(self.body_stmt()?);
                return Ok(Stmt::ForIn(None, t, o, b));
            }
            if let Some(Stmt::Expr(t)) = init.as_deref() {
                if (matches!(t, Expr::Ident(_)) || is_ref(&t)) {
                    self.strict_target(t)?;
                    self.p += 1;
                    let o = self.expr()?;
                    self.expect(")")?;
                    let b = Box::new(self.body_stmt()?);
                    if let Some(bx) = init {
                        if let Stmt::Expr(t) = *bx {
                            return Ok(Stmt::ForIn(None, t, o, b));
                        }
                    }
                    unreachable!()
                }
            }
            return Err("invalid for-in target".into());
        }
        self.expect(";")?;
        let cond = if self.is_p(";") {
            None
        } else {
            Some(self.expr()?)
        };
        self.expect(";")?;
        let upd = if self.is_p(")") {
            None
        } else {
            Some(self.expr()?)
        };
        self.expect(")")?;
        Ok(Stmt::For(init, cond, upd, Box::new(self.body_stmt()?)))
    }
    /// the statement governed by `if`, a loop or a label: not a `let`/`const` declaration
    fn body_stmt(&mut self) -> R<Stmt> {
        // `let` and a line break (not before `[`) is the identifier `let`, ended by automatic semicolon insertion
        if self.is_kw("let") && self.t[self.p + 1].nl && self.t[self.p + 1].t != Tok::P("[") {
            self.p += 1;
            return Ok(Stmt::Expr(Expr::Ident("let".into())));
        }
        if self.strict && self.is_kw("function") {
            return Err("SyntaxError: In strict mode code, functions cannot be statements".into());
        }
        let generator = self.is_kw("function") && self.t[self.p + 1].t == Tok::P("*");
        if self.is_kw("let")
            || self.is_kw("const")
            || self.is_kw("class")
            || generator
            || self.at_async_function()
        {
            return Err("SyntaxError: lexical declaration in a single-statement context".into());
        }
        self.stmt()
    }
    /// after `for (kind name in|of`. A lexical head becomes a hidden `var` loop variable and a body block that
    /// declares `name` from it, which gives every iteration its own binding.
    fn for_each(&mut self, kind: &str, name: Binding, of: bool) -> R<Stmt> {
        let lexical = kind != "var";
        let var = match &name {
            Binding::Name(n) if !lexical => n.clone(),
            _ => self.fresh("loop"),
        };
        let saved = std::mem::replace(&mut self.no_in, false);
        let o = if of { self.assign() } else { self.expr() };
        self.no_in = saved;
        let o = o?;
        self.expect(")")?;
        let mut b = self.body_stmt()?;
        if lexical || matches!(name, Binding::Pattern(_)) {
            let decl = vec![(name, Some(Expr::Ident(var.clone())))];
            let decl = if lexical {
                Stmt::Lexical(kind == "const", decl)
            } else {
                Stmt::Var(decl)
            };
            b = Stmt::Block(vec![decl, b]);
        }
        let (v, t, b) = (Some(var.clone()), Expr::Ident(var), Box::new(b));
        Ok(if of {
            Stmt::ForOf(v, t, o, b)
        } else {
            Stmt::ForIn(v, t, o, b)
        })
    }
    /// the rest of a `for-of` statement, from the `of`
    fn for_of(&mut self, var: Option<String>, target: Expr) -> R<Stmt> {
        self.p += 1;
        let saved = std::mem::replace(&mut self.no_in, false);
        let o = self.assign();
        self.no_in = saved;
        let o = o?;
        self.expect(")")?;
        Ok(Stmt::ForOf(var, target, o, Box::new(self.body_stmt()?)))
    }
    /// an argument or array element, possibly spread
    fn item(&mut self) -> R<Expr> {
        if self.eat_p("...") {
            return Ok(Expr::Spread(Box::new(self.assign()?)));
        }
        self.assign()
    }
    /// Expression including the comma operator
    fn expr(&mut self) -> R<Expr> {
        let first = self.assign()?;
        if !self.is_p(",") {
            return Ok(first);
        }
        let mut v = vec![first];
        while self.eat_p(",") {
            v.push(self.assign()?);
        }
        Ok(Expr::Seq(v))
    }
    fn assign(&mut self) -> R<Expr> {
        if self.in_gen && self.is_word("yield") {
            self.p += 1;
            return self.yield_expr();
        }
        if self.at_async_arrow() {
            self.p += 1;
            return self.arrow(true);
        }
        if self.at_arrow() {
            return self.arrow(false);
        }
        let parenthesized = self.is_p("(");
        let mut l = self.cond()?;
        if let Tok::P(op) = self.peek().clone() {
            if matches!(
                op,
                "=" | "+="
                    | "-="
                    | "*="
                    | "/="
                    | "%="
                    | "&="
                    | "|="
                    | "^="
                    | "<<="
                    | ">>="
                    | ">>>="
            ) {
                if op == "=" && !parenthesized && matches!(l, Expr::Arr(_) | Expr::Obj(_)) {
                    l = to_pattern(l, false)?;
                } else if !(matches!(l, Expr::Ident(_)) || is_ref(&l)) {
                    return Err("invalid assignment target".into());
                }
                self.strict_target(&l)?;
                self.p += 1;
                let r = self.assign()?;
                return Ok(Expr::Assign(op, Box::new(l), Box::new(r)));
            }
        }
        Ok(l)
    }
    fn cond(&mut self) -> R<Expr> {
        let c = self.bin(0)?;
        if self.eat_p("?") {
            let a = self.assign()?;
            self.expect(":")?;
            let b = self.assign()?;
            return Ok(Expr::Cond(Box::new(c), Box::new(a), Box::new(b)));
        }
        Ok(c)
    }
    fn prec(op: &str) -> Option<u8> {
        Some(match op {
            "||" => 1,
            "&&" => 2,
            "|" => 3,
            "^" => 4,
            "&" => 5,
            "==" | "!=" | "===" | "!==" => 6,
            "<" | ">" | "<=" | ">=" | "instanceof" | "in" => 7,
            "<<" | ">>" | ">>>" => 8,
            "+" | "-" => 9,
            "*" | "/" | "%" => 10,
            _ => return None,
        })
    }
    fn bin(&mut self, min: u8) -> R<Expr> {
        let mut l = self.unary()?;
        loop {
            let op = match self.peek() {
                Tok::P(o) => *o,
                Tok::Kw("instanceof") => "instanceof",
                Tok::Kw("in") if !self.no_in => "in",
                _ => break,
            };
            let pr = match Self::prec(op) {
                Some(p) if p > min => p,
                _ => break,
            };
            self.p += 1;
            let r = self.bin(pr)?;
            l = match op {
                "&&" => Expr::Logic(true, Box::new(l), Box::new(r)),
                "||" => Expr::Logic(false, Box::new(l), Box::new(r)),
                _ => Expr::Bin(op, Box::new(l), Box::new(r)),
            };
        }
        Ok(l)
    }
    fn unary(&mut self) -> R<Expr> {
        if self.in_async && self.is_word("await") {
            self.p += 1;
            self.suspends += 1;
            if matches!(
                self.peek(),
                Tok::Eof | Tok::P(")" | "]" | "}" | "," | ";" | ":")
            ) {
                return Err("SyntaxError: 'await' without a value".into());
            }
            return Ok(Expr::Await(Box::new(self.unary()?)));
        }
        match self.peek().clone() {
            Tok::P(op @ ("!" | "-" | "+" | "~")) => {
                self.p += 1;
                Ok(Expr::Unary(op, Box::new(self.unary()?)))
            }
            Tok::Kw("delete") => {
                self.p += 1;
                let e = self.unary()?;
                if matches!(e, Expr::PrivMember(..)) {
                    return Err("SyntaxError: Private fields can not be deleted".into());
                }
                if self.strict && matches!(e, Expr::Ident(_)) {
                    return Err(
                        "SyntaxError: Delete of an unqualified identifier in strict mode".into(),
                    );
                }
                Ok(Expr::Delete(Box::new(e)))
            }
            Tok::Kw("void") => {
                self.p += 1;
                Ok(Expr::Unary("void", Box::new(self.unary()?)))
            }
            Tok::Kw("typeof") => {
                self.p += 1;
                Ok(Expr::Unary("typeof", Box::new(self.unary()?)))
            }
            Tok::P(op @ ("++" | "--")) => {
                self.p += 1;
                let t = self.unary()?;
                if !(matches!(t, Expr::Ident(_)) || is_ref(&t)) {
                    return Err("invalid update target".into());
                }
                self.strict_target(&t)?;
                Ok(Expr::Update {
                    prefix: true,
                    delta: if op == "++" { 1 } else { -1 },
                    target: Box::new(t),
                })
            }
            _ => self.postfix(),
        }
    }
    fn postfix(&mut self) -> R<Expr> {
        let e = self.call()?;
        if let Tok::P(op @ ("++" | "--")) = self.peek().clone() {
            if !self.t[self.p].nl {
                if !(matches!(e, Expr::Ident(_)) || is_ref(&e)) {
                    return Err("invalid update target".into());
                }
                self.strict_target(&e)?;
                self.p += 1;
                return Ok(Expr::Update {
                    prefix: false,
                    delta: if op == "++" { 1 } else { -1 },
                    target: Box::new(e),
                });
            }
        }
        Ok(e)
    }
    fn call(&mut self) -> R<Expr> {
        let mut e = self.primary()?;
        loop {
            if self.eat_p(".") {
                e = self.member(e)?;
            } else if self.eat_p("[") {
                let i = self.expr()?;
                self.expect("]")?;
                e = Expr::Index(Box::new(e), Box::new(i));
            } else if self.eat_p("(") {
                let mut a = vec![];
                while !self.is_p(")") {
                    a.push(self.item()?);
                    if !self.eat_p(",") {
                        break;
                    }
                }
                self.expect(")")?;
                e = Expr::Call(Box::new(e), a);
            } else if let Tok::Template(t) = self.peek().clone() {
                self.p += 1;
                let mut a = vec![Expr::TemplateObj(t.cooked, t.raw)];
                a.extend(self.substitutions(t.subs)?);
                e = Expr::Call(Box::new(e), a);
            } else {
                break;
            }
        }
        Ok(e)
    }
    /// what follows the `.` of a member expression
    fn member(&mut self, o: Expr) -> R<Expr> {
        Ok(match self.next() {
            Tok::Ident(s) => Expr::Member(Box::new(o), s),
            Tok::Kw(k) | Tok::EscKw(k) => Expr::Member(Box::new(o), k.to_string()),
            Tok::Private(n) => Expr::PrivMember(Box::new(o), n),
            t => return Err(format!("bad property {:?}", t)),
        })
    }
    /// `new Callee(args)`: the callee is a member expression without calls
    fn new_expr(&mut self) -> R<Expr> {
        let mut c = if self.eat_kw("new") {
            self.new_expr()?
        } else {
            self.primary()?
        };
        loop {
            if self.eat_p(".") {
                c = self.member(c)?;
            } else if self.eat_p("[") {
                let i = self.expr()?;
                self.expect("]")?;
                c = Expr::Index(Box::new(c), Box::new(i));
            } else {
                break;
            }
        }
        let mut a = vec![];
        if self.eat_p("(") {
            while !self.is_p(")") {
                a.push(self.item()?);
                if !self.eat_p(",") {
                    break;
                }
            }
            self.expect(")")?;
        }
        Ok(Expr::New(Box::new(c), a))
    }
    fn primary(&mut self) -> R<Expr> {
        if self.is_kw("new") {
            self.p += 1;
            if self.eat_p(".") {
                return match self.next() {
                    Tok::Ident(s) if s == "target" => Ok(Expr::NewTarget),
                    t => Err(format!(
                        "SyntaxError: unexpected token {:?} after 'new.'",
                        t
                    )),
                };
            }
            return self.new_expr();
        }
        match self.next() {
            Tok::Num(n) => Ok(Expr::Num(n)),
            Tok::Str(s) => Ok(Expr::Str(s)),
            Tok::Template(t) => {
                let subs = self.substitutions(t.subs)?;
                let mut parts = t.cooked.into_iter().map(|c| {
                    c.map(Expr::Str)
                        .ok_or("SyntaxError: invalid escape sequence in template literal")
                });
                let mut e = parts.next().unwrap_or(Ok(Expr::Str(JsString::new())))?;
                for (sub, part) in subs.into_iter().zip(parts) {
                    let sub = Expr::Unary("tostring", Box::new(sub));
                    e = Expr::Bin("+", Box::new(e), Box::new(sub));
                    match part? {
                        Expr::Str(s) if s == JsString::new() => {}
                        s => e = Expr::Bin("+", Box::new(e), Box::new(s)),
                    }
                }
                Ok(e)
            }
            // a literal is `new %RegExp(pattern, flags)`: a fresh object per evaluation, and the
            // hidden binding cannot be shadowed. A bad pattern is an early (parse-time) error.
            Tok::Regex(pat, flags) => {
                crate::regex::Regex::new(&pat, &flags)?;
                Ok(Expr::New(
                    Box::new(Expr::Ident("%RegExp".into())),
                    vec![Expr::Str(pat.into()), Expr::Str(flags.into())],
                ))
            }
            Tok::Kw("true") => Ok(Expr::Bool(true)),
            Tok::Kw("false") => Ok(Expr::Bool(false)),
            Tok::Kw("null") => Ok(Expr::Null),
            Tok::Kw("this") => Ok(Expr::This),
            Tok::Kw("function") => Ok(Expr::Func(self.func(false, false)?)),
            Tok::Ident(s)
                if s == "async"
                    && !self.t[self.p - 1].esc
                    && self.is_kw("function")
                    && !self.t[self.p].nl =>
            {
                self.p += 1;
                Ok(Expr::Func(self.func(false, true)?))
            }
            Tok::Kw("class") => {
                let name = match self.peek() {
                    Tok::Ident(_) => Some(self.ident()?),
                    _ => None,
                };
                self.class_rest(name.clone(), name)
            }
            Tok::Kw("super") => {
                if self.eat_p("(") {
                    let mut a = vec![];
                    while !self.is_p(")") {
                        a.push(self.item()?);
                        if !self.eat_p(",") {
                            break;
                        }
                    }
                    self.expect(")")?;
                    Ok(Expr::SuperCall(a))
                } else if self.eat_p(".") {
                    self.supers += 1;
                    match self.next() {
                        Tok::Ident(s) => Ok(Expr::SuperMember(Box::new(Expr::Str(s.into())))),
                        Tok::Kw(k) | Tok::EscKw(k) => {
                            Ok(Expr::SuperMember(Box::new(Expr::Str(k.into()))))
                        }
                        t => Err(format!("SyntaxError: unexpected {:?} after 'super.'", t)),
                    }
                } else if self.eat_p("[") {
                    self.supers += 1;
                    let k = self.expr()?;
                    self.expect("]")?;
                    Ok(Expr::SuperMember(Box::new(k)))
                } else {
                    Err("SyntaxError: 'super' keyword unexpected here".into())
                }
            }
            Tok::Private(n) if self.is_kw("in") && !self.no_in => {
                self.p += 1;
                let o = self.bin(7)?;
                Ok(Expr::PrivIn(n, Box::new(o)))
            }
            Tok::Ident(s) => {
                self.reserved_here(&s)?;
                Ok(Expr::Ident(s))
            }
            Tok::P("(") => {
                let saved = std::mem::replace(&mut self.no_in, false);
                let e = self.expr();
                self.no_in = saved;
                let e = e?;
                self.expect(")")?;
                Ok(e)
            }
            Tok::P("[") => {
                let saved = std::mem::replace(&mut self.no_in, false);
                let mut v = vec![];
                while !self.is_p("]") {
                    if self.eat_p(",") {
                        v.push(Expr::Hole);
                        continue;
                    }
                    v.push(self.item()?);
                    if !self.eat_p(",") {
                        break;
                    }
                    if self.is_p("]") && matches!(v.last(), Some(Expr::Spread(_))) {
                        v.push(Expr::TrailingComma);
                    }
                }
                self.no_in = saved;
                self.expect("]")?;
                Ok(Expr::Arr(v))
            }
            Tok::P("{") => {
                let saved = std::mem::replace(&mut self.no_in, false);
                let v = self.object_members();
                self.no_in = saved;
                Ok(object_literal(v?))
            }
            t => Err(format!("unexpected token {:?}", t)),
        }
    }
    /// the expressions inside `${...}`
    fn substitutions(&mut self, subs: Vec<Vec<Token>>) -> R<Vec<Expr>> {
        let mut out = vec![];
        for toks in subs {
            let mut p = Parser::new(toks, self.hidden);
            (p.in_gen, p.in_async) = (self.in_gen, self.in_async);
            p.strict = self.strict;
            out.push(p.expr()?);
            if p.peek() != &Tok::Eof {
                return Err(format!(
                    "SyntaxError: unexpected {:?} in template",
                    p.peek()
                ));
            }
            self.hidden = p.hidden;
            self.suspends += p.suspends;
        }
        Ok(out)
    }
    /// a class after its name: heritage and body
    fn class_rest(&mut self, binding: Option<String>, name: Option<String>) -> R<Expr> {
        let outer = std::mem::replace(&mut self.strict, true);
        let start = self.p;
        let mut class = match &binding {
            Some(n) if n == "eval" || n == "arguments" || strict_reserved(n) => {
                Err(eval_or_args_error())
            }
            _ => self.class_body(binding, name),
        };
        if class.is_ok() && has_legacy(&self.t[start..self.p]) {
            class = Err(legacy_error());
        }
        self.strict = outer;
        class
    }
    fn class_body(&mut self, binding: Option<String>, name: Option<String>) -> R<Expr> {
        let heritage = if self.eat_kw("extends") {
            Some(self.call()?)
        } else {
            None
        };
        self.expect("{")?;
        let mut ctor = None;
        let mut elements: Vec<Element> = vec![];
        // private names declared so far: name -> (getter/setter/other bits, static)
        let mut privates: std::collections::HashMap<String, (u8, bool)> = Default::default();
        let saved = std::mem::replace(&mut self.no_in, false);
        while !self.eat_p("}") {
            if self.eat_p(";") {
                continue;
            }
            let is_static = self.word_is_modifier("static");
            if is_static && self.is_p("{") {
                let body = self.func_body()?;
                elements.push(Element {
                    is_static,
                    key: ElemKey::Name(JsString::new()),
                    kind: ElemKind::Block(body),
                });
                continue;
            }
            let is_async = !self.t[self.p + 1].nl && self.word_is_modifier("async");
            let is_gen = self.eat_p("*");
            let kind = if is_async || is_gen {
                0
            } else if self.word_is_modifier("get") {
                1
            } else if self.word_is_modifier("set") {
                2
            } else {
                0u8
            };
            let key = match self.next() {
                Tok::P("[") => {
                    let k = self.assign()?;
                    self.expect("]")?;
                    ElemKey::Computed(k)
                }
                Tok::Ident(s) => ElemKey::Name(s.into()),
                Tok::Str(s) => ElemKey::Name(s),
                Tok::Num(n) => ElemKey::Name(crate::number::to_string(n).into()),
                Tok::Kw(k) | Tok::EscKw(k) => ElemKey::Name(k.into()),
                Tok::Private(n) => ElemKey::Private(n),
                t => return Err(format!("SyntaxError: bad class member {:?}", t)),
            };
            let plain = match &key {
                ElemKey::Name(k) => Some(k.to_lossy()),
                _ => None,
            };
            let is_method = self.is_p("(");
            if (is_gen || is_async) && !is_method {
                return Err("SyntaxError: expected a method".into());
            }
            if kind != 0 && !is_method {
                return Err("SyntaxError: accessor without a parameter list".into());
            }
            if let ElemKey::Private(n) = &key {
                if n == "#constructor" {
                    return Err("SyntaxError: a private name cannot be '#constructor'".into());
                }
                let bits = match (is_method, kind) {
                    (true, 1) => 1,
                    (true, 2) => 2,
                    _ => 3,
                };
                let old = privates.get(n).copied();
                if old.map_or(false, |(b, s)| b & bits != 0 || s != is_static) {
                    return Err(format!(
                        "SyntaxError: Identifier '{}' has already been declared",
                        n
                    ));
                }
                privates.insert(n.clone(), (old.map_or(0, |o| o.0) | bits, is_static));
            }
            if plain.as_deref() == Some("constructor") && !is_static {
                if !is_method || kind != 0 || is_gen || is_async {
                    return Err(
                        "SyntaxError: a class constructor may not be a field or accessor".into(),
                    );
                }
                if ctor.is_some() {
                    return Err("SyntaxError: A class may only have one constructor".into());
                }
                let kind = if heritage.is_some() {
                    FnKind::Derived
                } else {
                    FnKind::Ctor
                };
                ctor = Some(self.class_func(name.clone(), kind, "%home", false, false)?);
                continue;
            }
            if is_static && plain.as_deref() == Some("prototype") {
                return Err(
                    "SyntaxError: Classes may not have a static property named 'prototype'".into(),
                );
            }
            let home = if is_static { "%ctor" } else { "%home" };
            let kind = if is_method {
                let f = self.class_func(None, FnKind::Method, home, is_gen, is_async)?;
                if (kind == 1 && f.length != 0) || (kind == 2 && f.params.len() != 1) {
                    return Err("SyntaxError: wrong number of parameters for an accessor".into());
                }
                ElemKind::Method(kind, f)
            } else {
                if plain.as_deref() == Some("constructor") {
                    return Err(
                        "SyntaxError: Classes may not have a field named 'constructor'".into(),
                    );
                }
                let value = if self.eat_p("=") {
                    let mut e = self.assign()?;
                    match &key {
                        ElemKey::Name(k) => name_fn(&mut e, &k.to_lossy()),
                        ElemKey::Private(n) => name_fn(&mut e, n),
                        ElemKey::Computed(_) => {}
                    }
                    Some(e)
                } else {
                    None
                };
                self.semi()?;
                ElemKind::Field(value)
            };
            elements.push(Element {
                is_static,
                key,
                kind,
            });
        }
        self.no_in = saved;
        Ok(Expr::Class(Box::new(ClassDef {
            binding,
            name,
            heritage,
            ctor,
            elements,
        })))
    }
    fn is_word(&self, w: &str) -> bool {
        matches!(self.peek(), Tok::Ident(x) if x == w) && !self.t[self.p].esc
    }
    /// eats `static` / `get` / `set` when it modifies a member rather than naming one
    fn word_is_modifier(&mut self, w: &str) -> bool {
        let modifies =
            self.is_word(w) && !matches!(self.t[self.p + 1].t, Tok::P("(" | "=" | ";" | "}"));
        if modifies {
            self.p += 1;
        }
        modifies
    }
    /// a method or constructor, from its `(`; class code is strict
    fn class_func(
        &mut self,
        name: Option<String>,
        kind: FnKind,
        home: &'static str,
        is_gen: bool,
        is_async: bool,
    ) -> R<Rc<FuncDef>> {
        let mut f = self.func_rest(name, is_gen, is_async)?;
        let d = Rc::make_mut(&mut f);
        d.body.insert(0, Stmt::Expr(Expr::Str("use strict".into())));
        d.kind = kind;
        d.home = Some(home);
        Ok(f)
    }
    /// a method or accessor of an object literal, from its `(`
    fn object_method(&mut self, is_gen: bool, is_async: bool) -> R<Rc<FuncDef>> {
        let before = self.supers;
        let mut f = self.func_rest(None, is_gen, is_async)?;
        unique_params(&f.params, &f.rest)?;
        if self.supers != before {
            Rc::make_mut(&mut f).home = Some("%objhome");
        }
        Ok(f)
    }
    /// the members of an object literal, after the `{`
    fn object_members(&mut self) -> R<Vec<Prop>> {
        let mut v = vec![];
        while !self.is_p("}") {
            if self.eat_p("...") {
                let val = self.assign()?;
                v.push(Prop {
                    key: Key::Name(JsString::new()),
                    val,
                    kind: 3,
                });
                if !self.eat_p(",") {
                    break;
                }
                if self.is_p("}") {
                    v.push(Prop {
                        key: Key::Name(JsString::new()),
                        val: Expr::Null,
                        kind: 5,
                    });
                }
                continue;
            }
            let mut kind = 0u8;
            let is_async = self.is_word("async")
                && !self.t[self.p + 1].nl
                && !matches!(self.t[self.p + 1].t, Tok::P(":" | "(" | "," | "}" | "="));
            if is_async {
                self.p += 1;
            }
            let is_gen = self.eat_p("*");
            if is_async || is_gen {
                kind = 0;
            } else if let Tok::Ident(w) = self.peek() {
                let w = w.clone();
                if (w == "get" || w == "set")
                    && !self.t[self.p].esc
                    && !matches!(self.t[self.p + 1].t, Tok::P(":" | "(" | "," | "}"))
                {
                    kind = if w == "get" { 1 } else { 2 };
                    self.p += 1;
                }
            }
            // an identifier key may be shorthand for `name: name`
            let mut short = None;
            let key = match self.next() {
                Tok::P("[") => {
                    let k = self.assign()?;
                    self.expect("]")?;
                    Key::Computed(Box::new(k))
                }
                Tok::Ident(s) => {
                    short = Some(s.clone());
                    Key::Name(s.into())
                }
                Tok::Str(s) => Key::Name(s),
                Tok::Num(n) => Key::Name(crate::number::to_string(n).into()),
                Tok::Kw(k) | Tok::EscKw(k) => Key::Name(k.into()),
                t => return Err(format!("bad key {:?}", t)),
            };
            let name = match &key {
                Key::Name(k) => Some(k.to_lossy()),
                Key::Computed(_) => None,
            };
            let mut key = key;
            if (is_gen || is_async) && !self.is_p("(") {
                return Err("SyntaxError: expected a method".into());
            }
            let mut val = if kind != 0 {
                Expr::Func(self.object_method(false, false)?)
            } else if let (Some(n), true) = (&short, self.is_p("=")) {
                // `{a = 1}`: only meaningful in a pattern
                self.p += 1;
                kind = 4;
                let d = Box::new(self.assign()?);
                Expr::Assign("=", Box::new(Expr::Ident(n.clone())), d)
            } else if self.is_p("(") {
                Expr::Func(self.object_method(is_gen, is_async)?)
            } else if let (Some(n), true) = (short, self.is_p(",") || self.is_p("}")) {
                // shorthand `__proto__` defines an own property, unlike `__proto__: x`
                if n == "__proto__" {
                    key = Key::Computed(Box::new(Expr::Str(n.as_str().into())));
                }
                self.reserved_here(&n)?;
                Expr::Ident(n)
            } else {
                self.expect(":")?;
                self.assign()?
            };
            // `__proto__: x` sets the prototype and names nothing
            if let (0, Some(n)) = (kind, name.as_ref().filter(|n| *n != "__proto__")) {
                name_fn(&mut val, n);
            }
            v.push(Prop { key, val, kind });
            if !self.eat_p(",") {
                break;
            }
        }
        self.expect("}")?;
        Ok(v)
    }
}

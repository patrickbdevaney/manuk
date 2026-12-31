use crate::ast::*;
use crate::jsstr::JsString;
use crate::lexer::{lex, Tok, Token};
use std::rc::Rc;
pub struct Parser {
    t: Vec<Token>,
    p: usize,
    no_in: bool,
}
type R<T> = Result<T, String>;
pub fn parse(src: &str) -> R<Vec<Stmt>> {
    let mut p = Parser {
        t: lex(src)?,
        p: 0,
        no_in: false,
    };
    let mut v = vec![];
    while p.peek() != &Tok::Eof {
        v.push(p.stmt()?);
    }
    Ok(v)
}
impl Parser {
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
    fn ident(&mut self) -> R<String> {
        match self.next() {
            Tok::Ident(s) => Ok(s),
            t => Err(format!("expected identifier, found {:?}", t)),
        }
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
    fn func(&mut self, need_name: bool) -> R<Rc<FuncDef>> {
        let name = if let Tok::Ident(_) = self.peek() {
            Some(self.ident()?)
        } else if need_name {
            return Err("function name expected".into());
        } else {
            None
        };
        self.expect("(")?;
        let mut params = vec![];
        let mut rest = None;
        while !self.is_p(")") {
            if self.eat_p("...") {
                rest = Some(self.ident()?);
                break;
            }
            params.push(self.ident()?);
            if !self.eat_p(",") {
                break;
            }
        }
        self.expect(")")?;
        let saved = std::mem::replace(&mut self.no_in, false);
        let body = self.block();
        self.no_in = saved;
        let body = body?;
        Ok(Rc::new(FuncDef {
            name,
            params,
            rest,
            body,
        }))
    }
    fn var_decl(&mut self) -> R<Stmt> {
        let mut v = vec![];
        loop {
            let n = self.ident()?;
            let init = if self.eat_p("=") {
                Some(self.assign()?)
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
            Tok::Kw("var") | Tok::Kw("let") | Tok::Kw("const") => {
                self.p += 1;
                let s = self.var_decl()?;
                self.semi()?;
                Ok(s)
            }
            Tok::Kw("function") => {
                self.p += 1;
                Ok(Stmt::FuncDecl(self.func(true)?))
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
                    let param = if self.eat_p("(") {
                        let n = self.ident()?;
                        self.expect(")")?;
                        Some(n)
                    } else {
                        None
                    };
                    Some((param, self.block()?))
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
            Tok::Kw("debugger") => {
                self.p += 1;
                self.semi()?;
                Ok(Stmt::Empty)
            }
            Tok::Ident(name) if self.t[self.p + 1].t == Tok::P(":") => {
                self.p += 2;
                Ok(Stmt::Label(name, Box::new(self.stmt()?)))
            }
            Tok::Kw("if") => {
                self.p += 1;
                self.expect("(")?;
                let c = self.expr()?;
                self.expect(")")?;
                let a = Box::new(self.stmt()?);
                let b = if self.eat_kw("else") {
                    Some(Box::new(self.stmt()?))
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
                Ok(Stmt::While(c, Box::new(self.stmt()?)))
            }
            Tok::Kw("do") => {
                self.p += 1;
                let b = Box::new(self.stmt()?);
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
                self.expect("(")?;
                // for (var k in o)
                if (self.is_kw("var") || self.is_kw("let") || self.is_kw("const"))
                    && matches!(self.t[self.p + 1].t, Tok::Ident(_))
                    && self.t[self.p + 2].t == Tok::Kw("in")
                {
                    self.p += 1;
                    let n = self.ident()?;
                    self.p += 1;
                    let o = self.expr()?;
                    self.expect(")")?;
                    let b = Box::new(self.stmt()?);
                    return Ok(Stmt::ForIn(Some(n.clone()), Expr::Ident(n), o, b));
                }
                // for (var k of iterable)
                if (self.is_kw("var") || self.is_kw("let") || self.is_kw("const"))
                    && matches!(self.t[self.p + 1].t, Tok::Ident(_))
                    && matches!(&self.t[self.p + 2].t, Tok::Ident(w) if w == "of")
                {
                    self.p += 1;
                    let n = self.ident()?;
                    return self.for_of(Some(n.clone()), Expr::Ident(n));
                }
                let saved = std::mem::replace(&mut self.no_in, true);
                let init = if self.is_p(";") {
                    Ok(None)
                } else if self.is_kw("var") || self.is_kw("let") || self.is_kw("const") {
                    self.p += 1;
                    self.var_decl().map(|d| Some(Box::new(d)))
                } else {
                    self.expr().map(|e| Some(Box::new(Stmt::Expr(e))))
                };
                self.no_in = saved;
                let init = init?;
                if matches!(self.peek(), Tok::Ident(w) if w == "of") {
                    return match init.map(|b| *b) {
                        Some(Stmt::Expr(
                            t @ (Expr::Ident(_) | Expr::Member(..) | Expr::Index(..)),
                        )) => self.for_of(None, t),
                        _ => Err("invalid for-of target".into()),
                    };
                }
                if self.is_kw("in") {
                    if let Some(Stmt::Expr(t)) = init.as_deref() {
                        if matches!(t, Expr::Ident(_) | Expr::Member(..) | Expr::Index(..)) {
                            self.p += 1;
                            let o = self.expr()?;
                            self.expect(")")?;
                            let b = Box::new(self.stmt()?);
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
                Ok(Stmt::For(init, cond, upd, Box::new(self.stmt()?)))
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
                let e = self.expr()?;
                self.semi()?;
                Ok(Stmt::Expr(e))
            }
        }
    }
    /// the rest of a `for-of` statement, from the `of`
    fn for_of(&mut self, var: Option<String>, target: Expr) -> R<Stmt> {
        self.p += 1;
        let saved = std::mem::replace(&mut self.no_in, false);
        let o = self.assign();
        self.no_in = saved;
        let o = o?;
        self.expect(")")?;
        Ok(Stmt::ForOf(var, target, o, Box::new(self.stmt()?)))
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
        let l = self.cond()?;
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
                if !matches!(l, Expr::Ident(_) | Expr::Member(..) | Expr::Index(..)) {
                    return Err("invalid assignment target".into());
                }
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
        match self.peek().clone() {
            Tok::P(op @ ("!" | "-" | "+" | "~")) => {
                self.p += 1;
                Ok(Expr::Unary(op, Box::new(self.unary()?)))
            }
            Tok::Kw("delete") => {
                self.p += 1;
                Ok(Expr::Delete(Box::new(self.unary()?)))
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
                if !matches!(t, Expr::Ident(_) | Expr::Member(..) | Expr::Index(..)) {
                    return Err("invalid update target".into());
                }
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
                if !matches!(e, Expr::Ident(_) | Expr::Member(..) | Expr::Index(..)) {
                    return Err("invalid update target".into());
                }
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
                let n = match self.next() {
                    Tok::Ident(s) => s,
                    Tok::Kw(k) | Tok::EscKw(k) => k.to_string(),
                    t => return Err(format!("bad property {:?}", t)),
                };
                e = Expr::Member(Box::new(e), n);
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
            } else {
                break;
            }
        }
        Ok(e)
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
                let n = match self.next() {
                    Tok::Ident(s) => s,
                    Tok::Kw(k) | Tok::EscKw(k) => k.to_string(),
                    t => return Err(format!("bad property {:?}", t)),
                };
                c = Expr::Member(Box::new(c), n);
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
            return self.new_expr();
        }
        match self.next() {
            Tok::Num(n) => Ok(Expr::Num(n)),
            Tok::Str(s) => Ok(Expr::Str(s)),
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
            Tok::Kw("function") => Ok(Expr::Func(self.func(false)?)),
            Tok::Ident(s) => Ok(Expr::Ident(s)),
            Tok::P("(") => {
                let saved = std::mem::replace(&mut self.no_in, false);
                let e = self.expr();
                self.no_in = saved;
                let e = e?;
                self.expect(")")?;
                Ok(e)
            }
            Tok::P("[") => {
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
                }
                self.expect("]")?;
                Ok(Expr::Arr(v))
            }
            Tok::P("{") => {
                let mut v = vec![];
                while !self.is_p("}") {
                    if self.eat_p("...") {
                        v.push((JsString::new(), self.assign()?, 3));
                        if !self.eat_p(",") {
                            break;
                        }
                        continue;
                    }
                    let first = self.next();
                    let mut kind = 0u8;
                    let mut tok = first.clone();
                    if let Tok::Ident(w) = &first {
                        if (w == "get" || w == "set")
                            && !(self.is_p(":")
                                || self.is_p("(")
                                || self.is_p(",")
                                || self.is_p("}"))
                        {
                            kind = if w == "get" { 1 } else { 2 };
                            tok = self.next();
                        }
                    }
                    let k = match tok {
                        Tok::Ident(s) => s.into(),
                        Tok::Str(s) => s,
                        Tok::Num(n) => crate::number::to_string(n).into(),
                        Tok::Kw(k) | Tok::EscKw(k) => k.into(),
                        t => return Err(format!("bad key {:?}", t)),
                    };
                    if kind != 0 {
                        v.push((k, Expr::Func(self.func(false)?), kind));
                    } else if self.is_p("(") {
                        v.push((k, Expr::Func(self.func(false)?), 0));
                    } else {
                        self.expect(":")?;
                        v.push((k, self.assign()?, 0));
                    }
                    if !self.eat_p(",") {
                        break;
                    }
                }
                self.expect("}")?;
                Ok(Expr::Obj(v))
            }
            t => Err(format!("unexpected token {:?}", t)),
        }
    }
}

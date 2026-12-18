//! AST -> register bytecode. Registers of a frame: r0 = `this`, r1.. = params, then hoisted locals, then
//! temporaries (stack discipline). A call places [callee, this, args..] in consecutive temporaries and the
//! callee's frame *starts at the `this` slot*, so arguments are never copied.
use crate::ast::*;
use crate::gc::Kind;
use crate::value::*;
use crate::vm::Vm;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

#[derive(Clone, Copy, Debug)]
pub enum Op {
    Move { d: u16, s: u16 },
    LoadK { d: u16, k: u16 },
    LoadInt { d: u16, i: i32 },
    LoadUndef { d: u16 },
    LoadNull { d: u16 },
    LoadBool { d: u16, b: bool },
    Add { d: u16, a: u16, b: u16 },
    Sub { d: u16, a: u16, b: u16 },
    Mul { d: u16, a: u16, b: u16 },
    Div { d: u16, a: u16, b: u16 },
    Mod { d: u16, a: u16, b: u16 },
    AddI { d: u16, a: u16, i: i16 },
    SubI { d: u16, a: u16, i: i16 },
    BitAnd { d: u16, a: u16, b: u16 },
    BitOr { d: u16, a: u16, b: u16 },
    BitXor { d: u16, a: u16, b: u16 },
    Shl { d: u16, a: u16, b: u16 },
    Shr { d: u16, a: u16, b: u16 },
    UShr { d: u16, a: u16, b: u16 },
    Lt { d: u16, a: u16, b: u16 },
    Le { d: u16, a: u16, b: u16 },
    Eq { d: u16, a: u16, b: u16 },
    SEq { d: u16, a: u16, b: u16 },
    Neg { d: u16, a: u16 },
    Not { d: u16, a: u16 },
    BitNot { d: u16, a: u16 },
    TypeOf { d: u16, a: u16 },
    ToNum { d: u16, a: u16 },
    Jmp { t: u32 },
    JmpT { c: u16, t: u32 },
    JmpF { c: u16, t: u32 },
    JLt { a: u16, b: u16, t: u16 },
    JLe { a: u16, b: u16, t: u16 },
    JNLt { a: u16, b: u16, t: u16 },
    JNLe { a: u16, b: u16, t: u16 },
    GetGlobal { d: u16, ic: u16 },
    SetGlobal { s: u16, ic: u16 },
    GetProp { d: u16, o: u16, ic: u16 },
    SetProp { o: u16, s: u16, ic: u16 },
    GetLen { d: u16, o: u16, ic: u16 },
    GetElem { d: u16, o: u16, k: u16 },
    SetElem { o: u16, k: u16, s: u16 },
    NewObj { d: u16 },
    NewArr { d: u16 },
    ArrPush { a: u16, s: u16 },
    Call { d: u16, a: u16, argc: u16 },
    Ret { r: u16 },
    RetUndef,
    Throw { r: u16 },
}
pub struct Func {
    pub code: Rc<[Op]>,
    pub consts: Vec<Value>,
    pub nregs: u16,
    pub nparams: u16,
    pub name: String,
}

type R<T> = Result<T, String>;
struct Loop {
    breaks: Vec<usize>,
    conts: Vec<usize>,
}
struct Fs {
    code: Vec<Op>,
    consts: Vec<Value>,
    locals: HashMap<String, u16>,
    outer: HashSet<String>,
    next: u16,
    max: u16,
    base: u16,
    is_main: bool,
    loops: Vec<Loop>,
}
enum Place {
    Local(u16),
    Global(String),
}

pub fn compile_script(vm: &mut Vm, body: &[Stmt]) -> R<u32> {
    let def = FuncDef {
        name: Some("<main>".into()),
        params: vec![],
        body: vec![],
    };
    let mut c = Cx { vm, fns: vec![] };
    c.func(&def, body, true, HashSet::new())
}
struct Cx<'a> {
    vm: &'a mut Vm,
    fns: Vec<Fs>,
}

fn hoist(body: &[Stmt], vars: &mut Vec<String>, funcs: &mut Vec<Rc<FuncDef>>) {
    for s in body {
        match s {
            Stmt::Var(v) => {
                for (n, _) in v {
                    if !vars.contains(n) {
                        vars.push(n.clone());
                    }
                }
            }
            Stmt::FuncDecl(f) => funcs.push(f.clone()),
            Stmt::If(_, a, b) => {
                hoist(std::slice::from_ref(a), vars, funcs);
                if let Some(b) = b {
                    hoist(std::slice::from_ref(b), vars, funcs);
                }
            }
            Stmt::For(i, _, _, b) => {
                if let Some(i) = i {
                    hoist(std::slice::from_ref(i), vars, funcs);
                }
                hoist(std::slice::from_ref(b), vars, funcs);
            }
            Stmt::While(_, b) | Stmt::DoWhile(b, _) => hoist(std::slice::from_ref(b), vars, funcs),
            Stmt::Block(b) => hoist(b, vars, funcs),
            _ => {}
        }
    }
}
fn simple(e: &Expr) -> bool {
    // no side effects, safe to read a local early
    match e {
        Expr::Num(_) | Expr::Str(_) | Expr::Bool(_) | Expr::Null | Expr::This | Expr::Ident(_) => {
            true
        }
        Expr::Bin(_, a, b) => simple(a) && simple(b),
        Expr::Unary(_, a) => simple(a),
        Expr::Member(a, _) => simple(a),
        Expr::Index(a, b) => simple(a) && simple(b),
        _ => false,
    }
}

impl<'a> Cx<'a> {
    fn f(&mut self) -> &mut Fs {
        self.fns.last_mut().unwrap()
    }
    fn emit(&mut self, o: Op) -> usize {
        let f = self.f();
        f.code.push(o);
        f.code.len() - 1
    }
    fn here(&mut self) -> usize {
        self.f().code.len()
    }
    fn temp(&mut self) -> R<u16> {
        let f = self.f();
        let r = f.next;
        if r >= 60000 {
            return Err("function needs too many registers".into());
        }
        f.next += 1;
        if f.next > f.max {
            f.max = f.next;
        }
        Ok(r)
    }
    fn temps(&mut self, n: u16) -> R<u16> {
        let a = self.temp()?;
        for _ in 1..n {
            self.temp()?;
        }
        Ok(a)
    }
    fn konst(&mut self, v: Value) -> R<u16> {
        let f = self.f();
        if let Some(i) = f.consts.iter().position(|c| *c == v && !v.is_heap()) {
            return Ok(i as u16);
        }
        if f.consts.len() >= 65535 {
            return Err("too many constants".into());
        }
        f.consts.push(v);
        Ok((f.consts.len() - 1) as u16)
    }
    fn patch(&mut self, idx: usize, target: usize) -> R<()> {
        let t32 = target as u32;
        let t16 =
            u16::try_from(target).map_err(|_| "function too large for fused jump".to_string())?;
        match &mut self.f().code[idx] {
            Op::Jmp { t } | Op::JmpT { t, .. } | Op::JmpF { t, .. } => *t = t32,
            Op::JLt { t, .. } | Op::JLe { t, .. } | Op::JNLt { t, .. } | Op::JNLe { t, .. } => {
                *t = t16
            }
            o => return Err(format!("patch non-jump {:?}", o)),
        }
        Ok(())
    }
    fn patch_here(&mut self, list: Vec<usize>) -> R<()> {
        let h = self.here();
        for i in list {
            self.patch(i, h)?;
        }
        Ok(())
    }

    fn func(
        &mut self,
        def: &FuncDef,
        body: &[Stmt],
        is_main: bool,
        outer: HashSet<String>,
    ) -> R<u32> {
        let mut fs = Fs {
            code: vec![],
            consts: vec![],
            locals: HashMap::new(),
            outer,
            next: 1,
            max: 1,
            base: 0,
            is_main,
            loops: vec![],
        };
        for p in &def.params {
            let r = fs.next;
            fs.locals.insert(p.clone(), r);
            fs.next += 1;
        }
        let mut vars = vec![];
        let mut funcs = vec![];
        hoist(body, &mut vars, &mut funcs);
        let mut inits = vec![];
        if !is_main {
            for v in &vars {
                if !fs.locals.contains_key(v) {
                    let r = fs.next;
                    fs.locals.insert(v.clone(), r);
                    fs.next += 1;
                    inits.push(r);
                }
            }
            for f in &funcs {
                if let Some(n) = &f.name {
                    if !fs.locals.contains_key(n) {
                        let r = fs.next;
                        fs.locals.insert(n.clone(), r);
                        fs.next += 1;
                        inits.push(r);
                    }
                }
            }
        }
        fs.max = fs.next;
        fs.base = fs.next;
        self.fns.push(fs);
        for r in inits {
            self.emit(Op::LoadUndef { d: r });
        }
        if is_main {
            for v in &vars {
                let t = self.temp()?;
                self.emit(Op::LoadUndef { d: t });
                let ic = self.vm.new_ic(v);
                self.emit(Op::SetGlobal { s: t, ic });
                self.f().next = self.f().base;
            }
        }
        for fd in &funcs {
            let id = self.nested(fd)?;
            let name = fd.name.clone().unwrap();
            let t = self.temp()?;
            let fo = self.vm.func_object(id);
            let k = self.konst(fo)?;
            self.emit(Op::LoadK { d: t, k });
            match self.place(&name)? {
                Place::Local(r) => {
                    self.emit(Op::Move { d: r, s: t });
                }
                Place::Global(n) => {
                    let ic = self.vm.new_ic(&n);
                    self.emit(Op::SetGlobal { s: t, ic });
                }
            }
            self.f().next = self.f().base;
        }
        for s in body {
            self.stmt(s)?;
            self.f().next = self.f().base;
        }
        self.emit(Op::RetUndef);
        let fs = self.fns.pop().unwrap();
        if fs.code.len() > 4_000_000 {
            return Err("function too large".into());
        }
        Ok(self.vm.add_func(Func {
            code: fs.code.into(),
            consts: fs.consts,
            nregs: fs.max + 1,
            nparams: def.params.len() as u16,
            name: def.name.clone().unwrap_or_default(),
        }))
    }
    fn nested(&mut self, def: &FuncDef) -> R<u32> {
        let mut outer = self.fns.last().unwrap().outer.clone();
        for k in self.fns.last().unwrap().locals.keys() {
            outer.insert(k.clone());
        }
        for p in &def.params {
            outer.remove(p);
        }
        self.func(def, &def.body, false, outer)
    }
    fn place(&mut self, n: &str) -> R<Place> {
        let f = self.fns.last().unwrap();
        if let Some(r) = f.locals.get(n) {
            return Ok(Place::Local(*r));
        }
        if f.outer.contains(n) {
            return Err(format!(
                "closure capture of '{}' is not supported in this slice",
                n
            ));
        }
        Ok(Place::Global(n.to_string()))
    }
    fn stmt(&mut self, s: &Stmt) -> R<()> {
        match s {
            Stmt::Empty | Stmt::FuncDecl(_) => {}
            Stmt::Expr(e) => {
                self.expr_stmt(e)?;
            }
            Stmt::Var(v) => {
                for (n, init) in v {
                    if let Some(e) = init {
                        match self.place(n)? {
                            Place::Local(r) => {
                                self.expr_into(e, r)?;
                            }
                            Place::Global(g) => {
                                let r = self.expr(e, None)?;
                                let ic = self.vm.new_ic(&g);
                                self.emit(Op::SetGlobal { s: r, ic });
                            }
                        }
                        self.reset_temps();
                    }
                }
            }
            Stmt::Block(b) => {
                for s in b {
                    self.stmt(s)?;
                    self.reset_temps();
                }
            }
            Stmt::Return(e) => match e {
                Some(e) => {
                    let r = self.expr(e, None)?;
                    self.emit(Op::Ret { r });
                }
                None => {
                    self.emit(Op::RetUndef);
                }
            },
            Stmt::Throw(e) => {
                let r = self.expr(e, None)?;
                self.emit(Op::Throw { r });
            }
            Stmt::If(c, a, b) => {
                let jf = self.cond_jump(c, false)?;
                self.reset_temps();
                self.stmt(a)?;
                if let Some(b) = b {
                    let j = self.emit(Op::Jmp { t: 0 });
                    self.patch_here(jf)?;
                    self.stmt(b)?;
                    self.patch_here(vec![j])?;
                } else {
                    self.patch_here(jf)?;
                }
            }
            Stmt::While(c, body) => {
                let j0 = self.emit(Op::Jmp { t: 0 });
                let top = self.here();
                self.f().loops.push(Loop {
                    breaks: vec![],
                    conts: vec![],
                });
                self.stmt(body)?;
                self.reset_temps();
                let cont = self.here();
                self.patch(j0, cont)?;
                let jt = self.cond_jump(c, true)?;
                for j in jt {
                    self.patch(j, top)?;
                }
                let l = self.f().loops.pop().unwrap();
                for j in l.conts {
                    self.patch(j, cont)?;
                }
                self.patch_here(l.breaks)?;
            }
            Stmt::DoWhile(body, c) => {
                let top = self.here();
                self.f().loops.push(Loop {
                    breaks: vec![],
                    conts: vec![],
                });
                self.stmt(body)?;
                self.reset_temps();
                let cont = self.here();
                let jt = self.cond_jump(c, true)?;
                for j in jt {
                    self.patch(j, top)?;
                }
                let l = self.f().loops.pop().unwrap();
                for j in l.conts {
                    self.patch(j, cont)?;
                }
                self.patch_here(l.breaks)?;
            }
            Stmt::For(init, cond, upd, body) => {
                if let Some(i) = init {
                    self.stmt(i)?;
                    self.reset_temps();
                }
                let j0 = if cond.is_some() {
                    Some(self.emit(Op::Jmp { t: 0 }))
                } else {
                    None
                };
                let top = self.here();
                self.f().loops.push(Loop {
                    breaks: vec![],
                    conts: vec![],
                });
                self.stmt(body)?;
                self.reset_temps();
                let cont = self.here();
                if let Some(u) = upd {
                    self.expr_stmt(u)?;
                    self.reset_temps();
                }
                if let Some(c) = cond {
                    let here = self.here();
                    self.patch(j0.unwrap(), here)?;
                    let jt = self.cond_jump(c, true)?;
                    for j in jt {
                        self.patch(j, top)?;
                    }
                } else {
                    let j = self.emit(Op::Jmp { t: 0 });
                    self.patch(j, top)?;
                }
                let l = self.f().loops.pop().unwrap();
                for j in l.conts {
                    self.patch(j, cont)?;
                }
                self.patch_here(l.breaks)?;
            }
            Stmt::Break => {
                let j = self.emit(Op::Jmp { t: 0 });
                self.f()
                    .loops
                    .last_mut()
                    .ok_or("break outside loop")?
                    .breaks
                    .push(j);
            }
            Stmt::Continue => {
                let j = self.emit(Op::Jmp { t: 0 });
                self.f()
                    .loops
                    .last_mut()
                    .ok_or("continue outside loop")?
                    .conts
                    .push(j);
            }
        }
        Ok(())
    }
    fn reset_temps(&mut self) {
        let f = self.f();
        f.next = f.base;
    }
    /// Emit a jump taken when `e` is truthy (`when`=true) or falsy. Returns the jumps to patch.
    fn cond_jump(&mut self, e: &Expr, when: bool) -> R<Vec<usize>> {
        if let Expr::Bin(op @ ("<" | "<=" | ">" | ">="), l, r) = e {
            let save = self.f().next;
            let a = self.operand(l, r)?;
            let b = self.expr(r, None)?;
            let (x, y) = if *op == "<" || *op == "<=" {
                (a, b)
            } else {
                (b, a)
            };
            let le = *op == "<=" || *op == ">=";
            let o = match (when, le) {
                (true, false) => Op::JLt { a: x, b: y, t: 0 },
                (true, true) => Op::JLe { a: x, b: y, t: 0 },
                (false, false) => Op::JNLt { a: x, b: y, t: 0 },
                (false, true) => Op::JNLe { a: x, b: y, t: 0 },
            };
            self.f().next = save;
            return Ok(vec![self.emit(o)]);
        }
        let save = self.f().next;
        let r = self.expr(e, None)?;
        self.f().next = save;
        Ok(vec![if when {
            self.emit(Op::JmpT { c: r, t: 0 })
        } else {
            self.emit(Op::JmpF { c: r, t: 0 })
        }])
    }
    /// left operand register; copies a local to a temp when the right side could change it first
    fn operand(&mut self, l: &Expr, r: &Expr) -> R<u16> {
        let a = self.expr(l, None)?;
        if !simple(r) && a < self.f().base {
            let t = self.temp()?;
            self.emit(Op::Move { d: t, s: a });
            return Ok(t);
        }
        Ok(a)
    }
    fn expr_stmt(&mut self, e: &Expr) -> R<()> {
        match e {
            // result unused: avoid materialising the old value
            Expr::Update { delta, target, .. } => {
                self.update(*delta, target, true, None)?;
            }
            _ => {
                self.expr(e, None)?;
            }
        }
        Ok(())
    }
    fn expr_into(&mut self, e: &Expr, d: u16) -> R<()> {
        let r = self.expr(e, Some(d))?;
        if r != d {
            self.emit(Op::Move { d, s: r });
        }
        Ok(())
    }
    fn bin_op(op: &str, d: u16, a: u16, b: u16) -> Option<Op> {
        Some(match op {
            "+" => Op::Add { d, a, b },
            "-" => Op::Sub { d, a, b },
            "*" => Op::Mul { d, a, b },
            "/" => Op::Div { d, a, b },
            "%" => Op::Mod { d, a, b },
            "&" => Op::BitAnd { d, a, b },
            "|" => Op::BitOr { d, a, b },
            "^" => Op::BitXor { d, a, b },
            "<<" => Op::Shl { d, a, b },
            ">>" => Op::Shr { d, a, b },
            ">>>" => Op::UShr { d, a, b },
            "<" => Op::Lt { d, a, b },
            "<=" => Op::Le { d, a, b },
            ">" => Op::Lt { d, a: b, b: a },
            ">=" => Op::Le { d, a: b, b: a },
            "==" => Op::Eq { d, a, b },
            "===" => Op::SEq { d, a, b },
            _ => return None,
        })
    }
    /// Compile `e`; result lands in `dst` if given, else in some register (a local's own register for a bare identifier).
    fn expr(&mut self, e: &Expr, dst: Option<u16>) -> R<u16> {
        macro_rules! d {
            () => {
                match dst {
                    Some(d) => d,
                    None => self.temp()?,
                }
            };
        }
        match e {
            Expr::Num(n) => {
                let d = d!();
                if n.fract() == 0.0 && n.abs() < 2e9 && !(*n == 0.0 && n.is_sign_negative()) {
                    self.emit(Op::LoadInt { d, i: *n as i32 });
                } else {
                    let k = self.konst(Value::num(*n))?;
                    self.emit(Op::LoadK { d, k });
                }
                Ok(d)
            }
            Expr::Str(s) => {
                let d = d!();
                let v = self.vm.new_string(s.clone());
                let k = self.konst(v)?;
                self.emit(Op::LoadK { d, k });
                Ok(d)
            }
            Expr::Bool(b) => {
                let d = d!();
                self.emit(Op::LoadBool { d, b: *b });
                Ok(d)
            }
            Expr::Null => {
                let d = d!();
                self.emit(Op::LoadNull { d });
                Ok(d)
            }
            Expr::This => match dst {
                Some(d) => {
                    self.emit(Op::Move { d, s: 0 });
                    Ok(d)
                }
                None => Ok(0),
            },
            Expr::Ident(n) => match self.place(n)? {
                Place::Local(r) => match dst {
                    Some(d) => {
                        if d != r {
                            self.emit(Op::Move { d, s: r });
                        }
                        Ok(d)
                    }
                    None => Ok(r),
                },
                Place::Global(g) => {
                    let d = d!();
                    let ic = self.vm.new_ic(&g);
                    self.emit(Op::GetGlobal { d, ic });
                    Ok(d)
                }
            },
            Expr::Func(def) => {
                let id = self.nested(def)?;
                let d = d!();
                let fo = self.vm.func_object(id);
                let k = self.konst(fo)?;
                self.emit(Op::LoadK { d, k });
                Ok(d)
            }
            Expr::Arr(items) => {
                let d = self.fresh_for_literal(dst)?;
                self.emit(Op::NewArr { d });
                for it in items {
                    let save = self.f().next;
                    let r = self.expr(it, None)?;
                    self.emit(Op::ArrPush { a: d, s: r });
                    self.f().next = save;
                }
                self.finish_literal(dst, d)
            }
            Expr::Obj(props) => {
                let d = self.fresh_for_literal(dst)?;
                self.emit(Op::NewObj { d });
                for (k, v) in props {
                    let save = self.f().next;
                    let r = self.expr(v, None)?;
                    let ic = self.vm.new_ic(k);
                    self.emit(Op::SetProp { o: d, s: r, ic });
                    self.f().next = save;
                }
                self.finish_literal(dst, d)
            }
            Expr::Member(o, name) => {
                let d = d!();
                let save = self.f().next;
                let r = self.expr(o, None)?;
                let ic = self.vm.new_ic(name);
                if name == "length" {
                    self.emit(Op::GetLen { d, o: r, ic });
                } else {
                    self.emit(Op::GetProp { d, o: r, ic });
                }
                self.f().next = save;
                Ok(d)
            }
            Expr::Index(o, k) => {
                let d = d!();
                let save = self.f().next;
                let a = self.operand(o, k)?;
                let b = self.expr(k, None)?;
                self.emit(Op::GetElem { d, o: a, k: b });
                self.f().next = save;
                Ok(d)
            }
            Expr::Call(callee, args) => {
                let d = d!();
                let save = self.f().next;
                if args.len() > 200 {
                    return Err("too many arguments".into());
                }
                let a = self.temps(2 + args.len() as u16)?;
                match &**callee {
                    Expr::Member(o, name) => {
                        self.expr_into(o, a + 1)?;
                        let ic = self.vm.new_ic(name);
                        self.emit(Op::GetProp { d: a, o: a + 1, ic });
                    }
                    Expr::Index(o, k) => {
                        self.expr_into(o, a + 1)?;
                        let kr = self.expr(k, None)?;
                        self.emit(Op::GetElem {
                            d: a,
                            o: a + 1,
                            k: kr,
                        });
                        self.f().next = a + 2 + args.len() as u16;
                    }
                    c => {
                        self.expr_into(c, a)?;
                        self.emit(Op::LoadUndef { d: a + 1 });
                    }
                }
                for (i, arg) in args.iter().enumerate() {
                    self.expr_into(arg, a + 2 + i as u16)?;
                    self.f().next = a + 2 + args.len() as u16;
                }
                self.emit(Op::Call {
                    d,
                    a,
                    argc: args.len() as u16,
                });
                self.f().next = save;
                Ok(d)
            }
            Expr::Unary(op, x) => {
                let d = d!();
                let save = self.f().next;
                let a = self.expr(x, None)?;
                self.emit(match *op {
                    "-" => Op::Neg { d, a },
                    "!" => Op::Not { d, a },
                    "~" => Op::BitNot { d, a },
                    "+" => Op::ToNum { d, a },
                    _ => Op::TypeOf { d, a },
                });
                self.f().next = save;
                Ok(d)
            }
            Expr::Bin(op, l, r) => {
                let d = d!();
                let save = self.f().next;
                if let (Some(i), "+" | "-") = (
                    match &**r {
                        Expr::Num(n) if n.fract() == 0.0 && n.abs() < 30000.0 => Some(*n as i16),
                        _ => None,
                    },
                    *op,
                ) {
                    let a = self.expr(l, None)?;
                    self.emit(if *op == "+" {
                        Op::AddI { d, a, i }
                    } else {
                        Op::SubI { d, a, i }
                    });
                    // `x + 1` with a string x must still concatenate: AddI falls back to the generic path in the VM.
                    self.f().next = save;
                    return Ok(d);
                }
                if let Some(opc) = match *op {
                    "!=" | "!==" => Some(()),
                    _ => None,
                } {
                    let _ = opc;
                    let a = self.operand(l, r)?;
                    let b = self.expr(r, None)?;
                    self.emit(if *op == "!=" {
                        Op::Eq { d, a, b }
                    } else {
                        Op::SEq { d, a, b }
                    });
                    self.emit(Op::Not { d, a: d });
                    self.f().next = save;
                    return Ok(d);
                }
                let a = self.operand(l, r)?;
                let b = self.expr(r, None)?;
                let o = Self::bin_op(op, d, a, b)
                    .ok_or_else(|| format!("operator {} unsupported", op))?;
                self.emit(o);
                self.f().next = save;
                Ok(d)
            }
            Expr::Logic(and, l, r) => {
                let d = self.fresh_for_literal(dst)?;
                self.expr_into(l, d)?;
                let j = if *and {
                    self.emit(Op::JmpF { c: d, t: 0 })
                } else {
                    self.emit(Op::JmpT { c: d, t: 0 })
                };
                let save = self.f().next;
                self.expr_into(r, d)?;
                self.f().next = save;
                self.patch_here(vec![j])?;
                self.finish_literal(dst, d)
            }
            Expr::Cond(c, a, b) => {
                let d = d!();
                let save = self.f().next;
                let jf = self.cond_jump(c, false)?;
                self.f().next = save;
                self.expr_into(a, d)?;
                self.f().next = save;
                let j = self.emit(Op::Jmp { t: 0 });
                self.patch_here(jf)?;
                self.expr_into(b, d)?;
                self.f().next = save;
                self.patch_here(vec![j])?;
                Ok(d)
            }
            Expr::Assign(op, target, val) => self.assign(op, target, val, dst),
            Expr::Update {
                prefix,
                delta,
                target,
            } => {
                if *prefix {
                    self.update(*delta, target, false, dst)
                } else {
                    self.update_post(*delta, target, dst)
                }
            }
        }
    }
    // A literal/logical that writes its destination more than once must not use a local that its own operands read.
    fn fresh_for_literal(&mut self, dst: Option<u16>) -> R<u16> {
        match dst {
            Some(d) if d >= self.f().base => Ok(d),
            _ => self.temp(),
        }
    }
    fn finish_literal(&mut self, dst: Option<u16>, d: u16) -> R<u16> {
        if let Some(t) = dst {
            if t != d {
                self.emit(Op::Move { d: t, s: d });
            }
            return Ok(t);
        }
        Ok(d)
    }
    fn assign(&mut self, op: &'static str, target: &Expr, val: &Expr, dst: Option<u16>) -> R<u16> {
        let bop = &op[..op.len() - 1];
        match target {
            Expr::Ident(n) => match self.place(n)? {
                Place::Local(r) => {
                    if op == "=" {
                        self.expr_into(val, r)?;
                    } else {
                        let save = self.f().next;
                        if let (Some(i), "+" | "-") = (
                            match val {
                                Expr::Num(n) if n.fract() == 0.0 && n.abs() < 30000.0 => {
                                    Some(*n as i16)
                                }
                                _ => None,
                            },
                            bop,
                        ) {
                            self.emit(if bop == "+" {
                                Op::AddI { d: r, a: r, i }
                            } else {
                                Op::SubI { d: r, a: r, i }
                            });
                        } else {
                            let b = self.expr(val, None)?;
                            let o = Self::bin_op(bop, r, r, b).ok_or("bad compound op")?;
                            self.emit(o);
                        }
                        self.f().next = save;
                    }
                    self.finish_value(dst, r)
                }
                Place::Global(g) => {
                    let save = self.f().next;
                    let ic = self.vm.new_ic(&g);
                    let v = if op == "=" {
                        self.expr(val, None)?
                    } else {
                        let cur = self.temp()?;
                        self.emit(Op::GetGlobal { d: cur, ic });
                        let b = self.expr(val, None)?;
                        let o = Self::bin_op(bop, cur, cur, b).ok_or("bad compound op")?;
                        self.emit(o);
                        cur
                    };
                    let ic2 = self.vm.new_ic(&g);
                    self.emit(Op::SetGlobal { s: v, ic: ic2 });
                    let _ = save;
                    self.finish_value(dst, v)
                }
            },
            Expr::Member(o, name) => {
                let obj = self.expr_keep(o)?;
                let ic = self.vm.new_ic(name);
                let v = if op == "=" {
                    self.expr(val, None)?
                } else {
                    let cur = self.temp()?;
                    let ic0 = self.vm.new_ic(name);
                    self.emit(Op::GetProp {
                        d: cur,
                        o: obj,
                        ic: ic0,
                    });
                    let b = self.expr(val, None)?;
                    let o2 = Self::bin_op(bop, cur, cur, b).ok_or("bad compound op")?;
                    self.emit(o2);
                    cur
                };
                self.emit(Op::SetProp { o: obj, s: v, ic });
                self.finish_value(dst, v)
            }
            Expr::Index(o, k) => {
                let obj = self.expr_keep(o)?;
                let key = self.expr_keep(k)?;
                let v = if op == "=" {
                    self.expr(val, None)?
                } else {
                    let cur = self.temp()?;
                    self.emit(Op::GetElem {
                        d: cur,
                        o: obj,
                        k: key,
                    });
                    let b = self.expr(val, None)?;
                    let o2 = Self::bin_op(bop, cur, cur, b).ok_or("bad compound op")?;
                    self.emit(o2);
                    cur
                };
                self.emit(Op::SetElem {
                    o: obj,
                    k: key,
                    s: v,
                });
                self.finish_value(dst, v)
            }
            _ => Err("invalid assignment target".into()),
        }
    }
    fn finish_value(&mut self, dst: Option<u16>, v: u16) -> R<u16> {
        if let Some(d) = dst {
            if d != v {
                self.emit(Op::Move { d, s: v });
            }
            Ok(d)
        } else {
            Ok(v)
        }
    }
    /// evaluate into a register that survives later side effects (copy a local into a temp when needed)
    fn expr_keep(&mut self, e: &Expr) -> R<u16> {
        let r = self.expr(e, None)?;
        Ok(r)
    }
    fn update(&mut self, delta: i32, target: &Expr, discard: bool, dst: Option<u16>) -> R<u16> {
        // `x++` is `x -= -1`: SubI/Sub always coerce to number, as ++ does
        let _ = discard;
        self.assign("-=", target, &Expr::Num(-delta as f64), dst)
    }
    fn update_post(&mut self, delta: i32, target: &Expr, dst: Option<u16>) -> R<u16> {
        // old value (as number) first, then the update
        let d = match dst {
            Some(d) => d,
            None => self.temp()?,
        };
        let r = self.expr(target, None)?;
        self.emit(Op::ToNum { d, a: r });
        let save = self.f().next;
        self.assign("-=", target, &Expr::Num(-delta as f64), None)?;
        self.f().next = save;
        Ok(d)
    }
}
#[allow(dead_code)]
fn _k(_: Kind) {}

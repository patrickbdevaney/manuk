//! AST -> register bytecode. Registers of a frame: r0 = `this`, r1.. = params, then hoisted locals, then
//! temporaries (stack discipline). A call places [callee, this, args..] in consecutive temporaries and the
//! callee's frame *starts at the `this` slot*, so arguments are never copied.
use crate::ast::*;
use crate::gc::Kind;
use crate::hash::{HashMap, HashSet};
use crate::value::*;
use crate::vm::Vm;
use std::rc::Rc;

#[derive(Clone, Copy, Debug)]
pub enum Op {
    /// if `r[a]` is the intrinsic `eval`: run `r[a + 2]` at `Vm::eval_sites[site]` with `this = r[a + 1]`,
    /// leave the completion value in `r[a]` and skip the next instruction (the ordinary call)
    DirectEval {
        a: u16,
        site: u16,
    },
    Move {
        d: u16,
        s: u16,
    },
    LoadK {
        d: u16,
        k: u16,
    },
    LoadInt {
        d: u16,
        i: i32,
    },
    LoadUndef {
        d: u16,
    },
    LoadNull {
        d: u16,
    },
    LoadBool {
        d: u16,
        b: bool,
    },
    Add {
        d: u16,
        a: u16,
        b: u16,
    },
    Sub {
        d: u16,
        a: u16,
        b: u16,
    },
    Mul {
        d: u16,
        a: u16,
        b: u16,
    },
    Div {
        d: u16,
        a: u16,
        b: u16,
    },
    Mod {
        d: u16,
        a: u16,
        b: u16,
    },
    AddI {
        d: u16,
        a: u16,
        i: i16,
    },
    SubI {
        d: u16,
        a: u16,
        i: i16,
    },
    BitAnd {
        d: u16,
        a: u16,
        b: u16,
    },
    BitOr {
        d: u16,
        a: u16,
        b: u16,
    },
    BitXor {
        d: u16,
        a: u16,
        b: u16,
    },
    Shl {
        d: u16,
        a: u16,
        b: u16,
    },
    Shr {
        d: u16,
        a: u16,
        b: u16,
    },
    UShr {
        d: u16,
        a: u16,
        b: u16,
    },
    Lt {
        d: u16,
        a: u16,
        b: u16,
    },
    Le {
        d: u16,
        a: u16,
        b: u16,
    },
    Eq {
        d: u16,
        a: u16,
        b: u16,
    },
    SEq {
        d: u16,
        a: u16,
        b: u16,
    },
    Neg {
        d: u16,
        a: u16,
    },
    Not {
        d: u16,
        a: u16,
    },
    BitNot {
        d: u16,
        a: u16,
    },
    TypeOf {
        d: u16,
        a: u16,
    },
    ToNum {
        d: u16,
        a: u16,
    },
    Jmp {
        t: u32,
    },
    JmpT {
        c: u16,
        t: u32,
    },
    JmpF {
        c: u16,
        t: u32,
    },
    JLt {
        a: u16,
        b: u16,
        t: u16,
    },
    JLe {
        a: u16,
        b: u16,
        t: u16,
    },
    JNLt {
        a: u16,
        b: u16,
        t: u16,
    },
    JNLe {
        a: u16,
        b: u16,
        t: u16,
    },
    /// fused compare-with-small-int-literal jumps: `a < i` / `a <= i` (and their negations)
    JLtI {
        a: u16,
        i: i16,
        t: u16,
    },
    JLeI {
        a: u16,
        i: i16,
        t: u16,
    },
    JNLtI {
        a: u16,
        i: i16,
        t: u16,
    },
    JNLeI {
        a: u16,
        i: i16,
        t: u16,
    },
    GetGlobal {
        d: u16,
        ic: u16,
    },
    /// throw a ReferenceError unless the global object has the property of `ics[ic]`
    CheckGlobal {
        ic: u16,
    },
    SetGlobal {
        s: u16,
        ic: u16,
    },
    GetProp {
        d: u16,
        o: u16,
        ic: u16,
    },
    SetProp {
        o: u16,
        s: u16,
        ic: u16,
    },
    /// object-literal accessor: kind 1 = getter, 2 = setter, function in register `f`
    DefAcc {
        o: u16,
        f: u16,
        ic: u16,
        kind: u8,
    },
    GetLen {
        d: u16,
        o: u16,
        ic: u16,
    },
    GetElem {
        d: u16,
        o: u16,
        k: u16,
    },
    SetElem {
        o: u16,
        k: u16,
        s: u16,
    },
    NewObj {
        d: u16,
    },
    /// d = new object whose prototype is callee(r[a]).prototype, stored in r[a+1] (`this`); then called like Call.
    New {
        d: u16,
        a: u16,
        argc: u16,
    },
    InstOf {
        d: u16,
        a: u16,
        b: u16,
    },
    In {
        d: u16,
        a: u16,
        b: u16,
    },
    Delete {
        d: u16,
        o: u16,
        k: u16,
    },
    /// d = array of the for-in key strings of r[o]
    ForInKeys {
        d: u16,
        o: u16,
    },
    NewArr {
        d: u16,
    },
    /// d = iterator of r[o], d+1 = its `next` method
    GetIter {
        d: u16,
        o: u16,
    },
    /// d = the next value of the iterator at `it`; jumps to t when done
    IterNext {
        d: u16,
        it: u16,
        t: u16,
    },
    /// IteratorClose of the iterator at `it` unless it finished; `quiet` while a throw is in flight
    IterClose {
        it: u16,
        quiet: bool,
    },
    /// object spread: define every own enumerable property of r[s] on r[o]
    CopyProps {
        o: u16,
        s: u16,
    },
    /// append every value of the iterable r[s] to the array r[a]
    Spread {
        a: u16,
        s: u16,
    },
    /// copy the elements of the array r[s] to the argument registers of the `Call` / `New` (argc = SPREAD)
    /// that follows immediately
    SpreadArgs {
        a: u16,
        s: u16,
    },
    /// d = array of the arguments from index `from`, read from the arguments object r[a]
    Rest {
        d: u16,
        a: u16,
        from: u16,
    },
    ArrPush {
        a: u16,
        s: u16,
    },
    /// `u`: the call has no receiver, so the VM itself sets `this` (a+1) to undefined (saves a LoadUndef)
    Call {
        d: u16,
        a: u16,
        argc: u16,
        u: bool,
    },
    /// d = new environment [parent, undefined x n]; parent is the env of the running closure (callee slot, base-1).
    MkEnv {
        d: u16,
        n: u16,
    },
    /// d = env the running closure was created with (undefined for a plain function).
    LoadEnvIn {
        d: u16,
    },
    /// d = environment of a block [r[p], uninitialized x n]; `p` may be `d`
    BlockEnv {
        d: u16,
        p: u16,
        n: u16,
    },
    /// replace the environment in r[e] by a copy (`for (let ...)` gives each iteration its own bindings)
    CopyEnv {
        e: u16,
    },
    /// ReferenceError if r[s] is still uninitialized (temporal dead zone); constant k is the name
    CheckTdz {
        s: u16,
        k: u16,
    },
    ThrowConst,
    /// ReferenceError: `delete super.x`
    ThrowDeleteSuper,
    /// TypeError if `s` is undefined or null (an object pattern's value)
    RequireObj {
        s: u16,
    },
    /// copy the own enumerable properties of `s` into `o`, except the keys in the array `ex`
    RestProps {
        o: u16,
        s: u16,
        ex: u16,
    },
    /// the next value of the iterator at `it`, or undefined once it is done
    IterStep {
        d: u16,
        it: u16,
    },
    /// an array of the values the iterator at `it` still has; uses `d + 1` as scratch
    IterRest {
        d: u16,
        it: u16,
    },
    ToStr {
        d: u16,
        a: u16,
    },
    /// ToPropertyKey of a computed key, before its value is evaluated
    ToKey {
        d: u16,
        a: u16,
    },
    /// define own property r[k] = r[v] of the object literal r[o]; kind as in `ast::Prop`
    DefElem {
        o: u16,
        k: u16,
        v: u16,
        kind: u8,
    },
    ParentEnv {
        d: u16,
        e: u16,
    },
    GetEnv {
        d: u16,
        e: u16,
        i: u16,
    },
    SetEnv {
        e: u16,
        i: u16,
        s: u16,
    },
    /// d = closure over function constant k with environment register e.
    MkClosure {
        d: u16,
        k: u16,
        e: u16,
    },
    /// d = the `arguments` object of the call that just entered this frame (first op of the function)
    Arguments {
        d: u16,
    },
    Ret {
        r: u16,
    },
    RetUndef,
    Throw {
        r: u16,
    },
    /// install an exception handler: on a throw, unwind to this frame, put the exception in r, jump to t
    TryEnter {
        r: u16,
        t: u32,
    },
    TryLeave,
    NewTarget {
        d: u16,
    },
    /// d = the private member r[k] of r[o]
    PrivGet {
        d: u16,
        o: u16,
        k: u16,
    },
    PrivSet {
        o: u16,
        k: u16,
        s: u16,
    },
    /// d = `super[r[k]]`, with the home object in r[h] and `this` in r[h+1]
    SuperGet {
        d: u16,
        h: u16,
        k: u16,
    },
    SuperSet {
        h: u16,
        k: u16,
        s: u16,
    },
    /// d = [[Construct]] of the parent r[a] with `new.target` r[a+1]; arguments as for `New`
    SuperNew {
        d: u16,
        a: u16,
        argc: u16,
    },
    /// ReferenceError if `super()` already bound the `this` in r[s]
    BindThisOnce {
        s: u16,
    },
    /// suspend the generator / async frame, handing out r[v]. On resume r[d] is the sent value and r[d+1] the
    /// completion (0 next, 1 return, 2 throw). `kind`: 1 yield, 2 await, 3 yield an iterator result as is, 4 start
    Yield {
        d: u16,
        v: u16,
        kind: u8,
    },
    /// throw r[d] if the generator was resumed with `throw`
    ResumeThrow {
        d: u16,
    },
    /// d = async iterator of r[o] (a sync one is wrapped), d+1 = its `next`
    GetAsyncIter {
        d: u16,
        o: u16,
    },
    /// one `yield*` step: call next / throw / return of the iterator at `it` with r[d]; the result goes to r[d]
    DelegCall {
        d: u16,
        it: u16,
    },
    /// inspect the (awaited) result of `DelegCall`: r[d+1] = 0 go on yielding, 1 done, 2 done by `return`
    DelegDone {
        d: u16,
        it: u16,
        asynch: bool,
    },
    /// `for await`: d = next() of the iterator at `it`
    AsyncNext {
        d: u16,
        it: u16,
    },
    /// `for await`: replace the awaited iterator result r[d] by its value, or jump to t when done
    AsyncStep {
        d: u16,
        it: u16,
        t: u16,
    },
    /// AsyncIteratorClose of the iterator at `it`: d = what `return()` gave, to be awaited
    AsyncClose {
        d: u16,
        it: u16,
        quiet: bool,
    },
    /// `this` in sloppy code: undefined/null become the global object, primitives are wrapped
    This {
        d: u16,
    },
}
// the dispatch loop copies one Op per step: keep it one machine word
const _: () = assert!(std::mem::size_of::<Op>() == 8);
pub struct Func {
    /// offset of this function's bytecode in `Vm::code` (set by `Vm::add_func`)
    pub start: u32,
    pub consts: Vec<Value>,
    pub nregs: u16,
    pub nparams: u16,
    pub name: String,
    pub strict: bool,
    pub arrow: bool,
    /// the `length` property
    pub length: u16,
    pub kind: FnKind,
    /// `GEN` | `ASYNC`
    pub flags: u8,
    /// what is needed to compile the body on the first call; `None` once `start` is set
    pub lazy: Option<Rc<Lazy>>,
}
/// `Func::start` of a function whose body has not been compiled yet. Its `consts` are empty and its `nregs` 0.
pub const LAZY: u32 = u32::MAX;
/// A function that was parsed, scope-resolved and capture-analysed but not compiled (FL.J1.1.a): its AST and
/// the compiler's view of the functions around it, as they were where it is defined.
pub struct Lazy {
    def: Rc<FuncDef>,
    info: Rc<HashMap<usize, Info>>,
    blocks: Rc<HashSet<String>>,
    globals: Rc<HashMap<String, (bool, bool)>>,
    /// outermost first
    outer: Vec<Outer>,
}
/// what name resolution reads from an enclosing function (the maps are shared until the parent changes them)
pub(crate) struct Outer {
    locals: Rc<HashMap<String, u16>>,
    captured: Rc<HashMap<String, u16>>,
    lex: Rc<HashMap<String, Lex>>,
    depth: u16,
    own_env: bool,
    strict: bool,
}

type R<T> = Result<T, String>;
/// `Func::flags`
pub const GEN: u8 = 1;
pub const ASYNC: u8 = 2;
/// `argc` of a call whose arguments were placed by `Op::SpreadArgs` (literal argument lists stop at 200)
pub const SPREAD: u16 = u16::MAX;
/// A break target: a loop, a `switch` (`sw`), or a labelled non-loop statement (`block`)
struct Loop {
    breaks: Vec<usize>,
    conts: Vec<usize>,
    sw: bool,
    block: bool,
    labels: Vec<String>,
}
/// A try statement being compiled: what a return/break/continue leaving it must run first.
struct TryCtx {
    fin: Option<Rc<Vec<Stmt>>>,
    /// a for-of loop: the iterator register to close
    close: Option<u16>,
    /// `close` is the iterator of a `for await`
    close_async: bool,
    /// number of enclosing loops when the try began
    loops: usize,
}
struct Fs {
    code: Vec<Op>,
    consts: Vec<Value>,
    locals: Rc<HashMap<String, u16>>,
    captured: Rc<HashMap<String, u16>>,
    own_env: bool,
    env_reg: Option<u16>,
    next: u16,
    max: u16,
    base: u16,
    is_main: bool,
    /// "use strict" code: `this` is passed through as the caller gave it
    strict: bool,
    loops: Vec<Loop>,
    /// labels of the loop/switch statement about to be compiled
    pending_labels: Vec<String>,
    tries: Vec<TryCtx>,
    /// block-scoped bindings (names are unique after `scope::resolve`)
    lex: Rc<HashMap<String, Lex>>,
    /// number of block environments between `env_reg` and the function's own one
    depth: u16,
    flags: u8,
}
#[derive(Clone, Copy)]
struct Lex {
    konst: bool,
    /// every later read in code order is after the initialization, so no check is needed
    init: bool,
    /// (register, 0) or (environment depth, slot)
    at: (u16, u16),
    in_env: bool,
}
/// what leaving a block restores
struct Scope {
    base: u16,
    env_reg: Option<u16>,
    depth: u16,
}
enum Place {
    Local(u16),
    Global(String),
    Env { hops: u16, idx: u16 },
}
#[derive(Default, Clone)]
struct Info {
    captured: Vec<String>,
    uses_outer: bool,
}
/// most mentions of a name are repeats: look before cloning it
fn note(refs: &mut HashSet<String>, n: &String) {
    if !refs.contains(n) {
        refs.insert(n.clone());
    }
}
fn walk_expr(e: &Expr, refs: &mut HashSet<String>, kids: &mut Vec<Rc<FuncDef>>) {
    match e {
        Expr::Ident(n) => note(refs, n),
        Expr::Arr(v) => v.iter().for_each(|x| walk_expr(x, refs, kids)),
        Expr::Obj(v) => v.iter().for_each(|p| {
            if let Key::Computed(k) = &p.key {
                walk_expr(k, refs, kids);
            }
            walk_expr(&p.val, refs, kids)
        }),
        Expr::Func(f) => kids.push(f.clone()),
        Expr::DirectEval(d) => {
            // not a name any program can write: it reaches every enclosing function as a free name
            refs.insert(EVAL_MARK.into());
            walk_expr(&d.callee, refs, kids);
            walk_expr(&d.this, refs, kids);
            d.args.iter().for_each(|x| walk_expr(x, refs, kids));
        }
        Expr::Member(a, _) | Expr::Unary(_, a) => walk_expr(a, refs, kids),
        Expr::Index(a, b) | Expr::Bin(_, a, b) | Expr::Logic(_, a, b) | Expr::Assign(_, a, b) => {
            walk_expr(a, refs, kids);
            walk_expr(b, refs, kids);
        }
        Expr::Delete(a) | Expr::Spread(a) | Expr::CheckedThis(a) => walk_expr(a, refs, kids),
        Expr::PrivGet(a, b) => {
            walk_expr(a, refs, kids);
            walk_expr(b, refs, kids);
        }
        Expr::SuperRef(a, b, c) => {
            walk_expr(a, refs, kids);
            walk_expr(b, refs, kids);
            walk_expr(c, refs, kids);
        }
        Expr::SuperConstruct(s) => {
            walk_expr(&s.class, refs, kids);
            walk_expr(&s.new_target, refs, kids);
            s.args.iter().for_each(|x| walk_expr(x, refs, kids));
            refs.insert(s.this.clone());
            if let Some(f) = &s.fields {
                walk_expr(f, refs, kids);
            }
        }
        Expr::Seq(v) => v.iter().for_each(|x| walk_expr(x, refs, kids)),
        Expr::Call(c, args) | Expr::New(c, args) => {
            walk_expr(c, refs, kids);
            args.iter().for_each(|x| walk_expr(x, refs, kids));
        }
        Expr::Cond(a, b, c) => {
            walk_expr(a, refs, kids);
            walk_expr(b, refs, kids);
            walk_expr(c, refs, kids);
        }
        Expr::Update { target, .. } => walk_expr(target, refs, kids),
        Expr::Yield(a, _) => {
            if let Some(a) = a {
                walk_expr(a, refs, kids);
            }
        }
        Expr::Await(a) => walk_expr(a, refs, kids),
        Expr::Num(_)
        | Expr::Str(_)
        | Expr::Bool(_)
        | Expr::Null
        | Expr::This
        | Expr::NewTarget
        | Expr::Hole
        | Expr::TrailingComma
        | Expr::Uninit
        | Expr::TemplateObj(..) => {}
        // lowered away by `scope::resolve`
        Expr::Class(_)
        | Expr::PrivMember(..)
        | Expr::PrivIn(..)
        | Expr::SuperMember(_)
        | Expr::SuperCall(_) => {}
    }
}
fn walk_stmt(s: &Stmt, refs: &mut HashSet<String>, kids: &mut Vec<Rc<FuncDef>>) {
    match s {
        Stmt::Var(v) | Stmt::Lexical(_, v) => {
            for (n, e) in v {
                match n {
                    Binding::Name(n) => note(refs, n),
                    Binding::Pattern(p) => walk_expr(p, refs, kids),
                }
                if let Some(e) = e {
                    walk_expr(e, refs, kids);
                }
            }
        }
        Stmt::Expr(e) | Stmt::Throw(e) => walk_expr(e, refs, kids),
        Stmt::If(c, a, b) => {
            walk_expr(c, refs, kids);
            walk_stmt(a, refs, kids);
            if let Some(b) = b {
                walk_stmt(b, refs, kids);
            }
        }
        Stmt::For(i, c, u, b) => {
            if let Some(i) = i {
                walk_stmt(i, refs, kids);
            }
            if let Some(c) = c {
                walk_expr(c, refs, kids);
            }
            if let Some(u) = u {
                walk_expr(u, refs, kids);
            }
            walk_stmt(b, refs, kids);
        }
        Stmt::While(c, b) | Stmt::DoWhile(b, c) => {
            walk_expr(c, refs, kids);
            walk_stmt(b, refs, kids);
        }
        Stmt::Return(e) => {
            if let Some(e) = e {
                walk_expr(e, refs, kids);
            }
        }
        Stmt::Block(b) => b.iter().for_each(|x| walk_stmt(x, refs, kids)),
        Stmt::FuncDecl(f) => kids.push(f.clone()),
        Stmt::ForIn(_, t, o, b) | Stmt::ForOf(_, t, o, b) => {
            walk_expr(t, refs, kids);
            walk_expr(o, refs, kids);
            walk_stmt(b, refs, kids);
        }
        Stmt::Switch(d, cases) => {
            walk_expr(d, refs, kids);
            for (t, b) in cases {
                if let Some(t) = t {
                    walk_expr(t, refs, kids);
                }
                b.iter().for_each(|x| walk_stmt(x, refs, kids));
            }
        }
        Stmt::Try(b, c, f) => {
            b.iter().for_each(|x| walk_stmt(x, refs, kids));
            if let Some((p, cb)) = c {
                if let Some(p) = p {
                    refs.insert(p.clone());
                }
                cb.iter().for_each(|x| walk_stmt(x, refs, kids));
            }
            if let Some(f) = f {
                f.iter().for_each(|x| walk_stmt(x, refs, kids));
            }
        }
        Stmt::Label(_, s) => walk_stmt(s, refs, kids),
        // lowered away by `scope::resolve`, which also asks before that (`mentions_eval`)
        Stmt::With(o, b) => {
            walk_expr(o, refs, kids);
            walk_stmt(b, refs, kids);
        }
        Stmt::Break(_) | Stmt::Continue(_) | Stmt::Empty => {}
    }
}
/// does `body` use the name `eval`, outside the functions nested in it
pub(crate) fn mentions_eval(body: &[Stmt]) -> bool {
    let (mut refs, mut kids) = (HashSet::default(), vec![]);
    body.iter().for_each(|s| walk_stmt(s, &mut refs, &mut kids));
    refs.contains("eval")
}
/// how a pattern writes the names it binds
#[derive(Clone, Copy)]
enum Mode {
    Assign,
    Var,
    Lexical,
}
/// an evaluated pattern target
enum Ref<'e> {
    Name(&'e String),
    Prop(u16, &'e str),
    Elem(u16, u16),
    Priv(u16, u16),
    Super(u16, u16),
    Pattern(&'e Expr),
}
fn split_default(e: &Expr) -> (&Expr, Option<&Expr>) {
    match e {
        Expr::Assign("=", t, d) => (t, Some(d)),
        e => (e, None),
    }
}
/// Capture analysis. Returns the free names of the function; records, per function, which of its own
/// declarations are captured by a nested function (they live in a heap environment) and whether it (or a
/// descendant) reads a name declared by an enclosing function.
/// `eval` code as `analyze` sees it: the function wrapped round it, whose `var` names `external` belong to
/// the caller or the global object
type EvalRoot<'a> = Option<(*const FuncDef, &'a HashSet<String>)>;
const EVAL_MARK: &str = "%eval";
fn analyze(
    key: Option<*const FuncDef>,
    arrow: bool,
    root: EvalRoot,
    params: &[String],
    body: &[Stmt],
    scopes: &mut Vec<HashSet<String>>,
    out: &mut HashMap<usize, Info>,
    blocks: &mut HashSet<String>,
) -> HashSet<String> {
    let mut decl: Vec<String> = vec![];
    let (mut vars, mut funcs, mut lex) = (vec![], vec![], vec![]);
    hoist(body, &mut vars, &mut funcs, &mut lex);
    if key.is_some() {
        decl.extend(params.iter().cloned());
        decl.extend(vars);
        decl.extend(funcs.iter().filter_map(|f| f.name.clone()));
    }
    let external = root.filter(|r| Some(r.0) == key).map(|r| r.1);
    if let Some(x) = external {
        decl.retain(|n| !x.contains(n));
    }
    // the block-scoped names of this function (of the script too: a closure may capture them)
    decl.extend(lex);
    let (mut refs, mut kids) = (HashSet::default(), vec![]);
    body.iter().for_each(|s| walk_stmt(s, &mut refs, &mut kids));
    let mut declared: HashSet<String> = decl.iter().cloned().collect();
    let mut kid_free = HashSet::default();
    scopes.push(declared.clone());
    for k in &kids {
        let params: Vec<String> = k.params.iter().chain(&k.rest).cloned().collect();
        let (key, arrow) = (Some(Rc::as_ptr(k)), k.arrow);
        let f = analyze(key, arrow, root, &params, &k.body, scopes, out, blocks);
        kid_free.extend(f);
    }
    scopes.pop();
    // `eval` can name anything visible to it, so everything declared around it lives in an environment
    let has_eval = refs.contains(EVAL_MARK) || kid_free.contains(EVAL_MARK);
    if key.is_some() && external.is_none() && (refs.contains("arguments") || (has_eval && !arrow)) {
        decl.push("arguments".into());
        declared.insert("arguments".into());
    }
    let mut captured = vec![];
    for n in &decl {
        if (has_eval || kid_free.contains(n)) && !captured.contains(n) {
            // block-scoped names live in their block's environment, not the function's
            if crate::scope::is_block_name(n) {
                blocks.insert(n.clone());
            } else {
                captured.push(n.clone());
            }
        }
    }
    let mut free = refs;
    free.extend(kid_free);
    free.retain(|n| !declared.contains(n));
    let uses_outer = has_eval || free.iter().any(|n| scopes.iter().any(|sc| sc.contains(n)));
    if let Some(k) = key {
        out.insert(
            k as usize,
            Info {
                captured,
                uses_outer,
            },
        );
    }
    free
}

/// does the directive prologue say "use strict"
fn use_strict(body: &[Stmt]) -> bool {
    for s in body {
        match s {
            Stmt::Expr(Expr::Str(t)) if t.to_lossy() == "use strict" => return true,
            Stmt::Expr(Expr::Str(_)) => {}
            _ => return false,
        }
    }
    false
}
/// The function, its top-level function names and its other `var` names: the script's global declarations.
pub fn compile_script(vm: &mut Vm, body: &[Stmt]) -> R<(u32, Vec<String>, Vec<String>)> {
    let def = FuncDef {
        name: Some("<main>".into()),
        params: vec![],
        rest: None,
        body: vec![],
        arrow: false,
        length: 0,
        defaults: 0,
        kind: FnKind::Plain,
        home: None,
        no_args: false,
        is_gen: false,
        is_async: false,
    };
    let mut info = HashMap::default();
    let mut blocks = HashSet::default();
    let scopes = &mut vec![];
    analyze(None, false, None, &[], body, scopes, &mut info, &mut blocks);
    // the script's own `let`/`const` become properties of the global object, so later scripts see them
    let mut globals = HashMap::default();
    for s in body {
        if let Stmt::Lexical(konst, v) = s {
            for n in v.iter().flat_map(|d| d.0.names()) {
                globals.insert(n.clone(), (*konst, false));
            }
        }
    }
    let mut c = Cx {
        vm,
        fns: vec![],
        info: Rc::new(info),
        blocks: Rc::new(blocks),
        globals: Rc::new(globals),
        root: None,
    };
    let (f, code) = c.func(&def, body, true)?;
    for (n, (konst, _)) in c.globals.iter() {
        c.vm.lex_globals.insert(n.clone(), *konst);
    }
    let (mut funcs, mut names) = (vec![], HashSet::default());
    hoist(body, &mut vec![], &mut funcs, &mut vec![]);
    body.iter()
        .for_each(|s| crate::scope::var_names(s, &mut names));
    let funcs: Vec<String> = funcs.iter().filter_map(|f| f.name.clone()).collect();
    let mut vars: Vec<String> = names.into_iter().filter(|n| !funcs.contains(n)).collect();
    vars.sort();
    Ok((c.vm.add_func(f, code), funcs, vars))
}
/// Compile the body of function `fid`, deferred until now. The caller installs the result.
pub fn compile_lazy(vm: &mut Vm, l: &Lazy) -> R<(Func, Vec<Op>)> {
    let fns = l.outer.iter().map(Fs::enclosing).collect();
    let mut c = Cx {
        vm,
        fns,
        info: l.info.clone(),
        blocks: l.blocks.clone(),
        globals: l.globals.clone(),
        root: None,
    };
    c.func(&l.def, &l.def.body, false)
}
/// What a direct `eval` call sees: the compiler's view of the functions around it, outermost first.
#[derive(Default)]
pub struct EvalSite {
    pub(crate) outer: Vec<Outer>,
    /// the register that holds the environment at the call
    pub env_reg: Option<u16>,
    pub strict: bool,
    /// a `var` in sloppy `eval` code here makes a global, not a binding of some function
    pub global: bool,
    pub visible: Rc<HashMap<String, String>>,
    pub scope: Rc<EvalScope>,
}
impl Outer {
    /// is `n` a plain (not block-scoped) binding of this function that closures reach
    pub(crate) fn binds(&self, n: &str) -> bool {
        self.captured.contains_key(n)
    }
}
/// Compile `eval` code as the body of a function nested at `site`. `def` has been through `scope::resolve_in`.
/// Its `var` names in `external` are not its own locals.
pub fn compile_eval(
    vm: &mut Vm,
    site: &EvalSite,
    def: &FuncDef,
    external: HashSet<String>,
) -> R<(Func, Vec<Op>)> {
    let key = def as *const FuncDef;
    let seen: HashSet<String> = site
        .outer
        .iter()
        .flat_map(|o| o.captured.keys().chain(o.lex.keys()))
        .cloned()
        .collect();
    let (mut info, mut blocks) = (HashMap::default(), HashSet::default());
    analyze(
        Some(key),
        false,
        Some((key, &external)),
        &[],
        &def.body,
        &mut vec![seen],
        &mut info,
        &mut blocks,
    );
    // it reaches its caller's names through the closure environment
    info.entry(key as usize)
        .or_insert_with(Info::default)
        .uses_outer = true;
    let mut c = Cx {
        vm,
        fns: site.outer.iter().map(Fs::enclosing).collect(),
        info: Rc::new(info),
        blocks: Rc::new(blocks),
        globals: Rc::default(),
        root: Some((key, Rc::new(external), site.global)),
    };
    c.func(def, &def.body, false)
}
impl Fs {
    fn snapshot(&self) -> Outer {
        Outer {
            locals: self.locals.clone(),
            captured: self.captured.clone(),
            lex: self.lex.clone(),
            depth: self.depth,
            own_env: self.own_env,
            strict: self.strict,
        }
    }
    /// an enclosing function as a lazily compiled one sees it: only name resolution reads it
    fn enclosing(o: &Outer) -> Fs {
        Fs {
            code: vec![],
            consts: vec![],
            locals: o.locals.clone(),
            captured: o.captured.clone(),
            own_env: o.own_env,
            env_reg: None,
            next: 1,
            max: 1,
            base: 0,
            is_main: false,
            strict: o.strict,
            loops: vec![],
            pending_labels: vec![],
            tries: vec![],
            lex: o.lex.clone(),
            depth: o.depth,
            flags: 0,
        }
    }
}
struct Cx<'a> {
    vm: &'a mut Vm,
    fns: Vec<Fs>,
    info: Rc<HashMap<usize, Info>>,
    /// block-scoped names some closure captures
    blocks: Rc<HashSet<String>>,
    /// this script's top-level `let`/`const`: name -> (is const, initialized)
    globals: Rc<HashMap<String, (bool, bool)>>,
    /// compiling `eval` code: its wrapper function, the `var` names that are not its own, `EvalSite::global`
    root: Option<(*const FuncDef, Rc<HashSet<String>>, bool)>,
}

/// The `var` names, hoisted function declarations and block-scoped names of a function body. A function
/// declared inside a block or a `switch` is only a `var` here: it is instantiated when that is entered.
fn hoist(
    body: &[Stmt],
    vars: &mut Vec<String>,
    funcs: &mut Vec<Rc<FuncDef>>,
    lex: &mut Vec<String>,
) {
    let nested = |b: &[Stmt],
                  vars: &mut Vec<String>,
                  funcs: &mut Vec<Rc<FuncDef>>,
                  lex: &mut Vec<String>| {
        for s in b {
            match s {
                Stmt::FuncDecl(f) => vars.extend(f.name.clone().filter(|n| !vars.contains(n))),
                s => hoist(std::slice::from_ref(s), vars, funcs, lex),
            }
        }
    };
    for s in body {
        match s {
            Stmt::Lexical(_, v) => lex.extend(
                v.iter()
                    .flat_map(|d| d.0.names())
                    .filter(|n| crate::scope::is_block_name(n))
                    .cloned(),
            ),
            Stmt::Var(v) => {
                for n in v.iter().flat_map(|d| d.0.names()) {
                    if !vars.contains(n) {
                        vars.push(n.clone());
                    }
                }
            }
            Stmt::FuncDecl(f) => funcs.push(f.clone()),
            Stmt::If(_, a, b) => {
                hoist(std::slice::from_ref(a), vars, funcs, lex);
                if let Some(b) = b {
                    hoist(std::slice::from_ref(b), vars, funcs, lex);
                }
            }
            Stmt::For(i, _, _, b) => {
                if let Some(i) = i {
                    hoist(std::slice::from_ref(i), vars, funcs, lex);
                }
                hoist(std::slice::from_ref(b), vars, funcs, lex);
            }
            Stmt::While(_, b) | Stmt::DoWhile(b, _) => {
                hoist(std::slice::from_ref(b), vars, funcs, lex)
            }
            Stmt::Block(b) => nested(b, vars, funcs, lex),
            Stmt::Label(_, s) => hoist(std::slice::from_ref(s), vars, funcs, lex),
            Stmt::ForIn(v, _, _, b) | Stmt::ForOf(v, _, _, b) => {
                if let Some(n) = v {
                    if !vars.contains(n) {
                        vars.push(n.clone());
                    }
                }
                hoist(std::slice::from_ref(b), vars, funcs, lex);
            }
            Stmt::Switch(_, cases) => {
                for (_, b) in cases {
                    nested(b, vars, funcs, lex);
                }
            }
            Stmt::Try(b, c, f) => {
                hoist(b, vars, funcs, lex);
                if let Some((p, cb)) = c {
                    // the catch parameter is function-scoped here (a deviation from block scoping)
                    if let Some(p) = p {
                        if !vars.contains(p) {
                            vars.push(p.clone());
                        }
                    }
                    hoist(cb, vars, funcs, lex);
                }
                if let Some(f) = f {
                    hoist(f, vars, funcs, lex);
                }
            }
            _ => {}
        }
    }
}
fn simple(e: &Expr) -> bool {
    // no side effects, safe to read a local early
    match e {
        Expr::Num(_)
        | Expr::Str(_)
        | Expr::Bool(_)
        | Expr::Null
        | Expr::This
        | Expr::NewTarget
        | Expr::Ident(_)
        | Expr::Hole
        | Expr::TrailingComma
        | Expr::TemplateObj(..) => true,
        Expr::Bin(_, a, b) => simple(a) && simple(b),
        Expr::Unary(op, a) => *op != "tostring" && simple(a),
        Expr::Member(a, _) | Expr::CheckedThis(a) => simple(a),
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
            Op::Jmp { t } | Op::JmpT { t, .. } | Op::JmpF { t, .. } | Op::TryEnter { t, .. } => {
                *t = t32
            }
            Op::JLt { t, .. }
            | Op::JLe { t, .. }
            | Op::JNLt { t, .. }
            | Op::JNLe { t, .. }
            | Op::JLtI { t, .. }
            | Op::JLeI { t, .. }
            | Op::JNLtI { t, .. }
            | Op::JNLeI { t, .. }
            | Op::IterNext { t, .. }
            | Op::AsyncStep { t, .. } => *t = t16,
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

    fn func(&mut self, def: &FuncDef, body: &[Stmt], is_main: bool) -> R<(Func, Vec<Op>)> {
        let info = self
            .info
            .get(&(def as *const FuncDef as usize))
            .cloned()
            .unwrap_or_default();
        let mut fs = Fs {
            code: vec![],
            consts: vec![],
            locals: Rc::default(),
            captured: Rc::default(),
            own_env: !info.captured.is_empty(),
            env_reg: None,
            next: 1,
            max: 1,
            base: 0,
            is_main,
            strict: self.fns.last().map_or(false, |f| f.strict) || use_strict(body),
            loops: vec![],
            pending_labels: vec![],
            tries: vec![],
            lex: Rc::default(),
            depth: 0,
            flags: if def.is_gen { GEN } else { 0 } | if def.is_async { ASYNC } else { 0 },
        };
        let mut copies = vec![];
        let cap_idx = |fs: &mut Fs, n: &str| -> Option<u16> {
            if !info.captured.iter().any(|c| c == n) {
                return None;
            }
            let next = fs.captured.len() as u16;
            Some(
                *Rc::make_mut(&mut fs.captured)
                    .entry(n.to_string())
                    .or_insert(next),
            )
        };
        for p in &def.params {
            let r = fs.next;
            fs.next += 1;
            match cap_idx(&mut fs, p) {
                Some(i) => copies.push((r, i)),
                None => {
                    Rc::make_mut(&mut fs.locals).insert(p.clone(), r);
                }
            }
        }
        let mut rest_reg = None;
        if let Some(p) = &def.rest {
            let r = fs.next;
            fs.next += 1;
            match cap_idx(&mut fs, p) {
                Some(i) => copies.push((r, i)),
                None => {
                    Rc::make_mut(&mut fs.locals).insert(p.clone(), r);
                }
            }
            rest_reg = Some(r);
        }
        let mut vars = vec![];
        let mut funcs = vec![];
        hoist(body, &mut vars, &mut funcs, &mut vec![]);
        let root = self.root.as_ref().filter(|r| std::ptr::eq(r.0, def));
        let external = root.map(|r| r.1.clone());
        let mut inits = vec![];
        // the `arguments` object, unless the name is taken by a parameter or a function declaration
        let mut args_reg = None;
        let mut args_env = None;
        // (`eval` code reads its caller's)
        let shadowed = external.is_some()
            || def.params.iter().chain(&def.rest).any(|p| p == "arguments")
            || funcs.iter().any(|f| f.name.as_deref() == Some("arguments"));
        let uses_args = !is_main && !shadowed && {
            let (mut refs, mut kids) = (HashSet::default(), vec![]);
            body.iter().for_each(|s| walk_stmt(s, &mut refs, &mut kids));
            refs.contains("arguments") || (refs.contains(EVAL_MARK) && !def.arrow)
        };
        if uses_args {
            match cap_idx(&mut fs, "arguments") {
                Some(i) => args_env = Some(i),
                None => {
                    let r = fs.next;
                    Rc::make_mut(&mut fs.locals).insert("arguments".into(), r);
                }
            }
            args_reg = Some(fs.next);
            fs.next += 1;
        } else if rest_reg.is_some() {
            // the rest array is sliced from an arguments object the program cannot name
            args_reg = Some(fs.next);
            fs.next += 1;
        }
        let theirs = |n: &str| external.as_ref().map_or(false, |x| x.contains(n));
        if !is_main {
            for v in vars.iter().filter(|v| !theirs(v)) {
                if fs.locals.contains_key(v) || cap_idx(&mut fs, v).is_some() {
                    continue;
                }
                let r = fs.next;
                Rc::make_mut(&mut fs.locals).insert(v.clone(), r);
                fs.next += 1;
                inits.push(r);
            }
            for f in &funcs {
                if let Some(n) = f.name.as_ref().filter(|n| !theirs(n)) {
                    if fs.locals.contains_key(n) || cap_idx(&mut fs, n).is_some() {
                        continue;
                    }
                    let r = fs.next;
                    Rc::make_mut(&mut fs.locals).insert(n.clone(), r);
                    fs.next += 1;
                    inits.push(r);
                }
            }
        }
        if fs.own_env || info.uses_outer {
            fs.env_reg = Some(fs.next);
            fs.next += 1;
        }
        let env_n = info.captured.len() as u16;
        let (env_reg, own_env) = (fs.env_reg, fs.own_env);
        fs.max = fs.next;
        fs.base = fs.next;
        self.fns.push(fs);
        // must be first: it reads the argument registers, which locals and temporaries reuse
        if let Some(d) = args_reg {
            self.emit(Op::Arguments { d });
            if let Some(r) = rest_reg {
                let from = def.params.len() as u16;
                self.emit(Op::Rest { d: r, a: d, from });
            }
        }
        if let Some(e) = env_reg {
            if own_env {
                self.emit(Op::MkEnv { d: e, n: env_n });
            } else {
                self.emit(Op::LoadEnvIn { d: e });
            }
            for (r, i) in copies {
                self.emit(Op::SetEnv { e, i, s: r });
            }
            if let (Some(s), Some(i)) = (args_reg, args_env) {
                self.emit(Op::SetEnv { e, i, s });
            }
        }
        for r in inits {
            self.emit(Op::LoadUndef { d: r });
        }
        if is_main {
            // a script's `var`s are declared before it runs (`Vm::declare_globals`), and keep the value an
            // earlier script gave them. What is left is the `catch` parameters, which are `var`s here
            let mut declared = HashSet::default();
            body.iter()
                .for_each(|s| crate::scope::var_names(s, &mut declared));
            for v in vars.iter().filter(|v| !declared.contains(*v)) {
                let t = self.temp()?;
                self.emit(Op::LoadUndef { d: t });
                let ic = self.vm.new_ic(v);
                self.emit(Op::SetGlobal { s: t, ic });
                self.f().next = self.f().base;
            }
            let mut names: Vec<String> = self.globals.keys().cloned().collect();
            names.sort();
            for n in names {
                let t = self.temp()?;
                let k = self.konst(UNINIT)?;
                self.emit(Op::LoadK { d: t, k });
                let ic = self.vm.new_ic(&n);
                self.emit(Op::SetGlobal { s: t, ic });
                self.f().next = self.f().base;
            }
        } else {
            // the function body is itself a block (entered before the hoisted functions capture it)
            self.enter_scope(body.iter())?;
        }
        for fd in &funcs {
            self.instantiate(fd)?;
        }
        // a generator runs its parameter initializers when called, then stops
        let start = (def.is_gen).then(|| crate::scope::directives(body) + def.defaults);
        for (i, s) in body.iter().enumerate() {
            if start == Some(i) {
                self.initial_yield()?;
            }
            self.stmt(s)?;
            self.f().next = self.f().base;
        }
        if start.map_or(false, |at| at >= body.len()) {
            self.initial_yield()?;
        }
        self.emit(Op::RetUndef);
        let fs = self.fns.pop().unwrap();
        if fs.code.len() > 4_000_000 {
            return Err("function too large".into());
        }
        Ok((
            Func {
                start: 0,
                lazy: None,
                consts: fs.consts,
                nregs: fs.max + 1,
                nparams: def.params.len() as u16,
                name: def.name.clone().unwrap_or_default(),
                strict: fs.strict,
                arrow: def.arrow,
                length: def.length as u16,
                kind: def.kind,
                flags: fs.flags,
            },
            fs.code,
        ))
    }
    fn initial_yield(&mut self) -> R<()> {
        let d = self.temps(2)?;
        self.emit(Op::Yield { d, v: d, kind: 4 });
        self.reset_temps();
        Ok(())
    }
    /// `await r[v]`: the register that receives the result
    fn await_reg(&mut self, v: u16) -> R<u16> {
        let d = self.temps(2)?;
        self.emit(Op::Yield { d, v, kind: 2 });
        self.emit(Op::ResumeThrow { d });
        Ok(d)
    }
    fn is_async_gen(&mut self) -> bool {
        self.f().flags == GEN | ASYNC
    }
    /// return r[r] from the middle of an expression, running the enclosing `finally` blocks
    fn return_reg(&mut self, r: u16) -> R<()> {
        self.unwind_tries(0)?;
        self.emit(Op::Ret { r });
        Ok(())
    }
    /// move a value computed above the live temporaries into `dst`, or into a temporary of its own
    fn keep_value(&mut self, dst: Option<u16>, r: u16) -> R<u16> {
        let d = match dst {
            Some(d) => d,
            None => self.temp()?,
        };
        if d != r {
            self.emit(Op::Move { d, s: r });
        }
        Ok(d)
    }
    /// `yield v`
    fn yield_value(&mut self, arg: Option<&Expr>) -> R<u16> {
        let v = match arg {
            Some(a) => self.expr(a, None)?,
            None => {
                let t = self.temp()?;
                self.emit(Op::LoadUndef { d: t });
                t
            }
        };
        let asynch = self.is_async_gen();
        let v = if asynch { self.await_reg(v)? } else { v };
        let d = self.temps(2)?;
        self.emit(Op::Yield { d, v, kind: 1 });
        self.emit(Op::ResumeThrow { d });
        // resumed by `return()`: d+1 is 1
        let go_on = self.emit(Op::JmpF { c: d + 1, t: 0 });
        let r = if asynch { self.await_reg(d)? } else { d };
        self.return_reg(r)?;
        self.patch_here(vec![go_on])?;
        Ok(d)
    }
    /// `yield* arg`
    fn yield_star(&mut self, arg: &Expr) -> R<u16> {
        let asynch = self.is_async_gen();
        let it = self.temps(2)?;
        let st = self.temps(2)?;
        let o = self.expr(arg, None)?;
        if asynch {
            self.emit(Op::GetAsyncIter { d: it, o });
        } else {
            self.emit(Op::GetIter { d: it, o });
        }
        self.emit(Op::LoadUndef { d: st });
        self.emit(Op::LoadInt { d: st + 1, i: 0 });
        let keep = self.f().next;
        let top = self.here();
        self.emit(Op::DelegCall { d: st, it });
        if asynch {
            let w = self.await_reg(st)?;
            self.emit(Op::Move { d: st, s: w });
            self.f().next = keep;
        }
        self.emit(Op::DelegDone { d: st, it, asynch });
        let go_on = self.emit(Op::JmpF { c: st + 1, t: 0 });
        let done = self.emit(Op::JLtI {
            a: st + 1,
            i: 2,
            t: 0,
        });
        self.return_reg(st)?;
        self.patch_here(vec![go_on])?;
        let kind = if asynch { 1 } else { 3 };
        self.emit(Op::Yield { d: st, v: st, kind });
        if asynch {
            // `return(x)` awaits x before the delegate sees it
            let t = self.temps(2)?;
            self.emit(Op::LoadInt { d: t, i: 1 });
            self.emit(Op::SEq {
                d: t + 1,
                a: st + 1,
                b: t,
            });
            let skip = self.emit(Op::JmpF { c: t + 1, t: 0 });
            let w = self.await_reg(st)?;
            self.emit(Op::Move { d: st, s: w });
            self.patch_here(vec![skip])?;
            self.f().next = keep;
        }
        let back = self.emit(Op::Jmp { t: 0 });
        self.patch(back, top)?;
        self.patch_here(vec![done])?;
        Ok(st)
    }
    /// AsyncIteratorClose, awaited; `quiet` while a throw is in flight
    fn async_close(&mut self, it: u16, quiet: bool) -> R<()> {
        let save = self.f().next;
        let d = self.temp()?;
        self.emit(Op::AsyncClose { d, it, quiet });
        if quiet {
            // the original error wins over whatever `return()` settles with
            let w = self.temps(2)?;
            self.emit(Op::Yield {
                d: w,
                v: d,
                kind: 2,
            });
        } else {
            self.await_reg(d)?;
        }
        self.f().next = save;
        Ok(())
    }
    /// compile a function declaration and bind its name
    fn instantiate(&mut self, fd: &Rc<FuncDef>) -> R<()> {
        let id = self.nested(fd)?;
        let name = fd.name.clone().unwrap();
        let t = self.temp()?;
        self.load_func(fd, id, t)?;
        self.store(&name, t)?;
        self.reset_temps();
        Ok(())
    }
    /// write register `s` to the binding `n`, with no TDZ or `const` check
    fn store(&mut self, n: &str, s: u16) -> R<()> {
        match self.place(n)? {
            Place::Local(r) => {
                self.emit(Op::Move { d: r, s });
            }
            Place::Global(g) => {
                let ic = self.vm.new_ic(&g);
                self.emit(Op::SetGlobal { s, ic });
            }
            Place::Env { hops, idx } => {
                let e = self.env_at(hops)?;
                self.emit(Op::SetEnv { e, i: idx, s });
            }
        }
        Ok(())
    }
    /// Create the block-scoped bindings declared directly in `stmts`, uninitialized.
    fn enter_scope<'s>(&mut self, stmts: impl Iterator<Item = &'s Stmt>) -> R<Scope> {
        let saved = {
            let f = self.f();
            Scope {
                base: f.base,
                env_reg: f.env_reg,
                depth: f.depth,
            }
        };
        let mut decls: Vec<(&String, bool)> = vec![];
        for s in stmts {
            if let Stmt::Lexical(konst, v) = s {
                let names = v.iter().flat_map(|d| d.0.names());
                let names = names.filter(|n| crate::scope::is_block_name(n));
                decls.extend(names.map(|n| (n, *konst)));
            }
        }
        if decls.is_empty() {
            return Ok(saved);
        }
        self.reset_temps();
        let in_env: Vec<bool> = decls.iter().map(|d| self.blocks.contains(d.0)).collect();
        let n = in_env.iter().filter(|x| **x).count() as u16;
        if n > 0 {
            let d = self.temp()?;
            let p = match self.f().env_reg {
                Some(p) => p,
                None => {
                    self.emit(Op::LoadUndef { d });
                    d
                }
            };
            self.emit(Op::BlockEnv { d, p, n });
            self.f().env_reg = Some(d);
            self.f().depth += 1;
        }
        let mut slot = 0;
        for ((name, konst), in_env) in decls.into_iter().zip(in_env) {
            let at = if in_env {
                slot += 1;
                (self.f().depth, slot - 1)
            } else {
                let r = self.temp()?;
                let k = self.konst(UNINIT)?;
                self.emit(Op::LoadK { d: r, k });
                (r, 0)
            };
            let lex = Lex {
                konst,
                init: false,
                at,
                in_env,
            };
            Rc::make_mut(&mut self.f().lex).insert(name.clone(), lex);
        }
        self.f().base = self.f().next;
        Ok(saved)
    }
    fn leave_scope(&mut self, s: Scope) {
        let f = self.f();
        f.base = s.base;
        f.next = s.base;
        f.env_reg = s.env_reg;
        f.depth = s.depth;
    }
    /// a block: its bindings, the functions it declares, its statements
    fn block_body(&mut self, b: &[Stmt]) -> R<()> {
        let scope = self.enter_scope(b.iter())?;
        for s in b {
            if let Stmt::FuncDecl(f) = s {
                self.instantiate(f)?;
            }
        }
        for s in b {
            self.stmt(s)?;
            self.reset_temps();
        }
        self.leave_scope(scope);
        Ok(())
    }
    /// register the function `def` without compiling it (`compile_lazy` does, on the first call)
    fn nested(&mut self, def: &Rc<FuncDef>) -> R<u32> {
        let outer = self.fns.iter().map(Fs::snapshot);
        let lazy = Lazy {
            def: def.clone(),
            info: self.info.clone(),
            blocks: self.blocks.clone(),
            globals: self.globals.clone(),
            outer: outer.collect(),
        };
        let stub = Func {
            start: LAZY,
            consts: vec![],
            nregs: 0,
            nparams: def.params.len() as u16,
            name: def.name.clone().unwrap_or_default(),
            strict: self.fns.last().map_or(false, |f| f.strict) || use_strict(&def.body),
            arrow: def.arrow,
            length: def.length as u16,
            kind: def.kind,
            flags: if def.is_gen { GEN } else { 0 } | if def.is_async { ASYNC } else { 0 },
            lazy: Some(Rc::new(lazy)),
        };
        Ok(self.vm.add_stub(stub))
    }
    /// put the function object for `def` (compiled as `id`) in `d`; a closure when it reads enclosing variables
    fn load_func(&mut self, def: &FuncDef, id: u32, d: u16) -> R<()> {
        let fo = self.vm.func_object(id);
        let k = self.konst(fo)?;
        let uses = self
            .info
            .get(&(def as *const FuncDef as usize))
            .map_or(false, |i| i.uses_outer);
        match (uses, self.f().env_reg) {
            (true, Some(e)) => self.emit(Op::MkClosure { d, k, e }),
            _ => self.emit(Op::LoadK { d, k }),
        };
        Ok(())
    }
    /// register holding the environment `hops` parent-links above the current function's env register
    fn env_at(&mut self, hops: u16) -> R<u16> {
        let e = self.f().env_reg.ok_or("internal: no environment")?;
        if hops == 0 {
            return Ok(e);
        }
        let t = self.temp()?;
        self.emit(Op::ParentEnv { d: t, e });
        for _ in 1..hops {
            self.emit(Op::ParentEnv { d: t, e: t });
        }
        Ok(t)
    }
    fn place(&mut self, n: &str) -> R<Place> {
        let f = self.fns.last().unwrap();
        if let Some(r) = f.locals.get(n) {
            return Ok(Place::Local(*r));
        }
        if let Some(l) = f.lex.get(n) {
            return Ok(match l.in_env {
                true => Place::Env {
                    hops: f.depth - l.at.0,
                    idx: l.at.1,
                },
                false => Place::Local(l.at.0),
            });
        }
        if let Some(i) = f.captured.get(n) {
            return Ok(Place::Env {
                hops: f.depth,
                idx: *i,
            });
        }
        let mut hops = f.depth + f.own_env as u16;
        for anc in self.fns[..self.fns.len() - 1].iter().rev() {
            if let Some(l) = anc.lex.get(n).filter(|l| l.in_env) {
                return Ok(Place::Env {
                    hops: hops + anc.depth - l.at.0,
                    idx: l.at.1,
                });
            }
            if let Some(i) = anc.captured.get(n) {
                return Ok(Place::Env {
                    hops: hops + anc.depth,
                    idx: *i,
                });
            }
            hops += anc.depth + anc.own_env as u16;
        }
        Ok(Place::Global(n.to_string()))
    }
    /// for a `let`/`const` binding: (is const, a read here needs the TDZ check)
    fn lexical(&self, n: &str) -> Option<(bool, bool)> {
        if crate::scope::is_block_name(n) {
            let l = self.fns.iter().rev().find_map(|f| f.lex.get(n))?;
            return Some((l.konst, !l.init));
        }
        let here = self.globals.get(n);
        let earlier = self.vm.lex_globals.get(n);
        if here.is_none() && earlier.is_none() {
            return None;
        }
        // a local or parameter of the same name shadows the script's binding
        let shadowed = self
            .fns
            .iter()
            .any(|f| f.locals.contains_key(n) || f.captured.contains_key(n));
        if shadowed {
            return None;
        }
        Some(match here {
            Some((konst, init)) => (*konst, !init),
            None => (*earlier?, true),
        })
    }
    fn check_tdz(&mut self, s: u16, n: &str) -> R<()> {
        let v = self.vm.new_string(crate::scope::source_name(n));
        let k = self.konst(v)?;
        self.emit(Op::CheckTdz { s, k });
        Ok(())
    }
    fn stmt(&mut self, s: &Stmt) -> R<()> {
        match s {
            Stmt::Empty | Stmt::FuncDecl(_) => {}
            Stmt::With(..) => return Err("unlowered with".into()),
            Stmt::Expr(e) => {
                self.expr_stmt(e)?;
            }
            Stmt::Var(v) => {
                for (b, init) in v {
                    if let Some(e) = init {
                        match b {
                            Binding::Name(n) => match self.place(n)? {
                                Place::Local(r) => {
                                    self.expr_into(e, r)?;
                                }
                                Place::Global(g) => {
                                    let r = self.expr(e, None)?;
                                    let ic = self.vm.new_ic(&g);
                                    self.emit(Op::SetGlobal { s: r, ic });
                                }
                                Place::Env { hops, idx } => {
                                    let r = self.expr(e, None)?;
                                    let e = self.env_at(hops)?;
                                    self.emit(Op::SetEnv { e, i: idx, s: r });
                                }
                            },
                            Binding::Pattern(p) => {
                                let r = self.temp()?;
                                self.expr_into(e, r)?;
                                self.destructure(p, r, Mode::Var)?;
                            }
                        }
                        self.reset_temps();
                    }
                }
            }
            Stmt::Block(b) => self.block_body(b)?,
            Stmt::Lexical(_, v) => {
                for (b, init) in v {
                    match (b, init) {
                        (Binding::Name(n), Some(e)) => {
                            let r = self.expr(e, None)?;
                            self.init_lexical(n, r)?;
                        }
                        (Binding::Name(n), None) => {
                            let r = self.temp()?;
                            self.emit(Op::LoadUndef { d: r });
                            self.init_lexical(n, r)?;
                        }
                        (Binding::Pattern(p), init) => {
                            let r = self.temp()?;
                            let e = init.as_ref().ok_or("internal: pattern without a value")?;
                            self.expr_into(e, r)?;
                            self.destructure(p, r, Mode::Lexical)?;
                        }
                    }
                    self.reset_temps();
                }
            }
            Stmt::Return(e) => match e {
                Some(Expr::Cond(..)) if self.f().tries.is_empty() && !self.is_async_gen() => {
                    self.ret_branches(e.as_ref().unwrap())?;
                }
                Some(e) => {
                    let mut r = self.expr(e, None)?;
                    if self.is_async_gen() {
                        r = self.await_reg(r)?;
                    }
                    if !self.f().tries.is_empty() {
                        // a finally block may reassign the variable being returned: return the value as computed
                        let t = self.temp()?;
                        self.emit(Op::Move { d: t, s: r });
                        r = t;
                        self.unwind_tries(0)?;
                    }
                    self.emit(Op::Ret { r });
                }
                None => {
                    self.unwind_tries(0)?;
                    self.emit(Op::RetUndef);
                }
            },
            Stmt::Try(block, catch, fin) => self.try_stmt(block, catch, fin)?,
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
                self.push_loop(false);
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
                self.push_loop(false);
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
                let scope = self.enter_scope(init.iter().map(|i| &**i))?;
                if let Some(i) = init {
                    self.stmt(i)?;
                    self.reset_temps();
                }
                // captured `let` bindings are copied for every iteration
                let copy = self.f().env_reg.filter(|_| self.f().depth > scope.depth);
                if let Some(e) = copy {
                    self.emit(Op::CopyEnv { e });
                }
                let j0 = if cond.is_some() {
                    Some(self.emit(Op::Jmp { t: 0 }))
                } else {
                    None
                };
                let top = self.here();
                self.push_loop(false);
                self.stmt(body)?;
                self.reset_temps();
                let cont = self.here();
                if let Some(e) = copy {
                    self.emit(Op::CopyEnv { e });
                }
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
                self.leave_scope(scope);
            }
            Stmt::ForIn(_, target, obj, body) => {
                let saved_base = self.f().base;
                let (keys, idx, len) = (self.temp()?, self.temp()?, self.temp()?);
                let o = self.expr(obj, None)?;
                self.emit(Op::ForInKeys { d: keys, o });
                self.emit(Op::LoadInt { d: idx, i: 0 });
                let hidden_top = len + 1;
                self.f().next = hidden_top;
                self.f().base = hidden_top;
                let j0 = self.emit(Op::Jmp { t: 0 });
                let top = self.here();
                self.push_loop(false);
                let kr = self.temp()?;
                self.emit(Op::GetElem {
                    d: kr,
                    o: keys,
                    k: idx,
                });
                self.assign_from(target, kr)?;
                self.reset_temps();
                self.stmt(body)?;
                self.reset_temps();
                let cont = self.here();
                self.emit(Op::AddI {
                    d: idx,
                    a: idx,
                    i: 1,
                });
                let here = self.here();
                self.patch(j0, here)?;
                let ic = self.vm.new_ic("length");
                self.emit(Op::GetLen {
                    d: len,
                    o: keys,
                    ic,
                });
                let jl = self.emit(Op::JLt {
                    a: idx,
                    b: len,
                    t: 0,
                });
                self.patch(jl, top)?;
                let l = self.f().loops.pop().unwrap();
                for j in l.conts {
                    self.patch(j, cont)?;
                }
                self.patch_here(l.breaks)?;
                self.f().base = saved_base;
                self.f().next = saved_base;
            }
            Stmt::ForOf(_, target, obj, body) => {
                let saved_base = self.f().base;
                // (`for await` keeps `next` aside in a third register while a step is in flight)
                let awaits = matches!(obj, Expr::Unary("forawait", _));
                let it = self.temps(if awaits { 3 } else { 2 })?;
                let rexc = self.temp()?;
                let obj = match obj {
                    Expr::Unary("forawait", o) => &**o,
                    o => o,
                };
                let o = self.expr(obj, None)?;
                if awaits {
                    self.emit(Op::GetAsyncIter { d: it, o });
                } else {
                    self.emit(Op::GetIter { d: it, o });
                }
                self.f().next = rexc + 1;
                self.f().base = rexc + 1;
                // a throw from the loop variable or the body closes the iterator
                let enter = self.emit(Op::TryEnter { r: rexc, t: 0 });
                let loops = self.f().loops.len();
                self.f().tries.push(TryCtx {
                    fin: None,
                    close: Some(it),
                    close_async: awaits,
                    loops,
                });
                self.push_loop(false);
                let top = self.here();
                let kr = self.temp()?;
                let done = if awaits {
                    self.emit(Op::AsyncNext { d: kr, it });
                    let w = self.await_reg(kr)?;
                    let done = self.emit(Op::AsyncStep { d: w, it, t: 0 });
                    self.emit(Op::Move { d: kr, s: w });
                    self.f().next = kr + 1;
                    done
                } else {
                    self.emit(Op::IterNext { d: kr, it, t: 0 })
                };
                self.assign_from(target, kr)?;
                self.reset_temps();
                self.stmt(body)?;
                self.reset_temps();
                let cont = self.here();
                let j = self.emit(Op::Jmp { t: 0 });
                self.patch(j, top)?;
                let l = self.f().loops.pop().unwrap();
                for j in l.conts {
                    self.patch(j, cont)?;
                }
                self.f().tries.pop();
                let mut to_end = vec![];
                if !l.breaks.is_empty() {
                    self.patch_here(l.breaks)?;
                    self.emit(Op::TryLeave);
                    if awaits {
                        self.async_close(it, false)?;
                    } else {
                        self.emit(Op::IterClose { it, quiet: false });
                    }
                    to_end.push(self.emit(Op::Jmp { t: 0 }));
                }
                self.patch_here(vec![done])?;
                self.emit(Op::TryLeave);
                to_end.push(self.emit(Op::Jmp { t: 0 }));
                self.patch_here(vec![enter])?;
                if awaits {
                    self.async_close(it, true)?;
                } else {
                    self.emit(Op::IterClose { it, quiet: true });
                }
                self.emit(Op::Throw { r: rexc });
                self.patch_here(to_end)?;
                self.f().base = saved_base;
                self.f().next = saved_base;
            }
            Stmt::Switch(disc, cases) => {
                let saved_base = self.f().base;
                let d = self.temp()?;
                self.expr_into(disc, d)?;
                let cmp = self.temp()?;
                self.f().next = cmp + 1;
                self.f().base = cmp + 1;
                let all = || cases.iter().flat_map(|c| c.1.iter());
                let scope = self.enter_scope(all())?;
                for s in all() {
                    if let Stmt::FuncDecl(f) = s {
                        self.instantiate(f)?;
                    }
                }
                let lexical: Vec<String> = all()
                    .filter_map(|s| match s {
                        Stmt::Lexical(_, v) => Some(v.iter().flat_map(|d| d.0.names()).cloned()),
                        _ => None,
                    })
                    .flatten()
                    .collect();
                let mut to_body: Vec<Option<usize>> = vec![];
                for (test, _) in cases {
                    match test {
                        Some(t) => {
                            let r = self.expr(t, None)?;
                            self.emit(Op::SEq { d: cmp, a: d, b: r });
                            to_body.push(Some(self.emit(Op::JmpT { c: cmp, t: 0 })));
                            self.reset_temps();
                        }
                        None => to_body.push(None),
                    }
                }
                let jdefault = self.emit(Op::Jmp { t: 0 });
                self.push_loop(true);
                let mut default_at = None;
                for (i, (_, body)) in cases.iter().enumerate() {
                    let here = self.here();
                    match to_body[i] {
                        Some(j) => self.patch(j, here)?,
                        None => default_at = Some(here),
                    }
                    for s in body {
                        self.stmt(s)?;
                        self.reset_temps();
                        for n in &lexical {
                            if let Some(l) = Rc::make_mut(&mut self.f().lex).get_mut(n) {
                                l.init = false;
                            }
                        }
                    }
                }
                self.leave_scope(scope);
                let l = self.f().loops.pop().unwrap();
                let end = self.here();
                self.patch(jdefault, default_at.unwrap_or(end))?;
                for j in l.breaks {
                    self.patch(j, end)?;
                }
                self.f().base = saved_base;
                self.f().next = saved_base;
            }
            Stmt::Break(label) => {
                let loops = &self.fns.last().unwrap().loops;
                let idx = match label {
                    None => loops.iter().rposition(|l| !l.block),
                    Some(n) => loops.iter().rposition(|l| l.labels.contains(n)),
                }
                .ok_or("SyntaxError: illegal break statement")?;
                self.unwind_to_loop(idx)?;
                let j = self.emit(Op::Jmp { t: 0 });
                self.f().loops[idx].breaks.push(j);
            }
            Stmt::Continue(label) => {
                let loops = &self.fns.last().unwrap().loops;
                let idx = match label {
                    None => loops.iter().rposition(|l| !l.sw && !l.block),
                    Some(n) => loops
                        .iter()
                        .rposition(|l| l.labels.contains(n))
                        .filter(|&i| !loops[i].sw && !loops[i].block),
                }
                .ok_or("SyntaxError: illegal continue statement")?;
                self.unwind_to_loop(idx)?;
                let j = self.emit(Op::Jmp { t: 0 });
                self.f().loops[idx].conts.push(j);
            }
            Stmt::Label(..) => self.labelled(s)?,
        }
        Ok(())
    }
    /// initialize the `let`/`const` binding `n` with register `r`
    fn init_lexical(&mut self, n: &str, r: u16) -> R<()> {
        self.store(n, r)?;
        // (a `switch` clears the flag again: its cases can jump over a declaration)
        if let Some(l) = Rc::make_mut(&mut self.f().lex).get_mut(n) {
            l.init = true;
        } else if let Some(g) = Rc::make_mut(&mut self.globals).get_mut(n) {
            if self.fns.len() == 1 {
                g.1 = true;
            }
        }
        Ok(())
    }
    /// Destructure the value in register `v` (a temporary nothing else writes) into the pattern `pat`.
    fn destructure(&mut self, pat: &Expr, v: u16, mode: Mode) -> R<()> {
        match pat {
            Expr::Obj(props) => self.destructure_object(props, v, mode),
            Expr::Arr(items) => self.destructure_array(items, v, mode),
            _ => Err("internal: not a pattern".into()),
        }
    }
    fn destructure_object(&mut self, props: &[Prop], v: u16, mode: Mode) -> R<()> {
        self.emit(Op::RequireObj { s: v });
        // the keys already read, which a `...rest` leaves out
        let taken = match props.last() {
            Some(p) if p.kind == 3 => {
                let d = self.temp()?;
                self.emit(Op::NewArr { d });
                Some(d)
            }
            _ => None,
        };
        for Prop { key, val, kind } in props {
            let save = self.f().next;
            if *kind == 3 {
                let r = self.pattern_ref(val)?;
                let got = self.temp()?;
                self.emit(Op::NewObj { d: got });
                let ex = taken.ok_or("internal: rest without keys")?;
                self.emit(Op::RestProps { o: got, s: v, ex });
                self.store_ref(r, got, mode)?;
                self.f().next = save;
                continue;
            }
            let kr = self.temp()?;
            match key {
                Key::Name(k) => {
                    let s = self.vm.new_string(k.clone());
                    let k = self.konst(s)?;
                    self.emit(Op::LoadK { d: kr, k });
                }
                Key::Computed(k) => {
                    let a = self.expr(k, None)?;
                    self.emit(Op::ToKey { d: kr, a });
                }
            }
            if let Some(a) = taken {
                self.emit(Op::ArrPush { a, s: kr });
            }
            let (target, default) = split_default(val);
            let r = self.pattern_ref(target)?;
            let got = self.temp()?;
            self.emit(Op::GetElem {
                d: got,
                o: v,
                k: kr,
            });
            self.apply_default(got, default)?;
            self.store_ref(r, got, mode)?;
            self.f().next = save;
        }
        Ok(())
    }
    fn destructure_array(&mut self, items: &[Expr], v: u16, mode: Mode) -> R<()> {
        let it = self.temps(2)?;
        let rexc = self.temp()?;
        self.emit(Op::GetIter { d: it, o: v });
        // a throw from a target, a default or a nested pattern closes the iterator
        let enter = self.emit(Op::TryEnter { r: rexc, t: 0 });
        for item in items {
            let save = self.f().next;
            match item {
                Expr::Hole => {
                    let d = self.temp()?;
                    self.emit(Op::IterStep { d, it });
                }
                Expr::Spread(t) => {
                    let r = self.pattern_ref(t)?;
                    // the second register is the VM's scratch slot
                    let d = self.temps(2)?;
                    self.emit(Op::IterRest { d, it });
                    self.store_ref(r, d, mode)?;
                }
                item => {
                    let (target, default) = split_default(item);
                    let r = self.pattern_ref(target)?;
                    let d = self.temp()?;
                    self.emit(Op::IterStep { d, it });
                    self.apply_default(d, default)?;
                    self.store_ref(r, d, mode)?;
                }
            }
            self.f().next = save;
        }
        self.emit(Op::TryLeave);
        self.emit(Op::IterClose { it, quiet: false });
        let end = self.emit(Op::Jmp { t: 0 });
        self.patch_here(vec![enter])?;
        self.emit(Op::IterClose { it, quiet: true });
        self.emit(Op::Throw { r: rexc });
        self.patch_here(vec![end])
    }
    /// evaluate the object and key of a pattern target, which happens before its value is fetched
    fn pattern_ref<'e>(&mut self, t: &'e Expr) -> R<Ref<'e>> {
        Ok(match t {
            Expr::Ident(n) => Ref::Name(n),
            Expr::Member(o, name) => {
                let obj = self.temp()?;
                self.expr_into(o, obj)?;
                Ref::Prop(obj, name)
            }
            Expr::Index(o, k) => {
                let obj = self.temp()?;
                self.expr_into(o, obj)?;
                let key = self.temp()?;
                self.expr_into(k, key)?;
                Ref::Elem(obj, key)
            }
            Expr::PrivGet(o, k) => {
                let obj = self.temp()?;
                self.expr_into(o, obj)?;
                let key = self.temp()?;
                self.expr_into(k, key)?;
                Ref::Priv(obj, key)
            }
            Expr::SuperRef(home, this, k) => {
                let (h, key) = self.super_ref(home, this, k)?;
                Ref::Super(h, key)
            }
            p => Ref::Pattern(p),
        })
    }
    fn apply_default(&mut self, v: u16, default: Option<&Expr>) -> R<()> {
        let Some(e) = default else { return Ok(()) };
        let save = self.f().next;
        let c = self.temp()?;
        self.emit(Op::LoadUndef { d: c });
        self.emit(Op::SEq { d: c, a: v, b: c });
        let skip = self.emit(Op::JmpF { c, t: 0 });
        self.expr_into(e, v)?;
        self.f().next = save;
        self.patch_here(vec![skip])
    }
    fn store_ref(&mut self, r: Ref, v: u16, mode: Mode) -> R<()> {
        match r {
            Ref::Name(n) => match mode {
                Mode::Assign => self.assign_from(&Expr::Ident(n.clone()), v)?,
                Mode::Var => self.store(n, v)?,
                Mode::Lexical => self.init_lexical(n, v)?,
            },
            Ref::Prop(o, name) => {
                let ic = self.vm.new_ic(name);
                self.emit(Op::SetProp { o, s: v, ic });
            }
            Ref::Elem(o, k) => {
                self.emit(Op::SetElem { o, k, s: v });
            }
            Ref::Priv(o, k) => {
                self.emit(Op::PrivSet { o, k, s: v });
            }
            Ref::Super(h, k) => {
                self.emit(Op::SuperSet { h, k, s: v });
            }
            Ref::Pattern(p) => self.destructure(p, v, mode)?,
        }
        Ok(())
    }
    fn push_loop(&mut self, sw: bool) {
        let labels = std::mem::take(&mut self.f().pending_labels);
        self.f().loops.push(Loop {
            breaks: vec![],
            conts: vec![],
            sw,
            block: false,
            labels,
        });
    }
    fn labelled(&mut self, mut s: &Stmt) -> R<()> {
        let mut labels: Vec<String> = vec![];
        while let Stmt::Label(name, inner) = s {
            if labels.contains(name) || self.f().loops.iter().any(|l| l.labels.contains(name)) {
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
            self.f().pending_labels = labels;
            return self.stmt(s);
        }
        self.f().loops.push(Loop {
            breaks: vec![],
            conts: vec![],
            sw: false,
            block: true,
            labels,
        });
        self.stmt(s)?;
        let l = self.f().loops.pop().unwrap();
        self.patch_here(l.breaks)
    }
    /// Leave (and run the finally blocks of) every try entered inside loop `idx`.
    fn unwind_to_loop(&mut self, idx: usize) -> R<()> {
        let keep = self.f().tries.iter().take_while(|c| c.loops <= idx).count();
        self.unwind_tries(keep)
    }
    /// Emit the exits for a jump/return leaving every try beyond the first `keep`: pop its handler and inline its
    /// finally block (compiled with the outer tries only, so a nested exit inside it unwinds correctly).
    fn unwind_tries(&mut self, keep: usize) -> R<()> {
        let mut out = vec![];
        while self.f().tries.len() > keep {
            let ctx = self.f().tries.pop().unwrap();
            self.emit(Op::TryLeave);
            if let Some(it) = ctx.close {
                if ctx.close_async {
                    self.async_close(it, false)?;
                } else {
                    self.emit(Op::IterClose { it, quiet: false });
                }
            }
            if let Some(fin) = ctx.fin.clone() {
                self.inline_block(&fin)?;
            }
            out.push(ctx);
        }
        while let Some(c) = out.pop() {
            self.f().tries.push(c);
        }
        Ok(())
    }
    /// Compile a finally block in place without disturbing live temporaries.
    fn inline_block(&mut self, b: &[Stmt]) -> R<()> {
        let (sb, sn) = (self.f().base, self.f().next);
        self.f().base = sn;
        self.block_body(b)?;
        self.f().base = sb;
        self.f().next = sn;
        Ok(())
    }
    fn try_stmt(
        &mut self,
        block: &[Stmt],
        catch: &Option<(Option<String>, Vec<Stmt>)>,
        fin: &Option<Vec<Stmt>>,
    ) -> R<()> {
        let saved_base = self.f().base;
        let rexc = self.temp()?;
        let nl = self.f().next;
        self.f().base = nl;
        let finp: Option<Rc<Vec<Stmt>>> = fin.as_ref().map(|f| Rc::new(f.clone()));
        let loops = self.f().loops.len();
        let mut to_end = vec![];
        // protected block
        let enter = self.emit(Op::TryEnter { r: rexc, t: 0 });
        self.f().tries.push(TryCtx {
            fin: finp.clone(),
            close: None,
            close_async: false,
            loops,
        });
        self.block_body(block)?;
        self.f().tries.pop();
        self.emit(Op::TryLeave);
        if let Some(f) = finp.clone() {
            self.inline_block(&f)?;
        }
        to_end.push(self.emit(Op::Jmp { t: 0 }));
        let mut fin_enter = None;
        if let Some((param, cbody)) = catch {
            let here = self.here();
            self.patch(enter, here)?;
            if finp.is_some() {
                fin_enter = Some(self.emit(Op::TryEnter { r: rexc, t: 0 }));
                self.f().tries.push(TryCtx {
                    fin: finp.clone(),
                    close: None,
                    close_async: false,
                    loops,
                });
            }
            if let Some(p) = param {
                match self.place(p)? {
                    Place::Local(r) => {
                        self.emit(Op::Move { d: r, s: rexc });
                    }
                    Place::Global(g) => {
                        let ic = self.vm.new_ic(&g);
                        self.emit(Op::SetGlobal { s: rexc, ic });
                    }
                    Place::Env { hops, idx } => {
                        let e = self.env_at(hops)?;
                        self.emit(Op::SetEnv { e, i: idx, s: rexc });
                    }
                }
                self.reset_temps();
            }
            self.block_body(cbody)?;
            if let Some(f) = finp.clone() {
                self.f().tries.pop();
                self.emit(Op::TryLeave);
                self.inline_block(&f)?;
            }
            to_end.push(self.emit(Op::Jmp { t: 0 }));
        }
        if let Some(f) = finp.clone() {
            // exceptional path: run the finally, then rethrow
            let here = self.here();
            match fin_enter {
                Some(j) => self.patch(j, here)?,
                None => self.patch(enter, here)?,
            }
            self.inline_block(&f)?;
            self.emit(Op::Throw { r: rexc });
        }
        self.patch_here(to_end)?;
        self.f().base = saved_base;
        self.f().next = saved_base;
        Ok(())
    }
    /// `return c ? a : b` (outside try): each arm returns directly, no Move/Jmp to a join point
    fn ret_branches(&mut self, e: &Expr) -> R<()> {
        let save = self.f().next;
        if let Expr::Cond(c, a, b) = e {
            let jf = self.cond_jump(c, false)?;
            self.f().next = save;
            self.ret_branches(a)?;
            self.patch_here(jf)?;
            self.ret_branches(b)
        } else {
            let r = self.expr(e, None)?;
            self.f().next = save;
            self.emit(Op::Ret { r });
            Ok(())
        }
    }
    fn reset_temps(&mut self) {
        let f = self.f();
        f.next = f.base;
    }
    /// Emit a jump taken when `e` is truthy (`when`=true) or falsy. Returns the jumps to patch.
    fn cond_jump(&mut self, e: &Expr, when: bool) -> R<Vec<usize>> {
        if let Expr::Bin(op @ ("<" | "<="), l, r) = e {
            if let Expr::Num(n) = **r {
                if n == (n as i16) as f64 && (n != 0.0 || n.to_bits() == 0) {
                    let save = self.f().next;
                    let a = self.expr(l, None)?;
                    let (i, le) = (n as i16, *op == "<=");
                    let o = match (when, le) {
                        (true, false) => Op::JLtI { a, i, t: 0 },
                        (true, true) => Op::JLeI { a, i, t: 0 },
                        (false, false) => Op::JNLtI { a, i, t: 0 },
                        (false, true) => Op::JNLeI { a, i, t: 0 },
                    };
                    self.f().next = save;
                    return Ok(vec![self.emit(o)]);
                }
            }
        }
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
    /// load the binding `n` (no TDZ check), into `dst` if given
    fn read(&mut self, n: &str, dst: Option<u16>) -> R<u16> {
        match self.place(n)? {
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
                let d = match dst {
                    Some(d) => d,
                    None => self.temp()?,
                };
                let ic = self.vm.new_ic(&g);
                self.emit(Op::GetGlobal { d, ic });
                Ok(d)
            }
            Place::Env { hops, idx } => {
                let d = match dst {
                    Some(d) => d,
                    None => self.temp()?,
                };
                let save = self.f().next;
                let e = self.env_at(hops)?;
                self.emit(Op::GetEnv { d, e, i: idx });
                self.f().next = save;
                Ok(d)
            }
        }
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
            Expr::Yield(a, delegate) => {
                let save = self.f().next;
                let r = match (a, delegate) {
                    (Some(a), true) => self.yield_star(a)?,
                    (a, _) => self.yield_value(a.as_deref())?,
                };
                self.f().next = save;
                self.keep_value(dst, r)
            }
            Expr::Await(a) => {
                let save = self.f().next;
                let v = self.expr(a, None)?;
                let r = self.await_reg(v)?;
                self.f().next = save;
                self.keep_value(dst, r)
            }
            Expr::DirectEval(e) => self.direct_eval(e, dst),
            Expr::NewTarget => {
                let d = d!();
                self.emit(Op::NewTarget { d });
                return Ok(d);
            }
            Expr::Uninit => {
                let d = d!();
                let k = self.konst(UNINIT)?;
                self.emit(Op::LoadK { d, k });
                Ok(d)
            }
            Expr::CheckedThis(this) => {
                let r = self.expr(this, dst)?;
                self.check_tdz(r, "this")?;
                Ok(r)
            }
            Expr::PrivGet(o, name) => {
                let d = d!();
                let save = self.f().next;
                let a = self.operand(o, name)?;
                let k = self.expr(name, None)?;
                self.emit(Op::PrivGet { d, o: a, k });
                self.f().next = save;
                Ok(d)
            }
            Expr::SuperRef(home, this, key) => {
                let d = d!();
                let save = self.f().next;
                let (h, k) = self.super_ref(home, this, key)?;
                self.emit(Op::SuperGet { d, h, k });
                self.f().next = save;
                Ok(d)
            }
            Expr::SuperConstruct(s) => self.super_construct(s, dst),
            Expr::Class(_)
            | Expr::PrivMember(..)
            | Expr::PrivIn(..)
            | Expr::SuperMember(_)
            | Expr::SuperCall(_) => Err("internal: class syntax was not lowered".into()),
            Expr::This => {
                // strict code reads the slot as it is; sloppy code coerces it in place first
                if !self.f().strict {
                    let d = d!();
                    self.emit(Op::This { d });
                    return Ok(d);
                }
                if let Some(d) = dst {
                    self.emit(Op::Move { d, s: 0 });
                }
                Ok(dst.unwrap_or(0))
            }
            Expr::Ident(n) => {
                let check = self.lexical(n).map_or(false, |l| l.1);
                let r = self.read(n, dst)?;
                if check {
                    self.check_tdz(r, n)?;
                }
                Ok(r)
            }
            Expr::TemplateObj(cooked, raw) => {
                let d = d!();
                let v = self.vm.template_object(cooked, raw)?;
                let k = self.konst(v)?;
                self.emit(Op::LoadK { d, k });
                Ok(d)
            }
            Expr::Func(def) => {
                let id = self.nested(def)?;
                let d = d!();
                self.load_func(def, id, d)?;
                Ok(d)
            }
            Expr::Hole => {
                let d = d!();
                let k = self.konst(crate::value::HOLE)?;
                self.emit(Op::LoadK { d, k });
                Ok(d)
            }
            Expr::Arr(items) => {
                let d = self.fresh_for_literal(dst)?;
                self.emit(Op::NewArr { d });
                self.push_items(d, items)?;
                self.finish_literal(dst, d)
            }
            Expr::Obj(props) => {
                let d = self.fresh_for_literal(dst)?;
                self.emit(Op::NewObj { d });
                for Prop { key, val, kind } in props {
                    match kind {
                        4 => {
                            return Err("SyntaxError: Invalid shorthand property initializer".into())
                        }
                        5 => continue,
                        _ => {}
                    }
                    let save = self.f().next;
                    let k = match key {
                        Key::Name(k) => k,
                        Key::Computed(k) => {
                            let a = self.expr(k, None)?;
                            let kr = self.temp()?;
                            self.emit(Op::ToKey { d: kr, a });
                            let v = self.expr(val, None)?;
                            self.emit(Op::DefElem {
                                o: d,
                                k: kr,
                                v,
                                kind: *kind,
                            });
                            self.f().next = save;
                            continue;
                        }
                    };
                    let r = self.expr(val, None)?;
                    if *kind == 3 {
                        self.emit(Op::CopyProps { o: d, s: r });
                        self.f().next = save;
                        continue;
                    }
                    let ic = self.vm.new_ic_js(k);
                    if *kind != 0 {
                        self.emit(Op::DefAcc {
                            o: d,
                            f: r,
                            ic,
                            kind: *kind,
                        });
                    } else {
                        self.emit(Op::SetProp { o: d, s: r, ic });
                    }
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
                let spread = args.iter().any(|a| matches!(a, Expr::Spread(_)));
                // spread: the arguments are collected in an array below the callee
                let list = if spread { Some(self.temp()?) } else { None };
                let argc = if spread { 0 } else { args.len() as u16 };
                let a = self.temps(2 + argc)?;
                let mut bare = false;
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
                        self.f().next = a + 2 + argc;
                    }
                    Expr::PrivGet(o, name) => {
                        self.expr_into(o, a + 1)?;
                        let k = self.expr(name, None)?;
                        self.emit(Op::PrivGet { d: a, o: a + 1, k });
                        self.f().next = a + 2 + argc;
                    }
                    Expr::SuperRef(home, this, key) => {
                        let (h, k) = self.super_ref(home, this, key)?;
                        self.emit(Op::Move { d: a + 1, s: h + 1 });
                        self.emit(Op::SuperGet { d: a, h, k });
                        self.f().next = a + 2 + argc;
                    }
                    c => {
                        self.expr_into(c, a)?;
                        bare = true;
                    }
                }
                if let Some(s) = list {
                    if bare {
                        self.emit(Op::LoadUndef { d: a + 1 });
                    }
                    self.emit(Op::NewArr { d: s });
                    self.push_items(s, args)?;
                    self.emit(Op::SpreadArgs { a, s });
                    self.emit(Op::Call {
                        d,
                        a,
                        argc: SPREAD,
                        u: false,
                    });
                } else {
                    for (i, arg) in args.iter().enumerate() {
                        self.expr_into(arg, a + 2 + i as u16)?;
                        self.f().next = a + 2 + argc;
                    }
                    self.emit(Op::Call {
                        d,
                        a,
                        argc,
                        u: bare,
                    });
                }
                self.f().next = save;
                Ok(d)
            }
            Expr::New(callee, args) => {
                let d = d!();
                let save = self.f().next;
                if args.len() > 200 {
                    return Err("too many arguments".into());
                }
                if args.iter().any(|a| matches!(a, Expr::Spread(_))) {
                    let s = self.temp()?;
                    let a = self.temps(2)?;
                    self.expr_into(callee, a)?;
                    self.emit(Op::LoadUndef { d: a + 1 });
                    self.emit(Op::NewArr { d: s });
                    self.push_items(s, args)?;
                    self.emit(Op::SpreadArgs { a, s });
                    self.emit(Op::New { d, a, argc: SPREAD });
                } else {
                    let a = self.temps(2 + args.len() as u16)?;
                    self.expr_into(callee, a)?;
                    self.emit(Op::LoadUndef { d: a + 1 });
                    for (i, arg) in args.iter().enumerate() {
                        self.expr_into(arg, a + 2 + i as u16)?;
                        self.f().next = a + 2 + args.len() as u16;
                    }
                    self.emit(Op::New {
                        d,
                        a,
                        argc: args.len() as u16,
                    });
                }
                self.f().next = save;
                Ok(d)
            }
            Expr::Spread(_) => Err("SyntaxError: unexpected '...'".into()),
            Expr::TrailingComma => Err("internal: stray trailing comma".into()),
            Expr::Delete(x) => {
                let d = d!();
                let save = self.f().next;
                match &**x {
                    Expr::Member(o, name) => {
                        let obj = self.expr_keep(o)?;
                        let v = self.vm.new_string(name.as_str());
                        let k = self.konst(v)?;
                        let kr = self.temp()?;
                        self.emit(Op::LoadK { d: kr, k });
                        self.emit(Op::Delete { d, o: obj, k: kr });
                    }
                    Expr::Index(o, k) => {
                        let obj = self.expr_keep(o)?;
                        let kr = self.expr_keep(k)?;
                        self.emit(Op::Delete { d, o: obj, k: kr });
                    }
                    Expr::SuperRef(home, this, key) => {
                        self.super_ref(home, this, key)?;
                        self.emit(Op::ThrowDeleteSuper);
                    }
                    // a declared binding stays; any other name is a property of the global object
                    Expr::Ident(n) => match self.place(n)? {
                        Place::Global(g)
                            if !self.globals.contains_key(&g) && !self.vm.is_lex_global(&g) =>
                        {
                            let k = self.konst(self.vm.global)?;
                            let obj = self.temp()?;
                            self.emit(Op::LoadK { d: obj, k });
                            let v = self.vm.new_string(g.as_str());
                            let k = self.konst(v)?;
                            let kr = self.temp()?;
                            self.emit(Op::LoadK { d: kr, k });
                            self.emit(Op::Delete { d, o: obj, k: kr });
                        }
                        _ => {
                            self.emit(Op::LoadBool { d, b: false });
                        }
                    },
                    other => {
                        self.expr(other, None)?;
                        self.emit(Op::LoadBool { d, b: true });
                    }
                }
                self.f().next = save;
                Ok(d)
            }
            Expr::Unary(op, x) => {
                let d = d!();
                let save = self.f().next;
                let a = match &**x {
                    // `typeof undeclared` is "undefined", not a ReferenceError: read it as a property
                    Expr::Ident(n)
                        if *op == "typeof"
                            && self.lexical(n).is_none()
                            && matches!(self.place(n)?, Place::Global(_)) =>
                    {
                        let k = self.konst(self.vm.global)?;
                        let o = self.temp()?;
                        self.emit(Op::LoadK { d: o, k });
                        let ic = self.vm.new_ic(n);
                        self.emit(Op::GetProp { d: o, o, ic });
                        o
                    }
                    x => self.expr(x, None)?,
                };
                self.emit(match *op {
                    "void" => Op::LoadUndef { d },
                    "-" => Op::Neg { d, a },
                    "!" => Op::Not { d, a },
                    "~" => Op::BitNot { d, a },
                    "tostring" => Op::ToStr { d, a },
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
                if matches!(*op, "instanceof" | "in") {
                    let a = self.operand(l, r)?;
                    let b = self.expr(r, None)?;
                    self.emit(if *op == "in" {
                        Op::In { d, a, b }
                    } else {
                        Op::InstOf { d, a, b }
                    });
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
            Expr::Seq(items) => {
                let (last, init) = items.split_last().ok_or("internal: empty sequence")?;
                let save = self.f().next;
                for x in init {
                    self.expr_stmt(x)?;
                    self.f().next = save;
                }
                self.expr(last, dst)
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
    /// append array-literal elements or call arguments to the array in `d`
    fn direct_eval(&mut self, e: &DirectEval, dst: Option<u16>) -> R<u16> {
        let spread = e.args.iter().any(|a| matches!(a, Expr::Spread(_)));
        if !spread && e.args.len() > 200 {
            return Err("too many arguments".into());
        }
        let d = match dst {
            Some(d) => d,
            None => self.temp()?,
        };
        let save = self.f().next;
        let argc = if spread {
            1
        } else {
            e.args.len().max(1) as u16
        };
        let a = self.temps(2 + argc)?;
        self.expr_into(&e.callee, a)?;
        self.expr_into(&e.this, a + 1)?;
        // `eval(...list)` evaluates the first element of the list
        let mut list = None;
        if spread {
            let s = self.temps(2)?;
            self.emit(Op::NewArr { d: s });
            self.push_items(s, &e.args)?;
            let k = self.konst(Value::num(0.0))?;
            self.emit(Op::LoadK { d: s + 1, k });
            self.emit(Op::GetElem {
                d: a + 2,
                o: s,
                k: s + 1,
            });
            list = Some(s);
        } else {
            if e.args.is_empty() {
                self.emit(Op::LoadUndef { d: a + 2 });
            }
            for (i, arg) in e.args.iter().enumerate() {
                self.expr_into(arg, a + 2 + i as u16)?;
                self.f().next = a + 2 + argc;
            }
        }
        let root_global = self.root.as_ref().map_or(false, |r| r.2);
        let here = self.fns.last().expect("function");
        let site = EvalSite {
            global: here.is_main || (root_global && self.fns.len() == 1),
            env_reg: here.env_reg,
            strict: here.strict,
            visible: e.visible.clone(),
            scope: e.scope.clone(),
            outer: self.fns.iter().map(Fs::snapshot).collect(),
        };
        let site = self.vm.add_eval_site(site)?;
        // skips the call when the callee is the real `eval`
        self.emit(Op::DirectEval { a, site });
        if let Some(s) = list {
            // the skipped instruction jumps over the ordinary call
            let call = self.emit(Op::Jmp { t: 0 });
            let done = self.emit(Op::Jmp { t: 0 });
            self.patch_here(vec![call])?;
            self.emit(Op::SpreadArgs { a, s });
            self.emit(Op::Call {
                d: a,
                a,
                argc: SPREAD,
                u: false,
            });
            self.patch_here(vec![done])?;
        } else {
            self.emit(Op::Call {
                d: a,
                a,
                argc: e.args.len() as u16,
                u: false,
            });
        }
        self.emit(Op::Move { d, s: a });
        self.f().next = save;
        Ok(d)
    }
    /// strict code cannot create a global by assigning to it
    fn check_declared(&mut self, ic: u16) {
        if self.f().strict {
            self.emit(Op::CheckGlobal { ic });
        }
    }
    fn push_items(&mut self, d: u16, items: &[Expr]) -> R<()> {
        for it in items {
            let save = self.f().next;
            match it {
                Expr::TrailingComma => {}
                Expr::Spread(x) => {
                    let r = self.expr(x, None)?;
                    self.emit(Op::Spread { a: d, s: r });
                }
                _ => {
                    let r = self.expr(it, None)?;
                    self.emit(Op::ArrPush { a: d, s: r });
                }
            }
            self.f().next = save;
        }
        Ok(())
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
        if let Expr::Arr(_) | Expr::Obj(_) = target {
            // the value of the expression is the right-hand side, which targets cannot change
            let v = self.temp()?;
            self.expr_into(val, v)?;
            let save = self.f().next;
            self.destructure(target, v, Mode::Assign)?;
            self.f().next = save;
            return self.finish_value(dst, v);
        }
        if let Expr::Ident(n) = target {
            match self.lexical(n) {
                // `const`, or a binding that may still be in its dead zone
                Some((konst, check)) if konst || check => {
                    let save = self.f().next;
                    if check && op != "=" {
                        self.expr(target, None)?;
                    }
                    let v = self.temp()?;
                    if op == "=" {
                        self.expr_into(val, v)?;
                    } else {
                        let cur = self.temp()?;
                        self.read(n, Some(cur))?;
                        let b = self.expr(val, None)?;
                        let o = Self::bin_op(bop, v, cur, b).ok_or("bad compound op")?;
                        self.emit(o);
                    }
                    if check {
                        let cur = self.temp()?;
                        self.read(n, Some(cur))?;
                        self.check_tdz(cur, n)?;
                    }
                    if konst {
                        self.emit(Op::ThrowConst);
                    } else {
                        self.store(n, v)?;
                    }
                    self.f().next = save.max(v + 1);
                    return self.finish_value(dst, v);
                }
                _ => {}
            }
        }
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
                    // after the right-hand side: what it throws comes first
                    if op == "=" {
                        self.check_declared(ic2);
                    }
                    self.emit(Op::SetGlobal { s: v, ic: ic2 });
                    let _ = save;
                    self.finish_value(dst, v)
                }
                Place::Env { hops, idx } => {
                    let v = if op == "=" {
                        self.expr(val, None)?
                    } else {
                        let cur = self.temp()?;
                        let e = self.env_at(hops)?;
                        self.emit(Op::GetEnv { d: cur, e, i: idx });
                        let b = self.expr(val, None)?;
                        let o = Self::bin_op(bop, cur, cur, b).ok_or("bad compound op")?;
                        self.emit(o);
                        cur
                    };
                    let e = self.env_at(hops)?;
                    self.emit(Op::SetEnv { e, i: idx, s: v });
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
            Expr::PrivGet(o, name) => {
                let obj = self.temp()?;
                self.expr_into(o, obj)?;
                let key = self.temp()?;
                self.expr_into(name, key)?;
                let v = if op == "=" {
                    self.expr(val, None)?
                } else {
                    let cur = self.temp()?;
                    self.emit(Op::PrivGet {
                        d: cur,
                        o: obj,
                        k: key,
                    });
                    let b = self.expr(val, None)?;
                    let o2 = Self::bin_op(bop, cur, cur, b).ok_or("bad compound op")?;
                    self.emit(o2);
                    cur
                };
                self.emit(Op::PrivSet {
                    o: obj,
                    k: key,
                    s: v,
                });
                self.finish_value(dst, v)
            }
            Expr::SuperRef(home, this, k) => {
                let (h, key) = self.super_ref(home, this, k)?;
                let v = if op == "=" {
                    self.expr(val, None)?
                } else {
                    let cur = self.temp()?;
                    self.emit(Op::SuperGet { d: cur, h, k: key });
                    let b = self.expr(val, None)?;
                    let o2 = Self::bin_op(bop, cur, cur, b).ok_or("bad compound op")?;
                    self.emit(o2);
                    cur
                };
                self.emit(Op::SuperSet { h, k: key, s: v });
                self.finish_value(dst, v)
            }
            _ => Err("invalid assignment target".into()),
        }
    }
    /// store register `v` into an assignment target (for-in variable)
    fn assign_from(&mut self, target: &Expr, v: u16) -> R<()> {
        match target {
            Expr::Arr(_) | Expr::Obj(_) => {
                // a copy: `v` may be a loop variable that the pattern assigns
                let t = self.temp()?;
                self.emit(Op::Move { d: t, s: v });
                self.destructure(target, t, Mode::Assign)?;
            }
            Expr::Ident(n) if self.lexical(n).map_or(false, |l| l.0 || l.1) => {
                let (konst, check) = self.lexical(n).unwrap_or_default();
                if check {
                    let cur = self.temp()?;
                    self.read(n, Some(cur))?;
                    self.check_tdz(cur, n)?;
                }
                if konst {
                    self.emit(Op::ThrowConst);
                } else {
                    self.store(n, v)?;
                }
            }
            Expr::Ident(n) => match self.place(n)? {
                Place::Local(r) => {
                    self.emit(Op::Move { d: r, s: v });
                }
                Place::Global(g) => {
                    let ic = self.vm.new_ic(&g);
                    self.check_declared(ic);
                    self.emit(Op::SetGlobal { s: v, ic });
                }
                Place::Env { hops, idx } => {
                    let e = self.env_at(hops)?;
                    self.emit(Op::SetEnv { e, i: idx, s: v });
                }
            },
            Expr::Member(o, name) => {
                let obj = self.expr_keep(o)?;
                let ic = self.vm.new_ic(name);
                self.emit(Op::SetProp { o: obj, s: v, ic });
            }
            Expr::Index(o, k) => {
                let obj = self.expr_keep(o)?;
                let key = self.expr_keep(k)?;
                self.emit(Op::SetElem {
                    o: obj,
                    k: key,
                    s: v,
                });
            }
            Expr::PrivGet(..) | Expr::SuperRef(..) => {
                let r = self.pattern_ref(target)?;
                self.store_ref(r, v, Mode::Assign)?;
            }
            _ => return Err("invalid for-in target".into()),
        }
        Ok(())
    }
    /// evaluate `super[key]`: the register of [home, this] and the key register
    fn super_ref(&mut self, home: &Expr, this: &Expr, key: &Expr) -> R<(u16, u16)> {
        let h = self.temps(2)?;
        // `this` first: an unbound `this` is an error before the key is evaluated
        self.expr_into(this, h + 1)?;
        self.expr_into(home, h)?;
        let k = self.temp()?;
        self.expr_into(key, k)?;
        Ok((h, k))
    }
    /// `super(...)`: construct the parent, bind `this`, then run the instance field initializers
    fn super_construct(&mut self, s: &SuperCtor, dst: Option<u16>) -> R<u16> {
        let d = match dst {
            Some(d) if d >= self.f().base => d,
            _ => self.temp()?,
        };
        let save = self.f().next;
        let spread = s.args.iter().any(|a| matches!(a, Expr::Spread(_)));
        let list = if spread { Some(self.temp()?) } else { None };
        let n = if spread { 0 } else { s.args.len() as u16 };
        if s.args.len() > 200 {
            return Err("too many arguments".into());
        }
        let a = self.temps(2 + n)?;
        // the parent is read before the arguments are evaluated
        let class = self.expr(&s.class, None)?;
        let ic = self.vm.new_ic("__proto__");
        self.emit(Op::GetProp { d: a, o: class, ic });
        self.expr_into(&s.new_target, a + 1)?;
        if let Some(list) = list {
            self.emit(Op::NewArr { d: list });
            self.push_items(list, &s.args)?;
            self.emit(Op::SpreadArgs { a, s: list });
            self.emit(Op::SuperNew { d, a, argc: SPREAD });
        } else {
            for (i, arg) in s.args.iter().enumerate() {
                self.expr_into(arg, a + 2 + i as u16)?;
                self.f().next = a + 2 + n;
            }
            self.emit(Op::SuperNew { d, a, argc: n });
        }
        let cur = self.temp()?;
        self.read(&s.this, Some(cur))?;
        self.emit(Op::BindThisOnce { s: cur });
        self.store(&s.this, d)?;
        if let Some(f) = &s.fields {
            let init = self.temps(4)?;
            let (callee, args) = (init, init + 2);
            let ic = self.vm.new_ic("%init");
            self.emit(Op::GetGlobal { d: callee, ic });
            self.expr_into(f, args)?;
            self.emit(Op::Move { d: args + 1, s: d });
            self.emit(Op::Call {
                d: cur,
                a: callee,
                argc: 2,
                u: true,
            });
        }
        self.f().next = save;
        if let Some(t) = dst {
            if t != d {
                self.emit(Op::Move { d: t, s: d });
            }
            return Ok(t);
        }
        Ok(d)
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

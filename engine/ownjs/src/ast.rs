use crate::jsstr::JsString;
use std::rc::Rc;
#[derive(Debug, Clone)]
pub enum Expr {
    Num(f64),
    /// `yield x` / `yield* x` (true)
    Yield(Option<Box<Expr>>, bool),
    Await(Box<Expr>),
    Str(JsString),
    Bool(bool),
    Null,
    This,
    /// `new.target`
    NewTarget,
    /// `eval(..)` written as a call of the plain name `eval` (`scope::resolve` makes it)
    DirectEval(Box<DirectEval>),
    Ident(String),
    Arr(Vec<Expr>),
    /// an elision in an array literal (`[1,,3]`)
    Hole,
    /// `...x` in an array literal or an argument list
    Spread(Box<Expr>),
    /// marks a comma between a final `...x` and `]`: the literal ignores it, a pattern rejects it
    TrailingComma,
    Obj(Vec<Prop>),
    /// the frozen strings array a tagged template passes to its tag, one per site
    TemplateObj(Vec<Option<JsString>>, Vec<JsString>),
    Func(Rc<FuncDef>),
    /// a class expression; `classes::lower` (run by `scope::resolve`) rewrites it, the compiler never sees it
    Class(Box<ClassDef>),
    /// `obj.#name`; `name` includes the `#`
    PrivMember(Box<Expr>, String),
    /// `#name in obj`
    PrivIn(String, Box<Expr>),
    /// `super.x` / `super[x]`, as parsed (the key only)
    SuperMember(Box<Expr>),
    /// `super(...args)`, as parsed
    SuperCall(Vec<Expr>),
    /// lowered `obj.#name`: (object, the private name)
    PrivGet(Box<Expr>, Box<Expr>),
    /// lowered `super[key]`: (home object, this, key)
    SuperRef(Box<Expr>, Box<Expr>, Box<Expr>),
    /// lowered `super(...)` of a derived constructor
    SuperConstruct(Box<SuperCtor>),
    /// `this` of a derived constructor: a ReferenceError until `super()` ran
    CheckedThis(Box<Expr>),
    /// the value of a `this` that `super()` has not bound yet
    Uninit,
    Member(Box<Expr>, String),
    Index(Box<Expr>, Box<Expr>),
    Call(Box<Expr>, Vec<Expr>),
    Unary(&'static str, Box<Expr>),
    New(Box<Expr>, Vec<Expr>),
    Delete(Box<Expr>),
    Bin(&'static str, Box<Expr>, Box<Expr>),
    Logic(bool, Box<Expr>, Box<Expr>), // true = &&
    Cond(Box<Expr>, Box<Expr>, Box<Expr>),
    /// comma operator: every operand is evaluated, the value is the last one (always >= 2)
    Seq(Vec<Expr>),
    Assign(&'static str, Box<Expr>, Box<Expr>), // op "=" or "+=" etc.
    Update {
        prefix: bool,
        delta: i32,
        target: Box<Expr>,
    },
}
/// an object-literal member: kind 0 = init, 1 = getter, 2 = setter, 3 = `...value` (no key),
/// 4 = `name = default` (only valid once it became a pattern), 5 = comma after a final `...value`
#[derive(Debug, Clone)]
pub struct Prop {
    pub key: Key,
    pub val: Expr,
    pub kind: u8,
}
#[derive(Debug, Clone)]
pub enum Key {
    Name(JsString),
    Computed(Box<Expr>),
}
/// What a declaration binds. A pattern is the literal it was written as (`Expr::Arr` / `Expr::Obj`), checked by
/// the parser: elements are targets, `Assign("=", target, default)`, `Hole` or a final `Spread`.
#[derive(Debug, Clone)]
pub enum Binding {
    Name(String),
    Pattern(Box<Expr>),
}
impl Binding {
    /// every name this binds, in source order
    pub fn names(&self) -> Vec<&String> {
        let mut out = vec![];
        match self {
            Binding::Name(n) => out.push(n),
            Binding::Pattern(p) => pattern_names(p, &mut out),
        }
        out
    }
}
pub fn pattern_names<'a>(e: &'a Expr, out: &mut Vec<&'a String>) {
    match e {
        Expr::Ident(n) => out.push(n),
        Expr::Assign(_, t, _) | Expr::Spread(t) => pattern_names(t, out),
        Expr::Arr(v) => v.iter().for_each(|x| pattern_names(x, out)),
        Expr::Obj(v) => v.iter().for_each(|p| pattern_names(&p.val, out)),
        _ => {}
    }
}
#[derive(Debug, Clone)]
pub enum Stmt {
    Var(Vec<(Binding, Option<Expr>)>),
    /// `let` (false) / `const` (true); `scope::resolve` renames block-scoped names to be unique
    Lexical(bool, Vec<(Binding, Option<Expr>)>),
    Expr(Expr),
    If(Expr, Box<Stmt>, Option<Box<Stmt>>),
    For(Option<Box<Stmt>>, Option<Expr>, Option<Expr>, Box<Stmt>),
    While(Expr, Box<Stmt>),
    DoWhile(Box<Stmt>, Expr),
    Return(Option<Expr>),
    Break(Option<String>),
    Continue(Option<String>),
    Label(String, Box<Stmt>),
    Block(Vec<Stmt>),
    FuncDecl(Rc<FuncDef>),
    Throw(Expr),
    /// try { block } catch (param?) { handler } finally { cleanup }
    Try(
        Vec<Stmt>,
        Option<(Option<String>, Vec<Stmt>)>,
        Option<Vec<Stmt>>,
    ),
    /// for (var? target in obj) body; the Option is the `var` name to hoist
    ForIn(Option<String>, Expr, Expr, Box<Stmt>),
    /// for (var? target of iterable) body
    ForOf(Option<String>, Expr, Expr, Box<Stmt>),
    Switch(Expr, Vec<(Option<Expr>, Vec<Stmt>)>),
    /// `with (object) body`; `scope::resolve` lowers it, the compiler never sees it
    With(Box<Expr>, Box<Stmt>),
    Empty,
}
/// what kind of function a `FuncDef` compiles to
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FnKind {
    #[default]
    Plain,
    /// a class method, accessor or field initializer: no `prototype`, not a constructor
    Method,
    /// a class constructor: throws when called without `new`
    Ctor,
    /// the constructor of a class with `extends`
    Derived,
}
#[derive(Debug, Clone)]
pub struct ClassDef {
    /// the name bound inside the class body
    pub binding: Option<String>,
    /// the `name` property
    pub name: Option<String>,
    pub heritage: Option<Expr>,
    pub ctor: Option<Rc<FuncDef>>,
    pub elements: Vec<Element>,
}
#[derive(Debug, Clone)]
pub enum ElemKey {
    Name(JsString),
    Computed(Expr),
    /// includes the `#`
    Private(String),
}
#[derive(Debug, Clone)]
pub enum ElemKind {
    /// 0 method, 1 getter, 2 setter
    Method(u8, Rc<FuncDef>),
    Field(Option<Expr>),
    Block(Vec<Stmt>),
}
#[derive(Debug, Clone)]
pub struct Element {
    pub is_static: bool,
    pub key: ElemKey,
    pub kind: ElemKind,
}
#[derive(Debug, Clone)]
pub struct SuperCtor {
    /// the class constructor whose prototype is the parent
    pub class: Expr,
    pub new_target: Expr,
    pub args: Vec<Expr>,
    /// the `this` binding of the constructor
    pub this: String,
    /// the instance field initializer
    pub fields: Option<Expr>,
}
#[derive(Debug, Clone)]
pub struct FuncDef {
    pub name: Option<String>,
    pub params: Vec<String>,
    /// `...name` after the parameters
    pub rest: Option<String>,
    pub body: Vec<Stmt>,
    pub arrow: bool,
    /// the `length` property: parameters before the first default
    pub length: usize,
    /// leading statements of `body` (after its directives) that evaluate parameter defaults
    pub defaults: usize,
    pub kind: FnKind,
    /// for a class element: the hidden binding that holds its home object (`super.x`)
    pub home: Option<&'static str>,
    /// a class field initializer: `arguments` is an early error
    pub no_args: bool,
    pub is_gen: bool,
    pub is_async: bool,
}
#[derive(Debug, Clone)]
pub struct DirectEval {
    pub callee: Expr,
    pub args: Vec<Expr>,
    /// `this` as the code around the call reads it
    pub this: Expr,
    /// the block-scoped names visible at the call: source name -> the name `scope::resolve` gave it
    pub visible: Rc<crate::hash::HashMap<String, String>>,
    pub scope: Rc<EvalScope>,
}
/// an object environment around an `eval` call: that of a `with` statement, or the one that holds the names
/// sloppy `eval` code declared in a function
#[derive(Debug, Clone)]
pub struct EvalWith {
    /// the binding that holds the object
    pub name: String,
    pub eval_object: bool,
    /// names declared between the object and the call: they hide its properties
    pub shadow: Rc<crate::hash::HashSet<String>>,
}
#[derive(Debug, Clone, Default)]
pub struct EvalScope {
    /// outermost first
    pub withs: Vec<EvalWith>,
    /// where a `var` of sloppy code goes: the function's eval object, and the names the function declares
    pub target: Option<(String, Rc<crate::hash::HashSet<String>>)>,
}

use crate::jsstr::JsString;
use std::rc::Rc;
#[derive(Debug, Clone)]
pub enum Expr {
    Num(f64),
    Str(JsString),
    Bool(bool),
    Null,
    This,
    /// `new.target`
    NewTarget,
    Ident(String),
    Arr(Vec<Expr>),
    /// an elision in an array literal (`[1,,3]`)
    Hole,
    /// `...x` in an array literal or an argument list
    Spread(Box<Expr>),
    Obj(Vec<Prop>),
    /// the frozen strings array a tagged template passes to its tag, one per site
    TemplateObj(Vec<Option<JsString>>, Vec<JsString>),
    Func(Rc<FuncDef>),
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
/// an object-literal member: kind 0 = init, 1 = getter, 2 = setter, 3 = `...value` (no key)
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
#[derive(Debug, Clone)]
pub enum Stmt {
    Var(Vec<(String, Option<Expr>)>),
    /// `let` (false) / `const` (true); `scope::resolve` renames block-scoped names to be unique
    Lexical(bool, Vec<(String, Option<Expr>)>),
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
    Empty,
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
}

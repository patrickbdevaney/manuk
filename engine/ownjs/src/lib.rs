//! Own JS engine, first slice (FL.J1). Safe Rust only: `#![forbid(unsafe_code)]` — heap handles are
//! indices, so the GC module needs no `unsafe` either. No JIT. Subset: see docs/sprint/fl/OWN-JS.md.
#![forbid(unsafe_code)]
pub mod ast;
pub mod classes;
pub mod compiler;
pub mod gc;
pub mod jsstr;
pub mod lexer;
pub mod number;
pub mod parser;
pub mod regex;
pub mod scope;
pub mod value;
pub mod vm;
pub use vm::Vm;

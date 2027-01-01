//! Own JS engine, first slice (FL.J1). Safe Rust only: `#![forbid(unsafe_code)]` — heap handles are
//! indices, so the GC module needs no `unsafe` either. No JIT. Subset: see docs/sprint/fl/OWN-JS.md.
#![forbid(unsafe_code)]
pub mod ast;
pub mod classes;
pub mod compiler;
mod eval;
pub mod gc;
pub mod jsstr;
pub mod lexer;
pub mod number;
pub mod parser;
pub mod regex;
pub mod scope;
/// Maps keyed by names from the source, for the passes that hash every identifier (SipHash was ~9% of a realm
/// build). The seed is random per process: the names are page content, and fixed-seed Fx is easy to collide.
pub(crate) mod hash {
    use std::sync::OnceLock;
    #[derive(Clone, Copy, Default)]
    pub struct Seeded;
    impl std::hash::BuildHasher for Seeded {
        type Hasher = rustc_hash::FxHasher;
        fn build_hasher(&self) -> Self::Hasher {
            static SEED: OnceLock<usize> = OnceLock::new();
            let seed = SEED.get_or_init(|| {
                std::collections::hash_map::RandomState::new().hash_one(0u8) as usize
            });
            rustc_hash::FxHasher::with_seed(*seed)
        }
    }
    pub type HashMap<K, V> = std::collections::HashMap<K, V, Seeded>;
    pub type HashSet<T> = std::collections::HashSet<T, Seeded>;
}
pub mod value;
pub mod vm;
pub use vm::Vm;

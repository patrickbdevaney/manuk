#[path = "../engine.rs"]
#[allow(dead_code)]
mod engine;
use nova_vm::ecmascript::{GcAgent, RealmRoot};
type E = (GcAgent, RealmRoot);
fn warm() -> E { let mut a = engine::new_agent(); let r = a.create_default_realm(); (a, r) }
fn eval_str(e: &mut E, s: &str) -> String { engine::eval(&mut e.0, &e.1, s).unwrap() }
include!("../../../own-engine/fork_common.rs");

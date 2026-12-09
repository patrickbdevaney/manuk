use boa_engine::{Context, Source};
type E = Context;
fn warm() -> E { Context::default() }
fn eval_str(c: &mut E, s: &str) -> String {
    let v = c.eval(Source::from_bytes(s)).unwrap();
    v.to_string(c).unwrap().to_std_string_escaped()
}
include!("../../fork_common.rs");

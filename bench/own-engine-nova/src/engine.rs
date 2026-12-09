// Nova embedding shared by the bench bin and the fork bin: agent/realm, eval, job queue.
use nova_vm::ecmascript::{
    finish_loading_imported_module, parse_script, script_evaluation, Agent, AgentOptions, ExceptionType, GcAgent,
    GraphLoadingStateRecord, HostDefined, HostHooks, Job, ModuleRequest, RealmRoot, Referrer, String as JsStr,
};
use nova_vm::engine::{Bindable, NoGcScope};
use std::string::String as StdString;
use std::cell::RefCell;
use std::collections::VecDeque;

thread_local! { pub static JOBS: RefCell<VecDeque<Job>> = RefCell::new(VecDeque::new()); }
#[derive(Debug)]
struct Hooks;
impl HostHooks for Hooks {
    fn enqueue_generic_job(&self, job: Job) { JOBS.with(|j| j.borrow_mut().push_back(job)); }
    fn enqueue_promise_job(&self, job: Job) { JOBS.with(|j| j.borrow_mut().push_back(job)); }
    fn enqueue_timeout_job(&self, job: Job, _ms: u64) { JOBS.with(|j| j.borrow_mut().push_back(job)); }
    // Every import() rejects, as Boa's default (idle) module loader does; nova_vm's default hook is `unimplemented!()`.
    fn load_imported_module<'gc>(&self, agent: &mut Agent, referrer: Referrer<'gc>, req: ModuleRequest<'gc>, _h: Option<HostDefined>,
        payload: &mut GraphLoadingStateRecord<'gc>, gc: NoGcScope<'gc, '_>) {
        let e = agent.throw_exception_with_static_message(ExceptionType::TypeError, "module loading is not supported", gc);
        finish_loading_imported_module(agent, referrer, req, payload, Err(e), gc);
    }
}
static HOOKS: Hooks = Hooks;

pub fn new_agent() -> GcAgent { GcAgent::new(AgentOptions::default(), &HOOKS) }

/// Evaluate `src` in a realm; Ok(string value) or Err(error string).
pub fn eval(agent: &mut GcAgent, realm: &RealmRoot, src: &str) -> Result<StdString, StdString> {
    let src = src.to_string();
    agent.run_in_realm(realm, move |agent, mut gc| {
        let r = agent.current_realm(gc.nogc());
        let text = JsStr::from_string(agent, src, gc.nogc());
        let script = match parse_script(agent, text, r, false, None, gc.nogc()) {
            Ok(s) => s,
            Err(e) => return Err(format!("SyntaxError: {}", e.first().map(|d| d.message.to_string()).unwrap_or_default())),
        };
        match script_evaluation(agent, script.unbind(), gc.reborrow()) {
            Ok(v) => { let v = v.unbind(); Ok(v.to_string(agent, gc.reborrow()).map(|s| s.to_string_lossy(agent).to_string()).unwrap_or_else(|_| "<unstringifiable>".into())) }
            Err(e) => { let e = e.unbind(); Err(e.value().string_repr(agent, gc.reborrow()).to_string_lossy(agent).to_string()) }
        }
    })
}
pub fn drain_jobs(agent: &mut GcAgent, realm: &RealmRoot) {
    for _ in 0..100000 {
        let j = JOBS.with(|j| j.borrow_mut().pop_front());
        match j { Some(j) => agent.run_in_realm(realm, |a, gc| { let _ = j.run(a, gc); }), None => break }
    }
}


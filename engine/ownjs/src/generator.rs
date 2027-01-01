//! FL.J1.d.h: generators, async functions and async generators. An activation is the function's register frame
//! and `try` handlers, moved out of the register file at a `yield` / `await` (`Op::Yield`) into a heap cell and
//! moved back by `gen_resume`, which runs it as a nested interpreter run. The async drivers (promises,
//! the async-generator queue, the sync-to-async iterator wrapper) are in `promise.js`.
use super::*;
use crate::compiler::{ASYNC, GEN};
use crate::gc::GenState;

/// how `Op::Yield` left the frame
pub(super) struct Suspend {
    kind: u8,
    resume: u16,
    pc: u32,
    handlers: Vec<(u32, u32)>,
}
/// what `gen_resume` came back with (the values of `Op::Yield`'s `kind`)
const DONE: u8 = 0;
const YIELD_RAW: u8 = 3;
const STARTED: u8 = 4;
/// Every nested resume (a generator stepping a generator, an async function calling one) is a nested
/// interpreter run on the Rust stack, a few KB each: this many fit a 2 MB thread.
const MAX_RESUMES: u32 = 400;
/// completions a resumption carries
const NEXT: i32 = 0;
const RETURN: i32 = 1;
const THROW: i32 = 2;

impl Vm {
    /// `[[Prototype]]` of a generator / async function object
    pub(super) fn set_fn_kind_proto(&mut self, f: Value, fid: u32) {
        let flags = self.funcs[fid as usize].flags;
        if flags != 0 {
            let p = self.fn_kind_protos[flags as usize - 1];
            if p.is_obj() {
                self.heap.obj_mut(f.handle()).proto = p.handle();
            }
        }
    }
    /// the `prototype` property of a generator function: what its generator objects inherit from
    pub(super) fn define_gen_prototype(&mut self, h: u32, flags: u8) {
        let parent = if flags & ASYNC != 0 {
            self.async_gen_proto
        } else {
            self.gen_proto
        };
        let p = self.new_object();
        if parent.is_obj() {
            self.heap.obj_mut(p.handle()).proto = parent.handle();
        }
        let pa = self.a_prototype;
        self.define_own(h, pa, p, F_NOENUM | F_NOCFG);
    }
    /// `Op::Yield`: take the running frame off the stack; `gen_resume` saves its registers
    #[inline(never)]
    pub(super) fn suspend(&mut self, kind: u8, resume: u16, pc: u32) {
        let depth = self.frames.len();
        let mut handlers = vec![];
        while self
            .handlers
            .last()
            .map_or(false, |h| h.frames_len >= depth)
        {
            let h = self.handlers.pop().expect("handler");
            handlers.push((h.reg as u32, h.pc as u32));
        }
        handlers.reverse();
        self.frames.pop();
        self.suspended = Some(Suspend {
            kind,
            resume,
            pc,
            handlers,
        });
    }
    /// a call of a generator or async function: the generator object, or the function's promise
    pub(super) fn start_activation(
        &mut self,
        fid: u32,
        callee: Value,
        this: Value,
        args: &[Value],
    ) -> R<Value> {
        self.ready(fid)?;
        let (nregs, flags) = {
            let f = &self.funcs[fid as usize];
            (f.nregs as usize, f.flags)
        };
        let mut regs = vec![UNDEF; nregs.max(args.len() + 1) + 2];
        regs[0] = callee;
        regs[1] = this;
        regs[2..2 + args.len()].copy_from_slice(args);
        let mut proto = self.object_proto;
        if flags & GEN != 0 {
            let pa = self.a_prototype;
            self.fn_meta(callee.handle());
            proto = self.get_prop_slow(callee, pa, None)?;
            if !proto.is_obj() {
                proto = if flags & ASYNC != 0 {
                    self.async_gen_proto
                } else {
                    self.gen_proto
                };
            }
        }
        let state = GenState {
            status: 0,
            fid,
            pc: 0,
            resume: 0,
            regs,
            argc: args.len(),
            handlers: vec![],
        };
        let h = self
            .heap
            .alloc_obj(PLAIN_ROOT, Kind::Generator(Box::new(state)));
        self.heap.obj_mut(h).proto = proto.handle();
        let g = Value::obj(h);
        if flags & GEN != 0 {
            // parameter initializers run now, and throw to the caller
            self.gen_resume(g, NEXT, UNDEF)?;
            return Ok(g);
        }
        let run = self
            .get_global("%asyncRun")
            .ok_or("TypeError: async functions need the prelude")?;
        self.call_value(run, UNDEF, &[g])
    }
    fn gen_state(&mut self, g: Value) -> Option<&mut GenState> {
        if !g.is_obj() {
            return None;
        }
        match &mut self.heap.obj_mut(g.handle()).kind {
            Kind::Generator(s) => Some(s),
            _ => None,
        }
    }
    /// the function flags of a generator object, and its status
    fn gen_info(&mut self, g: Value) -> Option<(u8, u8)> {
        let (fid, status) = self.gen_state(g).map(|s| (s.fid, s.status))?;
        Some((self.funcs[fid as usize].flags, status))
    }
    fn gen_close(&mut self, g: Value) {
        if let Some(s) = self.gen_state(g) {
            s.status = 3;
            s.regs = vec![];
            s.handlers = vec![];
        }
    }
    /// run the activation `g` (not running, not finished) until it suspends or returns
    fn gen_resume(&mut self, g: Value, mode: i32, v: Value) -> R<(u8, Value)> {
        if self.frames.len() >= MAX_DEPTH || self.resumes >= MAX_RESUMES {
            return Err("RangeError: Maximum call stack size exceeded".into());
        }
        let Some(s) = self.gen_state(g) else {
            return Err("TypeError: not a generator".into());
        };
        if s.status >= 2 {
            return Err("TypeError: Generator is already running".into());
        }
        // status 1: suspended where a value is expected
        let receive = (s.status == 1).then_some(s.resume as usize);
        let (fid, pc, argc) = (s.fid, s.pc as usize, s.argc);
        let saved = std::mem::take(&mut s.regs);
        let handlers = std::mem::take(&mut s.handlers);
        s.status = 2;
        let top = self.cur_top;
        let base = top + 2;
        let nregs = self.funcs[fid as usize].nregs as usize;
        self.ensure(top + saved.len() + nregs + 2);
        self.regs[top] = g;
        self.regs[top + 1..top + 1 + saved.len()].copy_from_slice(&saved);
        if let Some(d) = receive {
            self.regs[base + d] = v;
            self.regs[base + d + 1] = Value::int(mode);
        }
        self.argc = argc;
        let floor = self.handlers.len();
        let depth = self.frames.len();
        self.frames.push(Frame {
            fid,
            pc: 0,
            base: top,
            ret: top,
            construct: false,
            stop: true,
            nt: UNDEF,
        });
        for (reg, pc) in handlers {
            self.handlers.push(Handler {
                frames_len: depth + 1,
                fid,
                base,
                reg: reg as usize,
                pc: pc as usize,
            });
        }
        self.resumes += 1;
        let res = self.exec(fid, base, pc, false);
        let res = self.unwind_to(floor, res);
        self.resumes -= 1;
        self.cur_top = top;
        let Some(sus) = self.suspended.take() else {
            self.frames.truncate(depth);
            self.gen_close(g);
            return res.map(|v| (DONE, v));
        };
        let value = res?;
        let regs = self.regs[top + 1..top + 1 + saved.len()].to_vec();
        let s = self.gen_state(g).expect("generator");
        s.status = if sus.kind == STARTED { 0 } else { 1 };
        (s.pc, s.resume, s.regs, s.handlers) = (sus.pc, sus.resume, regs, sus.handlers);
        Ok((sus.kind, value))
    }
    /// `%GeneratorPrototype%.next / return / throw`
    fn gen_method(&mut self, this: Value, v: Value, mode: i32) -> R<Value> {
        let Some((GEN, status)) = self.gen_info(this) else {
            return Err("TypeError: not a generator object".into());
        };
        if status == 2 {
            return Err("TypeError: Generator is already running".into());
        }
        if status == 3 || (status == 0 && mode != NEXT) {
            self.gen_close(this);
            return match mode {
                NEXT => self.iter_result(UNDEF, true),
                RETURN => self.iter_result(v, true),
                _ => {
                    self.thrown = Some(v);
                    Err(format!("Uncaught {}", self.to_string(v)))
                }
            };
        }
        match self.gen_resume(this, mode, v)? {
            (YIELD_RAW, r) => Ok(r),
            (kind, r) => self.iter_result(r, kind == DONE),
        }
    }

    /// GetIterator(v, async): a sync iterable is wrapped (`%asyncFromSync`)
    #[inline(never)]
    pub(super) fn get_async_iterator(&mut self, v: Value) -> R<(Value, Value)> {
        let m = if v.is_undef() || v.is_null() {
            UNDEF
        } else {
            let a = self.wk.async_iterator;
            self.get_prop_slow(v, a, None)?
        };
        let it = if m.is_undef() || m.is_null() {
            let (it, next) = self.get_iterator(v)?;
            let wrap = self
                .get_global("%asyncFromSync")
                .ok_or("TypeError: async iteration needs the prelude")?;
            self.call_value(wrap, UNDEF, &[it, next])?
        } else {
            self.call_value(m, v, &[])?
        };
        if !it.is_obj() {
            return Err(
                "TypeError: Result of the Symbol.asyncIterator method is not an object".into(),
            );
        }
        let mark = self.roots.len();
        self.roots.push(it);
        let a = self.intern("next");
        let next = self.get_prop_slow(it, a, None);
        self.roots.truncate(mark);
        Ok((it, next?))
    }
    fn method_of(&mut self, o: Value, name: &str) -> R<Option<Value>> {
        let a = self.intern(name);
        let f = self.get_prop_slow(o, a, None)?;
        Ok((!(f.is_undef() || f.is_null())).then_some(f))
    }
    /// one `yield*` step: registers `d` (received value) and `d + 1` (completion), `at` (iterator, next)
    #[inline(never)]
    pub(super) fn deleg_call(&mut self, d: usize, at: usize) -> R<()> {
        let (v, mode) = (self.regs[d], self.regs[d + 1].as_int());
        let (it, next) = (self.regs[at], self.regs[at + 1]);
        let r = match mode {
            NEXT => self.call_value(next, it, &[v])?,
            THROW => match self.method_of(it, "throw")? {
                Some(f) => self.call_value(f, it, &[v])?,
                None => {
                    self.iter_close(it, false)?;
                    return Err("TypeError: The iterator does not provide a 'throw' method".into());
                }
            },
            _ => match self.method_of(it, "return")? {
                Some(f) => self.call_value(f, it, &[v])?,
                None => {
                    // no `return`: the generator returns the value it was given
                    self.regs[d + 1] = Value::int(NO_RETURN);
                    return Ok(());
                }
            },
        };
        self.regs[d] = r;
        Ok(())
    }
    /// look at the result of `deleg_call`: `d + 1` becomes 0 (yield `d` on), 1 (done) or 2 (return `d`)
    #[inline(never)]
    pub(super) fn deleg_done(&mut self, d: usize, asynch: bool) -> R<()> {
        let mode = self.regs[d + 1].as_int();
        if mode == NO_RETURN {
            self.regs[d + 1] = Value::int(2);
            return Ok(());
        }
        let r = self.regs[d];
        if !r.is_obj() {
            return Err("TypeError: Iterator result is not an object".into());
        }
        let (ad, av) = (self.intern("done"), self.intern("value"));
        let done = self.get_prop_slow(r, ad, None)?;
        let done = self.truthy(done);
        // a sync generator passes an unfinished result object through untouched
        if done || asynch {
            self.regs[d] = self.get_prop_slow(r, av, None)?;
        }
        self.regs[d + 1] = Value::int(match (done, mode) {
            (false, _) => 0,
            (true, RETURN) => 2,
            (true, _) => 1,
        });
        Ok(())
    }
    /// `for await`: the awaited result in `d`; false when done
    #[inline(never)]
    pub(super) fn async_step(&mut self, d: usize, at: usize) -> R<bool> {
        let r = self.regs[d];
        if !r.is_obj() {
            return Err("TypeError: Iterator result is not an object".into());
        }
        let (ad, av) = (self.intern("done"), self.intern("value"));
        let done = self.get_prop_slow(r, ad, None)?;
        if self.truthy(done) {
            return Ok(false);
        }
        self.regs[d] = self.get_prop_slow(r, av, None)?;
        self.regs[at + 1] = self.regs[at + 2];
        Ok(true)
    }
    /// `Op::Call` of a generator or async function: callee at register `at`, then `this` and `argc` arguments
    #[inline(never)]
    pub(super) fn call_suspendable(&mut self, at: usize, argc: usize) -> R<Value> {
        let (callee, this) = (self.regs[at], self.regs[at + 1]);
        let args = self.regs[at + 2..at + 2 + argc].to_vec();
        self.call_value(callee, this, &args)
    }
    #[cold]
    #[inline(never)]
    pub(super) fn resume_throw(&mut self, v: Value) -> String {
        self.thrown = Some(v);
        format!("Uncaught {}", self.to_string(v))
    }
    /// `Op::AsyncNext`: the iterator is not closable until the step's result is in
    #[inline(never)]
    pub(super) fn async_next(&mut self, d: usize, at: usize) -> R<()> {
        let (iter, next) = (self.regs[at], self.regs[at + 1]);
        self.regs[at + 2] = next;
        self.regs[at + 1] = UNDEF;
        self.regs[d] = self.call_value(next, iter, &[])?;
        Ok(())
    }
    /// `Op::AsyncClose`
    #[inline(never)]
    pub(super) fn async_close(&mut self, d: usize, at: usize, quiet: bool) -> R<()> {
        self.regs[d] = UNDEF;
        if !self.regs[at + 1].is_undef() {
            self.regs[at + 1] = UNDEF;
            let thrown = self.thrown;
            match self.async_return(self.regs[at]) {
                Ok(v) => self.regs[d] = v,
                Err(e) if !quiet => return Err(e),
                Err(_) => self.thrown = thrown,
            }
        }
        Ok(())
    }
    /// AsyncIteratorClose's call; the caller awaits what it returns
    #[inline(never)]
    fn async_return(&mut self, it: Value) -> R<Value> {
        let frames = self.frames.len();
        let r = match self.method_of(it, "return") {
            Ok(Some(f)) => self.call_value(f, it, &[]),
            Ok(None) => Ok(UNDEF),
            Err(e) => Err(e),
        };
        if r.is_err() {
            self.frames.truncate(frames);
        }
        r
    }

    /// the prototypes of the generator and async kinds (after `init_symbols`, before the preludes)
    pub(super) fn init_generators(&mut self) {
        let iterator_proto = self.heap.obj(self.array_iter_proto.handle()).proto;
        let (op, fp) = (self.object_proto.handle(), self.function_proto.handle());
        let child = |vm: &mut Vm, parent: u32| {
            let p = vm.new_object();
            vm.heap.obj_mut(p.handle()).proto = parent;
            vm.roots.push(p);
            p
        };
        let gp = child(self, iterator_proto);
        let aip = child(self, op);
        let agp = child(self, aip.handle());
        self.gen_proto = gp;
        self.async_gen_proto = agp;
        for (name, len, f) in [
            ("next", 1, n_gen_next as Native),
            ("return", 1, n_gen_return),
            ("throw", 1, n_gen_throw),
        ] {
            self.str_method(gp, name, len, f);
        }
        self.tag(gp, "Generator");
        self.tag(agp, "AsyncGenerator");
        let ai = self.wk.async_iterator;
        self.sym_method(aip, ai, "[Symbol.asyncIterator]", 0, n_identity);
        let pa = self.a_prototype;
        let ac = self.intern("constructor");
        let kinds: [(&str, Value, Native); 3] = [
            ("GeneratorFunction", gp, n_no_dynamic),
            ("AsyncFunction", UNDEF, n_no_dynamic),
            ("AsyncGeneratorFunction", agp, n_no_dynamic),
        ];
        for (i, (name, instance_proto, f)) in kinds.into_iter().enumerate() {
            let p = child(self, fp);
            self.fn_kind_protos[i] = p;
            let ctor = self.builtin_fn(name, 1, f);
            self.methods.remove(&(self.natives.len() as u32 - 1));
            self.roots.push(ctor);
            self.define_own(ctor.handle(), pa, p, F_RO | F_NOENUM | F_NOCFG);
            self.define_own(p.handle(), ac, ctor, F_RO | F_NOENUM);
            self.tag(p, name);
            if instance_proto.is_obj() {
                self.define_own(p.handle(), pa, instance_proto, F_RO | F_NOENUM);
                self.define_own(instance_proto.handle(), ac, p, F_RO | F_NOENUM);
            }
        }
        let g = self.global;
        self.hide(g, "%AsyncGeneratorPrototype%", agp);
        for (name, f) in [
            ("%genResume", n_resume as Native),
            ("%genState", n_state),
            ("%genClose", n_close),
        ] {
            let nf = self.native(f);
            self.hide(g, name, nf);
        }
    }
}
/// `yield*`: `return` was requested and the iterator has none
const NO_RETURN: i32 = 4;

fn n_gen_next(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let v = arg(vm, b, c, 0);
    vm.gen_method(this, v, NEXT)
}
fn n_gen_return(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let v = arg(vm, b, c, 0);
    vm.gen_method(this, v, RETURN)
}
fn n_gen_throw(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let v = arg(vm, b, c, 0);
    vm.gen_method(this, v, THROW)
}
fn n_identity(_vm: &mut Vm, this: Value, _b: usize, _c: usize) -> R<Value> {
    Ok(this)
}
fn n_no_dynamic(_vm: &mut Vm, _t: Value, _b: usize, _c: usize) -> R<Value> {
    Err("EvalError: creating functions from strings is not supported".into())
}
/// `%genResume(activation, completion, value)` -> `[how it left, value]`
fn n_resume(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let (g, mode, v) = (arg(vm, b, c, 0), arg(vm, b, c, 1), arg(vm, b, c, 2));
    let (kind, value) = vm.gen_resume(g, mode.as_int(), v)?;
    Ok(vm.new_array(vec![Value::int(kind as i32), value]))
}
/// `%genState(x)`: the status of an async generator object, -1 for anything else
fn n_state(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let g = arg(vm, b, c, 0);
    Ok(Value::int(match vm.gen_info(g) {
        Some((flags, status)) if flags == GEN | ASYNC => status as i32,
        _ => -1,
    }))
}
fn n_close(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let g = arg(vm, b, c, 0);
    vm.gen_close(g);
    Ok(UNDEF)
}

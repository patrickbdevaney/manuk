//! Register-bytecode interpreter with hidden classes (shapes) and per-instruction inline caches.
use crate::ast::FnKind;
use crate::compiler::{compile_lazy, compile_script, Func, Op, LAZY, SPREAD};
use crate::gc::{Dict, Heap, Kind, NIL};
use crate::jsstr::JsString;
use crate::number;
use crate::value::*;
use std::collections::HashMap;
use std::rc::Rc;
#[path = "builtins.rs"]
mod builtins;
#[path = "class_rt.rs"]
mod class_rt;
#[path = "generator.rs"]
mod generator;
#[path = "intrinsics.rs"]
mod intrinsics;
#[path = "proxy.rs"]
mod proxy;
#[path = "symbol.rs"]
mod symbol;
#[path = "typed.rs"]
mod typed;

pub struct Ic {
    pub atom: u32,
    pub shape: u32,
    pub slot: u32,
    pub new_shape: u32,
    pub proto: bool,
}
pub struct Shape {
    pub keys: Vec<u32>,
    pub trans: HashMap<u32, u32>,
}
const NO: u32 = u32::MAX;
const DICT: u32 = u32::MAX - 1;
const PLAIN_ROOT: u32 = 0;
const ARRAY_ROOT: u32 = 1;
const MAX_INLINE: usize = 128;
/// property attribute bits (an absent entry = writable, enumerable, configurable data property)
const F_RO: u8 = 1;
const F_NOENUM: u8 = 2;
const F_NOCFG: u8 = 4;
/// the slot holds an accessor cell: an Array-kind object [getter, setter]
const F_ACC: u8 = 8;
const MAX_DEPTH: usize = 6000;
type R<T> = Result<T, String>;
pub type Native = fn(&mut Vm, Value, usize, usize) -> R<Value>;
/// A function the embedder provides to script: (vm, this, args). `Err("TypeError: ...")` is thrown as that error.
pub type HostFn = Rc<dyn Fn(&mut Vm, Value, &[Value]) -> Result<Value, String>>;

/// Trampoline for every host function: a native finds its callee two registers below the arguments.
fn host_call(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let callee = vm.regs[b - 2];
    let f = vm
        .host_fns
        .get(&callee.handle())
        .cloned()
        .ok_or("TypeError: not a function")?;
    let args = vm.regs[b..b + c].to_vec();
    f(vm, this, &args)
}

struct Frame {
    /// caller's function id; `pc` is absolute in `Vm::code`
    fid: u32,
    pc: usize,
    base: usize,
    ret: usize,
    /// the callee being entered was started by `new`: a non-object return yields its `this`
    construct: bool,
    /// a native re-entered the interpreter (getter/setter call): returning from this frame ends that nested run
    stop: bool,
    /// `new.target` of a construct frame, undefined otherwise
    nt: Value,
}
struct Handler {
    /// frames.len() when installed: the unwinder truncates the frame stack back to this
    frames_len: usize,
    fid: u32,
    base: usize,
    /// register (relative to base) that receives the exception, and where the handler resumes
    reg: usize,
    pc: usize,
}
pub struct Vm {
    pub heap: Heap,
    /// argument count of the latest function entry, read by `Op::Arguments`
    argc: usize,
    /// argument count copied by the latest `Op::SpreadArgs`, for the call right after it
    spread_n: usize,
    handlers: Vec<Handler>,
    /// the value of the throw statement currently unwinding (internal errors carry only a message)
    thrown: Option<Value>,
    /// set by `Op::Yield` for the `gen_resume` that is about to receive the frame's exit
    suspended: Option<generator::Suspend>,
    /// `gen_resume`s on the Rust stack
    resumes: u32,
    /// prototypes of generator / async-generator objects and of the three kinds of function objects
    gen_proto: Value,
    async_gen_proto: Value,
    fn_kind_protos: [Value; 3],
    error_protos: Vec<Value>,
    atoms: Vec<JsString>,
    atom_map: HashMap<JsString, u32>,
    /// atoms that are symbols, with their descriptions
    syms: HashMap<u32, Option<JsString>>,
    /// `Symbol.for` keys
    sym_registry: HashMap<JsString, u32>,
    wk: symbol::Wk,
    symbol_proto: Value,
    /// `Symbol`: a constructor to the language although `new Symbol` throws
    symbol_ctor: Value,
    array_iter_proto: Value,
    string_iter_proto: Value,
    shapes: Vec<Shape>,
    pub(crate) ics: Vec<Ic>,
    pub(crate) funcs: Vec<Rc<Func>>,
    /// property name -> the inline caches for it
    ic_sites: HashMap<u32, Vec<u32>>,
    /// every compiled function's bytecode, back to back (Func::start); append-only, so a pc stays valid
    /// across nested compiles and a call/return moves no refcounts
    code: Vec<Op>,
    func_objs: HashMap<u32, Value>,
    pub(crate) regs: Vec<Value>,
    frames: Vec<Frame>,
    pub(crate) global: Value,
    array_proto: Value,
    string_proto: Value,
    object_proto: Value,
    function_proto: Value,
    number_proto: Value,
    boolean_proto: Value,
    rng: u64,
    /// top-level `let`/`const` of earlier scripts: name -> is const
    pub(crate) lex_globals: HashMap<String, bool>,
    a_prototype: u32,
    a_dunder: u32,
    a_length: u32,
    /// arrays currently being joined: a cycle stringifies as empty instead of recursing
    joining: Vec<u32>,
    a_name: u32,
    natives: Vec<Native>,
    /// embedder functions, keyed by the function object's heap handle (rooted, so never reused)
    host_fns: HashMap<u32, HostFn>,
    /// the intrinsic `eval`: a call of it by that name is direct
    pub(crate) eval_fn: Value,
    pub(crate) eval_sites: Vec<Rc<crate::compiler::EvalSite>>,
    /// compiled `eval` code without functions in it, by (direct call site, source)
    pub(crate) eval_cache: HashMap<(Option<u16>, String), Rc<crate::eval::Compiled>>,
    /// `eval` calls running now (each one nests the interpreter on the native stack)
    pub(crate) eval_depth: u32,
    /// `eval` compilations so far (numbers their renamed block bindings)
    pub(crate) eval_seq: u64,
    /// ids of the natives that are methods: `new` on them is a TypeError
    methods: std::collections::HashSet<u32>,
    roots: Vec<Value>,
    pub gc_runs: usize,
    /// some property has attribute bits or is an accessor: only then do reads/writes pay for the checks
    special: bool,
    /// atoms that were ever an accessor: adding one is never cached, a prototype's setter must see it
    accessor_atoms: std::collections::HashSet<u32>,
    /// the last private name handed out by a class evaluation
    private_names: u32,
    /// first register above the running frame: where a native-initiated call may place its frame
    cur_top: usize,
    /// compiled regular expressions, keyed by (source, flags)
    re_cache: HashMap<(JsString, String), Rc<crate::regex::Regex>>,
    /// UTF-16 units of the last string a regex ran on (dropped at GC: the handle may be reused)
    re_text: Option<(u32, Rc<Vec<u16>>)>,
}

impl Vm {
    pub fn new() -> Vm {
        let mut vm = Vm {
            heap: Heap::new(),
            spread_n: 0,
            host_fns: HashMap::new(),
            eval_fn: UNDEF,
            eval_sites: vec![],
            eval_cache: HashMap::new(),
            eval_depth: 0,
            eval_seq: 0,
            handlers: vec![],
            thrown: None,
            suspended: None,
            resumes: 0,
            gen_proto: UNDEF,
            async_gen_proto: UNDEF,
            fn_kind_protos: [UNDEF; 3],
            error_protos: vec![],
            atoms: vec![],
            atom_map: HashMap::new(),
            syms: HashMap::new(),
            sym_registry: HashMap::new(),
            wk: Default::default(),
            symbol_proto: UNDEF,
            symbol_ctor: UNDEF,
            array_iter_proto: UNDEF,
            string_iter_proto: UNDEF,
            shapes: vec![
                Shape {
                    keys: vec![],
                    trans: HashMap::new(),
                },
                Shape {
                    keys: vec![],
                    trans: HashMap::new(),
                },
            ],
            ics: vec![],
            ic_sites: Default::default(),
            funcs: vec![],
            code: vec![],
            func_objs: HashMap::new(),
            regs: vec![UNDEF; 4096],
            frames: vec![],
            global: UNDEF,
            array_proto: UNDEF,
            string_proto: UNDEF,
            object_proto: UNDEF,
            function_proto: UNDEF,
            number_proto: UNDEF,
            boolean_proto: UNDEF,
            rng: 0x2545F4914F6CDD1D,
            a_prototype: 0,
            a_dunder: 0,
            a_length: 0,
            joining: vec![],
            a_name: 0,
            natives: vec![],
            methods: Default::default(),
            roots: vec![],
            gc_runs: 0,
            special: false,
            accessor_atoms: Default::default(),
            private_names: 0,
            argc: 0,
            lex_globals: HashMap::new(),
            cur_top: 0,
            re_cache: HashMap::new(),
            re_text: None,
        };
        vm.a_prototype = vm.intern("prototype");
        vm.a_dunder = vm.intern("__proto__");
        vm.a_length = vm.intern("length");
        vm.a_name = vm.intern("name");
        vm.object_proto = vm.new_object();
        vm.global = vm.new_object();
        vm.array_proto = vm.new_object();
        vm.string_proto = vm.new_object();
        let (g, ap, sp, op) = (vm.global, vm.array_proto, vm.string_proto, vm.object_proto);
        vm.heap.obj_mut(ap.handle()).proto = op.handle();
        vm.roots.extend([g, ap, sp, op]);
        let objf = vm.native(intrinsics::n_object);
        let pa = vm.a_prototype;
        vm.set_prop(objf, pa, op);
        vm.set_global("Object", objf);
        vm.set_global("undefined", UNDEF);
        vm.set_global("NaN", Value::dbl(f64::NAN));
        vm.set_global("Infinity", Value::dbl(f64::INFINITY));
        vm.init_errors();
        let math = vm.new_object();
        vm.set_global("Math", math);
        for (o, n, f) in [
            (sp, "charCodeAt", n_char_code_at as Native),
            (sp, "charAt", n_char_at),
            (sp, "indexOf", n_index_of),
            (sp, "split", n_split),
            (math, "floor", n_floor),
            (math, "sqrt", n_sqrt),
            (math, "abs", n_abs),
            (math, "max", n_max),
            (math, "min", n_min),
        ] {
            let nf = vm.native(f);
            vm.methods.insert(vm.natives.len() as u32 - 1);
            let a = vm.intern(n);
            vm.set_prop(o, a, nf);
        }
        vm.init_builtins();
        vm
    }
    #[inline(always)]
    fn argc_of(&self, argc: u16) -> usize {
        if argc == SPREAD {
            self.spread_n
        } else {
            argc as usize
        }
    }
    fn native(&mut self, f: Native) -> Value {
        self.natives.push(f);
        let id = (self.natives.len() - 1) as u32;
        let h = self.heap.alloc_obj(PLAIN_ROOT, Kind::Native(id));
        Value::obj(h)
    }
    /// Define a global function backed by Rust: the embedding seam (writable, configurable, non-enumerable).
    pub fn define_host_fn(
        &mut self,
        name: &str,
        f: impl Fn(&mut Vm, Value, &[Value]) -> Result<Value, String> + 'static,
    ) {
        let v = self.native(host_call);
        self.roots.push(v);
        self.host_fns.insert(v.handle(), Rc::new(f));
        let text = self.new_string(name.to_string());
        self.hide(v, "name", text);
        let g = self.global;
        self.hide(g, name, v);
    }
    pub fn intern(&mut self, s: &str) -> u32 {
        self.intern_js(&JsString::from(s))
    }
    pub(crate) fn intern_js(&mut self, s: &JsString) -> u32 {
        if let Some(a) = self.atom_map.get(s) {
            return *a;
        }
        self.atoms.push(s.clone());
        let a = (self.atoms.len() - 1) as u32;
        self.atom_map.insert(s.clone(), a);
        a
    }
    pub fn new_ic(&mut self, name: &str) -> u16 {
        self.new_ic_js(&JsString::from(name))
    }
    pub(crate) fn new_ic_js(&mut self, name: &JsString) -> u16 {
        let atom = self.intern_js(name);
        self.ics.push(Ic {
            atom,
            shape: NO,
            slot: 0,
            new_shape: NO,
            proto: false,
        });
        let at = (self.ics.len() - 1) as u32;
        self.ic_sites.entry(atom).or_default().push(at);
        (self.ics.len() - 1).min(65535) as u16 // >65535 inline caches in one program is rejected by `eval`
    }
    pub fn new_string(&mut self, s: impl Into<JsString>) -> Value {
        Value::str(self.heap.alloc_str(s))
    }
    pub fn add_func(&mut self, mut f: Func, code: Vec<Op>) -> u32 {
        f.start = self.code.len() as u32;
        self.code.extend(code);
        self.funcs.push(Rc::new(f));
        (self.funcs.len() - 1) as u32
    }
    /// a function whose body is compiled on the first call
    pub(crate) fn add_stub(&mut self, f: Func) -> u32 {
        self.funcs.push(Rc::new(f));
        (self.funcs.len() - 1) as u32
    }
    /// compile `fid` if it has not been: every path that runs a function's code or reads `nregs` comes first here
    #[inline]
    pub(super) fn ready(&mut self, fid: u32) -> R<()> {
        if self.funcs[fid as usize].start != LAZY {
            return Ok(());
        }
        self.compile_now(fid)
    }
    #[cold]
    fn compile_now(&mut self, fid: u32) -> R<()> {
        let Some(lazy) = self.funcs[fid as usize].lazy.clone() else {
            return Err("internal: function without a body".into());
        };
        let ic_before = self.ics.len();
        let (mut f, code) = compile_lazy(self, &lazy)?;
        if self.ics.len() > 65535 {
            self.ics.truncate(ic_before);
            return Err("RangeError: program too large: more than 65535 property sites".into());
        }
        f.start = self.code.len() as u32;
        self.code.extend(code);
        self.funcs[fid as usize] = Rc::new(f);
        Ok(())
    }
    /// functions compiled and functions still waiting for their first call (for tests)
    pub fn function_counts(&self) -> (usize, usize) {
        let lazy = self.funcs.iter().filter(|f| f.start == LAZY).count();
        (self.funcs.len() - lazy, lazy)
    }
    pub fn func_object(&mut self, id: u32) -> Value {
        if let Some(v) = self.func_objs.get(&id) {
            return *v;
        }
        let v = Value::obj(self.heap.alloc_obj(PLAIN_ROOT, Kind::Func(id)));
        self.set_fn_kind_proto(v, id);
        self.func_objs.insert(id, v);
        self.roots.push(v);
        v
    }
    /// an object with no prototype
    pub(crate) fn new_bare_object(&mut self) -> Value {
        Value::obj(self.heap.alloc_obj(PLAIN_ROOT, Kind::Plain))
    }
    fn new_object(&mut self) -> Value {
        let h = self.heap.alloc_obj(PLAIN_ROOT, Kind::Plain);
        if self.object_proto.is_obj() {
            self.heap.obj_mut(h).proto = self.object_proto.handle();
        }
        Value::obj(h)
    }
    /// prototype of an object as the language sees it (arrays default to Array.prototype)
    fn proto_of(&self, h: u32) -> u32 {
        let o = self.heap.obj(h);
        if let Kind::Proxy(t, _) = o.kind {
            return self.proto_of(t.handle());
        }
        if o.proto == NIL && matches!(o.kind, Kind::Array(_)) && h != self.array_proto.handle() {
            return self.array_proto.handle();
        }
        if o.proto == NIL
            && matches!(o.kind, Kind::Func(_) | Kind::Closure(..) | Kind::Native(_))
            && self.function_proto.is_obj()
            && h != self.function_proto.handle()
        {
            return self.function_proto.handle();
        }
        o.proto
    }
    /// own property names in `for-in` order (integer keys ascending, then insertion order)
    fn own_keys(&self, h: u32, all: bool) -> Vec<JsString> {
        let o = self.heap.obj(h);
        if let Kind::Proxy(t, _) = o.kind {
            return self.own_keys(t.handle(), all);
        }
        let mut out: Vec<JsString> = vec![];
        let mut elems: Vec<(u32, JsString)> = vec![];
        if let Kind::Array(a) = &o.kind {
            elems.extend(
                (0..a.len())
                    .filter(|&i| a[i] != HOLE)
                    .map(|i| (i as u32, JsString::from(i.to_string()))),
            );
        }
        if let Kind::Typed { len, .. } = o.kind {
            elems.extend((0..len).map(|i| (i, JsString::from(i.to_string()))));
        }
        let atoms: &[u32] = if o.shape == DICT {
            &o.dict.as_ref().unwrap().keys
        } else {
            &self.shapes[o.shape as usize].keys
        };
        let (mut ints, mut rest): (Vec<(u32, JsString)>, Vec<JsString>) = (vec![], vec![]);
        for a in atoms {
            if !self.syms.is_empty() && self.syms.contains_key(a) {
                continue;
            }
            if !all && self.flag(h, *a) & F_NOENUM != 0 {
                continue;
            }
            let s = &self.atoms[*a as usize];
            match canon_index(s) {
                Some(i) => ints.push((i, s.clone())),
                None => rest.push(s.clone()),
            }
        }
        ints.extend(elems);
        ints.sort_by_key(|x| x.0);
        out.extend(ints.into_iter().map(|x| x.1));
        if all && matches!(o.kind, Kind::Array(_)) {
            out.push("length".into());
        }
        out.extend(rest);
        out
    }
    fn for_in_keys(&mut self, v: Value) -> Value {
        let mut names: Vec<JsString> = vec![];
        if v.is_str() {
            let n = self.heap.str_len(v.handle());
            names.extend((0..n).map(|i| JsString::from(i.to_string())));
        } else if v.is_obj() {
            let mut seen = std::collections::HashSet::new();
            let mut cur = v.handle();
            let mut depth = 0;
            while cur != NIL && depth < 10_000 {
                let enumerable = self.own_keys(cur, false);
                for k in self.own_keys(cur, true) {
                    if seen.insert(k.clone()) && enumerable.contains(&k) {
                        names.push(k);
                    }
                }
                cur = self.heap.obj(cur).proto;
                depth += 1;
            }
        }
        let vals: Vec<Value> = names.into_iter().map(|s| self.new_string(s)).collect();
        self.new_array(vals)
    }
    /// an own property, array elements and `length` included
    fn has_own_raw(&self, h: u32, atom: u32) -> bool {
        if self.lookup(h, atom).is_some() {
            return true;
        }
        if let Kind::Typed { len, .. } = self.heap.obj(h).kind {
            return canon_index(&self.atoms[atom as usize]).map_or(false, |i| i < len);
        }
        if let Kind::Array(a) = &self.heap.obj(h).kind {
            let s = &self.atoms[atom as usize];
            return *s == JsString::from("length")
                || canon_index(s)
                    .map_or(false, |i| a.get(i as usize).map_or(false, |x| *x != HOLE));
        }
        false
    }
    fn has_property(&self, h: u32, atom: u32) -> bool {
        let mut cur = h;
        let mut depth = 0;
        while cur != NIL && depth < 10_000 {
            if let Kind::Proxy(t, _) = self.heap.obj(cur).kind {
                cur = t.handle();
                depth += 1;
                continue;
            }
            if self.has_own_raw(cur, atom) {
                return true;
            }
            cur = self.proto_of(cur);
            depth += 1;
        }
        false
    }
    /// move an object's own properties out of its shape into a private dictionary (idempotent)
    fn to_dict(&mut self, h: u32) {
        let o = self.heap.obj_mut(h);
        if o.shape != DICT {
            let keys = self.shapes[o.shape as usize].keys.clone();
            let o = self.heap.obj_mut(h);
            let vals = std::mem::take(&mut o.slots);
            let mut d = Dict::default();
            for (i, k) in keys.iter().enumerate() {
                d.idx.insert(*k, i);
            }
            d.keys = keys;
            d.vals = vals;
            o.dict = Some(Box::new(d));
            o.shape = DICT;
        }
    }
    /// attribute bits of own property `atom` (0 for an ordinary one or an absent one)
    fn flag(&self, h: u32, atom: u32) -> u8 {
        if !self.special {
            return 0;
        }
        let o = self.heap.obj(h);
        if o.shape != DICT {
            return 0;
        }
        o.dict
            .as_ref()
            .unwrap()
            .flags
            .get(&atom)
            .copied()
            .unwrap_or(0)
    }
    fn invalidate_ics(&mut self, atom: u32, all_proto: bool) {
        if all_proto {
            for ic in self.ics.iter_mut() {
                if ic.atom == atom || ic.proto {
                    ic.shape = NO;
                }
            }
            return;
        }
        // only this name's sites: a scan of every site made each `defineProperty` cost the program's size
        // (an index left over from a truncated program only invalidates a site needlessly)
        for &i in self.ic_sites.get(&atom).into_iter().flatten() {
            if let Some(ic) = self.ics.get_mut(i as usize) {
                ic.shape = NO;
            }
        }
    }
    /// define own property `atom` with attribute bits `flags` (F_ACC: `val` is an accessor cell)
    fn define_own(&mut self, h: u32, atom: u32, val: Value, flags: u8) {
        let existing = self.flag(h, atom);
        if flags == 0 && existing == 0 && self.heap.obj(h).shape != DICT {
            self.set_prop(Value::obj(h), atom, val);
            return;
        }
        self.special = true;
        self.to_dict(h);
        self.set_prop(Value::obj(h), atom, val);
        let d = self.heap.obj_mut(h).dict.as_mut().unwrap();
        if flags == 0 {
            d.flags.remove(&atom);
        } else {
            d.flags.insert(atom, flags);
        }
        self.invalidate_ics(atom, h == self.array_proto.handle());
    }
    /// install/extend an accessor property; `None` keeps the existing half
    fn set_accessor(&mut self, h: u32, atom: u32, g: Option<Value>, s: Option<Value>, flags: u8) {
        let (mut cg, mut cs) = (UNDEF, UNDEF);
        if self.flag(h, atom) & F_ACC != 0 {
            (cg, cs) = self.accessor_pair(self.lookup(h, atom).unwrap());
        }
        let cell = self.new_array(vec![g.unwrap_or(cg), s.unwrap_or(cs)]);
        let fl = if self.flag(h, atom) & F_ACC != 0 {
            self.flag(h, atom)
        } else {
            F_ACC | flags
        };
        self.accessor_atoms.insert(atom);
        self.define_own(h, atom, cell, fl | F_ACC);
    }
    fn accessor_pair(&self, cell: Value) -> (Value, Value) {
        match &self.heap.obj(cell.handle()).kind {
            Kind::Array(a) => (a[0], a[1]),
            _ => (UNDEF, UNDEF),
        }
    }
    /// run a getter if `x` (found as own property `atom` of `owner`) is an accessor
    fn acc_get(&mut self, owner: u32, atom: u32, x: Value, this: Value) -> R<Value> {
        if self.special && self.flag(owner, atom) & F_ACC != 0 {
            let (g, _) = self.accessor_pair(x);
            if g.is_undef() {
                return Ok(UNDEF);
            }
            return self.call_value(g, this, &[]);
        }
        Ok(x)
    }
    /// call a function value from native code (getters, setters): a nested interpreter run above the live registers
    pub(crate) fn call_value(&mut self, f: Value, this: Value, args: &[Value]) -> R<Value> {
        if !f.is_obj() {
            return Err(format!("TypeError: {} is not a function", self.display(f)));
        }
        let top = self.cur_top;
        if let Some(p) = self.proxy_parts(f) {
            return self.proxy_call(p, this, args);
        }
        let kind = match self.heap.obj(f.handle()).kind {
            Kind::Native(n) => Err(n),
            Kind::Func(fid) | Kind::Closure(fid, _) => Ok(fid),
            _ => return Err("TypeError: not a function".into()),
        };
        let res = match kind {
            Err(n) => {
                self.ensure(top + args.len() + 3);
                self.regs[top] = f;
                self.regs[top + 1] = this;
                for (i, a) in args.iter().enumerate() {
                    self.regs[top + 2 + i] = *a;
                }
                let nf = self.natives[n as usize];
                self.cur_top = top + args.len() + 3;
                nf(self, this, top + 2, args.len())
            }
            Ok(fid) => {
                if self.frames.len() >= MAX_DEPTH {
                    return Err("RangeError: Maximum call stack size exceeded".into());
                }
                self.ready(fid)?;
                let fnc = Rc::clone(&self.funcs[fid as usize]);
                if matches!(fnc.kind, FnKind::Ctor | FnKind::Derived) {
                    return Err(class_rt::needs_new(&fnc.name));
                }
                if fnc.flags != 0 {
                    let res = self.start_activation(fid, f, this, args);
                    self.cur_top = top;
                    return res;
                }
                let nb = top + 1;
                self.ensure(nb + (fnc.nregs as usize).max(args.len()) + 1);
                self.regs[top] = f;
                self.regs[nb] = this;
                for i in 0..(fnc.nparams as usize).max(args.len()) {
                    self.regs[nb + 1 + i] = args.get(i).copied().unwrap_or(UNDEF);
                }
                self.argc = args.len();
                self.frames.push(Frame {
                    fid,
                    pc: 0,
                    base: top,
                    ret: top,
                    construct: false,
                    stop: true,
                    nt: UNDEF,
                });
                self.run_from(fid, nb, false)
            }
        };
        self.cur_top = top;
        res
    }
    fn delete_prop(&mut self, h: u32, atom: u32) -> bool {
        self.fn_meta(h);
        if self.flag(h, atom) & F_NOCFG != 0 {
            return false;
        }
        if self.heap.obj(h).shape != DICT
            && !self.shapes[self.heap.obj(h).shape as usize]
                .keys
                .contains(&atom)
        {
            return true;
        }
        self.to_dict(h);
        let d = self.heap.obj_mut(h).dict.as_mut().unwrap();
        d.flags.remove(&atom);
        if let Some(i) = d.keys.iter().position(|k| *k == atom) {
            d.keys.remove(i);
            d.vals.remove(i);
            d.idx.clear();
            for (j, k) in d.keys.iter().enumerate() {
                d.idx.insert(*k, j);
            }
        }
        true
    }
    /// Unmapped `arguments`: an ordinary object (writes do not alias the parameters), indices plus a
    /// non-enumerable `length` and `callee`.
    fn arguments_object(&mut self, base: usize) -> Value {
        let n = self.argc;
        let o = self.new_object();
        let h = o.handle();
        for i in 0..n {
            let k = self.intern(&i.to_string());
            self.set_prop(o, k, self.regs[base + 1 + i]);
        }
        // a fresh object has no inline-cache entries, so set the attributes directly (no invalidation sweep)
        let hidden = [
            (self.intern("length"), Value::num(n as f64)),
            (self.intern("callee"), self.regs[base - 1]),
        ];
        for (k, v) in hidden {
            self.set_prop(o, k, v);
        }
        let iterator = self.wk.iterator;
        self.set_prop(o, iterator, Value(self.wk.array_values));
        self.special = true;
        self.to_dict(h);
        if let Some(d) = self.heap.obj_mut(h).dict.as_mut() {
            d.flags.extend(hidden.map(|(k, _)| (k, F_NOENUM)));
            d.flags.insert(iterator, F_NOENUM);
        }
        o
    }
    fn new_array(&mut self, v: Vec<Value>) -> Value {
        Value::obj(self.heap.alloc_obj(ARRAY_ROOT, Kind::Array(v)))
    }
    /// did a script declare `n` with `let` / `const`
    pub(crate) fn is_lex_global(&self, n: &str) -> bool {
        self.lex_globals.contains_key(n)
    }
    /// The `var`s and functions of a script or of global `eval` code: all of them can be declared, or none
    /// is and it throws. A name that does not exist yet starts as `undefined`. A script's bindings are
    /// non-configurable; those of `eval` code (`deletable`) are not.
    pub(crate) fn declare_globals(
        &mut self,
        funcs: &[String],
        vars: &[String],
        deletable: bool,
    ) -> R<()> {
        let g = self.global.handle();
        let closed = self.heap.obj(g).non_ext;
        for (names, function) in [(funcs, true), (vars, false)] {
            for n in names {
                let atom = self.intern(n);
                let ok = match self.own_property(g, atom) {
                    None => !closed,
                    Some((_, f)) => {
                        !function || f & F_NOCFG == 0 || f & (F_ACC | F_RO | F_NOENUM) == 0
                    }
                };
                if !ok {
                    return Err(format!("TypeError: Cannot declare global '{}'", n));
                }
            }
        }
        for (names, function) in [(funcs, true), (vars, false)] {
            for n in names {
                let atom = self.intern(n);
                // a script's function also takes over a configurable property of its name
                match self.own_property(g, atom) {
                    None if deletable => self.set_global(n, UNDEF),
                    None => self.define_own(g, atom, UNDEF, F_NOCFG),
                    Some((_, f)) if !deletable && function && f & F_NOCFG == 0 => {
                        self.define_own(g, atom, UNDEF, F_NOCFG)
                    }
                    Some(_) => {}
                }
            }
        }
        Ok(())
    }
    fn set_global(&mut self, n: &str, v: Value) {
        let a = self.intern(n);
        let g = self.global;
        self.set_prop(g, a, v);
    }
    pub fn get_global(&mut self, n: &str) -> Option<Value> {
        let a = self.intern(n);
        let g = self.global.handle();
        self.lookup(g, a)
    }

    // ---------- shapes & properties ----------
    fn find_slot(&self, shape: u32, atom: u32) -> Option<usize> {
        self.shapes[shape as usize]
            .keys
            .iter()
            .position(|k| *k == atom)
    }
    fn lookup(&self, h: u32, atom: u32) -> Option<Value> {
        let o = self.heap.obj(h);
        if o.shape == DICT {
            let d = o.dict.as_ref().unwrap();
            return d.idx.get(&atom).map(|i| d.vals[*i]);
        }
        self.find_slot(o.shape, atom).map(|s| o.slots[s])
    }
    fn shape_after(&mut self, shape: u32, atom: u32) -> u32 {
        if let Some(n) = self.shapes[shape as usize].trans.get(&atom) {
            return *n;
        }
        let mut keys = self.shapes[shape as usize].keys.clone();
        keys.push(atom);
        self.shapes.push(Shape {
            keys,
            trans: HashMap::new(),
        });
        let id = (self.shapes.len() - 1) as u32;
        self.shapes[shape as usize].trans.insert(atom, id);
        id
    }
    /// Define or overwrite own property `atom`. Returns (shape before, slot, shape after) if a slot was added.
    fn set_prop(&mut self, v: Value, atom: u32, val: Value) -> Option<(u32, u32, u32)> {
        let h = v.handle();
        let shape = self.heap.obj(h).shape;
        if shape == DICT {
            let d = self.heap.obj_mut(h).dict.as_mut().unwrap();
            if let Some(i) = d.idx.get(&atom).copied() {
                d.vals[i] = val;
            } else {
                d.idx.insert(atom, d.vals.len());
                d.keys.push(atom);
                d.vals.push(val);
            }
            return None;
        }
        if let Some(s) = self.find_slot(shape, atom) {
            self.heap.obj_mut(h).slots[s] = val;
            return None;
        }
        if self.shapes[shape as usize].keys.len() >= MAX_INLINE {
            let keys = self.shapes[shape as usize].keys.clone();
            let o = self.heap.obj_mut(h);
            let vals = std::mem::take(&mut o.slots);
            let mut d = Dict::default();
            for (i, k) in keys.iter().enumerate() {
                d.idx.insert(*k, i);
            }
            d.keys = keys;
            d.vals = vals;
            d.idx.insert(atom, d.vals.len());
            d.keys.push(atom);
            d.vals.push(val);
            o.dict = Some(Box::new(d));
            o.shape = DICT;
            return None;
        }
        let ns = self.shape_after(shape, atom);
        let o = self.heap.obj_mut(h);
        let slot = o.slots.len() as u32;
        o.slots.push(val);
        o.shape = ns;
        Some((shape, slot, ns))
    }
    fn get_prop_slow(&mut self, v: Value, atom: u32, ic: Option<usize>) -> R<Value> {
        if v.is_obj() {
            let h = v.handle();
            if let Kind::Proxy(t, ph) = self.heap.obj(h).kind {
                return self.proxy_get((t, ph), atom, v);
            }
            if atom == self.a_dunder {
                let p = self.proto_of(h);
                return Ok(if p == NIL { NULL } else { Value::obj(p) });
            }
            if atom == self.a_length || atom == self.a_name || atom == self.a_prototype {
                self.fn_meta(h);
            }
            if matches!(self.heap.obj(h).kind, Kind::Typed { .. }) {
                if let Some(i) = canon_index(&self.atoms[atom as usize]) {
                    let x = self.typed_get(h, i as usize).flatten();
                    return Ok(x.unwrap_or(UNDEF));
                }
            }
            if let Kind::Array(a) = &self.heap.obj(h).kind {
                if atom == self.a_length {
                    return Ok(Value::num(a.len() as f64));
                }
                if let Some(x) =
                    canon_index(&self.atoms[atom as usize]).and_then(|i| a.get(i as usize).copied())
                {
                    if x != HOLE {
                        return Ok(x);
                    }
                }
            }
            let o = self.heap.obj(h);
            let shape = o.shape;
            if shape != DICT {
                if let Some(s) = self.find_slot(shape, atom) {
                    let val = self.heap.obj(h).slots[s];
                    if let Some(i) = ic {
                        self.ics[i] = Ic {
                            atom,
                            shape,
                            slot: s as u32,
                            new_shape: NO,
                            proto: false,
                        };
                    }
                    return Ok(val);
                }
            } else if let Some(x) = self.lookup(h, atom) {
                return self.acc_get(h, atom, x, v);
            }
            if matches!(self.heap.obj(h).kind, Kind::Array(_))
                && (self.heap.obj(h).proto == NIL
                    || self.heap.obj(h).proto == self.array_proto.handle())
                && self.heap.obj(self.array_proto.handle()).shape != DICT
            {
                let ap = self.array_proto.handle();
                if let Some(s) = self.find_slot(self.heap.obj(ap).shape, atom) {
                    if let (Some(i), true) = (ic, shape != DICT) {
                        self.ics[i] = Ic {
                            atom,
                            shape,
                            slot: s as u32,
                            new_shape: NO,
                            proto: true,
                        };
                    }
                    return Ok(self.heap.obj(ap).slots[s]);
                }
            }
            let mut cur = self.proto_of(h);
            let mut depth = 0;
            while cur != NIL && depth < 10_000 {
                if let Some(x) = self.lookup(cur, atom) {
                    return self.acc_get(cur, atom, x, v);
                }
                if let Some(p) = self.proxy_parts(Value::obj(cur)) {
                    return self.proxy_get(p, atom, v);
                }
                cur = self.proto_of(cur);
                depth += 1;
            }
            return Ok(UNDEF);
        }
        if v.is_str() {
            let name = &self.atoms[atom as usize];
            if *name == JsString::from("length") {
                return Ok(Value::int(self.heap.str_len(v.handle()) as i32));
            }
            if let Some(i) = canon_index(name) {
                if let Some(u) = self.heap.flatten(v.handle()).get(i as usize) {
                    return Ok(self.new_string(JsString::from_units(&[u])));
                }
            }
            let mut cur = self.string_proto.handle();
            while cur != NIL {
                if let Some(x) = self.lookup(cur, atom) {
                    return self.acc_get(cur, atom, x, v);
                }
                cur = self.proto_of(cur);
            }
            return Ok(UNDEF);
        }
        if v.is_num() || v.is_sym() || v == TRUE || v == FALSE {
            let p = if v.is_sym() {
                self.symbol_proto
            } else if v.is_num() {
                self.number_proto
            } else {
                self.boolean_proto
            }
            .handle();
            let mut cur = p;
            while cur != NIL {
                if let Some(x) = self.lookup(cur, atom) {
                    return self.acc_get(cur, atom, x, v);
                }
                cur = self.proto_of(cur);
            }
            return Ok(UNDEF);
        }
        if v.is_undef() || v.is_null() {
            return Err(format!(
                "TypeError: Cannot read properties of {} (reading '{}')",
                if v.is_null() { "null" } else { "undefined" },
                self.atoms[atom as usize]
            ));
        }
        Ok(UNDEF)
    }
    fn set_prop_slow(&mut self, v: Value, atom: u32, val: Value, ic: Option<usize>) -> R<()> {
        if !v.is_obj() {
            if v.is_undef() || v.is_null() {
                return Err(format!(
                    "TypeError: Cannot set properties of {} (setting '{}')",
                    if v.is_null() { "null" } else { "undefined" },
                    self.atoms[atom as usize]
                ));
            }
            return Ok(());
        }
        let h = v.handle();
        if let Some(p) = self.proxy_parts(v) {
            return self.proxy_set(p, atom, val, v);
        }
        if atom == self.a_dunder {
            if val.is_obj() || val.is_null() {
                let np = if val.is_null() { NIL } else { val.handle() };
                let mut c = np;
                while c != NIL {
                    if c == h {
                        return Err("TypeError: Cyclic __proto__ value".into());
                    }
                    c = self.proto_of(c);
                }
                self.heap.obj_mut(h).proto = np;
            }
            return Ok(());
        }
        if atom == self.a_length || atom == self.a_name || atom == self.a_prototype {
            self.fn_meta(h);
        }
        if matches!(self.heap.obj(h).kind, Kind::Typed { .. }) {
            if let Some(i) = canon_index(&self.atoms[atom as usize]) {
                return self.typed_set(h, i as usize, val);
            }
        }
        if let Kind::Array(a) = &self.heap.obj(h).kind {
            let len = a.len();
            if atom == self.a_length {
                return self.set_array_length(h, val);
            }
            if let Some(i) = canon_index(&self.atoms[atom as usize]) {
                let i = i as usize;
                let present = a.get(i).map_or(false, |x| *x != HOLE);
                if present || (self.lookup(h, atom).is_none() && !self.heap.obj(h).non_ext) {
                    if !present && self.special && self.inherited_setter(h, atom, v, val)? {
                        return Ok(());
                    }
                    if i < len + (1 << 24) {
                        if let Kind::Array(a) = &mut self.heap.obj_mut(h).kind {
                            if i >= a.len() {
                                a.resize(i + 1, HOLE);
                            }
                            a[i] = val;
                        }
                        return Ok(());
                    }
                }
            }
        }
        if self.heap.obj(h).non_ext && self.lookup(h, atom).is_none() {
            return Ok(());
        }
        if self.special {
            // own attribute bits, else the nearest prototype's: a setter runs, a read-only property swallows the write
            let mut cur = h;
            let mut depth = 0;
            while cur != NIL && depth < 10_000 {
                if let Some(x) = self.lookup(cur, atom) {
                    let f = self.flag(cur, atom);
                    if f & F_ACC != 0 {
                        let (_, s) = self.accessor_pair(x);
                        if !s.is_undef() {
                            self.call_value(s, v, &[val])?;
                        }
                        return Ok(());
                    }
                    if f & F_RO != 0 {
                        return Ok(());
                    }
                    break;
                }
                cur = self.proto_of(cur);
                depth += 1;
            }
        }
        let before = self.heap.obj(h).shape;
        match self.set_prop(v, atom, val) {
            Some((os, slot, ns)) => {
                if let Some(i) = ic.filter(|_| !self.accessor_atoms.contains(&atom)) {
                    self.ics[i] = Ic {
                        atom,
                        shape: os,
                        slot,
                        new_shape: ns,
                        proto: false,
                    };
                }
            }
            None => {
                if let (Some(i), true) = (ic, before != DICT) {
                    let s = self.find_slot(before, atom).unwrap() as u32;
                    self.ics[i] = Ic {
                        atom,
                        shape: before,
                        slot: s,
                        new_shape: NO,
                        proto: false,
                    };
                }
            }
        }
        Ok(())
    }

    // ---------- conversions ----------
    fn to_num(&mut self, v: Value) -> f64 {
        if v.is_num() {
            return v.as_f64();
        }
        if v == UNDEF {
            return f64::NAN;
        }
        if v == NULL || v == FALSE {
            return 0.0;
        }
        if v == TRUE {
            return 1.0;
        }
        if v.is_str() {
            return number::from_string(&self.heap.flatten(v.handle()).to_lossy());
        }
        f64::NAN
    }
    /// ToPrimitive: `Symbol.toPrimitive`, else `valueOf`/`toString` in hint order; anything else is a TypeError
    pub(crate) fn to_primitive(&mut self, v: Value, string_hint: bool) -> R<Value> {
        if !v.is_obj() {
            return Ok(v);
        }
        self.to_primitive_hint(v, if string_hint { "string" } else { "number" })
    }
    /// the hint of `+` and `==`
    fn to_primitive_default(&mut self, v: Value) -> R<Value> {
        if !v.is_obj() {
            return Ok(v);
        }
        self.to_primitive_hint(v, "default")
    }
    fn to_primitive_hint(&mut self, v: Value, hint: &str) -> R<Value> {
        let fail = || "TypeError: Cannot convert object to primitive value".to_string();
        let exotic = self.wk.to_primitive;
        let f = self.get_prop_slow(v, exotic, None)?;
        if !f.is_undef() && !f.is_null() {
            let h = self.new_string(hint);
            let r = self.call_value(f, v, &[h])?;
            return if r.is_obj() { Err(fail()) } else { Ok(r) };
        }
        let names = if hint == "string" {
            ["toString", "valueOf"]
        } else {
            ["valueOf", "toString"]
        };
        for n in names {
            let a = self.intern(n);
            let f = self.get_prop_slow(v, a, None)?;
            if self.callable(f) {
                let r = self.call_value(f, v, &[])?;
                if !r.is_obj() {
                    return Ok(r);
                }
            }
        }
        Err(fail())
    }
    fn callable(&self, v: Value) -> bool {
        v.is_obj()
            && match self.heap.obj(v.handle()).kind {
                Kind::Func(_) | Kind::Closure(..) | Kind::Native(_) => true,
                Kind::Proxy(t, _) => self.callable(t),
                _ => false,
            }
    }
    fn to_num_r(&mut self, v: Value) -> R<f64> {
        let p = self.to_primitive(v, false)?;
        no_sym(p, "number")?;
        Ok(self.to_num(p))
    }
    fn to_i32_r(&mut self, v: Value) -> R<i32> {
        if v.is_int() {
            return Ok(v.as_int());
        }
        let p = self.to_primitive(v, false)?;
        no_sym(p, "number")?;
        Ok(self.to_i32(p))
    }
    fn to_str_r(&mut self, v: Value) -> R<JsString> {
        let p = self.to_primitive(v, true)?;
        no_sym(p, "string")?;
        Ok(self.to_jsstr(p))
    }
    fn key_atom_r(&mut self, k: Value) -> R<u32> {
        let p = self.to_primitive(k, true)?;
        Ok(self.key_atom(p))
    }
    fn to_i32(&mut self, v: Value) -> i32 {
        if v.is_int() {
            return v.as_int();
        }
        let d = self.to_num(v);
        if !d.is_finite() {
            return 0;
        }
        (d.trunc().rem_euclid(4294967296.0) as u64 as u32) as i32
    }
    /// ToString as Rust text (messages, parsing): lone surrogates become U+FFFD
    pub fn to_string(&mut self, v: Value) -> String {
        if v.is_num() {
            return if v.is_int() {
                v.as_int().to_string()
            } else {
                number::to_string(v.as_f64())
            };
        }
        if v.is_str() {
            return self.heap.flatten(v.handle()).to_lossy();
        }
        self.to_jsstr(v).to_lossy()
    }
    /// ToString: the code units of `v`
    pub(crate) fn to_jsstr(&mut self, v: Value) -> JsString {
        if v.is_str() {
            return self.heap.flatten(v.handle()).clone();
        }
        if v.is_num() {
            return self.to_string(v).into();
        }
        if v == UNDEF {
            return "undefined".into();
        }
        if v == NULL {
            return "null".into();
        }
        if v == TRUE {
            return "true".into();
        }
        if v == FALSE {
            return "false".into();
        }
        if v.is_sym() {
            return self.atoms[v.handle() as usize].clone();
        }
        if let Kind::Array(a) = &self.heap.obj(v.handle()).kind {
            let items = a.clone();
            let mut out = JsString::new();
            for (i, x) in items.iter().enumerate() {
                if i > 0 {
                    out.push_unit(u16::from(b','));
                }
                if !(x.is_undef() || x.is_null()) {
                    out.push_str(&self.to_jsstr(*x));
                }
            }
            return out;
        }
        if let Kind::Func(_) | Kind::Closure(..) | Kind::Native(_) = self.heap.obj(v.handle()).kind
        {
            return "function () { [native code] }".into();
        }
        if self.is_error(v) {
            return self.error_text(v);
        }
        if let Some(re) = self.regexp_text(v) {
            return re;
        }
        "[object Object]".into()
    }
    fn truthy(&self, v: Value) -> bool {
        if v.is_int() {
            return v.as_int() != 0;
        }
        if v.is_dbl() {
            let d = v.as_f64();
            return !(d == 0.0 || d.is_nan());
        }
        if v.is_str() {
            return self.heap.str_len(v.handle()) != 0;
        }
        !(v == UNDEF || v == NULL || v == FALSE)
    }
    fn concat(&mut self, a: Value, b: Value) -> R<Value> {
        // operands that are not strings become temporary strings, heap-allocated only if a rope needs them
        // an int needs no scan for its width, and is the common non-string operand
        let text = |vm: &mut Vm, v: Value| {
            if v.is_int() {
                JsString::Latin1(v.as_int().to_string().into_bytes())
            } else {
                vm.to_jsstr(v)
            }
        };
        let pa = if a.is_str() {
            Ok(a.handle())
        } else {
            Err(text(self, a))
        };
        let pb = if b.is_str() {
            Ok(b.handle())
        } else {
            Err(text(self, b))
        };
        let len = |vm: &Vm, p: &Result<u32, JsString>| match p {
            Ok(h) => vm.heap.str_len(*h),
            Err(s) => s.len(),
        };
        let (la, lb) = (len(self, &pa), len(self, &pb));
        if lb == 0 {
            if let Ok(h) = pa {
                return Ok(Value::str(h));
            }
        }
        if la == 0 {
            if let Ok(h) = pb {
                return Ok(Value::str(h));
            }
        }
        let tot = la + lb;
        if tot > (1 << 30) {
            return Err("RangeError: Invalid string length".into());
        }
        if tot <= 32 {
            let mut s = JsString::with_capacity(tot);
            for p in [&pa, &pb] {
                match p {
                    Ok(h) => s.push_str(self.heap.flatten(*h)),
                    Err(t) => s.push_str(t),
                }
            }
            return Ok(self.new_string(s));
        }
        let ha = match pa {
            Ok(h) => h,
            Err(s) => self.heap.alloc_str(s),
        };
        let hb = match pb {
            Ok(h) => h,
            Err(s) => self.heap.alloc_str(s),
        };
        Ok(Value::str(self.heap.alloc_rope(ha, hb, tot as u32)))
    }
    fn strict_eq(&mut self, a: Value, b: Value) -> bool {
        if a.is_num() && b.is_num() {
            return a.as_f64() == b.as_f64();
        }
        if a.is_str() && b.is_str() {
            if a == b {
                return true;
            }
            if self.heap.str_len(a.handle()) != self.heap.str_len(b.handle()) {
                return false;
            }
            self.heap.flatten(a.handle());
            self.heap.flatten(b.handle());
            return self.heap.flat(a.handle()) == self.heap.flat(b.handle());
        }
        a == b
    }
    fn loose_eq(&mut self, a: Value, b: Value) -> R<bool> {
        if (a == UNDEF || a == NULL) && (b == UNDEF || b == NULL) {
            return Ok(true);
        }
        if a == UNDEF || a == NULL || b == UNDEF || b == NULL {
            return Ok(false);
        }
        if (a.is_str() && b.is_str()) || (a.is_obj() && b.is_obj()) || (a.is_num() && b.is_num()) {
            return Ok(self.strict_eq(a, b));
        }
        if a.is_obj() {
            let p = self.to_primitive_default(a)?;
            return self.loose_eq(p, b);
        }
        if b.is_obj() {
            let p = self.to_primitive_default(b)?;
            return self.loose_eq(a, p);
        }
        if a.is_sym() || b.is_sym() {
            return Ok(a == b);
        }
        let (x, y) = (self.to_num(a), self.to_num(b));
        Ok(x == y)
    }
    fn less(&mut self, a: Value, b: Value, or_eq: bool) -> R<bool> {
        if a.is_num() && b.is_num() {
            let (x, y) = (a.as_f64(), b.as_f64());
            return Ok(if or_eq { x <= y } else { x < y });
        }
        let mark = self.roots.len();
        let a = self.to_primitive(a, false)?;
        self.roots.push(a);
        let b = self.to_primitive(b, false);
        self.roots.truncate(mark);
        let b = b?;
        no_sym(a, "number")?;
        no_sym(b, "number")?;
        if a.is_str() && b.is_str() {
            self.heap.flatten(a.handle());
            self.heap.flatten(b.handle());
            let o = self
                .heap
                .flat(a.handle())
                .cmp_units(self.heap.flat(b.handle()));
            return Ok(if or_eq { o.is_le() } else { o.is_lt() });
        }
        let (x, y) = (self.to_num(a), self.to_num(b));
        Ok(if or_eq { x <= y } else { x < y })
    }
    fn type_of(&self, v: Value) -> &'static str {
        if v.is_num() {
            "number"
        } else if v.is_str() {
            "string"
        } else if v == UNDEF {
            "undefined"
        } else if v == TRUE || v == FALSE {
            "boolean"
        } else if v.is_sym() {
            "symbol"
        } else if v.is_obj() {
            if self.callable(v) {
                "function"
            } else {
                "object"
            }
        } else {
            "object"
        }
    }
    fn key_atom(&mut self, k: Value) -> u32 {
        if k.is_sym() {
            return k.handle();
        }
        let s = self.to_jsstr(k);
        self.intern_js(&s)
    }

    fn collect(&mut self, top: usize) {
        let mut roots: Vec<Value> = self.regs[..top.min(self.regs.len())].to_vec();
        roots.extend_from_slice(&self.roots);
        roots.extend(self.thrown);
        roots.extend(self.frames.iter().map(|f| f.nt));
        for f in &self.funcs {
            roots.extend_from_slice(&f.consts);
        }
        self.re_text = None;
        self.heap.collect(&roots);
        self.gc_runs += 1;
    }

    /// Evaluate a script; the completion value is the value of the last expression statement (or undefined).
    pub fn eval(&mut self, src: &str) -> R<Value> {
        let mut ast = crate::parser::parse(src)?;
        // completion value: turn a trailing expression statement into a return
        if let Some(crate::ast::Stmt::Expr(_)) = ast.last() {
            if let Some(crate::ast::Stmt::Expr(e)) = ast.pop() {
                ast.push(crate::ast::Stmt::Return(Some(e)));
            }
        }
        self.run_program(&ast)
    }
    /// compile and run an already parsed program
    pub(super) fn run_program(&mut self, ast: &[crate::ast::Stmt]) -> R<Value> {
        let ic_before = self.ics.len();
        let (fid, funcs, vars) = compile_script(self, ast)?;
        if self.ics.len() > 65535 {
            self.ics.truncate(ic_before);
            return Err("program too large: more than 65535 property sites".into());
        }
        self.declare_globals(&funcs, &vars, false)?;
        let f = self.func_object(fid);
        self.frames.clear();
        self.handlers.clear();
        self.thrown = None;
        self.joining.clear();
        self.regs[0] = f;
        self.regs[1] = self.global;
        let mut r = self.run(fid, 1);
        self.frames.clear();
        if let Ok(v) = r {
            // the microtask checkpoint after a script
            if let Some(f) = self.get_global("%drainJobs") {
                let mark = self.roots.len();
                self.roots.push(v);
                self.cur_top = 2;
                self.thrown = None;
                r = self.call_value(f, UNDEF, &[]).map(|_| v);
                self.roots.truncate(mark);
                self.frames.clear();
            }
        }
        if matches!(&r, Err(e) if e.starts_with("Uncaught ")) {
            if let Some(t) = self.thrown.filter(|t| t.is_obj()) {
                self.handlers.clear();
                if let Ok(s) = self.to_str_r(t) {
                    r = Err(format!("Uncaught {}", s.to_lossy()));
                }
                self.frames.clear();
            }
        }
        r
    }
    pub fn display(&mut self, v: Value) -> String {
        if v.is_str() {
            format!("{:?}", self.to_string(v))
        } else {
            self.to_string(v)
        }
    }

    fn run(&mut self, entry: u32, entry_base: usize) -> R<Value> {
        self.run_from(entry, entry_base, true)
    }
    /// `init` = false: the frame's parameter registers are already filled (nested calls)
    fn run_from(&mut self, entry: u32, entry_base: usize, init: bool) -> R<Value> {
        let floor = self.handlers.len();
        let res = self.exec(entry, entry_base, 0, init);
        self.unwind_to(floor, res)
    }
    /// run the handlers above `floor` for as long as `res` is an exception
    fn unwind_to(&mut self, floor: usize, mut res: R<Value>) -> R<Value> {
        loop {
            match res {
                Err(e) if self.handlers.len() > floor => {
                    let h = self.handlers.pop().unwrap();
                    self.frames.truncate(h.frames_len);
                    let v = self.exception_value(e);
                    self.regs[h.base + h.reg] = v;
                    res = self.exec(h.fid, h.base, h.pc, false);
                }
                r => {
                    self.handlers.truncate(floor);
                    return r;
                }
            }
        }
    }
    /// The JS value a catch clause sees: the thrown value, or an Error object built from an engine error message.
    fn exception_value(&mut self, msg: String) -> Value {
        if let Some(v) = self.thrown.take() {
            return v;
        }
        let kinds = [
            "TypeError",
            "RangeError",
            "ReferenceError",
            "SyntaxError",
            "Error",
        ];
        let (name, text) = match msg.split_once(": ") {
            Some((n, t)) if kinds.contains(&n) => (n, t.to_string()),
            _ => ("Error", msg.clone()),
        };
        let idx = kinds.iter().position(|k| *k == name).unwrap_or(4);
        // error_protos: Error, TypeError, RangeError, ReferenceError, SyntaxError, EvalError, URIError
        let proto = self.error_protos[[1, 2, 3, 4, 0][idx]];
        let o = self.new_object();
        self.heap.obj_mut(o.handle()).proto = proto.handle();
        let (a, sv) = (self.intern("message"), self.heap.alloc_str(text));
        self.set_prop(o, a, Value::str(sv));
        o
    }
    fn init_errors(&mut self) {
        let mut base_proto = UNDEF;
        let ctors: [(&str, Native); 7] = [
            ("Error", n_err_error),
            ("TypeError", n_err_type),
            ("RangeError", n_err_range),
            ("ReferenceError", n_err_reference),
            ("SyntaxError", n_err_syntax),
            ("EvalError", n_err_eval),
            ("URIError", n_err_uri),
        ];
        for (i, (name, f)) in ctors.iter().enumerate() {
            let c = self.native(*f);
            let p = self.new_object();
            if i > 0 {
                self.heap.obj_mut(p.handle()).proto = base_proto.handle();
            } else {
                base_proto = p;
                let ts = self.native(n_err_to_string);
                let a = self.intern("toString");
                self.set_prop(p, a, ts);
            }
            let (an, am) = (self.intern("name"), self.intern("message"));
            let (nv, mv) = (
                self.heap.alloc_str(name.to_string()),
                self.heap.alloc_str(String::new()),
            );
            self.set_prop(p, an, Value::str(nv));
            self.set_prop(p, am, Value::str(mv));
            let ap = self.a_prototype;
            self.set_prop(c, ap, p);
            self.set_global(name, c);
            self.error_protos.push(p);
            self.roots.push(p);
        }
    }
    fn is_error(&self, v: Value) -> bool {
        if !v.is_obj() {
            return false;
        }
        let mut h = self.heap.obj(v.handle()).proto;
        for _ in 0..1000 {
            if self.error_protos.iter().any(|p| p.handle() == h) {
                return true;
            }
            if h == self.object_proto.handle() || h == NO {
                return false;
            }
            h = self.heap.obj(h).proto;
        }
        false
    }
    fn error_text(&mut self, v: Value) -> JsString {
        let (an, am) = (self.intern("name"), self.intern("message"));
        let get = |vm: &mut Vm, a: u32| {
            let mut h = v.handle();
            for _ in 0..1000 {
                if let Some(x) = vm.lookup(h, a) {
                    return if x.is_undef() {
                        JsString::new()
                    } else {
                        vm.to_jsstr(x)
                    };
                }
                let p = vm.heap.obj(h).proto;
                if p == NO {
                    break;
                }
                h = p;
            }
            JsString::new()
        };
        let (mut n, m) = (get(self, an), get(self, am));
        match (n.is_empty(), m.is_empty()) {
            (_, true) => n,
            (true, false) => m,
            _ => {
                n.push_str(&": ".into());
                n.push_str(&m);
                n
            }
        }
    }
    /// `pc0` is relative to the function's start
    fn exec(&mut self, entry: u32, entry_base: usize, pc0: usize, init: bool) -> R<Value> {
        let mut fid = entry;
        self.ready(entry)?;
        let (mut nregs, nparams, mut cb) = {
            let f = &self.funcs[fid as usize];
            (f.nregs as usize, f.nparams as usize, f.start as usize)
        };
        let mut base = entry_base;
        let mut pc = cb + pc0;
        self.cur_top = base + nregs;
        if init {
            self.ensure(base + nregs);
            for i in 1..=nparams {
                self.regs[base + i] = UNDEF;
            }
        }
        macro_rules! r {
            ($i:expr) => {
                self.regs[base + $i as usize]
            };
        }
        macro_rules! maybe_gc {
            () => {
                if self.heap.should_collect() {
                    let top = base + nregs;
                    self.collect(top);
                }
            };
        }
        loop {
            let op = self.code[pc];
            pc += 1;
            match op {
                Op::Move { d, s } => {
                    r!(d) = r!(s);
                }
                Op::LoadK { d, k } => {
                    r!(d) = self.funcs[fid as usize].consts[k as usize];
                }
                Op::LoadInt { d, i } => {
                    r!(d) = Value::int(i);
                }
                Op::LoadUndef { d } => {
                    r!(d) = UNDEF;
                }
                Op::LoadNull { d } => {
                    r!(d) = NULL;
                }
                Op::LoadBool { d, b } => {
                    r!(d) = Value::bool(b);
                }
                Op::Add { d, a, b } => {
                    let (x, y) = (r!(a), r!(b));
                    if x.is_int() && y.is_int() {
                        r!(d) = match x.as_int().checked_add(y.as_int()) {
                            Some(s) => Value::int(s),
                            None => Value::dbl(x.as_int() as f64 + y.as_int() as f64),
                        };
                    } else if x.is_num() && y.is_num() {
                        r!(d) = Value::num(x.as_f64() + y.as_f64());
                    } else {
                        maybe_gc!();
                        r!(d) = self.add_slow(x, y)?;
                    }
                }
                Op::AddI { d, a, i } => {
                    let x = r!(a);
                    if x.is_int() {
                        r!(d) = match x.as_int().checked_add(i as i32) {
                            Some(s) => Value::int(s),
                            None => Value::dbl(x.as_int() as f64 + i as f64),
                        };
                    } else if x.is_num() {
                        r!(d) = Value::num(x.as_f64() + i as f64);
                    } else {
                        maybe_gc!();
                        r!(d) = self.add_slow(x, Value::int(i as i32))?;
                    }
                }
                Op::SubI { d, a, i } => {
                    let x = r!(a);
                    if x.is_int() {
                        r!(d) = match x.as_int().checked_sub(i as i32) {
                            Some(s) => Value::int(s),
                            None => Value::dbl(x.as_int() as f64 - i as f64),
                        };
                    } else {
                        let n = self.to_num_r(x)?;
                        r!(d) = Value::num(n - i as f64);
                    }
                }
                Op::Sub { d, a, b } => {
                    let (x, y) = (r!(a), r!(b));
                    if x.is_int() && y.is_int() {
                        r!(d) = match x.as_int().checked_sub(y.as_int()) {
                            Some(s) => Value::int(s),
                            None => Value::dbl(x.as_int() as f64 - y.as_int() as f64),
                        };
                    } else {
                        let (p, q) = (self.to_num_r(x)?, self.to_num_r(y)?);
                        r!(d) = Value::num(p - q);
                    }
                }
                Op::Mul { d, a, b } => {
                    let (x, y) = (r!(a), r!(b));
                    if x.is_int() && y.is_int() {
                        let (p, q) = (x.as_int(), y.as_int());
                        r!(d) = match p.checked_mul(q) {
                            Some(m) if m != 0 || (p >= 0 && q >= 0) => Value::int(m),
                            _ => Value::dbl(p as f64 * q as f64),
                        };
                    } else {
                        let (p, q) = (self.to_num_r(x)?, self.to_num_r(y)?);
                        r!(d) = Value::num(p * q);
                    }
                }
                Op::Div { d, a, b } => {
                    let (p, q) = (self.to_num_r(r!(a))?, self.to_num_r(r!(b))?);
                    r!(d) = Value::num(p / q);
                }
                Op::Mod { d, a, b } => {
                    let (x, y) = (r!(a), r!(b));
                    if x.is_int() && y.is_int() && x.as_int() >= 0 && y.as_int() > 0 {
                        r!(d) = Value::int(x.as_int() % y.as_int());
                    } else {
                        let (p, q) = (self.to_num_r(x)?, self.to_num_r(y)?);
                        r!(d) = Value::num(p % q);
                    }
                }
                Op::BitAnd { d, a, b } => {
                    let (p, q) = (self.to_i32_r(r!(a))?, self.to_i32_r(r!(b))?);
                    r!(d) = Value::int(p & q);
                }
                Op::BitOr { d, a, b } => {
                    let (p, q) = (self.to_i32_r(r!(a))?, self.to_i32_r(r!(b))?);
                    r!(d) = Value::int(p | q);
                }
                Op::BitXor { d, a, b } => {
                    let (p, q) = (self.to_i32_r(r!(a))?, self.to_i32_r(r!(b))?);
                    r!(d) = Value::int(p ^ q);
                }
                Op::Shl { d, a, b } => {
                    let (p, q) = (self.to_i32_r(r!(a))?, self.to_i32_r(r!(b))?);
                    r!(d) = Value::int(p.wrapping_shl(q as u32 & 31));
                }
                Op::Shr { d, a, b } => {
                    let (p, q) = (self.to_i32_r(r!(a))?, self.to_i32_r(r!(b))?);
                    r!(d) = Value::int(p >> (q as u32 & 31));
                }
                Op::UShr { d, a, b } => {
                    let (p, q) = (self.to_i32_r(r!(a))? as u32, self.to_i32_r(r!(b))?);
                    r!(d) = Value::num((p >> (q as u32 & 31)) as f64);
                }
                Op::Lt { d, a, b } => {
                    let (x, y) = (r!(a), r!(b));
                    r!(d) = Value::bool(if x.is_int() && y.is_int() {
                        x.as_int() < y.as_int()
                    } else {
                        self.less(x, y, false)?
                    });
                }
                Op::Le { d, a, b } => {
                    let (x, y) = (r!(a), r!(b));
                    r!(d) = Value::bool(if x.is_int() && y.is_int() {
                        x.as_int() <= y.as_int()
                    } else {
                        self.less(x, y, true)?
                    });
                }
                Op::Eq { d, a, b } => {
                    let (x, y) = (r!(a), r!(b));
                    r!(d) = Value::bool(self.loose_eq(x, y)?);
                }
                Op::SEq { d, a, b } => {
                    let (x, y) = (r!(a), r!(b));
                    r!(d) = Value::bool(if x.is_int() && y.is_int() {
                        x == y
                    } else {
                        self.strict_eq(x, y)
                    });
                }
                Op::Neg { d, a } => {
                    let x = r!(a);
                    r!(d) = if x.is_int() && x.as_int() != 0 && x.as_int() != i32::MIN {
                        Value::int(-x.as_int())
                    } else {
                        let n = self.to_num_r(x)?;
                        Value::num(-n)
                    };
                }
                Op::Not { d, a } => {
                    let t = self.truthy(r!(a));
                    r!(d) = Value::bool(!t);
                }
                Op::BitNot { d, a } => {
                    let n = self.to_i32_r(r!(a))?;
                    r!(d) = Value::int(!n);
                }
                Op::ToNum { d, a } => {
                    let x = r!(a);
                    r!(d) = if x.is_num() {
                        x
                    } else {
                        let n = self.to_num_r(x)?;
                        Value::num(n)
                    };
                }
                Op::TypeOf { d, a } => {
                    let t = self.type_of(r!(a));
                    maybe_gc!();
                    r!(d) = self.new_string(t.to_string());
                }
                Op::Jmp { t } => {
                    pc = cb + t as usize;
                }
                Op::JmpT { c, t } => {
                    if self.truthy(r!(c)) {
                        pc = cb + t as usize;
                    }
                }
                Op::JmpF { c, t } => {
                    if !self.truthy(r!(c)) {
                        pc = cb + t as usize;
                    }
                }
                Op::JLt { a, b, t } => {
                    let (x, y) = (r!(a), r!(b));
                    if if x.is_int() && y.is_int() {
                        x.as_int() < y.as_int()
                    } else {
                        self.less(x, y, false)?
                    } {
                        pc = cb + t as usize;
                    }
                }
                Op::JLe { a, b, t } => {
                    let (x, y) = (r!(a), r!(b));
                    if if x.is_int() && y.is_int() {
                        x.as_int() <= y.as_int()
                    } else {
                        self.less(x, y, true)?
                    } {
                        pc = cb + t as usize;
                    }
                }
                Op::JNLt { a, b, t } => {
                    let (x, y) = (r!(a), r!(b));
                    if !(if x.is_int() && y.is_int() {
                        x.as_int() < y.as_int()
                    } else {
                        self.less(x, y, false)?
                    }) {
                        pc = cb + t as usize;
                    }
                }
                Op::JLtI { a, i, t } => {
                    let x = r!(a);
                    if if x.is_int() {
                        x.as_int() < i as i32
                    } else {
                        self.less(x, Value::int(i as i32), false)?
                    } {
                        pc = cb + t as usize;
                    }
                }
                Op::JLeI { a, i, t } => {
                    let x = r!(a);
                    if if x.is_int() {
                        x.as_int() <= i as i32
                    } else {
                        self.less(x, Value::int(i as i32), true)?
                    } {
                        pc = cb + t as usize;
                    }
                }
                Op::JNLtI { a, i, t } => {
                    let x = r!(a);
                    if !(if x.is_int() {
                        x.as_int() < i as i32
                    } else {
                        self.less(x, Value::int(i as i32), false)?
                    }) {
                        pc = cb + t as usize;
                    }
                }
                Op::JNLeI { a, i, t } => {
                    let x = r!(a);
                    if !(if x.is_int() {
                        x.as_int() <= i as i32
                    } else {
                        self.less(x, Value::int(i as i32), true)?
                    }) {
                        pc = cb + t as usize;
                    }
                }
                Op::JNLe { a, b, t } => {
                    let (x, y) = (r!(a), r!(b));
                    if !(if x.is_int() && y.is_int() {
                        x.as_int() <= y.as_int()
                    } else {
                        self.less(x, y, true)?
                    }) {
                        pc = cb + t as usize;
                    }
                }
                Op::GetGlobal { d, ic } => {
                    let e = &self.ics[ic as usize];
                    let g = self.global.handle();
                    let o = self.heap.obj(g);
                    if o.shape == e.shape && e.shape != DICT {
                        r!(d) = o.slots[e.slot as usize];
                    } else if o.shape == DICT
                        && e.shape == DICT
                        && o.dict
                            .as_ref()
                            .map_or(false, |dd| dd.keys.get(e.slot as usize) == Some(&e.atom))
                    {
                        // dictionary-mode global (>128 builtins): cached index, key re-checked so delete cannot alias
                        r!(d) = o.dict.as_ref().unwrap().vals[e.slot as usize];
                    } else {
                        let atom = e.atom;
                        // any data property: a redefinition as an accessor resets the site
                        if o.shape == DICT && self.flag(g, atom) & F_ACC == 0 {
                            let dd = o.dict.as_ref().unwrap();
                            if let Some(i) = dd.idx.get(&atom).copied() {
                                let v = dd.vals[i];
                                let e = &mut self.ics[ic as usize];
                                e.shape = DICT;
                                e.slot = i as u32;
                                r!(d) = v;
                                continue;
                            }
                        }
                        match self.get_prop_slow(self.global, atom, Some(ic as usize))? {
                            v if v.is_undef() && self.lookup(g, atom).is_none() => {
                                return Err(format!(
                                    "ReferenceError: {} is not defined",
                                    self.atoms[atom as usize]
                                ))
                            }
                            v => r!(d) = v,
                        }
                    }
                }
                Op::CheckGlobal { ic } => {
                    let atom = self.ics[ic as usize].atom;
                    if self.lookup(self.global.handle(), atom).is_none() {
                        return Err(format!(
                            "ReferenceError: {} is not defined",
                            self.atoms[atom as usize].to_lossy()
                        ));
                    }
                }
                Op::SetGlobal { s, ic } => {
                    let e = &self.ics[ic as usize];
                    let g = self.global.handle();
                    let (atom, shape, slot, ns) = (e.atom, e.shape, e.slot, e.new_shape);
                    let o = self.heap.obj_mut(g);
                    let v = r!(s);
                    if o.shape == shape {
                        if ns == NO {
                            o.slots[slot as usize] = v;
                        } else {
                            o.slots.push(v);
                            o.shape = ns;
                        }
                    } else {
                        let gv = self.global;
                        self.set_prop_slow(gv, atom, v, Some(ic as usize))?;
                    }
                }
                Op::GetProp { d, o, ic } => {
                    let v = r!(o);
                    let e = &self.ics[ic as usize];
                    if v.is_obj() {
                        let ob = self.heap.obj(v.handle());
                        if ob.shape == e.shape
                            && (!e.proto
                                || ob.proto == NIL
                                || ob.proto == self.array_proto.handle())
                        {
                            r!(d) = if e.proto {
                                self.heap.obj(self.array_proto.handle()).slots[e.slot as usize]
                            } else {
                                ob.slots[e.slot as usize]
                            };
                            continue;
                        }
                    }
                    let atom = e.atom;
                    r!(d) = self.get_prop_slow(v, atom, Some(ic as usize))?;
                }
                Op::GetLen { d, o, ic } => {
                    let v = r!(o);
                    if v.is_obj() {
                        if let Kind::Array(a) = &self.heap.obj(v.handle()).kind {
                            r!(d) = Value::int(a.len() as i32);
                            continue;
                        }
                    } else if v.is_str() {
                        r!(d) = Value::int(self.heap.str_len(v.handle()) as i32);
                        continue;
                    }
                    let atom = self.ics[ic as usize].atom;
                    r!(d) = self.get_prop_slow(v, atom, Some(ic as usize))?;
                }
                Op::SetProp { o, s, ic } => {
                    let v = r!(o);
                    let val = r!(s);
                    let e = &self.ics[ic as usize];
                    if v.is_obj() {
                        let (shape, slot, ns) = (e.shape, e.slot, e.new_shape);
                        let ob = self.heap.obj_mut(v.handle());
                        if ob.shape == shape {
                            if ns == NO {
                                ob.slots[slot as usize] = val;
                            } else {
                                ob.slots.push(val);
                                ob.shape = ns;
                            }
                            continue;
                        }
                    }
                    let atom = e.atom;
                    self.set_prop_slow(v, atom, val, Some(ic as usize))?;
                }
                Op::DefAcc { o, f, ic, kind } => {
                    let atom = self.ics[ic as usize].atom;
                    let fv = r!(f);
                    let h = r!(o).handle();
                    if kind == 1 {
                        self.set_accessor(h, atom, Some(fv), None, 0);
                    } else {
                        self.set_accessor(h, atom, None, Some(fv), 0);
                    }
                }
                Op::GetElem { d, o, k } => {
                    let (v, key) = (r!(o), r!(k));
                    if v.is_obj() && key.is_int() {
                        if let Kind::Array(a) = &self.heap.obj(v.handle()).kind {
                            let i = key.as_int();
                            let x = if i >= 0 && (i as usize) < a.len() {
                                a[i as usize]
                            } else {
                                UNDEF
                            };
                            if x != HOLE {
                                r!(d) = x;
                                continue;
                            }
                        }
                    }
                    maybe_gc!();
                    r!(d) = self.get_elem_slow(v, key)?;
                }
                Op::SetElem { o, k, s } => {
                    let (v, key, val) = (r!(o), r!(k), r!(s));
                    if v.is_obj() && key.is_int() {
                        let o = self.heap.obj_mut(v.handle());
                        let (ne, sp) = (o.non_ext, self.special);
                        if let Kind::Array(a) = &mut o.kind {
                            let i = key.as_int();
                            if i >= 0 && (i as usize) < a.len() && a[i as usize] != HOLE {
                                a[i as usize] = val;
                                continue;
                            }
                            if i >= 0
                                && !ne
                                && !sp
                                && (i as usize) >= a.len()
                                && (i as usize) < a.len() + (1 << 24)
                            {
                                a.resize(i as usize, HOLE);
                                a.push(val);
                                continue;
                            }
                        }
                    }
                    if !v.is_obj() {
                        if v.is_undef() || v.is_null() {
                            return Err("TypeError: Cannot set properties of undefined".into());
                        }
                        continue;
                    }
                    let atom = self.key_atom_r(key)?;
                    self.set_prop_slow(v, atom, val, None)?;
                }
                Op::NewObj { d } => {
                    maybe_gc!();
                    r!(d) = self.new_object();
                }
                Op::NewArr { d } => {
                    maybe_gc!();
                    r!(d) = self.new_array(Vec::new());
                }
                Op::ArrPush { a, s } => {
                    let (arr, v) = (r!(a), r!(s));
                    if let Kind::Array(x) = &mut self.heap.obj_mut(arr.handle()).kind {
                        x.push(v);
                    }
                }
                Op::New { d, a, argc } => {
                    maybe_gc!();
                    let callee = r!(a);
                    if self.proxy_parts(callee).is_some() {
                        let at = base + a as usize + 2;
                        let n = self.argc_of(argc);
                        let args = self.regs[at..at + n].to_vec();
                        r!(d) = self.construct(callee, &args, callee)?;
                        continue;
                    }
                    if !callee.is_obj()
                        || !matches!(
                            self.heap.obj(callee.handle()).kind,
                            Kind::Func(_) | Kind::Closure(..) | Kind::Native(_)
                        )
                        || matches!(self.heap.obj(callee.handle()).kind, Kind::Native(n) if self.methods.contains(&n))
                    {
                        return Err(format!(
                            "TypeError: {} is not a constructor",
                            self.display(callee)
                        ));
                    }
                    if let Kind::Func(f) | Kind::Closure(f, _) = self.heap.obj(callee.handle()).kind
                    {
                        if self.funcs[f as usize].arrow {
                            return Err("TypeError: arrow function is not a constructor".into());
                        }
                        if self.funcs[f as usize].flags != 0 {
                            return Err("TypeError: not a constructor".into());
                        }
                        if self.funcs[f as usize].kind == FnKind::Method {
                            return Err("TypeError: method is not a constructor".into());
                        }
                    }
                    let pa = self.a_prototype;
                    let pv = self.get_prop_slow(callee, pa, None)?;
                    let h = self.heap.alloc_obj(PLAIN_ROOT, Kind::Plain);
                    self.heap.obj_mut(h).proto = if pv.is_obj() {
                        pv.handle()
                    } else {
                        self.object_proto.handle()
                    };
                    r!(a + 1) = Value::obj(h);
                    match self.heap.obj(callee.handle()).kind {
                        Kind::Native(n) => {
                            let f = self.natives[n as usize];
                            let this = r!(a + 1);
                            let argc = self.argc_of(argc);
                            let v = f(self, this, base + a as usize + 2, argc)?;
                            r!(d) = if v.is_obj() { v } else { this };
                        }
                        Kind::Func(cfid) | Kind::Closure(cfid, _) => {
                            if self.frames.len() >= MAX_DEPTH {
                                return Err("RangeError: Maximum call stack size exceeded".into());
                            }
                            self.ready(cfid)?;
                            let (cn, cp, cs) = {
                                let f = &self.funcs[cfid as usize];
                                (f.nregs as usize, f.nparams as usize, f.start as usize)
                            };
                            let nb = base + a as usize + 1;
                            self.ensure(nb + cn);
                            let argc = self.argc_of(argc);
                            self.argc = argc;
                            for i in argc..cp {
                                self.regs[nb + 1 + i] = UNDEF;
                            }
                            self.frames.push(Frame {
                                fid,
                                pc,
                                base,
                                ret: base + d as usize,
                                construct: true,
                                stop: false,
                                nt: callee,
                            });
                            fid = cfid;
                            nregs = cn;
                            cb = cs;
                            base = nb;
                            pc = cb;
                            self.cur_top = base + nregs;
                        }
                        _ => unreachable!(),
                    }
                }
                Op::SuperNew { d, a, argc } => {
                    maybe_gc!();
                    let (parent, nt) = (r!(a), r!(a + 1));
                    if parent.is_obj() {
                        if let Kind::Func(f) | Kind::Closure(f, _) =
                            self.heap.obj(parent.handle()).kind
                        {
                            self.ready(f)?;
                        }
                    }
                    let target = match parent {
                        p if p.is_obj() => match self.heap.obj(p.handle()).kind {
                            Kind::Func(f) | Kind::Closure(f, _) => {
                                let f = &self.funcs[f as usize];
                                (!f.arrow
                                    && f.flags == 0
                                    && f.kind != FnKind::Method
                                    && nt.is_obj())
                                .then(|| {
                                    let (n, p, s) = (f.nregs, f.nparams, f.start);
                                    (n as usize, p as usize, s as usize)
                                })
                            }
                            _ => None,
                        },
                        _ => None,
                    };
                    let argc = self.argc_of(argc);
                    let Some((cn, cp, cs)) = target else {
                        // a built-in, proxy or bound parent (or no constructor at all)
                        let at = base + a as usize + 2;
                        let args = self.regs[at..at + argc].to_vec();
                        r!(d) = self.construct(parent, &args, nt)?;
                        continue;
                    };
                    if self.frames.len() >= MAX_DEPTH {
                        return Err("RangeError: Maximum call stack size exceeded".into());
                    }
                    let pa = self.a_prototype;
                    let pv = self.get_prop_slow(nt, pa, None)?;
                    let h = self.heap.alloc_obj(PLAIN_ROOT, Kind::Plain);
                    self.heap.obj_mut(h).proto = if pv.is_obj() {
                        pv.handle()
                    } else {
                        self.object_proto.handle()
                    };
                    r!(a + 1) = Value::obj(h);
                    let cfid = match self.heap.obj(parent.handle()).kind {
                        Kind::Func(f) | Kind::Closure(f, _) => f,
                        _ => unreachable!(),
                    };
                    let nb = base + a as usize + 1;
                    self.ensure(nb + cn);
                    self.argc = argc;
                    for i in argc..cp {
                        self.regs[nb + 1 + i] = UNDEF;
                    }
                    self.frames.push(Frame {
                        fid,
                        pc,
                        base,
                        ret: base + d as usize,
                        construct: true,
                        stop: false,
                        nt,
                    });
                    fid = cfid;
                    nregs = cn;
                    cb = cs;
                    base = nb;
                    pc = cb;
                    self.cur_top = base + nregs;
                }
                Op::BindThisOnce { s } => {
                    if r!(s) != UNINIT {
                        return Err(
                            "ReferenceError: Super constructor may only be called once".into()
                        );
                    }
                }
                Op::PrivGet { d, o, k } => {
                    maybe_gc!();
                    let (obj, key) = (r!(o), r!(k));
                    r!(d) = self.priv_get(obj, key)?;
                }
                Op::PrivSet { o, k, s } => {
                    maybe_gc!();
                    let (obj, key, val) = (r!(o), r!(k), r!(s));
                    self.priv_set(obj, key, val)?;
                }
                Op::SuperGet { d, h, k } => {
                    maybe_gc!();
                    let (home, this, key) = (r!(h), r!(h + 1), r!(k));
                    r!(d) = self.super_get(home, this, key)?;
                }
                Op::SuperSet { h, k, s } => {
                    maybe_gc!();
                    let (home, this, key, val) = (r!(h), r!(h + 1), r!(k), r!(s));
                    self.super_set(home, this, key, val)?;
                }
                Op::InstOf { d, a, b } => {
                    let (x, f) = (r!(a), r!(b));
                    r!(d) = Value::bool(self.instance_of(x, f)?);
                }
                Op::GetIter { d, o } => {
                    maybe_gc!();
                    let v = r!(o);
                    let (it, next) = self.get_iterator(v)?;
                    r!(d) = it;
                    r!(d + 1) = next;
                }
                Op::IterNext { d, it, t } => {
                    maybe_gc!();
                    if !self.iter_next_op(base + d as usize, base + it as usize)? {
                        pc = cb + t as usize;
                    }
                }
                Op::IterClose { it, quiet } => {
                    if !r!(it + 1).is_undef() {
                        r!(it + 1) = UNDEF;
                        let iter = r!(it);
                        self.iter_close(iter, quiet)?;
                    }
                }
                Op::RequireObj { s } => {
                    let v = r!(s);
                    if v.is_undef() || v.is_null() {
                        return Err(format!(
                            "TypeError: Cannot destructure '{}' as it has no properties",
                            self.display(v)
                        ));
                    }
                }
                Op::RestProps { o, s, ex } => {
                    maybe_gc!();
                    let (to, from, ex) = (r!(o), r!(s), r!(ex));
                    self.rest_props(to, from, ex)?;
                }
                // a finished iterator is marked by an undefined iterator register
                Op::IterStep { d, it } => {
                    maybe_gc!();
                    if r!(it).is_undef()
                        || !self.iter_next_op(base + d as usize, base + it as usize)?
                    {
                        r!(it) = UNDEF;
                        r!(d) = UNDEF;
                    }
                }
                Op::IterRest { d, it } => {
                    maybe_gc!();
                    r!(d) = self.iter_rest(base + d as usize + 1, base + it as usize)?;
                }
                Op::CopyProps { o, s } => {
                    maybe_gc!();
                    let (to, from) = (r!(o), r!(s));
                    self.copy_props(to, from)?;
                }
                Op::SpreadArgs { a, s } => {
                    let (at, list) = (base + a as usize + 2, r!(s));
                    self.spread_n = self.spread_args(at, list)?;
                    // the arguments can reach past the frame: nested calls must go above them
                    self.cur_top = (base + nregs).max(at + self.spread_n);
                }
                Op::Spread { a, s } => {
                    maybe_gc!();
                    let (arr, v) = (r!(a), r!(s));
                    self.spread_into(arr, v)?;
                }
                Op::Rest { d, a, from } => {
                    let args = r!(a);
                    r!(d) = self.rest_of(args, from as usize, self.argc);
                }
                Op::In { d, a, b } => {
                    let (k, o) = (r!(a), r!(b));
                    if !o.is_obj() {
                        return Err("TypeError: Cannot use 'in' operator to search for a key in a non-object".into());
                    }
                    let atom = self.key_atom_r(k)?;
                    self.fn_meta(o.handle());
                    r!(d) = Value::bool(self.has_property_r(o.handle(), atom)?);
                }
                Op::Delete { d, o, k } => {
                    let (ov, key) = (r!(o), r!(k));
                    if ov.is_undef() || ov.is_null() {
                        return Err("TypeError: Cannot convert undefined or null to object".into());
                    }
                    let mut ok = true;
                    if ov.is_obj() {
                        let atom = self.key_atom_r(key)?;
                        ok = match self.proxy_parts(ov) {
                            Some(p) => self.proxy_delete(p, atom)?,
                            None => self.delete_own(ov.handle(), atom),
                        };
                    }
                    r!(d) = Value::bool(ok);
                }
                Op::ForInKeys { d, o } => {
                    maybe_gc!();
                    let ov = r!(o);
                    r!(d) = self.for_in_keys(ov);
                }
                Op::Call { d, a, argc, u } => {
                    if u {
                        r!(a + 1) = UNDEF;
                    }
                    let callee = r!(a);
                    if !callee.is_obj() {
                        return Err(format!(
                            "TypeError: {} is not a function",
                            self.display(callee)
                        ));
                    }
                    match self.heap.obj(callee.handle()).kind {
                        Kind::Func(cfid) | Kind::Closure(cfid, _) => {
                            if self.frames.len() >= MAX_DEPTH {
                                return Err("RangeError: Maximum call stack size exceeded".into());
                            }
                            self.ready(cfid)?;
                            let (cn, cp, cs, flags) = {
                                let f = &self.funcs[cfid as usize];
                                if matches!(f.kind, FnKind::Ctor | FnKind::Derived) {
                                    return Err(class_rt::needs_new(&f.name));
                                }
                                (
                                    f.nregs as usize,
                                    f.nparams as usize,
                                    f.start as usize,
                                    f.flags,
                                )
                            };
                            if flags != 0 {
                                maybe_gc!();
                                let n = self.argc_of(argc);
                                r!(d) = self.call_suspendable(base + a as usize, n)?;
                                continue;
                            }
                            let nb = base + a as usize + 1;
                            self.ensure(nb + cn);
                            let argc = self.argc_of(argc);
                            self.argc = argc;
                            for i in argc..cp {
                                self.regs[nb + 1 + i] = UNDEF;
                            }
                            self.frames.push(Frame {
                                fid,
                                pc,
                                base,
                                ret: base + d as usize,
                                construct: false,
                                stop: false,
                                nt: UNDEF,
                            });
                            fid = cfid;
                            nregs = cn;
                            cb = cs;
                            base = nb;
                            pc = cb;
                            self.cur_top = base + nregs;
                        }
                        Kind::Native(n) => {
                            maybe_gc!();
                            let f = self.natives[n as usize];
                            let this = r!(a + 1);
                            let argc = self.argc_of(argc);
                            let v = f(self, this, base + a as usize + 2, argc)?;
                            r!(d) = v;
                        }
                        Kind::Proxy(..) => {
                            let this = r!(a + 1);
                            let at = base + a as usize + 2;
                            let n = self.argc_of(argc);
                            let args = self.regs[at..at + n].to_vec();
                            r!(d) = self.call_value(callee, this, &args)?;
                        }
                        _ => return Err("TypeError: not a function".into()),
                    }
                }
                Op::DirectEval { a, site } => {
                    if r!(a) == self.eval_fn {
                        maybe_gc!();
                        let (src, this) = (r!(a + 2), r!(a + 1));
                        let at = self.eval_sites[site as usize].clone();
                        let env = at.env_reg.map_or(UNDEF, |e| r!(e));
                        self.cur_top = base + nregs;
                        r!(a) = self.run_eval(Some(site), &at, src, env, this)?;
                        pc += 1;
                    } else {
                        r!(a + 1) = UNDEF;
                    }
                }
                Op::Arguments { d } => {
                    // no collection here: surplus arguments may sit above this frame's scanned registers
                    r!(d) = self.arguments_object(base);
                }
                Op::MkEnv { d, n } => {
                    if self.heap.should_collect() {
                        let top = base + nregs;
                        self.collect(top);
                    }
                    r!(d) = self.mk_env(base, n);
                }
                Op::BlockEnv { d, p, n } => {
                    if self.heap.should_collect() {
                        let top = base + nregs;
                        self.collect(top);
                    }
                    let mut v = vec![UNINIT; n as usize + 1];
                    v[0] = r!(p);
                    r!(d) = self.new_array(v);
                }
                Op::CopyEnv { e } => {
                    if self.heap.should_collect() {
                        let top = base + nregs;
                        self.collect(top);
                    }
                    let env = r!(e);
                    r!(e) = self.copy_env(env);
                }
                Op::CheckTdz { s, k } => {
                    if r!(s) == UNINIT {
                        let name = self.funcs[fid as usize].consts[k as usize];
                        return Err(format!(
                            "ReferenceError: Cannot access '{}' before initialization",
                            self.to_string(name)
                        ));
                    }
                }
                Op::ThrowDeleteSuper => {
                    return Err("ReferenceError: Unsupported reference to 'super'".into());
                }
                Op::ThrowConst => {
                    return Err("TypeError: Assignment to constant variable.".into());
                }
                Op::ToStr { d, a } => {
                    maybe_gc!();
                    let v = r!(a);
                    r!(d) = if v.is_str() {
                        v
                    } else {
                        let s = self.to_str_r(v)?;
                        self.new_string(s)
                    };
                }
                Op::ToKey { d, a } => {
                    maybe_gc!();
                    let v = r!(a);
                    r!(d) = self.to_primitive(v, true)?;
                }
                Op::DefElem { o, k, v, kind } => {
                    maybe_gc!();
                    let (h, key, val) = (r!(o).handle(), r!(k), r!(v));
                    let atom = self.key_atom(key);
                    match kind {
                        1 => self.set_accessor(h, atom, Some(val), None, 0),
                        2 => self.set_accessor(h, atom, None, Some(val), 0),
                        _ => self.define_own(h, atom, val, 0),
                    }
                }
                Op::LoadEnvIn { d } => {
                    r!(d) = self.env_in(base);
                }
                Op::ParentEnv { d, e } => {
                    let env = r!(e);
                    r!(d) = self.env_get(env, 0);
                }
                Op::GetEnv { d, e, i } => {
                    let env = r!(e);
                    r!(d) = self.env_get(env, i as usize + 1);
                }
                Op::SetEnv { e, i, s } => {
                    let (env, v) = (r!(e), r!(s));
                    self.env_set(env, i as usize + 1, v);
                }
                Op::MkClosure { d, k, e } => {
                    if self.heap.should_collect() {
                        let top = base + nregs;
                        self.collect(top);
                    }
                    let (f, env) = (self.funcs[fid as usize].consts[k as usize], r!(e));
                    r!(d) = self.mk_closure(f, env);
                }
                Op::Ret { r: rr } => {
                    let mut v = r!(rr);
                    let fl = self.frames.len();
                    while !self.handlers.is_empty()
                        && self
                            .handlers
                            .last()
                            .map_or(false, |h| h.frames_len >= fl && fl > 0)
                    {
                        self.handlers.pop();
                    }
                    match self.frames.pop() {
                        Some(f) => {
                            if f.stop {
                                return Ok(v);
                            }
                            if f.construct && !v.is_obj() {
                                v = self.regs[base];
                            }
                            self.regs[f.ret] = v;
                            fid = f.fid;
                            pc = f.pc;
                            base = f.base;
                            let cf = &self.funcs[fid as usize];
                            nregs = cf.nregs as usize;
                            cb = cf.start as usize;
                            self.cur_top = base + nregs;
                        }
                        None => return Ok(v),
                    }
                }
                Op::RetUndef => {
                    let fl = self.frames.len();
                    while !self.handlers.is_empty()
                        && self
                            .handlers
                            .last()
                            .map_or(false, |h| h.frames_len >= fl && fl > 0)
                    {
                        self.handlers.pop();
                    }
                    match self.frames.pop() {
                        Some(f) => {
                            if f.stop {
                                return Ok(UNDEF);
                            }
                            self.regs[f.ret] = if f.construct { self.regs[base] } else { UNDEF };
                            fid = f.fid;
                            pc = f.pc;
                            base = f.base;
                            let cf = &self.funcs[fid as usize];
                            nregs = cf.nregs as usize;
                            cb = cf.start as usize;
                            self.cur_top = base + nregs;
                        }
                        None => return Ok(UNDEF),
                    }
                }
                Op::Throw { r: rr } => {
                    let v = r!(rr);
                    self.thrown = Some(v);
                    return Err(format!("Uncaught {}", self.to_string(v)));
                }
                Op::TryEnter { r: rr, t } => {
                    self.handlers.push(Handler {
                        frames_len: self.frames.len(),
                        fid,
                        base,
                        reg: rr as usize,
                        pc: t as usize,
                    });
                }
                Op::This { d } => {
                    let t = self.regs[base];
                    if !t.is_obj() {
                        maybe_gc!();
                        let o = if t.is_undef() || t.is_null() {
                            self.global
                        } else {
                            self.wrap(t)
                        };
                        self.regs[base] = o;
                    }
                    r!(d) = self.regs[base];
                }
                Op::NewTarget { d } => {
                    r!(d) = self.frames.last().map_or(UNDEF, |f| f.nt);
                }
                Op::TryLeave => {
                    self.handlers.pop();
                }
                Op::Yield { d, v, kind } => {
                    let value = r!(v);
                    self.suspend(kind, d, (pc - cb) as u32);
                    return Ok(value);
                }
                Op::ResumeThrow { d } => {
                    if r!(d + 1) == Value::int(2) {
                        return Err(self.resume_throw(r!(d)));
                    }
                }
                Op::GetAsyncIter { d, o } => {
                    maybe_gc!();
                    let v = r!(o);
                    let (it, next) = self.get_async_iterator(v)?;
                    r!(d) = it;
                    r!(d + 1) = next;
                }
                Op::DelegCall { d, it } => {
                    maybe_gc!();
                    self.deleg_call(base + d as usize, base + it as usize)?;
                }
                Op::DelegDone { d, it, asynch } => {
                    maybe_gc!();
                    let _ = it;
                    self.deleg_done(base + d as usize, asynch)?;
                }
                Op::AsyncNext { d, it } => {
                    maybe_gc!();
                    self.async_next(base + d as usize, base + it as usize)?;
                }
                Op::AsyncStep { d, it, t } => {
                    maybe_gc!();
                    if !self.async_step(base + d as usize, base + it as usize)? {
                        pc = cb + t as usize;
                    }
                }
                Op::AsyncClose { d, it, quiet } => {
                    maybe_gc!();
                    self.async_close(base + d as usize, base + it as usize, quiet)?;
                }
            }
        }
    }
    /// environment the running function's closure was created with (callee sits just below the frame base)
    fn env_in(&self, base: usize) -> Value {
        if base == 0 {
            return UNDEF;
        }
        let c = self.regs[base - 1];
        if c.is_obj() {
            if let Kind::Closure(_, e) = self.heap.obj(c.handle()).kind {
                return e;
            }
        }
        UNDEF
    }
    #[inline(never)]
    fn mk_env(&mut self, base: usize, n: u16) -> Value {
        let mut v = vec![UNDEF; n as usize + 1];
        v[0] = self.env_in(base);
        self.new_array(v)
    }
    #[inline(never)]
    fn copy_env(&mut self, env: Value) -> Value {
        let v = match &self.heap.obj(env.handle()).kind {
            Kind::Array(a) => a.clone(),
            _ => return env,
        };
        self.new_array(v)
    }
    #[inline(never)]
    pub(crate) fn mk_closure(&mut self, f: Value, env: Value) -> Value {
        match self.heap.obj(f.handle()).kind {
            Kind::Func(fid) => {
                let v = Value::obj(self.heap.alloc_obj(PLAIN_ROOT, Kind::Closure(fid, env)));
                self.set_fn_kind_proto(v, fid);
                v
            }
            _ => UNDEF,
        }
    }
    #[inline(never)]
    fn env_set(&mut self, env: Value, i: usize, v: Value) {
        if let Kind::Array(a) = &mut self.heap.obj_mut(env.handle()).kind {
            a[i] = v;
        }
    }
    #[inline(always)]
    fn env_get(&self, env: Value, i: usize) -> Value {
        if let Kind::Array(a) = &self.heap.obj(env.handle()).kind {
            return a[i];
        }
        UNDEF
    }
    #[inline(always)]
    fn ensure(&mut self, n: usize) {
        if self.regs.len() < n {
            self.grow_regs(n);
        }
    }
    #[cold]
    #[inline(never)]
    fn grow_regs(&mut self, n: usize) {
        let l = (n * 2).max(4096);
        self.regs.resize(l, UNDEF);
    }
    fn add_slow(&mut self, x: Value, y: Value) -> R<Value> {
        if x.is_obj() || y.is_obj() {
            let mark = self.roots.len();
            let x = self.to_primitive_default(x)?;
            self.roots.push(x);
            let y = self.to_primitive_default(y);
            self.roots.truncate(mark);
            return self.add_slow(x, y?);
        }
        no_sym(x, "string")?;
        no_sym(y, "string")?;
        if x.is_str() || y.is_str() {
            return self.concat(x, y);
        }
        let (p, q) = (self.to_num(x), self.to_num(y));
        Ok(Value::num(p + q))
    }
    fn get_elem_slow(&mut self, v: Value, key: Value) -> R<Value> {
        if v.is_str() && key.is_int() {
            let i = key.as_int();
            let u = if i >= 0 {
                self.heap.flatten(v.handle()).get(i as usize)
            } else {
                None
            };
            return Ok(match u {
                Some(u) => self.new_string(JsString::from_units(&[u])),
                None => UNDEF,
            });
        }
        if v.is_obj() && key.is_str() {
            if matches!(self.heap.obj(v.handle()).kind, Kind::Array(_)) {
                let idx = canon_index(self.heap.flatten(key.handle()));
                if let (Some(i), Kind::Array(a)) = (idx, &self.heap.obj(v.handle()).kind) {
                    return Ok(a.get(i as usize).copied().unwrap_or(UNDEF));
                }
            }
        }
        let atom = self.key_atom_r(key)?;
        self.get_prop_slow(v, atom, None)
    }
}

// ---------- natives ----------
/// implicit conversion of a symbol is a TypeError
fn no_sym(v: Value, to: &str) -> R<()> {
    if v.is_sym() {
        return Err(format!(
            "TypeError: Cannot convert a Symbol value to a {}",
            to
        ));
    }
    Ok(())
}
fn canon_index(s: &JsString) -> Option<u32> {
    let JsString::Latin1(b) = s else {
        return None;
    };
    if b.is_empty()
        || b.len() > 9
        || !b.iter().all(|c| c.is_ascii_digit())
        || (b[0] == b'0' && b.len() > 1)
    {
        return None;
    }
    Some(b.iter().fold(0, |v, c| v * 10 + u32::from(c - b'0')))
}
/// own `message` and `cause`, both non-enumerable
fn err_fill(vm: &mut Vm, o: Value, m: Value, options: Value) -> R<()> {
    if !m.is_undef() {
        let s = vm.to_str_r(m)?;
        let (a, sv) = (vm.intern("message"), vm.heap.alloc_str(s));
        vm.define_own(o.handle(), a, Value::str(sv), F_NOENUM);
    }
    if options.is_obj() {
        let a = vm.intern("cause");
        if vm.has_property(options.handle(), a) {
            let v = vm.get_prop_slow(options, a, None)?;
            vm.define_own(o.handle(), a, v, F_NOENUM);
        }
    }
    Ok(())
}
fn err_ctor(vm: &mut Vm, this: Value, b: usize, c: usize, which: usize) -> R<Value> {
    // called as a function (`Error('x')`) there is no fresh `this`: make the object here
    let o = if this.is_obj() && vm.is_error(this) {
        this
    } else {
        let o = vm.new_object();
        let p = vm.error_protos[which];
        vm.heap.obj_mut(o.handle()).proto = p.handle();
        o
    };
    let m = arg(vm, b, c, 0);
    let options = arg(vm, b, c, 1);
    vm.roots.push(o);
    let r = err_fill(vm, o, m, options);
    vm.roots.pop();
    r.map(|_| o)
}
fn n_err_error(vm: &mut Vm, t: Value, b: usize, c: usize) -> R<Value> {
    err_ctor(vm, t, b, c, 0)
}
fn n_err_type(vm: &mut Vm, t: Value, b: usize, c: usize) -> R<Value> {
    err_ctor(vm, t, b, c, 1)
}
fn n_err_range(vm: &mut Vm, t: Value, b: usize, c: usize) -> R<Value> {
    err_ctor(vm, t, b, c, 2)
}
fn n_err_reference(vm: &mut Vm, t: Value, b: usize, c: usize) -> R<Value> {
    err_ctor(vm, t, b, c, 3)
}
fn n_err_syntax(vm: &mut Vm, t: Value, b: usize, c: usize) -> R<Value> {
    err_ctor(vm, t, b, c, 4)
}
fn n_err_eval(vm: &mut Vm, t: Value, b: usize, c: usize) -> R<Value> {
    err_ctor(vm, t, b, c, 5)
}
fn n_err_uri(vm: &mut Vm, t: Value, b: usize, c: usize) -> R<Value> {
    err_ctor(vm, t, b, c, 6)
}
fn n_err_to_string(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> R<Value> {
    if !this.is_obj() {
        return Err("TypeError: Error.prototype.toString called on non-object".into());
    }
    let s = vm.error_text(this);
    Ok(Value::str(vm.heap.alloc_str(s)))
}
fn arg(vm: &Vm, base: usize, argc: usize, i: usize) -> Value {
    if i < argc {
        vm.regs[base + i]
    } else {
        UNDEF
    }
}
/// ToString(this) as a heap string handle, flattened
fn this_handle(vm: &mut Vm, this: Value, name: &str) -> R<u32> {
    if this.is_undef() || this.is_null() {
        return Err(format!(
            "TypeError: String.prototype.{} called on null or undefined",
            name
        ));
    }
    let h = if this.is_str() {
        this.handle()
    } else {
        let s = vm.to_str_r(this)?;
        vm.heap.alloc_str(s)
    };
    vm.roots.push(Value::str(h));
    vm.roots.pop();
    vm.heap.flatten(h);
    Ok(h)
}
/// ToIntegerOrInfinity of the position argument of `charAt` and friends
fn pos_arg(vm: &mut Vm, b: usize, argc: usize) -> R<f64> {
    let i = arg(vm, b, argc, 0);
    let n = vm.to_num_r(i)?;
    Ok(if n.is_nan() { 0.0 } else { n.trunc() })
}
/// the code unit at the position argument, if it is in range
fn unit_at(vm: &mut Vm, this: Value, b: usize, argc: usize, name: &str) -> R<Option<u16>> {
    let h = this_handle(vm, this, name)?;
    let i = arg(vm, b, argc, 0);
    let i = if i.is_int() {
        i.as_int() as f64
    } else {
        pos_arg(vm, b, argc)?
    };
    Ok(if i >= 0.0 {
        vm.heap.flat(h).get(i as usize)
    } else {
        None
    })
}
fn n_char_code_at(vm: &mut Vm, this: Value, b: usize, argc: usize) -> R<Value> {
    Ok(match unit_at(vm, this, b, argc, "charCodeAt")? {
        Some(c) => Value::int(c as i32),
        None => Value::dbl(f64::NAN),
    })
}
fn n_char_at(vm: &mut Vm, this: Value, b: usize, argc: usize) -> R<Value> {
    let t = unit_at(vm, this, b, argc, "charAt")?
        .map_or_else(JsString::new, |u| JsString::from_units(&[u]));
    Ok(vm.new_string(t))
}
fn n_index_of(vm: &mut Vm, this: Value, b: usize, argc: usize) -> R<Value> {
    let h = this_handle(vm, this, "indexOf")?;
    let nv = arg(vm, b, argc, 0);
    let n = vm.to_str_r(nv)?;
    let fv = arg(vm, b, argc, 1);
    let from = vm.to_num_r(fv)?;
    let from = if from.is_nan() {
        0.0
    } else {
        from.clamp(0.0, vm.heap.str_len(h) as f64)
    };
    vm.heap.flatten(h);
    Ok(Value::int(
        vm.heap
            .flat(h)
            .find(&n, from as usize)
            .map_or(-1, |i| i as i32),
    ))
}
fn n_split(vm: &mut Vm, this: Value, b: usize, argc: usize) -> R<Value> {
    let sv = arg(vm, b, argc, 0);
    let limit = arg(vm, b, argc, 1);
    if sv.is_obj() {
        return vm.call_global("%reSplit", &[this, sv, limit]);
    }
    let h = this_handle(vm, this, "split")?;
    let limit = if limit.is_undef() {
        u32::MAX as usize
    } else {
        vm.to_i32(limit) as u32 as usize
    };
    let s = vm.heap.flat(h).clone();
    let mut parts: Vec<JsString> = vec![];
    if limit == 0 {
    } else if sv.is_undef() {
        parts.push(s);
    } else {
        let sep = vm.to_str_r(sv)?;
        if sep.is_empty() {
            parts.extend((0..s.len().min(limit)).map(|i| s.slice(i, i + 1)));
        } else {
            let mut at = 0;
            while let Some(i) = s.find(&sep, at) {
                parts.push(s.slice(at, i));
                at = i + sep.len();
                if parts.len() >= limit {
                    break;
                }
            }
            if parts.len() < limit {
                parts.push(s.slice(at, s.len()));
            }
        }
    }
    let vals: Vec<Value> = parts.into_iter().map(|p| vm.new_string(p)).collect();
    Ok(vm.new_array(vals))
}
fn n_floor(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let v = arg(vm, b, c, 0);
    let n = vm.to_num_r(v)?;
    Ok(Value::num(n.floor()))
}
fn n_sqrt(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let v = arg(vm, b, c, 0);
    let n = vm.to_num_r(v)?;
    Ok(Value::num(n.sqrt()))
}
fn n_abs(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let v = arg(vm, b, c, 0);
    let n = vm.to_num_r(v)?;
    Ok(Value::num(n.abs()))
}
fn n_max(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let mut m = f64::NEG_INFINITY;
    for i in 0..c {
        let v = vm.regs[b + i];
        let n = vm.to_num_r(v)?;
        if n.is_nan() {
            return Ok(Value::dbl(n));
        }
        if n > m {
            m = n;
        }
    }
    Ok(Value::num(m))
}
fn n_min(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let mut m = f64::INFINITY;
    for i in 0..c {
        let v = vm.regs[b + i];
        let n = vm.to_num_r(v)?;
        if n.is_nan() {
            return Ok(Value::dbl(n));
        }
        if n < m {
            m = n;
        }
    }
    Ok(Value::num(m))
}

//! Proxy (FL.J1.1): the traps the preludes use (get, set, has, deleteProperty, apply, construct, ownKeys,
//! getOwnPropertyDescriptor, defineProperty). A missing trap forwards to the target. Trap invariants are not
//! checked and `getPrototypeOf`/`preventExtensions` traps are not implemented. A proxy cell is an empty
//! dictionary-mode object, so no inline cache can ever match or write it.
use super::*;
use crate::ast::FnKind;

impl Vm {
    pub(super) fn proxy_parts(&self, v: Value) -> Option<(Value, Value)> {
        if !v.is_obj() {
            return None;
        }
        match self.heap.obj(v.handle()).kind {
            Kind::Proxy(t, h) => Some((t, h)),
            _ => None,
        }
    }
    pub(super) fn new_proxy(&mut self, target: Value, handler: Value) -> Value {
        let h = self
            .heap
            .alloc_obj(PLAIN_ROOT, Kind::Proxy(target, handler));
        let o = self.heap.obj_mut(h);
        o.shape = DICT;
        o.dict = Some(Box::default());
        Value::obj(h)
    }
    /// the property key `atom` names, as script sees it
    pub(super) fn key_value(&mut self, atom: u32) -> Value {
        if self.syms.contains_key(&atom) {
            return Value::sym(atom);
        }
        let s = self.atoms[atom as usize].clone();
        self.new_string(s)
    }
    fn trap(&mut self, handler: Value, name: &str) -> R<Option<Value>> {
        let a = self.intern(name);
        let f = self.get_prop_slow(handler, a, None)?;
        if f.is_undef() || f.is_null() {
            return Ok(None);
        }
        if !self.callable(f) {
            return Err(format!(
                "TypeError: proxy trap '{}' is not a function",
                name
            ));
        }
        Ok(Some(f))
    }
    pub(super) fn proxy_get(&mut self, p: (Value, Value), atom: u32, recv: Value) -> R<Value> {
        let (t, h) = p;
        if let Some(f) = self.trap(h, "get")? {
            let k = self.key_value(atom);
            return self.call_value(f, h, &[t, k, recv]);
        }
        // forward: an accessor up the target's chain still sees the proxy as `this`
        if t.is_obj() && self.special {
            let mut cur = t.handle();
            let mut depth = 0;
            while cur != NIL && depth < 10_000 {
                if let Some(x) = self.lookup(cur, atom) {
                    if self.flag(cur, atom) & F_ACC != 0 {
                        return self.acc_get(cur, atom, x, recv);
                    }
                    break;
                }
                cur = self.proto_of(cur);
                depth += 1;
            }
        }
        self.get_prop_slow(t, atom, None)
    }
    pub(super) fn proxy_set(
        &mut self,
        p: (Value, Value),
        atom: u32,
        val: Value,
        recv: Value,
    ) -> R<()> {
        let (t, h) = p;
        if let Some(f) = self.trap(h, "set")? {
            let k = self.key_value(atom);
            self.call_value(f, h, &[t, k, val, recv])?;
            return Ok(());
        }
        self.set_prop_slow(t, atom, val, None)
    }
    /// HasProperty, with the `has` trap of a proxy anywhere on the chain
    pub(super) fn has_property_r(&mut self, obj: u32, atom: u32) -> R<bool> {
        let mut cur = obj;
        let mut depth = 0;
        while cur != NIL && depth < 10_000 {
            if let Some((t, h)) = self.proxy_parts(Value::obj(cur)) {
                if let Some(f) = self.trap(h, "has")? {
                    let k = self.key_value(atom);
                    let r = self.call_value(f, h, &[t, k])?;
                    return Ok(self.truthy(r));
                }
                cur = t.handle();
                self.fn_meta(cur);
                continue;
            }
            if self.has_own_raw(cur, atom) {
                return Ok(true);
            }
            cur = self.proto_of(cur);
            depth += 1;
        }
        Ok(false)
    }
    pub(super) fn proxy_delete(&mut self, p: (Value, Value), atom: u32) -> R<bool> {
        let (t, h) = p;
        if let Some(f) = self.trap(h, "deleteProperty")? {
            let k = self.key_value(atom);
            let r = self.call_value(f, h, &[t, k])?;
            return Ok(self.truthy(r));
        }
        match self.proxy_parts(t) {
            Some(inner) => self.proxy_delete(inner, atom),
            None => Ok(self.delete_own(t.handle(), atom)),
        }
    }
    /// the atoms the `ownKeys` trap answers, or `None` without a trap
    pub(super) fn proxy_own_keys(&mut self, p: (Value, Value)) -> R<Option<Vec<u32>>> {
        let (t, h) = p;
        let Some(f) = self.trap(h, "ownKeys")? else {
            return Ok(None);
        };
        let list = self.call_value(f, h, &[t])?;
        if !list.is_obj() {
            return Err("TypeError: ownKeys trap result is not an object".into());
        }
        let n = self.len_of(list)?;
        let mut out = vec![];
        for i in 0..n {
            let k = self.get_idx(list, i)?;
            if !(k.is_str() || k.is_sym()) {
                return Err("TypeError: ownKeys trap result has a non-key element".into());
            }
            out.push(self.key_atom(k));
        }
        Ok(Some(out))
    }
    /// attribute bits of own property `atom` of the proxy, `None` if it reports no such property; the second
    /// value is the descriptor object the trap returned
    pub(super) fn proxy_descriptor(
        &mut self,
        p: (Value, Value),
        atom: u32,
    ) -> R<Option<Option<Value>>> {
        let (t, h) = p;
        let Some(f) = self.trap(h, "getOwnPropertyDescriptor")? else {
            return Ok(None);
        };
        let k = self.key_value(atom);
        let d = self.call_value(f, h, &[t, k])?;
        if d.is_undef() {
            return Ok(Some(None));
        }
        if !d.is_obj() {
            return Err("TypeError: getOwnPropertyDescriptor trap result is not an object".into());
        }
        Ok(Some(Some(d)))
    }
    /// true if a `defineProperty` trap handled the definition
    pub(super) fn proxy_define(&mut self, p: (Value, Value), key: Value, desc: Value) -> R<bool> {
        let (t, h) = p;
        let Some(f) = self.trap(h, "defineProperty")? else {
            return Ok(false);
        };
        let r = self.call_value(f, h, &[t, key, desc])?;
        if !self.truthy(r) {
            return Err("TypeError: proxy defineProperty trap returned false".into());
        }
        Ok(true)
    }
    pub(super) fn proxy_call(
        &mut self,
        p: (Value, Value),
        this: Value,
        args: &[Value],
    ) -> R<Value> {
        let (t, h) = p;
        if !self.callable(t) {
            return Err("TypeError: proxy target is not a function".into());
        }
        match self.trap(h, "apply")? {
            Some(f) => {
                let list = self.new_array(args.to_vec());
                self.call_value(f, h, &[t, this, list])
            }
            None => self.call_value(t, this, args),
        }
    }
    /// [[Construct]] of `f` with an explicit `new.target` (Reflect.construct, proxies)
    pub(super) fn construct(&mut self, f: Value, args: &[Value], nt: Value) -> R<Value> {
        let not_ctor = "TypeError: value is not a constructor";
        if let Some((t, h)) = self.proxy_parts(f) {
            let nt = if nt == f { f } else { nt };
            return match self.trap(h, "construct")? {
                Some(tr) => {
                    let list = self.new_array(args.to_vec());
                    let r = self.call_value(tr, h, &[t, list, nt])?;
                    if !r.is_obj() {
                        return Err("TypeError: proxy construct trap returned a non-object".into());
                    }
                    Ok(r)
                }
                None => self.construct(t, args, if nt == f { t } else { nt }),
            };
        }
        if !self.is_constructor(f) || !self.is_constructor(nt) {
            return Err(not_ctor.into());
        }
        let pa = self.a_prototype;
        let pv = self.get_prop_slow(nt, pa, None)?;
        let proto = if pv.is_obj() {
            pv.handle()
        } else {
            self.object_proto.handle()
        };
        let obj = self.heap.alloc_obj(PLAIN_ROOT, Kind::Plain);
        self.heap.obj_mut(obj).proto = proto;
        let this = Value::obj(obj);
        let top = self.cur_top;
        let res = match self.heap.obj(f.handle()).kind {
            Kind::Native(n) => {
                self.ensure(top + args.len() + 3);
                self.regs[top] = f;
                self.regs[top + 1] = this;
                for (i, a) in args.iter().enumerate() {
                    self.regs[top + 2 + i] = *a;
                }
                let nf = self.natives[n as usize];
                self.cur_top = top + args.len() + 3;
                nf(self, this, top + 2, args.len()).map(|v| {
                    if !v.is_obj() {
                        return this;
                    }
                    if v != this && nt != f {
                        self.heap.obj_mut(v.handle()).proto = proto;
                    }
                    v
                })
            }
            Kind::Func(fid) | Kind::Closure(fid, _) => {
                if self.frames.len() >= MAX_DEPTH {
                    return Err("RangeError: Maximum call stack size exceeded".into());
                }
                self.ready(fid)?;
                let fnc = Rc::clone(&self.funcs[fid as usize]);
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
                    construct: true,
                    stop: true,
                    nt,
                });
                self.run_from(fid, nb, false)
                    .map(|v| if v.is_obj() { v } else { self.regs[nb] })
            }
            _ => Err(not_ctor.into()),
        };
        self.cur_top = top;
        res
    }
    pub(super) fn is_constructor(&self, f: Value) -> bool {
        if !f.is_obj() {
            return false;
        }
        match self.heap.obj(f.handle()).kind {
            Kind::Native(n) => f == self.symbol_ctor || !self.methods.contains(&n),
            Kind::Func(n) | Kind::Closure(n, _) => {
                let f = &self.funcs[n as usize];
                !f.arrow && f.flags == 0 && f.kind != FnKind::Method
            }
            Kind::Proxy(t, _) => self.is_constructor(t),
            _ => false,
        }
    }
}

pub(super) fn n_proxy(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    if !this.is_obj() || vm.proxy_parts(this).is_some() || this == vm.global {
        return Err("TypeError: Constructor Proxy requires 'new'".into());
    }
    let (t, h) = (arg(vm, b, c, 0), arg(vm, b, c, 1));
    if !t.is_obj() || !h.is_obj() {
        return Err("TypeError: Cannot create proxy with a non-object as target or handler".into());
    }
    Ok(vm.new_proxy(t, h))
}
/// `%construct(F, argumentsArray, newTarget)`: the engine half of `Reflect.construct`
pub(super) fn n_construct(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let (f, list, nt) = (arg(vm, b, c, 0), arg(vm, b, c, 1), arg(vm, b, c, 2));
    if !list.is_obj() {
        return Err("TypeError: CreateListFromArrayLike called on non-object".into());
    }
    let n = vm.len_of(list)?;
    let mut args = vec![];
    let mark = vm.roots.len();
    for i in 0..n {
        let a = vm.get_idx(list, i)?;
        vm.roots.push(a);
        args.push(a);
    }
    let r = vm.construct(f, &args, nt);
    vm.roots.truncate(mark);
    r
}

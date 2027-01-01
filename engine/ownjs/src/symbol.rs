//! FL.J1.d.d: the Symbol primitive, the well-known symbols and the iteration protocol.
//!
//! A symbol is a unique atom: `Value::sym(atom)`. It is never in `atom_map`, so no string key can collide
//! with it, and atoms are never freed, so the collector does not need to know about symbols. The atom's text
//! is "Symbol(desc)", which is never an array index, "length", "name" or "prototype".
use super::builtins::this_str;
use super::*;

/// largest sequence `iterate` collects (an endless iterator must not exhaust the host)
const MAX_ITEMS: usize = 1 << 22;
/// largest argument list a spread call may build
const MAX_SPREAD_ARGS: usize = 1 << 19;

/// kinds of the built-in iterators (`Kind::Iter`)
const I_KEYS: u8 = 0;
const I_VALUES: u8 = 1;
const I_ENTRIES: u8 = 2;
const I_STRING: u8 = 3;

/// the well-known symbols the VM itself consults, and the builtins the fast paths compare against
#[derive(Default, Clone, Copy)]
pub(super) struct Wk {
    pub iterator: u32,
    pub async_iterator: u32,
    pub to_primitive: u32,
    pub has_instance: u32,
    pub to_string_tag: u32,
    pub concat_spreadable: u32,
    pub unscopables: u32,
    pub array_values: u64,
    pub array_next: u64,
    pub default_has_instance: u64,
}

impl Vm {
    pub(super) fn new_symbol(&mut self, desc: Option<JsString>) -> u32 {
        let mut text = JsString::from("Symbol(");
        if let Some(d) = &desc {
            text.push_str(d);
        }
        text.push_str(&")".into());
        self.atoms.push(text);
        let a = (self.atoms.len() - 1) as u32;
        self.syms.insert(a, desc);
        a
    }

    /// own symbol-keyed properties in insertion order
    pub(super) fn own_sym_atoms(&self, h: u32, all: bool) -> Vec<u32> {
        let o = self.heap.obj(h);
        let atoms: &[u32] = if o.shape == DICT {
            &o.dict.as_ref().unwrap().keys
        } else {
            &self.shapes[o.shape as usize].keys
        };
        atoms
            .iter()
            .copied()
            .filter(|a| self.syms.contains_key(a) && (all || self.flag(h, *a) & F_NOENUM == 0))
            .collect()
    }

    /// every own property key of `h` as an atom: string keys first, then symbols
    pub(super) fn own_atoms(&mut self, h: u32) -> Vec<u32> {
        let mut out: Vec<u32> = self
            .own_keys(h, true)
            .iter()
            .map(|k| self.intern_js(k))
            .collect();
        out.extend(self.own_sym_atoms(h, true));
        out
    }

    pub(super) fn sym_method(
        &mut self,
        o: Value,
        atom: u32,
        name: &str,
        len: usize,
        f: Native,
    ) -> Value {
        let nf = self.builtin_fn(name, len, f);
        self.define_own(o.handle(), atom, nf, F_NOENUM);
        nf
    }
    pub(super) fn builtin_fn(&mut self, name: &str, len: usize, f: Native) -> Value {
        let nf = self.native(f);
        self.methods.insert(self.natives.len() as u32 - 1);
        self.set_meta(nf.handle(), name, len);
        nf
    }
    pub(super) fn str_method(&mut self, o: Value, name: &str, len: usize, f: Native) -> Value {
        let nf = self.builtin_fn(name, len, f);
        let a = self.intern(name);
        self.define_own(o.handle(), a, nf, F_NOENUM);
        nf
    }
    pub(super) fn tag(&mut self, o: Value, text: &str) {
        let v = self.new_string(text);
        let a = self.wk.to_string_tag;
        self.define_own(o.handle(), a, v, F_RO | F_NOENUM);
    }

    pub(super) fn init_symbols(&mut self) {
        let sp = self.new_object();
        self.symbol_proto = sp;
        let ip = self.new_object();
        let aip = self.new_object();
        let sip = self.new_object();
        self.heap.obj_mut(aip.handle()).proto = ip.handle();
        self.heap.obj_mut(sip.handle()).proto = ip.handle();
        self.array_iter_proto = aip;
        self.string_iter_proto = sip;
        self.roots.extend([sp, ip, aip, sip]);

        let ctor = self.native(n_symbol);
        self.symbol_ctor = ctor;
        self.methods.insert(self.natives.len() as u32 - 1); // `new Symbol` is a TypeError
        let pa = self.a_prototype;
        self.set_prop(ctor, pa, sp);
        self.hide(sp, "constructor", ctor);
        self.set_global("Symbol", ctor);
        self.str_method(ctor, "for", 1, n_symbol_for);
        self.str_method(ctor, "keyFor", 1, n_symbol_key_for);
        for name in [
            "iterator",
            "asyncIterator",
            "hasInstance",
            "toPrimitive",
            "toStringTag",
            "species",
            "isConcatSpreadable",
            "unscopables",
            "match",
            "matchAll",
            "replace",
            "search",
            "split",
            "asyncDispose",
            "dispose",
        ] {
            let s = self.new_symbol(Some(format!("Symbol.{}", name).into()));
            match name {
                "iterator" => self.wk.iterator = s,
                "asyncIterator" => self.wk.async_iterator = s,
                "hasInstance" => self.wk.has_instance = s,
                "toPrimitive" => self.wk.to_primitive = s,
                "toStringTag" => self.wk.to_string_tag = s,
                "isConcatSpreadable" => self.wk.concat_spreadable = s,
                "unscopables" => self.wk.unscopables = s,
                _ => {}
            }
            let a = self.intern(name);
            self.define_own(ctor.handle(), a, Value::sym(s), F_RO | F_NOENUM | F_NOCFG);
        }

        self.str_method(sp, "toString", 0, n_symbol_to_string);
        self.str_method(sp, "valueOf", 0, n_symbol_value_of);
        let get = self.builtin_fn("get description", 0, n_symbol_description);
        let a = self.intern("description");
        self.set_accessor(sp.handle(), a, Some(get), None, F_NOENUM);
        let tp = self.wk.to_primitive;
        let f = self.sym_method(sp, tp, "[Symbol.toPrimitive]", 1, n_symbol_value_of);
        self.define_own(sp.handle(), tp, f, F_RO | F_NOENUM);
        self.tag(sp, "Symbol");

        let math = self.get_global("Math").unwrap();
        self.tag(math, "Math");
        let json = self.get_global("JSON").unwrap();
        self.tag(json, "JSON");

        let hi = self.wk.has_instance;
        let fp = self.function_proto;
        let f = self.sym_method(fp, hi, "[Symbol.hasInstance]", 1, n_has_instance);
        self.define_own(fp.handle(), hi, f, F_RO | F_NOENUM | F_NOCFG);
        self.wk.default_has_instance = f.0;

        let it = self.wk.iterator;
        self.sym_method(ip, it, "[Symbol.iterator]", 0, n_return_this);
        let next = self.str_method(aip, "next", 0, n_array_iter_next);
        self.wk.array_next = next.0;
        self.tag(aip, "Array Iterator");
        self.str_method(sip, "next", 0, n_string_iter_next);
        self.tag(sip, "String Iterator");

        let ap = self.array_proto;
        let values = self.str_method(ap, "values", 0, n_array_values);
        self.str_method(ap, "keys", 0, n_array_keys);
        self.str_method(ap, "entries", 0, n_array_entries);
        self.define_own(ap.handle(), it, values, F_NOENUM);
        self.wk.array_values = values.0;
        let strp = self.string_proto;
        self.sym_method(strp, it, "[Symbol.iterator]", 0, n_string_iterator);
    }

    fn iter_object(&mut self, target: Value, kind: u8) -> Value {
        let proto = if kind == I_STRING {
            self.string_iter_proto
        } else {
            self.array_iter_proto
        };
        let h = self.heap.alloc_obj(
            PLAIN_ROOT,
            Kind::Iter {
                target,
                index: 0,
                kind,
            },
        );
        self.heap.obj_mut(h).proto = proto.handle();
        Value::obj(h)
    }

    pub(super) fn iter_result(&mut self, value: Value, done: bool) -> R<Value> {
        let o = self.new_object();
        let (v, d) = (self.intern("value"), self.intern("done"));
        self.set_prop(o, v, value);
        self.set_prop(o, d, Value::bool(done));
        Ok(o)
    }

    /// GetIterator: (iterator, its `next` method)
    #[inline(never)]
    pub(super) fn get_iterator(&mut self, v: Value) -> R<(Value, Value)> {
        let m = if v.is_undef() || v.is_null() {
            UNDEF
        } else {
            let a = self.wk.iterator;
            self.get_prop_slow(v, a, None)?
        };
        if !self.callable(m) {
            let what = if v.is_obj() {
                "object".into()
            } else {
                self.to_string(v)
            };
            return Err(format!("TypeError: {} is not iterable", what));
        }
        let it = self.call_value(m, v, &[])?;
        if !it.is_obj() {
            return Err("TypeError: Result of the Symbol.iterator method is not an object".into());
        }
        let mark = self.roots.len();
        self.roots.push(it);
        let a = self.intern("next");
        let next = self.get_prop_slow(it, a, None);
        self.roots.truncate(mark);
        Ok((it, next?))
    }

    /// IteratorStep + IteratorValue: None when the iterator is done
    pub(super) fn iter_step(&mut self, it: Value, next: Value) -> R<Option<Value>> {
        let r = self.call_value(next, it, &[])?;
        if !r.is_obj() {
            return Err("TypeError: Iterator result is not an object".into());
        }
        let mark = self.roots.len();
        self.roots.push(r);
        let out = (|vm: &mut Vm| {
            let d = vm.intern("done");
            let done = vm.get_prop_slow(r, d, None)?;
            if vm.truthy(done) {
                return Ok(None);
            }
            let v = vm.intern("value");
            Ok(Some(vm.get_prop_slow(r, v, None)?))
        })(self);
        self.roots.truncate(mark);
        out
    }

    /// IteratorClose. `quiet`: the loop is being left by a throw, so whatever `return` does is discarded.
    #[inline(never)]
    pub(super) fn iter_close(&mut self, it: Value, quiet: bool) -> R<()> {
        let frames = self.frames.len();
        let thrown = self.thrown;
        let r = (|vm: &mut Vm| {
            let a = vm.intern("return");
            let f = vm.get_prop_slow(it, a, None)?;
            if f.is_undef() || f.is_null() {
                return Ok(());
            }
            if !vm.call_value(f, it, &[])?.is_obj() {
                return Err("TypeError: Iterator result is not an object".into());
            }
            Ok(())
        })(self);
        if quiet && r.is_err() {
            // the failed call left its frames behind and replaced the pending exception
            self.frames.truncate(frames);
            self.thrown = thrown;
            return Ok(());
        }
        r
    }

    /// is `v` an array whose iteration is the untouched built-in one?
    fn plain_iterable(&mut self, v: Value) -> R<bool> {
        if !v.is_obj() || !matches!(self.heap.obj(v.handle()).kind, Kind::Array(_)) {
            return Ok(false);
        }
        let a = self.wk.iterator;
        let m = self.get_prop_slow(v, a, None)?;
        let n = self.intern("next");
        Ok(m.0 == self.wk.array_values
            && self
                .lookup(self.array_iter_proto.handle(), n)
                .map_or(false, |x| x.0 == self.wk.array_next))
    }

    /// run `f` on every value of the iterable `v`; a failing `f` closes the iterator
    pub(super) fn iterate(
        &mut self,
        v: Value,
        mut f: impl FnMut(&mut Vm, Value) -> R<()>,
    ) -> R<()> {
        let too_many = || "RangeError: Invalid array length".to_string();
        let mark = self.roots.len();
        self.roots.push(v);
        let r = (|vm: &mut Vm| {
            if vm.plain_iterable(v)? {
                let mut i = 0;
                loop {
                    let x = match &vm.heap.obj(v.handle()).kind {
                        Kind::Array(a) if i < a.len() => a[i],
                        _ => return Ok(()),
                    };
                    let x = if x == HOLE {
                        let a = vm.intern(&i.to_string());
                        vm.get_prop_slow(v, a, None)?
                    } else {
                        x
                    };
                    if i >= MAX_ITEMS {
                        return Err(too_many());
                    }
                    f(vm, x)?;
                    i += 1;
                }
            }
            let (it, next) = vm.get_iterator(v)?;
            vm.roots.extend([it, next]);
            let mut n = 0;
            while let Some(x) = vm.iter_step(it, next)? {
                vm.roots.push(x);
                let r = if n >= MAX_ITEMS {
                    Err(too_many())
                } else {
                    f(vm, x)
                };
                vm.roots.pop();
                if let Err(e) = r {
                    vm.iter_close(it, true)?;
                    return Err(e);
                }
                n += 1;
            }
            Ok(())
        })(self);
        self.roots.truncate(mark);
        r
    }

    /// one for-of step: the value goes to `regs[dst]` (false = done); `regs[at]`, `regs[at + 1]` are
    /// the iterator and its `next`, the latter undefined once the iterator must not be closed
    #[inline(never)]
    pub(super) fn iter_next_op(&mut self, dst: usize, at: usize) -> R<bool> {
        let (iter, next) = (self.regs[at], self.regs[at + 1]);
        // the built-in array iterator over a present element: no call, no result object
        if next.0 == self.wk.array_next && iter.is_obj() {
            if let Kind::Iter {
                target,
                index,
                kind: I_VALUES,
            } = self.heap.obj(iter.handle()).kind
            {
                let v = match target
                    .is_obj()
                    .then(|| &self.heap.obj(target.handle()).kind)
                {
                    Some(Kind::Array(a)) => a.get(index).copied().filter(|v| *v != HOLE),
                    _ => None,
                };
                if let Some(v) = v {
                    iter_move(self, iter, index + 1, false);
                    self.regs[dst] = v;
                    return Ok(true);
                }
            }
        }
        match self.iter_step(iter, next) {
            Ok(Some(v)) => {
                self.regs[dst] = v;
                Ok(true)
            }
            Ok(None) => {
                self.regs[at + 1] = UNDEF;
                Ok(false)
            }
            Err(e) => {
                self.regs[at + 1] = UNDEF;
                Err(e)
            }
        }
    }

    /// `[a, ...rest]`: the remaining values of the iterator at register `at`, using register `tmp`
    #[inline(never)]
    pub(super) fn iter_rest(&mut self, tmp: usize, at: usize) -> R<Value> {
        let arr = self.new_array(vec![]);
        let mark = self.roots.len();
        self.roots.push(arr);
        while !self.regs[at].is_undef() {
            match self.iter_next_op(tmp, at) {
                Ok(true) => {
                    let x = self.regs[tmp];
                    if let Kind::Array(out) = &mut self.heap.obj_mut(arr.handle()).kind {
                        out.push(x);
                    }
                }
                Ok(false) => self.regs[at] = UNDEF,
                Err(e) => {
                    self.roots.truncate(mark);
                    return Err(e);
                }
            }
        }
        self.roots.truncate(mark);
        Ok(arr)
    }

    /// `[...v]`: append to the array `arr`
    #[inline(never)]
    pub(super) fn spread_into(&mut self, arr: Value, v: Value) -> R<()> {
        self.iterate(v, |vm, x| {
            if let Kind::Array(out) = &mut vm.heap.obj_mut(arr.handle()).kind {
                out.push(x);
            }
            Ok(())
        })
    }

    /// CopyDataProperties: `{...from}`
    #[inline(never)]
    pub(super) fn copy_props(&mut self, to: Value, from: Value) -> R<()> {
        self.copy_props_except(to, from, &[])
    }

    /// `{a, ...rest}`: CopyDataProperties without the keys in the array `ex`
    #[inline(never)]
    pub(super) fn rest_props(&mut self, to: Value, from: Value, ex: Value) -> R<()> {
        let keys = match &self.heap.obj(ex.handle()).kind {
            Kind::Array(a) => a.clone(),
            _ => Default::default(),
        };
        let mut skip = vec![];
        for k in keys.iter() {
            skip.push(self.key_atom_r(*k)?);
        }
        self.copy_props_except(to, from, &skip)
    }

    fn copy_props_except(&mut self, to: Value, from: Value, skip: &[u32]) -> R<()> {
        if self.proxy_parts(from).is_some() {
            return self.copy_proxy_props(to, from, skip);
        }
        let mut atoms = vec![];
        if from.is_str() {
            let n = self.heap.str_len(from.handle());
            atoms.extend((0..n).map(|i| self.intern(&i.to_string())));
        } else if from.is_obj() {
            let h = from.handle();
            for k in self.own_keys(h, false) {
                atoms.push(self.intern_js(&k));
            }
            atoms.extend(self.own_sym_atoms(h, false));
        }
        for a in atoms {
            if skip.contains(&a) {
                continue;
            }
            let v = self.get_prop_slow(from, a, None)?;
            self.define_own(to.handle(), a, v, 0);
        }
        Ok(())
    }

    /// copy the elements of the argument array `list` to the registers from `at`; returns the count
    #[inline(never)]
    pub(super) fn spread_args(&mut self, at: usize, list: Value) -> R<usize> {
        let n = match &self.heap.obj(list.handle()).kind {
            Kind::Array(a) => a.len(),
            _ => 0,
        };
        if n > MAX_SPREAD_ARGS {
            return Err("RangeError: Maximum call stack size exceeded".into());
        }
        self.ensure(at + n + 1);
        if let Kind::Array(a) = &self.heap.obj(list.handle()).kind {
            self.regs[at..at + n].copy_from_slice(a);
        }
        Ok(n)
    }

    /// the rest parameter: the elements of `args` (an arguments object) from index `from`
    #[inline(never)]
    pub(super) fn rest_of(&mut self, args: Value, from: usize, argc: usize) -> Value {
        let v = (from..argc)
            .map(|i| {
                let a = self.intern(&i.to_string());
                self.lookup(args.handle(), a).unwrap_or(UNDEF)
            })
            .collect();
        self.new_array(v)
    }

    /// `x instanceof f` without a user `Symbol.hasInstance`
    pub(super) fn ordinary_has_instance(&mut self, f: Value, x: Value) -> R<bool> {
        if !x.is_obj() {
            return Ok(false);
        }
        let pa = self.a_prototype;
        let pv = self.get_prop_slow(f, pa, None)?;
        if !pv.is_obj() {
            return Err("TypeError: Function has non-object prototype in instanceof check".into());
        }
        {
            let mut c = self.proto_of(x.handle());
            let mut depth = 0;
            while c != NIL && depth < 10_000 {
                if c == pv.handle() {
                    return Ok(true);
                }
                c = self.proto_of(c);
                depth += 1;
            }
        }
        Ok(false)
    }

    /// InstanceofOperator
    #[inline(never)]
    pub(super) fn instance_of(&mut self, x: Value, f: Value) -> R<bool> {
        let bad = || "TypeError: Right-hand side of 'instanceof' is not callable".to_string();
        if !f.is_obj() {
            return Err(bad());
        }
        let a = self.wk.has_instance;
        let h = self.get_prop_slow(f, a, None)?;
        if h.0 != self.wk.default_has_instance && !h.is_undef() && !h.is_null() {
            if !self.callable(h) {
                return Err(bad());
            }
            let r = self.call_value(h, f, &[x])?;
            return Ok(self.truthy(r));
        }
        if !self.callable(f) {
            return Err(bad());
        }
        self.ordinary_has_instance(f, x)
    }
}

// ----- Symbol -----
fn n_symbol(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let d = arg(vm, b, c, 0);
    let desc = if d.is_undef() {
        None
    } else {
        Some(vm.to_str_r(d)?)
    };
    Ok(Value::sym(vm.new_symbol(desc)))
}
fn n_symbol_for(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let k = arg(vm, b, c, 0);
    let key = vm.to_str_r(k)?;
    if let Some(a) = vm.sym_registry.get(&key) {
        return Ok(Value::sym(*a));
    }
    let a = vm.new_symbol(Some(key.clone()));
    vm.sym_registry.insert(key, a);
    Ok(Value::sym(a))
}
fn n_symbol_key_for(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let s = arg(vm, b, c, 0);
    if !s.is_sym() {
        return Err("TypeError: Symbol.keyFor requires a symbol".into());
    }
    let key = vm
        .sym_registry
        .iter()
        .find(|(_, a)| **a == s.handle())
        .map(|(k, _)| k.clone());
    Ok(key.map_or(UNDEF, |k| vm.new_string(k)))
}
fn this_symbol(vm: &mut Vm, this: Value) -> R<Value> {
    let v = if this.is_obj() {
        vm.boxed(this).unwrap_or(this)
    } else {
        this
    };
    if v.is_sym() {
        Ok(v)
    } else {
        Err("TypeError: Symbol.prototype method requires that 'this' be a Symbol".into())
    }
}
fn n_symbol_to_string(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> R<Value> {
    let s = this_symbol(vm, this)?;
    let text = vm.atoms[s.handle() as usize].clone();
    Ok(vm.new_string(text))
}
fn n_symbol_value_of(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> R<Value> {
    this_symbol(vm, this)
}
fn n_symbol_description(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> R<Value> {
    let s = this_symbol(vm, this)?;
    Ok(match vm.syms.get(&s.handle()).cloned().flatten() {
        Some(d) => vm.new_string(d),
        None => UNDEF,
    })
}

// ----- instanceof -----
fn n_has_instance(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let x = arg(vm, b, c, 0);
    Ok(Value::bool(
        vm.callable(this) && vm.ordinary_has_instance(this, x)?,
    ))
}

// ----- iterators -----
fn n_return_this(_vm: &mut Vm, this: Value, _b: usize, _c: usize) -> R<Value> {
    Ok(this)
}
fn array_iterator(vm: &mut Vm, this: Value, kind: u8) -> R<Value> {
    if this.is_undef() || this.is_null() {
        return Err("TypeError: Array iterator method called on null or undefined".into());
    }
    let target = if this.is_obj() { this } else { vm.wrap(this) };
    Ok(vm.iter_object(target, kind))
}
fn n_array_keys(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> R<Value> {
    array_iterator(vm, this, I_KEYS)
}
fn n_array_values(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> R<Value> {
    array_iterator(vm, this, I_VALUES)
}
fn n_array_entries(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> R<Value> {
    array_iterator(vm, this, I_ENTRIES)
}
fn n_string_iterator(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> R<Value> {
    let s = this_str(vm, this)?;
    let s = vm.new_string(s);
    Ok(vm.iter_object(s, I_STRING))
}
/// (target, index, kind) of the built-in iterator `this`
fn iter_state(vm: &Vm, this: Value, string: bool) -> R<(Value, usize, u8)> {
    if this.is_obj() {
        if let Kind::Iter {
            target,
            index,
            kind,
        } = vm.heap.obj(this.handle()).kind
        {
            if (kind == I_STRING) == string {
                return Ok((target, index, kind));
            }
        }
    }
    Err("TypeError: next method called on an incompatible receiver".into())
}
fn iter_move(vm: &mut Vm, this: Value, to: usize, finished: bool) {
    if let Kind::Iter { target, index, .. } = &mut vm.heap.obj_mut(this.handle()).kind {
        *index = to;
        if finished {
            *target = UNDEF;
        }
    }
}
fn n_array_iter_next(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> R<Value> {
    let (target, i, kind) = iter_state(vm, this, false)?;
    if target.is_undef() || i >= vm.len_raw(target)? {
        iter_move(vm, this, i, true);
        return vm.iter_result(UNDEF, true);
    }
    iter_move(vm, this, i + 1, false);
    let v = if kind == I_KEYS {
        Value::num(i as f64)
    } else {
        let v = vm.get_idx(target, i)?;
        if kind == I_ENTRIES {
            vm.new_array(vec![Value::num(i as f64), v])
        } else {
            v
        }
    };
    vm.iter_result(v, false)
}
fn n_string_iter_next(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> R<Value> {
    let (target, i, _) = iter_state(vm, this, true)?;
    if !target.is_str() || i >= vm.heap.str_len(target.handle()) {
        iter_move(vm, this, i, true);
        return vm.iter_result(UNDEF, true);
    }
    let s = vm.heap.flatten(target.handle());
    let first = s.get(i).unwrap_or(0);
    let mut units = vec![first];
    if (0xd800..0xdc00).contains(&first) {
        if let Some(low) = s.get(i + 1).filter(|l| (0xdc00..0xe000).contains(l)) {
            units.push(low);
        }
    }
    iter_move(vm, this, i + units.len(), false);
    let v = vm.new_string(JsString::from_units(&units));
    vm.iter_result(v, false)
}

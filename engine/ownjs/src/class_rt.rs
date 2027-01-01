//! FL.J1.d.g: the engine half of classes (`classes.rs` lowers to calls of these hidden globals) and the
//! `super` / private-name operations the class opcodes use.
use super::*;
use crate::ast::FnKind;
use crate::gc::Private;

pub(super) fn needs_new(name: &str) -> String {
    format!(
        "TypeError: Class constructor {} cannot be invoked without 'new'",
        name
    )
}
fn not_declared(write: bool) -> String {
    if write {
        "TypeError: Cannot write private member to an object whose class did not declare it".into()
    } else {
        "TypeError: Cannot read private member from an object whose class did not declare it".into()
    }
}

impl Vm {
    pub(super) fn init_classes(&mut self) {
        let g = self.global;
        for (name, f) in [
            ("%mkClass", n_mk_class as Native),
            ("%method", n_method),
            ("%field", n_field),
            ("%toKey", n_to_key),
            ("%init", n_init),
            ("%derivedReturn", n_derived_return),
            ("%privName", n_priv_name),
            ("%privFn", n_priv_fn),
            ("%privAdd", n_priv_add),
            ("%privHas", n_priv_has),
            ("%withObj", n_with_obj),
            ("%withBase", n_with_base),
            ("%withCall", n_with_call),
            ("%evalObject", n_eval_object),
            ("%evalDeclare", n_eval_declare),
        ] {
            let nf = self.native(f);
            self.methods.insert(self.natives.len() as u32 - 1);
            self.hide(g, name, nf);
        }
    }
    pub(super) fn is_class(&self, v: Value) -> bool {
        v.is_obj()
            && match self.heap.obj(v.handle()).kind {
                Kind::Func(f) | Kind::Closure(f, _) => {
                    matches!(self.funcs[f as usize].kind, FnKind::Ctor | FnKind::Derived)
                }
                _ => false,
            }
    }
    /// A function object of its own for this class evaluation: one that captures nothing is otherwise the
    /// same object every time.
    fn fresh_fn(&mut self, f: Value) -> Value {
        match self.heap.obj(f.handle()).kind {
            Kind::Func(id) => {
                let v = Value::obj(self.heap.alloc_obj(PLAIN_ROOT, Kind::Func(id)));
                self.set_fn_kind_proto(v, id);
                v
            }
            _ => f,
        }
    }
    /// the `name` of a method: a symbol key shows its description in brackets
    fn method_name(&self, key: Value, prefix: &str) -> JsString {
        let mut out = JsString::from(prefix);
        if key.is_sym() {
            if let Some(Some(d)) = self.syms.get(&key.handle()) {
                out.push_str(&"[".into());
                out.push_str(d);
                out.push_str(&"]".into());
            }
        } else if key.is_str() {
            out.push_str(self.heap.flat(key.handle()));
        }
        out
    }
    fn set_method_meta(&mut self, f: Value, key: Value, kind: u8) {
        if key.is_str() {
            self.heap.flatten(key.handle());
        }
        let prefix = ["", "get ", "set "][kind as usize % 3];
        let name = self.method_name(key, prefix);
        let len = match self.heap.obj(f.handle()).kind {
            Kind::Func(id) | Kind::Closure(id, _) => self.funcs[id as usize].length as usize,
            _ => 0,
        };
        self.heap.obj_mut(f.handle()).meta = true;
        let (al, an) = (self.a_length, self.a_name);
        self.define_own(f.handle(), al, Value::num(len as f64), F_RO | F_NOENUM);
        let s = self.new_string(name);
        self.define_own(f.handle(), an, s, F_RO | F_NOENUM);
        let flags = match self.heap.obj(f.handle()).kind {
            Kind::Func(id) | Kind::Closure(id, _) => self.funcs[id as usize].flags,
            _ => 0,
        };
        if flags & crate::compiler::GEN != 0 {
            self.define_gen_prototype(f.handle(), flags);
        }
    }
    /// CreateDataPropertyOrThrow
    fn create_data(&mut self, o: Value, key: Value, v: Value) -> R<()> {
        if !o.is_obj() {
            return Err("TypeError: Cannot define a property on a non-object".into());
        }
        if self.proxy_parts(o).is_some() {
            let desc = self.new_object();
            for (n, x) in [
                ("value", v),
                ("writable", TRUE),
                ("enumerable", TRUE),
                ("configurable", TRUE),
            ] {
                let a = self.intern(n);
                self.set_prop(desc, a, x);
            }
            self.roots.push(desc);
            let r = self.define_from_desc(o, key, desc);
            self.roots.pop();
            return r;
        }
        let h = o.handle();
        let atom = self.key_atom(key);
        let taken = self.has_own_raw(h, atom);
        if (taken && self.flag(h, atom) & F_NOCFG != 0) || (!taken && self.heap.obj(h).non_ext) {
            return Err("TypeError: Cannot define property on this object".into());
        }
        if matches!(self.heap.obj(h).kind, Kind::Array(_) | Kind::Typed { .. })
            && canon_index(&self.atoms[atom as usize]).is_some()
        {
            return self.set_prop_slow(o, atom, v, None);
        }
        self.define_own(h, atom, v, 0);
        Ok(())
    }

    // ---------- private names ----------
    fn priv_find(&self, o: Value, key: Value) -> Option<Private> {
        if !o.is_obj() {
            return None;
        }
        let name = key.as_int() as u32;
        self.heap
            .obj(o.handle())
            .privates
            .as_ref()?
            .iter()
            .find(|p| p.name == name)
            .copied()
    }
    pub(super) fn priv_get(&mut self, o: Value, key: Value) -> R<Value> {
        let p = self.priv_find(o, key).ok_or_else(|| not_declared(false))?;
        match p.kind {
            0 | 1 => Ok(p.value),
            3 => Err("TypeError: private accessor was defined without a getter".into()),
            _ => self.call_value(p.value, o, &[]),
        }
    }
    pub(super) fn priv_set(&mut self, o: Value, key: Value, v: Value) -> R<()> {
        let p = self.priv_find(o, key).ok_or_else(|| not_declared(true))?;
        match p.kind {
            0 => {
                let name = p.name;
                let list = self.heap.obj_mut(o.handle()).privates.as_mut();
                if let Some(x) = list.and_then(|l| l.iter_mut().find(|x| x.name == name)) {
                    x.value = v;
                }
                Ok(())
            }
            1 => Err("TypeError: private method is not writable".into()),
            2 => Err("TypeError: private accessor was defined without a setter".into()),
            _ => self.call_value(p.set, o, &[v]).map(|_| ()),
        }
    }

    // ---------- super ----------
    /// [[Get]] on the prototype of `home`, with `this` as the receiver
    pub(super) fn super_get(&mut self, home: Value, this: Value, key: Value) -> R<Value> {
        let mut cur = self.super_base(home)?;
        let atom = self.key_atom_r(key)?;
        for _ in 0..10_000 {
            if cur == NIL {
                break;
            }
            if let Some(p) = self.proxy_parts(Value::obj(cur)) {
                return self.proxy_get(p, atom, this);
            }
            if atom == self.a_length || atom == self.a_name || atom == self.a_prototype {
                self.fn_meta(cur);
            }
            if let Some(x) = self.lookup(cur, atom) {
                return self.acc_get(cur, atom, x, this);
            }
            if self.has_own_raw(cur, atom) {
                // an array element or `length`
                return self.get_prop_slow(Value::obj(cur), atom, None);
            }
            cur = self.proto_of(cur);
        }
        Ok(UNDEF)
    }
    fn super_base(&mut self, home: Value) -> R<u32> {
        if !home.is_obj() {
            return Err("TypeError: 'super' has no home object".into());
        }
        Ok(self.proto_of(home.handle()))
    }
    /// [[Set]] starting at the prototype of `home`, with `this` as the receiver
    pub(super) fn super_set(&mut self, home: Value, this: Value, key: Value, v: Value) -> R<()> {
        let mut cur = self.super_base(home)?;
        let atom = self.key_atom_r(key)?;
        let read_only = "TypeError: Cannot assign to read only property";
        for _ in 0..10_000 {
            if cur == NIL {
                break;
            }
            if let Some(p) = self.proxy_parts(Value::obj(cur)) {
                return self.proxy_set(p, atom, v, this);
            }
            if atom == self.a_length || atom == self.a_name || atom == self.a_prototype {
                self.fn_meta(cur);
            }
            if let Some(x) = self.lookup(cur, atom) {
                let f = self.flag(cur, atom);
                if f & F_ACC != 0 {
                    let (_, s) = self.accessor_pair(x);
                    if s.is_undef() {
                        return Err("TypeError: Cannot set property which has only a getter".into());
                    }
                    return self.call_value(s, this, &[v]).map(|_| ());
                }
                if f & F_RO != 0 {
                    return Err(read_only.into());
                }
                break;
            }
            cur = self.proto_of(cur);
        }
        // a data property (or none) above: write an own property of the receiver
        if !this.is_obj() {
            return Err(read_only.into());
        }
        if self.proxy_parts(this).is_some() {
            return self.create_data(this, key, v);
        }
        let h = this.handle();
        if self.has_own_raw(h, atom) {
            let f = self.flag(h, atom);
            if f & (F_ACC | F_RO) != 0 {
                return Err(read_only.into());
            }
            return self.set_prop_slow(this, atom, v, None);
        }
        if self.heap.obj(h).non_ext {
            return Err("TypeError: Cannot add property, object is not extensible".into());
        }
        if matches!(self.heap.obj(h).kind, Kind::Array(_) | Kind::Typed { .. }) {
            return self.set_prop_slow(this, atom, v, None);
        }
        self.define_own(h, atom, v, 0);
        Ok(())
    }
}

/// `%mkClass(constructor, heritage?)`: the class object, its `prototype` object and both prototype chains
fn n_mk_class(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let (f, heritage) = (arg(vm, b, c, 0), arg(vm, b, c, 1));
    let mut proto_parent = vm.object_proto.handle();
    let mut ctor_parent = NIL;
    if c > 1 {
        if heritage.is_null() {
            proto_parent = NIL;
        } else {
            if !vm.is_constructor(heritage) {
                return Err("TypeError: Class extends value is not a constructor or null".into());
            }
            let pa = vm.a_prototype;
            let p = vm.get_prop_slow(heritage, pa, None)?;
            if !(p.is_obj() || p.is_null()) {
                return Err(
                    "TypeError: Class extends value does not have a valid prototype".into(),
                );
            }
            proto_parent = if p.is_obj() { p.handle() } else { NIL };
            ctor_parent = heritage.handle();
        }
    }
    let class = vm.fresh_fn(f);
    let h = class.handle();
    if ctor_parent != NIL {
        vm.heap.obj_mut(h).proto = ctor_parent;
    }
    // `length`, `name`, `prototype`, in that order
    vm.fn_meta(h);
    let proto = vm.new_object();
    vm.heap.obj_mut(proto.handle()).proto = proto_parent;
    let constructor = vm.intern("constructor");
    vm.define_own(proto.handle(), constructor, class, F_NOENUM);
    let pa = vm.a_prototype;
    vm.define_own(h, pa, proto, F_RO | F_NOENUM | F_NOCFG);
    Ok(class)
}
/// `%method(target, key, function, kind)`
fn n_method(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let (target, key, f) = (arg(vm, b, c, 0), arg(vm, b, c, 1), arg(vm, b, c, 2));
    let kind = arg(vm, b, c, 3).as_int() as u8;
    let f = vm.fresh_fn(f);
    vm.regs[b + 2] = f;
    let h = target.handle();
    let atom = vm.key_atom(key);
    vm.fn_meta(h);
    if vm.has_own_raw(h, atom) && vm.flag(h, atom) & F_NOCFG != 0 {
        return Err("TypeError: Cannot redefine property".into());
    }
    vm.set_method_meta(f, key, kind);
    match kind {
        0 => vm.define_own(h, atom, f, F_NOENUM),
        _ => {
            if vm.has_own_raw(h, atom) && vm.flag(h, atom) & F_ACC == 0 {
                vm.delete_prop(h, atom);
            }
            let (g, s) = if kind == 1 {
                (Some(f), None)
            } else {
                (None, Some(f))
            };
            vm.set_accessor(h, atom, g, s, F_NOENUM);
        }
    }
    Ok(UNDEF)
}
/// `%field(object, key, value)`
fn n_field(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let (o, key, v) = (arg(vm, b, c, 0), arg(vm, b, c, 1), arg(vm, b, c, 2));
    vm.create_data(o, key, v)?;
    Ok(UNDEF)
}
/// ToPropertyKey of a computed element name
fn n_to_key(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let v = arg(vm, b, c, 0);
    let p = vm.to_primitive(v, true)?;
    if p.is_sym() || p.is_str() {
        return Ok(p);
    }
    let s = vm.to_jsstr(p);
    Ok(vm.new_string(s))
}
/// `%init(function, this)`: an initializer, if the class has one
fn n_init(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let (f, this) = (arg(vm, b, c, 0), arg(vm, b, c, 1));
    if !f.is_undef() {
        vm.call_value(f, this, &[])?;
    }
    Ok(UNDEF)
}
fn n_derived_return(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let (v, this) = (arg(vm, b, c, 0), arg(vm, b, c, 1));
    if v.is_obj() {
        return Ok(v);
    }
    if !v.is_undef() {
        return Err("TypeError: Derived constructors may only return object or undefined".into());
    }
    if this == UNINIT {
        return Err(
            "ReferenceError: Must call super constructor in derived class before returning".into(),
        );
    }
    Ok(this)
}
fn n_priv_name(vm: &mut Vm, _t: Value, _b: usize, _c: usize) -> R<Value> {
    vm.private_names += 1;
    Ok(Value::int(vm.private_names as i32))
}
/// `%privFn("#name", function, kind)`: the function object of a private method or accessor
fn n_priv_fn(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let (name, f) = (arg(vm, b, c, 0), arg(vm, b, c, 1));
    let kind = arg(vm, b, c, 2).as_int() as u8;
    let f = vm.fresh_fn(f);
    vm.regs[b + 1] = f;
    vm.set_method_meta(f, name, kind);
    Ok(f)
}
/// `%privAdd(object, name, value, kind)`: kind 0 field, 1 method, 2 getter, 3 setter
fn n_priv_add(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let (o, key, v) = (arg(vm, b, c, 0), arg(vm, b, c, 1), arg(vm, b, c, 2));
    let kind = arg(vm, b, c, 3).as_int() as u8;
    if !o.is_obj() {
        return Err("TypeError: Cannot add a private member to a non-object".into());
    }
    let name = key.as_int() as u32;
    let list = vm
        .heap
        .obj_mut(o.handle())
        .privates
        .get_or_insert_with(Default::default);
    if let Some(p) = list.iter_mut().find(|p| p.name == name) {
        // the other half of an accessor pair; anything else is a second initialization
        match (p.kind, kind) {
            (2, 3) => (p.kind, p.set) = (4, v),
            (3, 2) => (p.kind, p.value) = (4, v),
            _ => {
                return Err(
                    "TypeError: Cannot initialize private elements twice on the same object".into(),
                )
            }
        }
        return Ok(UNDEF);
    }
    let (value, set) = if kind == 3 { (UNDEF, v) } else { (v, UNDEF) };
    list.push(Private {
        name,
        kind,
        value,
        set,
    });
    Ok(UNDEF)
}
/// `#name in object`
fn n_priv_has(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let (o, key) = (arg(vm, b, c, 0), arg(vm, b, c, 1));
    if !o.is_obj() {
        return Err("TypeError: Cannot use 'in' operator on a non-object".into());
    }
    Ok(Value::bool(vm.priv_find(o, key).is_some()))
}
/// `%withObj(value)`: the object environment of a `with` statement
fn n_with_obj(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let v = arg(vm, b, c, 0);
    if v.is_undef() || v.is_null() {
        return Err("TypeError: Cannot convert undefined or null to object".into());
    }
    if v.is_obj() {
        return Ok(v);
    }
    let object = vm.get_global("Object").unwrap_or(UNDEF);
    vm.call_value(object, UNDEF, &[v])
}
/// `%evalObject()`: holds the names sloppy `eval` code declares in one activation of a function
fn n_eval_object(vm: &mut Vm, _t: Value, _b: usize, _c: usize) -> R<Value> {
    Ok(vm.new_bare_object())
}
/// `%evalDeclare(object, name...)`: a name the object does not have yet starts as `undefined`
fn n_eval_declare(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let o = arg(vm, b, c, 0);
    for i in 1..c {
        let atom = vm.key_atom_r(arg(vm, b, c, i))?;
        if !vm.has_property_r(o.handle(), atom)? {
            vm.set_prop(o, atom, UNDEF);
        }
    }
    Ok(UNDEF)
}
/// `%withBase(name, object...)`: the innermost `with` object that has `name` and does not list it in
/// `Symbol.unscopables`, else undefined
fn n_with_base(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let name = arg(vm, b, c, 0);
    let atom = vm.key_atom_r(name)?;
    for i in 1..c {
        let o = arg(vm, b, c, i);
        vm.fn_meta(o.handle());
        if !vm.has_property_r(o.handle(), atom)? {
            continue;
        }
        let unscopables = Value::sym(vm.wk.unscopables);
        let list = vm.get_elem_slow(o, unscopables)?;
        if list.is_obj() {
            let x = vm.get_elem_slow(list, name)?;
            if vm.truthy(x) {
                continue;
            }
        }
        return Ok(o);
    }
    Ok(UNDEF)
}
/// `%withCall(function, this, arguments)`: a call of a name that a `with` object may provide
fn n_with_call(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let (f, this, list) = (arg(vm, b, c, 0), arg(vm, b, c, 1), arg(vm, b, c, 2));
    let args: Vec<Value> = match &vm.heap.obj(list.handle()).kind {
        Kind::Array(a) => a
            .iter()
            .map(|x| if *x == crate::value::HOLE { UNDEF } else { *x })
            .collect(),
        _ => vec![],
    };
    vm.call_value(f, this, &args)
}

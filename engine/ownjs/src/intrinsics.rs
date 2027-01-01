//! FL.J1.d.c: the spec-shaped intrinsics that replaced the prelude.js shims: generic (array-like, hole
//! aware) Array methods, Object statics and property descriptors, lazy function `length`/`name`, the
//! primitive wrappers, JSON, the Function constructor, and the final attribute pass over the builtins.
use super::builtins::{
    n_bound_call, n_lower, n_obj_to_string, n_upper, perr, put, pval, quote, ret_str,
    same_value_zero, this_str, ws, P,
};
use super::*;

/// largest array-like a builtin will walk or build (a hostile `length` must not hang or exhaust the host)
const MAX_LEN: usize = 1 << 24;
type Nv = R<Value>;

fn range_len() -> String {
    "RangeError: Invalid array length".into()
}

/// `length` of a builtin, by property name (every name not listed takes one argument)
fn arity(name: &str) -> usize {
    match name {
        "Date" | "UTC" => 7,
        "now" => 0,
        "valueOf" | "pop" | "shift" | "reverse" | "trim" | "trimStart" | "trimEnd"
        | "toUpperCase" | "toLowerCase" | "toLocaleUpperCase" | "toLocaleLowerCase"
        | "toLocaleString" | "random" | "of" | "Map" | "Set" | "WeakMap" | "WeakSet" | "clear"
        | "keys" | "values" | "entries" | "Symbol" | "flat" | "normalize" => 0,
        "apply"
        | "assign"
        | "create"
        | "defineProperties"
        | "getOwnPropertyDescriptor"
        | "setPrototypeOf"
        | "is"
        | "hasOwn"
        | "slice"
        | "splice"
        | "substring"
        | "substr"
        | "split"
        | "replace"
        | "replaceAll"
        | "pow"
        | "atan2"
        | "max"
        | "min"
        | "hypot"
        | "imul"
        | "parse"
        | "parseInt"
        | "copyWithin"
        | "RegExp" => 2,
        "defineProperty" | "stringify" => 3,
        _ => 1,
    }
}

impl Vm {
    fn is_fn(&self, v: Value) -> bool {
        self.callable(v)
    }

    /// give a user function its own `length`, `name` and `prototype` the first time they can be observed
    pub(super) fn fn_meta(&mut self, h: u32) {
        let o = self.heap.obj(h);
        if o.meta {
            return;
        }
        let id = match o.kind {
            Kind::Func(id) | Kind::Closure(id, _) => id,
            _ => return,
        };
        self.heap.obj_mut(h).meta = true;
        let (n, name, arrow, flags) = {
            let f = &self.funcs[id as usize];
            let method = f.kind == crate::ast::FnKind::Method;
            (
                f.length as usize,
                f.name.clone(),
                f.arrow || method,
                f.flags,
            )
        };
        let had_proto = self.lookup(h, self.a_prototype).is_some();
        self.set_meta(h, &name, n);
        if flags & crate::compiler::GEN != 0 {
            if !had_proto {
                self.define_gen_prototype(h, flags);
            }
        } else if !had_proto && !arrow && flags == 0 {
            let p = self.new_object();
            let c = self.intern("constructor");
            self.define_own(p.handle(), c, Value::obj(h), F_NOENUM);
            let pa = self.a_prototype;
            self.define_own(h, pa, p, F_NOENUM | F_NOCFG);
        }
    }
    pub(super) fn set_meta(&mut self, h: u32, name: &str, len: usize) {
        self.heap.obj_mut(h).meta = true;
        let (al, an) = (self.a_length, self.a_name);
        self.define_own(h, al, Value::num(len as f64), F_RO | F_NOENUM);
        let s = self.new_string(name);
        self.define_own(h, an, s, F_RO | F_NOENUM);
    }

    /// own property `atom`: (value, or the accessor cell when F_ACC, attribute bits)
    pub(super) fn own_property(&mut self, h: u32, atom: u32) -> Option<(Value, u8)> {
        self.fn_meta(h);
        if let Kind::Array(a) = &self.heap.obj(h).kind {
            if atom == self.a_length {
                let ro = if self.heap.obj(h).non_ext && self.length_frozen(h) {
                    F_RO
                } else {
                    0
                };
                return Some((Value::num(a.len() as f64), F_NOENUM | F_NOCFG | ro));
            }
            if let Some(i) = canon_index(&self.atoms[atom as usize]) {
                if let Some(x) = a.get(i as usize).copied().filter(|x| *x != HOLE) {
                    return Some((x, 0));
                }
            }
        }
        if matches!(self.heap.obj(h).kind, Kind::Typed { .. }) {
            if let Some(i) = canon_index(&self.atoms[atom as usize]) {
                return self.typed_get(h, i as usize).flatten().map(|x| (x, 0));
            }
        }
        let x = self.lookup(h, atom)?;
        Some((x, self.flag(h, atom)))
    }
    fn length_frozen(&self, h: u32) -> bool {
        let a = self.a_length;
        self.heap
            .obj(h)
            .dict
            .as_ref()
            .map_or(false, |d| d.flags.get(&a).map_or(false, |f| f & F_RO != 0))
    }

    pub(super) fn set_array_length(&mut self, h: u32, val: Value) -> R<()> {
        let n = self.to_num_r(val)?;
        if !(n >= 0.0 && n.fract() == 0.0 && n <= 4294967295.0) {
            return Err(range_len());
        }
        let n = n as usize;
        if self.heap.obj(h).non_ext && self.length_frozen(h) {
            return Ok(());
        }
        // index properties held outside the element vector go away too (a non-configurable one stops it)
        let mut keep = n;
        if let Some(d) = self.heap.obj(h).dict.as_ref() {
            let doomed: Vec<(u32, u32)> = d
                .keys
                .iter()
                .filter_map(|a| canon_index(&self.atoms[*a as usize]).map(|i| (i, *a)))
                .filter(|(i, _)| *i as usize >= n)
                .collect();
            for (i, a) in doomed {
                if !self.delete_prop(h, a) {
                    keep = keep.max(i as usize + 1);
                }
            }
        }
        if let Kind::Array(a) = &mut self.heap.obj_mut(h).kind {
            if keep > a.len() + MAX_LEN {
                return Err(range_len());
            }
            a.resize(keep, HOLE);
        }
        Ok(())
    }

    /// a write that creates a property must first offer it to an inherited setter or read-only property
    pub(super) fn inherited_setter(
        &mut self,
        h: u32,
        atom: u32,
        this: Value,
        val: Value,
    ) -> R<bool> {
        let mut cur = self.proto_of(h);
        let mut depth = 0;
        while cur != NIL && depth < 10_000 {
            if let Some(x) = self.lookup(cur, atom) {
                let f = self.flag(cur, atom);
                if f & F_ACC != 0 {
                    let (_, s) = self.accessor_pair(x);
                    if !s.is_undef() {
                        self.call_value(s, this, &[val])?;
                    }
                    return Ok(true);
                }
                return Ok(f & F_RO != 0);
            }
            cur = self.proto_of(cur);
            depth += 1;
        }
        Ok(false)
    }

    /// `delete o[k]`
    pub(super) fn delete_own(&mut self, h: u32, atom: u32) -> bool {
        self.fn_meta(h);
        if let Kind::Array(a) = &self.heap.obj(h).kind {
            if atom == self.a_length {
                return false;
            }
            if let Some(i) = canon_index(&self.atoms[atom as usize]) {
                let i = i as usize;
                if a.get(i).map_or(false, |x| *x != HOLE) {
                    if let Kind::Array(a) = &mut self.heap.obj_mut(h).kind {
                        a[i] = HOLE;
                    }
                    return true;
                }
            }
        }
        self.delete_prop(h, atom)
    }

    /// ToPropertyDescriptor + ValidateAndApplyPropertyDescriptor
    pub(super) fn define_from_desc(&mut self, o: Value, key: Value, desc: Value) -> R<()> {
        if !desc.is_obj() {
            return Err("TypeError: Property description must be an object".into());
        }
        let h = o.handle();
        let atom = self.key_atom_r(key)?;
        let mut o = o;
        while let Some((t, ph)) = self.proxy_parts(o) {
            if self.proxy_define((t, ph), key, desc)? {
                return Ok(());
            }
            o = t;
        }
        let h = if o.handle() == h { h } else { o.handle() };
        let en = self.desc_field(desc, "enumerable")?;
        let cfg = self.desc_field(desc, "configurable")?;
        let value = self.desc_field(desc, "value")?;
        let writable = self.desc_field(desc, "writable")?;
        let get = self.desc_field(desc, "get")?;
        let set = self.desc_field(desc, "set")?;
        let is_acc = get.is_some() || set.is_some();
        if is_acc && (value.is_some() || writable.is_some()) {
            return Err("TypeError: Invalid property descriptor. Cannot both specify accessors and a value or writable attribute".into());
        }
        for f in [get, set].into_iter().flatten() {
            if !f.is_undef() && !self.is_fn(f) {
                return Err("TypeError: Getter must be a function".into());
            }
        }
        let (en, cfg, writable) = (
            en.map(|x| self.truthy(x)),
            cfg.map(|x| self.truthy(x)),
            writable.map(|x| self.truthy(x)),
        );
        let redefine = |k: &JsString| format!("TypeError: Cannot redefine property: {}", k);
        let name = self.atoms[atom as usize].clone();
        if matches!(self.heap.obj(h).kind, Kind::Array(_)) && atom == self.a_length {
            if is_acc || cfg == Some(true) || en == Some(true) {
                return Err(redefine(&name));
            }
            if let Some(v) = value {
                self.set_array_length(h, v)?;
            }
            if writable == Some(false) {
                self.heap.obj_mut(h).non_ext = true;
                let al = self.a_length;
                self.special = true;
                self.to_dict(h);
                if let Some(d) = self.heap.obj_mut(h).dict.as_mut() {
                    d.flags.insert(al, F_RO);
                }
            }
            return Ok(());
        }
        let cur = self.own_property(h, atom);
        if cur.is_none() && self.heap.obj(h).non_ext {
            return Err(format!(
                "TypeError: Cannot define property {}, object is not extensible",
                name
            ));
        }
        let old = cur.map_or(F_RO | F_NOENUM | F_NOCFG, |c| c.1);
        let old_acc = old & F_ACC != 0;
        if let Some((cur_val, _)) = cur {
            if old & F_NOCFG != 0 {
                let generic = !is_acc && value.is_none() && writable.is_none();
                let bad = cfg == Some(true)
                    || en.map_or(false, |e| e != (old & F_NOENUM == 0))
                    || (!generic && old_acc != is_acc)
                    || (!old_acc
                        && !is_acc
                        && old & F_RO != 0
                        && (writable == Some(true)
                            || value.map_or(false, |x| !self.same_value(x, cur_val))))
                    || (old_acc && {
                        let (g0, s0) = self.accessor_pair(cur_val);
                        get.map_or(false, |g| g != g0) || set.map_or(false, |s| s != s0)
                    });
                if bad {
                    return Err(redefine(&name));
                }
            }
        }
        let mut fl = old & (F_NOENUM | F_NOCFG);
        if let Some(e) = en {
            fl = (fl & !F_NOENUM) | if e { 0 } else { F_NOENUM };
        }
        if let Some(c) = cfg {
            fl = (fl & !F_NOCFG) | if c { 0 } else { F_NOCFG };
        }
        let generic = !is_acc && value.is_none() && writable.is_none();
        let val;
        if is_acc || (old_acc && generic) {
            let (mut g0, mut s0) = (UNDEF, UNDEF);
            if old_acc {
                (g0, s0) = self.accessor_pair(cur.map_or(UNDEF, |c| c.0));
            }
            val = self.new_array(vec![get.unwrap_or(g0), set.unwrap_or(s0)]);
            fl |= F_ACC;
        } else {
            let mut ro = if cur.is_some() && !old_acc {
                old & F_RO
            } else {
                F_RO
            };
            if let Some(w) = writable {
                ro = if w { 0 } else { F_RO };
            }
            fl |= ro;
            val = match (value, cur) {
                (Some(x), _) => x,
                (None, Some((v, _))) if !old_acc => v,
                _ => UNDEF,
            };
        }
        let index = match self.heap.obj(h).kind {
            Kind::Array(_) => canon_index(&name).map(|i| i as usize),
            _ => None,
        };
        let Some(i) = index else {
            self.define_own(h, atom, val, fl);
            return Ok(());
        };
        // array elements live in the vector while they are ordinary; otherwise in the property table
        let len = match &self.heap.obj(h).kind {
            Kind::Array(a) => a.len(),
            _ => 0,
        };
        if i >= len + MAX_LEN {
            return Err(range_len());
        }
        if i >= len {
            if let Kind::Array(a) = &mut self.heap.obj_mut(h).kind {
                a.resize(i + 1, HOLE);
            }
        }
        if fl == 0 {
            self.delete_prop(h, atom);
            if let Kind::Array(a) = &mut self.heap.obj_mut(h).kind {
                a[i] = val;
            }
        } else {
            if let Kind::Array(a) = &mut self.heap.obj_mut(h).kind {
                a[i] = HOLE;
            }
            self.define_own(h, atom, val, fl);
        }
        Ok(())
    }
    fn same_value(&mut self, x: Value, y: Value) -> bool {
        if x.is_num() && y.is_num() {
            let (p, q) = (x.as_f64(), y.as_f64());
            return (p.is_nan() && q.is_nan())
                || (p == q && p.is_sign_negative() == q.is_sign_negative());
        }
        self.strict_eq(x, y)
    }
    fn desc_field(&mut self, d: Value, name: &str) -> R<Option<Value>> {
        let a = self.intern(name);
        self.fn_meta(d.handle());
        if self.has_property(d.handle(), a) {
            Ok(Some(self.get_prop_slow(d, a, None)?))
        } else {
            Ok(None)
        }
    }

    fn key_names(&mut self, o: Value, all: bool) -> Vec<JsString> {
        if o.is_str() {
            let n = self.heap.str_len(o.handle());
            let mut v: Vec<JsString> = (0..n).map(|i| i.to_string().into()).collect();
            if all {
                v.push("length".into());
            }
            return v;
        }
        if !o.is_obj() {
            return vec![];
        }
        self.fn_meta(o.handle());
        self.own_keys(o.handle(), all)
    }

    /// the string keys of `o` with a proxy's `ownKeys` / `getOwnPropertyDescriptor` traps applied
    pub(super) fn key_names_r(&mut self, o: Value, all: bool) -> R<Vec<JsString>> {
        let Some(mut p) = self.proxy_parts(o) else {
            return Ok(self.key_names(o, all));
        };
        loop {
            if let Some(atoms) = self.proxy_own_keys(p)? {
                let mut out = vec![];
                for a in atoms {
                    if self.syms.contains_key(&a) {
                        continue;
                    }
                    if all || has_own_key_r(self, o, a)?.map_or(false, |f| f & F_NOENUM == 0) {
                        out.push(self.atoms[a as usize].clone());
                    }
                }
                return Ok(out);
            }
            match self.proxy_parts(p.0) {
                Some(inner) => p = inner,
                None => return Ok(self.key_names(p.0, all)),
            }
        }
    }

    /// `{...proxy}` / `{a, ...rest} = proxy`: string and symbol keys through the traps. A key in `skip` is not
    /// even asked for its descriptor.
    pub(super) fn copy_proxy_props(&mut self, to: Value, from: Value, skip: &[u32]) -> R<()> {
        let Some(mut p) = self.proxy_parts(from) else {
            return Ok(());
        };
        let atoms = loop {
            if let Some(atoms) = self.proxy_own_keys(p)? {
                break atoms;
            }
            match self.proxy_parts(p.0) {
                Some(inner) => p = inner,
                None => {
                    let h = p.0.handle();
                    let mut atoms = vec![];
                    for k in self.own_keys(h, true) {
                        atoms.push(self.intern_js(&k));
                    }
                    atoms.extend(self.own_sym_atoms(h, true));
                    break atoms;
                }
            }
        };
        for a in atoms {
            if skip.contains(&a)
                || !has_own_key_r(self, from, a)?.map_or(false, |f| f & F_NOENUM == 0)
            {
                continue;
            }
            let v = self.get_prop_slow(from, a, None)?;
            self.define_own(to.handle(), a, v, 0);
        }
        Ok(())
    }

    // ----- generic array-like access -----
    /// `len_raw`, for the methods that walk or build the whole range
    pub(super) fn len_of(&mut self, o: Value) -> R<usize> {
        let n = self.len_raw(o)?;
        let array = o.is_obj() && matches!(self.heap.obj(o.handle()).kind, Kind::Array(_));
        if n > MAX_LEN && !array && !o.is_str() {
            return Err(range_len());
        }
        Ok(n)
    }
    /// ToLength(o.length); a walk that can stop early bounds its own iterations (`step_cap`)
    pub(super) fn len_raw(&mut self, o: Value) -> R<usize> {
        if o.is_str() {
            return Ok(self.heap.str_len(o.handle()));
        }
        if !o.is_obj() {
            return Ok(0);
        }
        if let Kind::Array(a) = &self.heap.obj(o.handle()).kind {
            return Ok(a.len());
        }
        let al = self.a_length;
        let l = self.get_prop_slow(o, al, None)?;
        let n = self.to_num_r(l)?;
        if n.is_nan() || n <= 0.0 {
            return Ok(0);
        }
        Ok(n.trunc().min(9007199254740991.0) as usize)
    }
    fn elem(&self, o: Value, i: usize) -> Option<Value> {
        match &self.heap.obj(o.handle()).kind {
            Kind::Array(a) => a.get(i).copied().filter(|x| *x != HOLE),
            Kind::Typed { .. } => self.typed_get(o.handle(), i).flatten(),
            _ => None,
        }
    }
    fn has_idx(&mut self, o: Value, i: usize) -> bool {
        if o.is_str() {
            return i < self.heap.str_len(o.handle());
        }
        if !o.is_obj() {
            return false;
        }
        if self.elem(o, i).is_some() {
            return true;
        }
        if self.proxy_parts(o).is_some() {
            // an erroring `has` trap reads as absent here; the following [[Get]] still runs
            let a = self.intern(&i.to_string());
            return self.has_property_r(o.handle(), a).unwrap_or(false);
        }
        match self.index_atom(o.handle(), i) {
            Some(a) => self.has_property(o.handle(), a),
            None => false,
        }
    }
    /// the atom of index `i` when a property lookup is needed: a key that was never interned names no
    /// property anywhere, so only array elements up the prototype chain could answer (sparse walks
    /// over a large array must not fill the atom table)
    fn index_atom(&mut self, h: u32, i: usize) -> Option<u32> {
        let key = JsString::from(i.to_string());
        if matches!(self.heap.obj(h).kind, Kind::Proxy(..)) {
            return Some(self.intern_js(&key));
        }
        if let Some(a) = self.atom_map.get(&key) {
            return Some(*a);
        }
        let mut cur = self.proto_of(h);
        let mut depth = 0;
        while cur != NIL && depth < 10_000 {
            if matches!(&self.heap.obj(cur).kind, Kind::Array(a) if i < a.len()) {
                return Some(self.intern_js(&key));
            }
            cur = self.proto_of(cur);
            depth += 1;
        }
        None
    }
    pub(super) fn get_idx(&mut self, o: Value, i: usize) -> Nv {
        if o.is_obj() {
            if let Some(x) = self.elem(o, i) {
                return Ok(x);
            }
        }
        let a = if o.is_obj() {
            match self.index_atom(o.handle(), i) {
                Some(a) => a,
                None => return Ok(UNDEF),
            }
        } else {
            self.intern(&i.to_string())
        };
        self.get_prop_slow(o, a, None)
    }
    fn set_idx(&mut self, o: Value, i: usize, v: Value) -> R<()> {
        if !o.is_obj() {
            return Err("TypeError: Cannot assign to read only property".into());
        }
        if self.elem(o, i).is_some() {
            if let Kind::Array(a) = &mut self.heap.obj_mut(o.handle()).kind {
                a[i] = v;
            }
            return Ok(());
        }
        let a = self.intern(&i.to_string());
        self.check_writable(o.handle(), a)?;
        self.set_prop_slow(o, a, v, None)
    }
    /// the mutating Array methods throw where a plain assignment would be silently ignored
    fn check_writable(&mut self, h: u32, atom: u32) -> R<()> {
        let bad = match self.own_property(h, atom) {
            Some((x, f)) if f & F_ACC != 0 => self.accessor_pair(x).1.is_undef(),
            Some((_, f)) => f & F_RO != 0,
            None => self.heap.obj(h).non_ext,
        };
        if bad {
            return Err(format!(
                "TypeError: Cannot assign to read only property '{}'",
                self.atoms[atom as usize]
            ));
        }
        Ok(())
    }
    fn del_idx(&mut self, o: Value, i: usize) -> R<()> {
        let a = self.intern(&i.to_string());
        if o.is_obj() && !self.delete_own(o.handle(), a) {
            return Err(format!("TypeError: Cannot delete property '{}'", i));
        }
        Ok(())
    }
    fn set_len(&mut self, o: Value, n: usize) -> R<()> {
        if !o.is_obj() {
            return Err("TypeError: Cannot assign to read only property 'length'".into());
        }
        let al = self.a_length;
        if !matches!(self.heap.obj(o.handle()).kind, Kind::Array(_)) {
            self.check_writable(o.handle(), al)?;
        } else if self.heap.obj(o.handle()).non_ext && self.length_frozen(o.handle()) {
            return Err("TypeError: Cannot assign to read only property 'length'".into());
        }
        self.set_prop_slow(o, al, Value::num(n as f64), None)
    }
    /// an array of `items` (HOLE entries stay holes)
    fn array_of(&mut self, items: Vec<Value>) -> Value {
        self.new_array(items)
    }

    // ----- wrappers -----
    /// the primitive inside a `new Number/String/Boolean` object
    pub(super) fn boxed(&mut self, v: Value) -> Option<Value> {
        if !v.is_obj() {
            return None;
        }
        let a = self.intern("%prim");
        self.lookup(v.handle(), a)
    }
    fn box_into(&mut self, o: Value, prim: Value) {
        self.hide(o, "%prim", prim);
        if prim.is_str() {
            let n = self.heap.str_len(prim.handle());
            let al = self.a_length;
            self.define_own(
                o.handle(),
                al,
                Value::num(n as f64),
                F_RO | F_NOENUM | F_NOCFG,
            );
            for i in 0..n.min(1 << 16) {
                let u = self.heap.flatten(prim.handle()).get(i).unwrap_or(0);
                let c = self.new_string(JsString::from_units(&[u]));
                let a = self.intern(&i.to_string());
                self.define_own(o.handle(), a, c, F_RO | F_NOCFG);
            }
        }
    }
    pub(super) fn wrap(&mut self, prim: Value) -> Value {
        let p = if prim.is_sym() {
            self.symbol_proto
        } else if prim.is_str() {
            self.string_proto
        } else if prim.is_num() {
            self.number_proto
        } else {
            self.boolean_proto
        };
        let o = self.new_object();
        self.heap.obj_mut(o.handle()).proto = p.handle();
        self.box_into(o, prim);
        o
    }

    /// Attributes, `length` and `name` for everything installed above: builtin functions and constants
    /// are non-enumerable, constants and constructor `prototype`s are also read-only and fixed.
    fn finalize_intrinsics(&mut self) {
        const FIXED: u8 = F_RO | F_NOENUM | F_NOCFG;
        let g = self.global.handle();
        let mut work = vec![g];
        for k in self.own_keys(g, true) {
            let a = self.intern_js(&k);
            let Some(v) = self.lookup(g, a) else { continue };
            let name = k.to_lossy();
            if matches!(name.as_str(), "NaN" | "Infinity" | "undefined") {
                self.define_own(g, a, v, FIXED);
                continue;
            }
            if !v.is_obj() || v == self.global {
                continue;
            }
            self.define_own(g, a, v, F_NOENUM);
            if self.is_fn(v) {
                self.fn_meta_builtin(v.handle(), &name);
                let pa = self.a_prototype;
                if let Some(p) = self.lookup(v.handle(), pa) {
                    self.define_own(v.handle(), pa, p, FIXED);
                    work.push(p.handle());
                }
            }
            work.push(v.handle());
        }
        work.extend([self.function_proto.handle(), self.array_proto.handle()]);
        for h in work.into_iter().skip(1) {
            for k in self.own_keys(h, true) {
                let a = self.intern_js(&k);
                let on_fn = self.is_fn(Value::obj(h));
                if on_fn && (a == self.a_length || a == self.a_name || a == self.a_prototype) {
                    continue;
                }
                let Some(v) = self.lookup(h, a) else { continue };
                let fl = self.flag(h, a);
                let name = k.to_lossy();
                if fl & F_ACC != 0 {
                    let (get, _) = self.accessor_pair(v);
                    if get.is_obj() && !self.heap.obj(get.handle()).meta {
                        self.fn_meta_builtin(get.handle(), &format!("get {}", name));
                        let al = self.a_length;
                        self.define_own(get.handle(), al, Value::int(0), F_RO | F_NOENUM);
                    }
                    continue;
                }
                if v.is_num() {
                    self.define_own(h, a, v, FIXED);
                    continue;
                }
                self.define_own(h, a, v, fl | F_NOENUM);
                if self.is_fn(v) && name != "constructor" {
                    self.fn_meta_builtin(v.handle(), &name);
                }
            }
        }
    }
    fn fn_meta_builtin(&mut self, h: u32, name: &str) {
        let constructor_len = matches!(name, "Map" | "Set" | "WeakMap" | "WeakSet" | "Symbol");
        if self.heap.obj(h).meta && !constructor_len {
            return;
        }
        self.set_meta(h, name, arity(name));
    }

    pub(super) fn init_intrinsics(&mut self) {
        let (ap, sp, op, np, bp, fp) = (
            self.array_proto,
            self.string_proto,
            self.object_proto,
            self.number_proto,
            self.boolean_proto,
            self.function_proto,
        );
        let arrf = self.get_global("Array").unwrap();
        for (n, f) in [
            ("forEach", n_for_each as Native),
            ("map", n_map),
            ("filter", n_filter),
            ("some", n_some),
            ("every", n_every),
            ("find", n_find),
            ("findIndex", n_find_index),
            ("findLast", n_find_last),
            ("findLastIndex", n_find_last_index),
            ("reduce", n_reduce),
            ("reduceRight", n_reduce_right),
            ("indexOf", n_index_of_a),
            ("lastIndexOf", n_last_index_of_a),
            ("includes", n_includes_a),
            ("join", n_join),
            ("toString", n_array_to_string),
            ("toLocaleString", n_array_to_locale),
            ("push", n_push),
            ("pop", n_pop),
            ("shift", n_shift),
            ("unshift", n_unshift),
            ("reverse", n_reverse),
            ("slice", n_slice),
            ("splice", n_splice),
            ("concat", n_concat),
            ("fill", n_fill),
            ("copyWithin", n_copy_within),
            ("at", n_at),
            ("flat", n_flat),
            ("flatMap", n_flat_map),
            ("sort", n_sort),
        ] {
            self.method(ap, n, f);
        }
        self.method(arrf, "isArray", n_is_array);
        self.method(arrf, "from", n_array_from);
        self.method(arrf, "of", n_array_of);
        let objf = self.get_global("Object").unwrap();
        for (n, f) in [
            ("defineProperty", n_define_property as Native),
            ("defineProperties", n_define_properties),
            ("getOwnPropertyDescriptor", n_get_own_property_descriptor),
            ("getOwnPropertyDescriptors", n_get_own_property_descriptors),
            ("create", n_create),
            ("keys", n_keys),
            ("values", n_values),
            ("entries", n_entries),
            ("fromEntries", n_from_entries),
            ("getOwnPropertyNames", n_get_own_property_names),
            ("getOwnPropertySymbols", n_own_symbols),
            ("getPrototypeOf", n_get_prototype_of),
            ("setPrototypeOf", n_set_prototype_of),
            ("assign", n_assign),
            ("is", n_is),
            ("hasOwn", n_object_has_own),
            ("freeze", n_freeze),
            ("seal", n_seal),
            ("preventExtensions", n_prevent_extensions),
            ("isFrozen", n_is_frozen),
            ("isSealed", n_is_sealed),
            ("isExtensible", n_is_extensible),
        ] {
            self.method(objf, n, f);
        }
        for (n, f) in [
            ("hasOwnProperty", n_has_own as Native),
            ("propertyIsEnumerable", n_prop_is_enum),
            ("toLocaleString", n_obj_to_locale),
        ] {
            self.method(op, n, f);
        }
        // %ThrowTypeError%: the poisoned `caller` / `arguments` accessors
        let poison = self.native(n_throw_type_error);
        self.methods.insert(self.natives.len() as u32 - 1);
        self.set_meta(poison.handle(), "", 0);
        for n in ["caller", "arguments"] {
            let a = self.intern(n);
            self.set_accessor(fp.handle(), a, Some(poison), Some(poison), F_NOENUM);
        }
        self.method(fp, "apply", n_fn_apply);
        self.method(fp, "bind", n_fn_bind);
        self.method(fp, "toString", n_fn_to_string);
        for (n, f) in [
            ("toString", n_num_to_string as Native),
            ("toFixed", n_to_fixed),
            ("toPrecision", n_to_precision),
            ("toExponential", n_to_exponential),
            ("toLocaleString", n_num_locale),
            ("valueOf", n_num_value_of),
        ] {
            self.method(np, n, f);
        }
        self.method(bp, "toString", n_bool_to_string);
        self.method(bp, "valueOf", n_bool_value_of);
        for (n, f) in [
            ("toString", n_str_value_of as Native),
            ("valueOf", n_str_value_of),
            ("at", n_str_at),
            ("trimStart", n_trim_start),
            ("trimEnd", n_trim_end),
            ("localeCompare", n_locale_compare),
            ("toLocaleUpperCase", n_upper),
            ("toLocaleLowerCase", n_lower),
        ] {
            self.method(sp, n, f);
        }
        let numf = self.get_global("Number").unwrap();
        for n in ["parseInt", "parseFloat"] {
            let f = self.get_global(n).unwrap();
            self.hide(numf, n, f);
        }
        self.method(numf, "isSafeInteger", n_is_safe_integer);
        self.hide(numf, "MIN_VALUE", Value::dbl(f64::from_bits(1)));
        let math = self.get_global("Math").unwrap();
        for (n, f) in [
            ("log2", n_log2 as Native),
            ("log10", n_log10),
            ("log1p", n_log1p),
            ("expm1", n_expm1),
            ("cbrt", n_cbrt),
            ("tan", n_tan),
            ("asin", n_asin),
            ("acos", n_acos),
            ("atan", n_atan),
            ("sinh", n_sinh),
            ("cosh", n_cosh),
            ("tanh", n_tanh),
            ("asinh", n_asinh),
            ("acosh", n_acosh),
            ("atanh", n_atanh),
            ("fround", n_fround),
            ("clz32", n_clz32),
            ("imul", n_imul),
            ("hypot", n_hypot),
        ] {
            self.method(math, n, f);
        }
        for (n, v) in [
            ("LN2", std::f64::consts::LN_2),
            ("LN10", std::f64::consts::LN_10),
            ("LOG2E", std::f64::consts::LOG2_E),
            ("LOG10E", std::f64::consts::LOG10_E),
            ("SQRT2", std::f64::consts::SQRT_2),
            ("SQRT1_2", std::f64::consts::FRAC_1_SQRT_2),
        ] {
            self.hide(math, n, Value::dbl(v));
        }
        // every NativeError constructor inherits from Error
        let errf = self.get_global("Error").unwrap();
        for n in [
            "TypeError",
            "RangeError",
            "ReferenceError",
            "SyntaxError",
            "EvalError",
            "URIError",
        ] {
            let c = self.get_global(n).unwrap();
            self.heap.obj_mut(c.handle()).proto = errf.handle();
        }
        for i in 0..self.error_protos.len() {
            let p = self.error_protos[i];
            let ctor = self
                .get_global(
                    [
                        "Error",
                        "TypeError",
                        "RangeError",
                        "ReferenceError",
                        "SyntaxError",
                        "EvalError",
                        "URIError",
                    ][i],
                )
                .unwrap();
            self.hide(p, "constructor", ctor);
        }
        let json = self.get_global("JSON").unwrap();
        self.method(json, "stringify", n_json_stringify);
        self.method(json, "parse", n_json_parse);
    }
    pub(super) fn seal_intrinsics(&mut self) {
        self.finalize_intrinsics();
    }
}

// ----- Function -----
fn n_throw_type_error(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> Nv {
    // a sloppy function has no own `caller`/`arguments` here, so it reads as undefined
    if this.is_obj() {
        if let Kind::Func(id) | Kind::Closure(id, _) = vm.heap.obj(this.handle()).kind {
            if !vm.funcs[id as usize].strict {
                return Ok(UNDEF);
            }
        }
    }
    Err("TypeError: 'caller', 'callee', and 'arguments' may not be accessed".into())
}
fn list_from(vm: &mut Vm, a: Value) -> R<Vec<Value>> {
    if a.is_undef() || a.is_null() {
        return Ok(vec![]);
    }
    if !a.is_obj() {
        return Err("TypeError: CreateListFromArrayLike called on non-object".into());
    }
    let n = vm.len_of(a)?;
    if n > 1 << 16 {
        return Err("RangeError: too many arguments".into());
    }
    let mark = vm.roots.len();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let x = vm.get_idx(a, i);
        let x = match x {
            Ok(x) => x,
            Err(e) => {
                vm.roots.truncate(mark);
                return Err(e);
            }
        };
        vm.roots.push(x);
        out.push(x);
    }
    vm.roots.truncate(mark);
    Ok(out)
}
fn n_fn_apply(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let t = arg(vm, b, c, 0);
    let a = arg(vm, b, c, 1);
    let list = list_from(vm, a)?;
    vm.call_value(this, t, &list)
}
fn n_fn_bind(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    if !vm.is_fn(this) {
        return Err("TypeError: Bind must be called on a function".into());
    }
    let t = arg(vm, b, c, 0);
    let pre: Vec<Value> = (1..c).map(|i| vm.regs[b + i]).collect();
    let npre = pre.len();
    let al = vm.a_length;
    let l = vm.get_prop_slow(this, al, None)?;
    let len = if l.is_num() {
        (l.as_f64().trunc() - npre as f64).max(0.0) as usize
    } else {
        0
    };
    let an = vm.a_name;
    let n = vm.get_prop_slow(this, an, None)?;
    let name = if n.is_str() {
        format!("bound {}", vm.to_string(n))
    } else {
        "bound ".into()
    };
    let pre = vm.new_array(pre);
    let bf = vm.native(n_bound_call);
    vm.hide(bf, "__bt", this);
    vm.hide(bf, "__bthis", t);
    vm.hide(bf, "__bargs", pre);
    vm.set_meta(bf.handle(), &name, len);
    Ok(bf)
}
fn n_fn_to_string(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> Nv {
    if !vm.is_fn(this) {
        return Err(
            "TypeError: Function.prototype.toString requires that 'this' be a Function".into(),
        );
    }
    let an = vm.a_name;
    let n = vm.get_prop_slow(this, an, None)?;
    let n = if n.is_str() {
        vm.to_string(n)
    } else {
        String::new()
    };
    ret_str(vm, format!("function {}() {{ [native code] }}", n))
}
pub(super) fn n_function_ctor(vm: &mut Vm, _t: Value, b: usize, c: usize) -> Nv {
    let mut parts = vec![];
    for i in 0..c {
        let v = vm.regs[b + i];
        parts.push(vm.to_str_r(v)?.to_lossy());
    }
    let body = parts.pop().unwrap_or_default();
    let src = format!(
        "(function anonymous({}\n) {{\n{}\n}})",
        parts.join(","),
        body
    );
    let mut ast = crate::parser::parse(&src).map_err(|e| format!("SyntaxError: {}", e))?;
    if ast.len() != 1
        || !matches!(
            ast.last(),
            Some(crate::ast::Stmt::Expr(crate::ast::Expr::Func(_)))
        )
    {
        return Err("SyntaxError: invalid function body".into());
    }
    if let Some(crate::ast::Stmt::Expr(e)) = ast.pop() {
        ast.push(crate::ast::Stmt::Return(Some(e)));
    }
    let before = vm.ics.len();
    let (fid, ..) = compile_script(vm, &ast).map_err(|e| format!("SyntaxError: {}", e))?;
    if vm.ics.len() > 65535 {
        vm.ics.truncate(before);
        return Err("RangeError: program too large".into());
    }
    let main = vm.func_object(fid);
    vm.call_value(main, UNDEF, &[])
}

impl Vm {
    /// the frozen strings array of a tagged template (built once per site, at compile time)
    pub(crate) fn template_object(
        &mut self,
        cooked: &[Option<JsString>],
        raw: &[JsString],
    ) -> R<Value> {
        let mut c = Vec::with_capacity(cooked.len());
        for s in cooked {
            c.push(match s {
                Some(s) => self.new_string(s.clone()),
                None => UNDEF,
            });
        }
        let r = raw.iter().map(|s| self.new_string(s.clone())).collect();
        let (c, r) = (self.new_array(c), self.new_array(r));
        let key = self.intern("raw");
        self.define_own(c.handle(), key, r, F_NOENUM);
        for o in [r, c] {
            self.freeze(o);
        }
        Ok(c)
    }
}

// ----- Object -----
pub(super) fn n_object(vm: &mut Vm, _this: Value, b: usize, c: usize) -> Nv {
    let v = arg(vm, b, c, 0);
    Ok(if v.is_obj() {
        v
    } else if v.is_undef() || v.is_null() {
        vm.new_object()
    } else {
        vm.wrap(v)
    })
}
fn object_arg(vm: &mut Vm, b: usize, c: usize) -> Nv {
    let o = arg(vm, b, c, 0);
    if o.is_undef() || o.is_null() {
        return Err("TypeError: Cannot convert undefined or null to object".into());
    }
    Ok(o)
}
fn has_own_key(vm: &mut Vm, o: Value, atom: u32) -> Option<u8> {
    if o.is_str() {
        if atom == vm.a_length {
            return Some(F_RO | F_NOENUM | F_NOCFG);
        }
        let i = canon_index(&vm.atoms[atom as usize])? as usize;
        return (i < vm.heap.str_len(o.handle())).then_some(F_RO | F_NOCFG);
    }
    if !o.is_obj() {
        return None;
    }
    vm.own_property(o.handle(), atom).map(|p| p.1)
}
/// `has_own_key` with a proxy's `getOwnPropertyDescriptor` trap
fn has_own_key_r(vm: &mut Vm, o: Value, atom: u32) -> R<Option<u8>> {
    let mut o = o;
    while let Some(p) = vm.proxy_parts(o) {
        match vm.proxy_descriptor(p, atom)? {
            Some(None) => return Ok(None),
            Some(Some(d)) => {
                let en = vm.desc_field(d, "enumerable")?;
                let en = en.map_or(false, |v| vm.truthy(v));
                return Ok(Some(if en { 0 } else { F_NOENUM }));
            }
            None => o = p.0,
        }
    }
    Ok(has_own_key(vm, o, atom))
}
fn n_has_own(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let k = arg(vm, b, c, 0);
    let atom = vm.key_atom_r(k)?;
    if this.is_undef() || this.is_null() {
        return Err("TypeError: Cannot convert undefined or null to object".into());
    }
    Ok(Value::bool(has_own_key_r(vm, this, atom)?.is_some()))
}
fn n_object_has_own(vm: &mut Vm, _t: Value, b: usize, c: usize) -> Nv {
    let o = object_arg(vm, b, c)?;
    let k = arg(vm, b, c, 1);
    let atom = vm.key_atom_r(k)?;
    Ok(Value::bool(has_own_key_r(vm, o, atom)?.is_some()))
}
fn n_prop_is_enum(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let k = arg(vm, b, c, 0);
    let atom = vm.key_atom_r(k)?;
    if this.is_undef() || this.is_null() {
        return Err("TypeError: Cannot convert undefined or null to object".into());
    }
    Ok(Value::bool(
        has_own_key_r(vm, this, atom)?.map_or(false, |f| f & F_NOENUM == 0),
    ))
}
fn n_obj_to_locale(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> Nv {
    let a = vm.intern("toString");
    let f = vm.get_prop_slow(this, a, None)?;
    vm.call_value(f, this, &[])
}
fn n_define_property(vm: &mut Vm, _t: Value, b: usize, argc: usize) -> Nv {
    let (o, k, d) = (
        arg(vm, b, argc, 0),
        arg(vm, b, argc, 1),
        arg(vm, b, argc, 2),
    );
    if !o.is_obj() {
        return Err("TypeError: Object.defineProperty called on non-object".into());
    }
    vm.define_from_desc(o, k, d)?;
    Ok(o)
}
fn define_all(vm: &mut Vm, o: Value, ps: Value) -> R<()> {
    if ps.is_undef() || ps.is_null() {
        return Err("TypeError: Cannot convert undefined or null to object".into());
    }
    if !ps.is_obj() {
        return Ok(());
    }
    let mut atoms: Vec<u32> = vm
        .key_names(ps, false)
        .iter()
        .map(|k| vm.intern_js(k))
        .collect();
    atoms.extend(vm.own_sym_atoms(ps.handle(), false));
    for a in atoms {
        let kv = if vm.syms.contains_key(&a) {
            Value::sym(a)
        } else {
            let k = vm.atoms[a as usize].clone();
            vm.new_string(k)
        };
        let d = vm.get_prop_slow(ps, a, None)?;
        vm.roots.push(d);
        let r = vm.define_from_desc(o, kv, d);
        vm.roots.pop();
        r?;
    }
    Ok(())
}
fn n_define_properties(vm: &mut Vm, _t: Value, b: usize, argc: usize) -> Nv {
    let (o, ps) = (arg(vm, b, argc, 0), arg(vm, b, argc, 1));
    if !o.is_obj() {
        return Err("TypeError: Object.defineProperties called on non-object".into());
    }
    define_all(vm, o, ps)?;
    Ok(o)
}
fn n_create(vm: &mut Vm, _t: Value, b: usize, argc: usize) -> Nv {
    let (p, ps) = (arg(vm, b, argc, 0), arg(vm, b, argc, 1));
    if !(p.is_obj() || p.is_null()) {
        return Err("TypeError: Object prototype may only be an Object or null".into());
    }
    let o = vm.new_object();
    vm.heap.obj_mut(o.handle()).proto = if p.is_null() { NIL } else { p.handle() };
    if !ps.is_undef() {
        vm.roots.push(o);
        let r = define_all(vm, o, ps);
        vm.roots.pop();
        r?;
    }
    Ok(o)
}
/// FromPropertyDescriptor, or undefined
fn descriptor_of(vm: &mut Vm, o: Value, atom: u32) -> Value {
    let prop = if o.is_str() {
        has_own_key(vm, o, atom).map(|f| {
            let v = if atom == vm.a_length {
                Value::int(vm.heap.str_len(o.handle()) as i32)
            } else {
                let i = canon_index(&vm.atoms[atom as usize]).unwrap_or(0) as usize;
                let u = vm.heap.flatten(o.handle()).get(i).unwrap_or(0);
                vm.new_string(JsString::from_units(&[u]))
            };
            (v, f)
        })
    } else if o.is_obj() {
        vm.own_property(o.handle(), atom)
    } else {
        None
    };
    let Some((x, f)) = prop else { return UNDEF };
    let mut fields: Vec<(&str, Value)> = vec![];
    if f & F_ACC != 0 {
        let (g, s) = vm.accessor_pair(x);
        fields.push(("get", g));
        fields.push(("set", s));
    } else {
        fields.push(("value", x));
        fields.push(("writable", Value::bool(f & F_RO == 0)));
    }
    fields.push(("enumerable", Value::bool(f & F_NOENUM == 0)));
    fields.push(("configurable", Value::bool(f & F_NOCFG == 0)));
    let r = vm.new_object();
    for (n, x) in fields {
        let a = vm.intern(n);
        vm.set_prop(r, a, x);
    }
    r
}
fn n_get_own_property_descriptor(vm: &mut Vm, _t: Value, b: usize, argc: usize) -> Nv {
    let o = object_arg(vm, b, argc)?;
    let k = arg(vm, b, argc, 1);
    let atom = vm.key_atom_r(k)?;
    descriptor_r(vm, o, atom)
}
fn descriptor_r(vm: &mut Vm, o: Value, atom: u32) -> Nv {
    let mut o = o;
    while let Some(p) = vm.proxy_parts(o) {
        match vm.proxy_descriptor(p, atom)? {
            Some(d) => return Ok(d.unwrap_or(UNDEF)),
            None => o = p.0,
        }
    }
    Ok(descriptor_of(vm, o, atom))
}
fn n_get_own_property_descriptors(vm: &mut Vm, _t: Value, b: usize, argc: usize) -> Nv {
    let o = object_arg(vm, b, argc)?;
    let r = vm.new_object();
    let mut atoms: Vec<u32> = vm
        .key_names(o, true)
        .iter()
        .map(|k| vm.intern_js(k))
        .collect();
    if o.is_obj() {
        atoms.extend(vm.own_sym_atoms(o.handle(), true));
    }
    for a in atoms {
        let d = descriptor_of(vm, o, a);
        vm.set_prop(r, a, d);
    }
    Ok(r)
}
fn n_own_symbols(vm: &mut Vm, _t: Value, b: usize, argc: usize) -> Nv {
    let o = object_arg(vm, b, argc)?;
    let v = if o.is_obj() {
        let atoms = vm.own_sym_atoms(o.handle(), true);
        atoms.into_iter().map(Value::sym).collect()
    } else {
        vec![]
    };
    Ok(vm.new_array(v))
}
fn enumerable_entries(vm: &mut Vm, o: Value, pairs: bool) -> Nv {
    let mark = vm.roots.len();
    let mut out = vec![];
    for k in vm.key_names_r(o, false)? {
        let a = vm.intern_js(&k);
        // a getter earlier in the walk may have deleted or hidden this key
        if o.is_obj() && has_own_key_r(vm, o, a)?.map_or(true, |f| f & F_NOENUM != 0) {
            continue;
        }
        let v = match vm.get_prop_slow(o, a, None) {
            Ok(v) => v,
            Err(e) => {
                vm.roots.truncate(mark);
                return Err(e);
            }
        };
        let v = if pairs {
            let kv = vm.new_string(k);
            vm.new_array(vec![kv, v])
        } else {
            v
        };
        vm.roots.push(v);
        out.push(v);
    }
    vm.roots.truncate(mark);
    Ok(vm.new_array(out))
}
fn n_keys(vm: &mut Vm, _t: Value, b: usize, argc: usize) -> Nv {
    let o = object_arg(vm, b, argc)?;
    let names = vm.key_names_r(o, false)?;
    let vals: Vec<Value> = names.into_iter().map(|s| vm.new_string(s)).collect();
    Ok(vm.new_array(vals))
}
fn n_values(vm: &mut Vm, _t: Value, b: usize, c: usize) -> Nv {
    let o = object_arg(vm, b, c)?;
    enumerable_entries(vm, o, false)
}
fn n_entries(vm: &mut Vm, _t: Value, b: usize, c: usize) -> Nv {
    let o = object_arg(vm, b, c)?;
    enumerable_entries(vm, o, true)
}
fn n_from_entries(vm: &mut Vm, _t: Value, b: usize, c: usize) -> Nv {
    let src = object_arg(vm, b, c)?;
    let mark = vm.roots.len();
    let o = vm.new_object();
    vm.roots.push(o);
    let r = vm.iterate(src, |vm, e| {
        if !e.is_obj() {
            return Err("TypeError: Iterator value is not an entry object".into());
        }
        let k = vm.get_idx(e, 0)?;
        vm.roots.push(k);
        let v = vm.get_idx(e, 1)?;
        vm.roots.push(v);
        let k = vm.key_atom_r(k)?;
        vm.define_own(o.handle(), k, v, 0);
        Ok(())
    });
    vm.roots.truncate(mark);
    r.map(|()| o)
}
fn n_get_own_property_names(vm: &mut Vm, _t: Value, b: usize, argc: usize) -> Nv {
    let o = object_arg(vm, b, argc)?;
    let names = vm.key_names_r(o, true)?;
    let vals: Vec<Value> = names.into_iter().map(|s| vm.new_string(s)).collect();
    Ok(vm.new_array(vals))
}
fn n_get_prototype_of(vm: &mut Vm, _t: Value, b: usize, argc: usize) -> Nv {
    let o = object_arg(vm, b, argc)?;
    Ok(if o.is_str() {
        vm.string_proto
    } else if o.is_num() {
        vm.number_proto
    } else if o.is_sym() {
        vm.symbol_proto
    } else if !o.is_obj() {
        vm.boolean_proto
    } else {
        let p = vm.proto_of(o.handle());
        if p == NIL {
            NULL
        } else {
            Value::obj(p)
        }
    })
}
fn n_set_prototype_of(vm: &mut Vm, _t: Value, b: usize, argc: usize) -> Nv {
    let o = object_arg(vm, b, argc)?;
    let p = arg(vm, b, argc, 1);
    if !(p.is_obj() || p.is_null()) {
        return Err("TypeError: Object prototype may only be an Object or null".into());
    }
    if o.is_obj() {
        let np = if p.is_null() { NIL } else { p.handle() };
        if vm.heap.obj(o.handle()).non_ext && np != vm.proto_of(o.handle()) {
            return Err("TypeError: object is not extensible".into());
        }
        let mut c = np;
        while c != NIL {
            if c == o.handle() {
                return Err("TypeError: Cyclic __proto__ value".into());
            }
            c = vm.proto_of(c);
        }
        vm.heap.obj_mut(o.handle()).proto = np;
    }
    Ok(o)
}
fn n_assign(vm: &mut Vm, _t: Value, b: usize, c: usize) -> Nv {
    let mut target = object_arg(vm, b, c)?;
    if !target.is_obj() {
        target = vm.wrap(target);
    }
    let mark = vm.roots.len();
    vm.roots.push(target);
    let r = (|vm: &mut Vm| {
        for i in 1..c {
            let src = vm.regs[b + i];
            if src.is_obj() || src.is_str() {
                let mut atoms: Vec<u32> = vm
                    .key_names_r(src, false)?
                    .iter()
                    .map(|k| vm.intern_js(k))
                    .collect();
                if src.is_obj() {
                    atoms.extend(vm.own_sym_atoms(src.handle(), false));
                }
                for a in atoms {
                    let v = vm.get_prop_slow(src, a, None)?;
                    vm.check_writable(target.handle(), a)?;
                    vm.set_prop_slow(target, a, v, None)?;
                }
            }
        }
        Ok(target)
    })(vm);
    vm.roots.truncate(mark);
    r
}
fn n_is(vm: &mut Vm, _t: Value, b: usize, c: usize) -> Nv {
    let (x, y) = (arg(vm, b, c, 0), arg(vm, b, c, 1));
    Ok(Value::bool(vm.same_value(x, y)))
}
impl Vm {
    fn freeze(&mut self, o: Value) {
        integrity(self, o, 2);
    }
}
fn set_integrity(vm: &mut Vm, b: usize, c: usize, level: u8) -> Nv {
    let o = arg(vm, b, c, 0);
    if o.is_obj() {
        integrity(vm, o, level);
    }
    Ok(o)
}
/// SetIntegrityLevel; `level` 0 = preventExtensions, 1 = seal, 2 = freeze
fn integrity(vm: &mut Vm, o: Value, level: u8) {
    let h = o.handle();
    vm.fn_meta(h);
    vm.heap.obj_mut(h).non_ext = true;
    if level == 0 {
        // a fresh shape so no cached "add property" transition applies to this object any more
        vm.special = true;
        vm.to_dict(h);
        return;
    }
    let al = vm.a_length;
    let is_array = matches!(vm.heap.obj(h).kind, Kind::Array(_));
    for a in vm.own_atoms(h) {
        if is_array && a == al {
            continue;
        }
        let Some((v, f)) = vm.own_property(h, a) else {
            continue;
        };
        let ro = if level == 2 && f & F_ACC == 0 {
            F_RO
        } else {
            0
        };
        if let (true, Some(i)) = (is_array, canon_index(&vm.atoms[a as usize])) {
            if let Kind::Array(x) = &mut vm.heap.obj_mut(h).kind {
                if let Some(slot) = x.get_mut(i as usize) {
                    *slot = HOLE;
                }
            }
        }
        vm.define_own(h, a, v, f | F_NOCFG | ro);
    }
    vm.special = true;
    vm.to_dict(h);
    if is_array && level == 2 {
        if let Some(d) = vm.heap.obj_mut(h).dict.as_mut() {
            d.flags.insert(al, F_RO);
        }
    }
}
fn n_freeze(vm: &mut Vm, _t: Value, b: usize, c: usize) -> Nv {
    set_integrity(vm, b, c, 2)
}
fn n_seal(vm: &mut Vm, _t: Value, b: usize, c: usize) -> Nv {
    set_integrity(vm, b, c, 1)
}
fn n_prevent_extensions(vm: &mut Vm, _t: Value, b: usize, c: usize) -> Nv {
    set_integrity(vm, b, c, 0)
}
fn test_integrity(vm: &mut Vm, b: usize, c: usize, frozen: bool) -> Nv {
    let o = arg(vm, b, c, 0);
    if !o.is_obj() {
        return Ok(TRUE);
    }
    let h = o.handle();
    vm.fn_meta(h);
    if !vm.heap.obj(h).non_ext {
        return Ok(FALSE);
    }
    for a in vm.own_atoms(h) {
        let Some((_, f)) = vm.own_property(h, a) else {
            continue;
        };
        let is_len = a == vm.a_length && matches!(vm.heap.obj(h).kind, Kind::Array(_));
        if (!is_len && f & F_NOCFG == 0) || (frozen && f & (F_ACC | F_RO) == 0) {
            return Ok(FALSE);
        }
    }
    Ok(TRUE)
}
fn n_is_frozen(vm: &mut Vm, _t: Value, b: usize, c: usize) -> Nv {
    test_integrity(vm, b, c, true)
}
fn n_is_sealed(vm: &mut Vm, _t: Value, b: usize, c: usize) -> Nv {
    test_integrity(vm, b, c, false)
}
fn n_is_extensible(vm: &mut Vm, _t: Value, b: usize, c: usize) -> Nv {
    let o = arg(vm, b, c, 0);
    Ok(Value::bool(o.is_obj() && !vm.heap.obj(o.handle()).non_ext))
}

// ----- Array -----
fn step_cap(k: usize) -> R<()> {
    if k >= MAX_LEN {
        return Err(range_len());
    }
    Ok(())
}
fn is_array(vm: &Vm, v: Value) -> bool {
    v.is_obj()
        && match vm.heap.obj(v.handle()).kind {
            Kind::Array(_) => true,
            Kind::Proxy(t, _) => is_array(vm, t),
            _ => false,
        }
}
fn n_is_array(vm: &mut Vm, _t: Value, b: usize, c: usize) -> Nv {
    let v = arg(vm, b, c, 0);
    Ok(Value::bool(is_array(vm, v)))
}
fn array_this(vm: &mut Vm, this: Value) -> Nv {
    if this.is_undef() || this.is_null() {
        return Err("TypeError: Array.prototype method called on null or undefined".into());
    }
    Ok(if this.is_obj() { this } else { vm.wrap(this) })
}
/// runs `f` with the roots it pushes released afterwards, errors included
fn rooted(vm: &mut Vm, f: impl FnOnce(&mut Vm) -> Nv) -> Nv {
    let mark = vm.roots.len();
    let r = f(vm);
    vm.roots.truncate(mark);
    r
}
fn callback(vm: &mut Vm, b: usize, c: usize) -> Nv {
    let f = arg(vm, b, c, 0);
    if !vm.is_fn(f) {
        return Err(format!("TypeError: {} is not a function", vm.display(f)));
    }
    Ok(f)
}
/// the shared walk of the callback methods: `step(vm, index, element, callback result)` returns a
/// final value to stop early
fn each(
    vm: &mut Vm,
    o: Value,
    b: usize,
    c: usize,
    skip_holes: bool,
    backwards: bool,
    mut step: impl FnMut(&mut Vm, usize, Value, Value) -> R<Option<Value>>,
) -> R<Option<Value>> {
    let n = vm.len_raw(o)?;
    let f = callback(vm, b, c)?;
    let t = arg(vm, b, c, 1);
    for k in 0..n {
        step_cap(k)?;
        let i = if backwards { n - 1 - k } else { k };
        if skip_holes && !vm.has_idx(o, i) {
            continue;
        }
        let x = vm.get_idx(o, i)?;
        vm.roots.push(x);
        let r = vm.call_value(f, t, &[x, Value::num(i as f64), o]);
        let out = r.and_then(|r| step(vm, i, x, r));
        vm.roots.pop();
        if let Some(v) = out? {
            return Ok(Some(v));
        }
    }
    Ok(None)
}
fn n_for_each(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let o = array_this(vm, this)?;
    rooted(vm, |vm| {
        vm.roots.push(o);
        each(vm, o, b, c, true, false, |_, _, _, _| Ok(None))?;
        Ok(UNDEF)
    })
}
fn n_map(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let o = array_this(vm, this)?;
    rooted(vm, |vm| {
        vm.roots.push(o);
        let n = vm.len_of(o)?;
        callback(vm, b, c)?;
        let out = vm.array_of(vec![HOLE; n]);
        vm.roots.push(out);
        each(vm, o, b, c, true, false, |vm, i, _, r| {
            if let Kind::Array(a) = &mut vm.heap.obj_mut(out.handle()).kind {
                if i < a.len() {
                    a[i] = r;
                }
            }
            Ok(None)
        })?;
        Ok(out)
    })
}
fn n_filter(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let o = array_this(vm, this)?;
    rooted(vm, |vm| {
        let out = vm.array_of(vec![]);
        vm.roots.extend([o, out]);
        each(vm, o, b, c, true, false, |vm, _, x, r| {
            if vm.truthy(r) {
                if let Kind::Array(a) = &mut vm.heap.obj_mut(out.handle()).kind {
                    a.push(x);
                }
            }
            Ok(None)
        })?;
        Ok(out)
    })
}
fn n_some(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let o = array_this(vm, this)?;
    rooted(vm, |vm| {
        vm.roots.push(o);
        let r = each(vm, o, b, c, true, false, |vm, _, _, r| {
            Ok(vm.truthy(r).then_some(TRUE))
        })?;
        Ok(r.unwrap_or(FALSE))
    })
}
fn n_every(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let o = array_this(vm, this)?;
    rooted(vm, |vm| {
        vm.roots.push(o);
        let r = each(vm, o, b, c, true, false, |vm, _, _, r| {
            Ok((!vm.truthy(r)).then_some(FALSE))
        })?;
        Ok(r.unwrap_or(TRUE))
    })
}
fn find_impl(vm: &mut Vm, this: Value, b: usize, c: usize, backwards: bool, index: bool) -> Nv {
    let o = array_this(vm, this)?;
    rooted(vm, |vm| {
        vm.roots.push(o);
        let r = each(vm, o, b, c, false, backwards, |vm, i, x, r| {
            Ok(vm
                .truthy(r)
                .then_some(if index { Value::num(i as f64) } else { x }))
        })?;
        Ok(r.unwrap_or(if index { Value::int(-1) } else { UNDEF }))
    })
}
fn n_find(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    find_impl(vm, this, b, c, false, false)
}
fn n_find_index(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    find_impl(vm, this, b, c, false, true)
}
fn n_find_last(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    find_impl(vm, this, b, c, true, false)
}
fn n_find_last_index(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    find_impl(vm, this, b, c, true, true)
}
fn reduce_impl(vm: &mut Vm, this: Value, b: usize, c: usize, right: bool) -> Nv {
    let o = array_this(vm, this)?;
    rooted(vm, |vm| {
        vm.roots.push(o);
        let n = vm.len_raw(o)?;
        let f = callback(vm, b, c)?;
        let at = |k: usize| if right { n - 1 - k } else { k };
        let mut k = 0;
        let mut acc = if c >= 2 {
            vm.regs[b + 1]
        } else {
            loop {
                if k >= n {
                    return Err("TypeError: Reduce of empty array with no initial value".into());
                }
                step_cap(k)?;
                let i = at(k);
                k += 1;
                if vm.has_idx(o, i) {
                    break vm.get_idx(o, i)?;
                }
            }
        };
        let mark = vm.roots.len();
        while k < n {
            step_cap(k)?;
            let i = at(k);
            k += 1;
            if !vm.has_idx(o, i) {
                continue;
            }
            vm.roots.truncate(mark);
            vm.roots.push(acc);
            let x = vm.get_idx(o, i)?;
            vm.roots.push(x);
            acc = vm.call_value(f, UNDEF, &[acc, x, Value::num(i as f64), o])?;
        }
        Ok(acc)
    })
}
fn n_reduce(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    reduce_impl(vm, this, b, c, false)
}
fn n_reduce_right(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    reduce_impl(vm, this, b, c, true)
}
/// ToIntegerOrInfinity
fn integer(vm: &mut Vm, v: Value) -> R<f64> {
    let n = vm.to_num_r(v)?;
    Ok(if n.is_nan() { 0.0 } else { n.trunc() })
}
/// a relative index argument (slice/splice style): negative counts from the end, clamped to 0..=len
pub(super) fn rel(vm: &mut Vm, v: Value, len: usize, dflt: usize) -> R<usize> {
    if v.is_undef() {
        return Ok(dflt);
    }
    let n = integer(vm, v)?;
    Ok(if n < 0.0 {
        (len as f64 + n).max(0.0) as usize
    } else {
        n.min(len as f64) as usize
    })
}
fn index_search(vm: &mut Vm, this: Value, b: usize, c: usize, backwards: bool) -> Nv {
    let o = array_this(vm, this)?;
    rooted(vm, |vm| {
        vm.roots.push(o);
        let n = vm.len_raw(o)?;
        if n == 0 {
            return Ok(Value::int(-1));
        }
        let x = arg(vm, b, c, 0);
        let from = if c < 2 {
            if backwards {
                n as f64 - 1.0
            } else {
                0.0
            }
        } else {
            let v = vm.regs[b + 1];
            integer(vm, v)?
        };
        let from = if from < 0.0 { from + n as f64 } else { from };
        let order: Box<dyn Iterator<Item = usize>> = if backwards {
            if from < 0.0 {
                return Ok(Value::int(-1));
            }
            Box::new((0..=(from.min(n as f64 - 1.0) as usize)).rev())
        } else {
            Box::new((from.max(0.0).min(n as f64) as usize)..n)
        };
        for (k, i) in order.enumerate() {
            step_cap(k)?;
            if vm.has_idx(o, i) {
                let y = vm.get_idx(o, i)?;
                if vm.strict_eq(x, y) {
                    return Ok(Value::num(i as f64));
                }
            }
        }
        Ok(Value::int(-1))
    })
}
fn n_index_of_a(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    index_search(vm, this, b, c, false)
}
fn n_last_index_of_a(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    index_search(vm, this, b, c, true)
}
fn n_includes_a(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let o = array_this(vm, this)?;
    rooted(vm, |vm| {
        vm.roots.push(o);
        let n = vm.len_raw(o)?;
        if n == 0 {
            return Ok(FALSE);
        }
        let x = arg(vm, b, c, 0);
        let f = arg(vm, b, c, 1);
        let from = rel(vm, f, n, 0)?;
        for i in from..n {
            step_cap(i - from)?;
            let y = vm.get_idx(o, i)?;
            if same_value_zero(vm, x, y) {
                return Ok(TRUE);
            }
        }
        Ok(FALSE)
    })
}
fn join(vm: &mut Vm, o: Value, sep: JsString, locale: bool) -> Nv {
    // a cycle joins as the empty string, as browsers do
    if vm.joining.contains(&o.handle()) {
        return Ok(vm.new_string(""));
    }
    if vm.joining.len() > 100 {
        return Err("RangeError: Maximum call stack size exceeded".into());
    }
    let n = vm.len_of(o)?;
    vm.joining.push(o.handle());
    let r = (|vm: &mut Vm| {
        let mut out = JsString::new();
        for i in 0..n {
            if i > 0 {
                out.push_str(&sep);
            }
            let mut x = vm.get_idx(o, i)?;
            if !(x.is_undef() || x.is_null()) {
                if locale {
                    let a = vm.intern("toLocaleString");
                    let f = vm.get_prop_slow(x, a, None)?;
                    x = vm.call_value(f, x, &[])?;
                }
                out.push_str(&vm.to_str_r(x)?);
            }
            if out.len() > 1 << 28 {
                return Err("RangeError: Invalid string length".into());
            }
        }
        Ok(vm.new_string(out))
    })(vm);
    vm.joining.pop();
    r
}
fn n_join(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let o = array_this(vm, this)?;
    rooted(vm, |vm| {
        vm.roots.push(o);
        let s = arg(vm, b, c, 0);
        let sep = if s.is_undef() {
            ",".into()
        } else {
            vm.to_str_r(s)?
        };
        join(vm, o, sep, false)
    })
}
fn n_array_to_string(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> Nv {
    let o = array_this(vm, this)?;
    let a = vm.intern("join");
    let f = vm.get_prop_slow(o, a, None)?;
    if vm.is_fn(f) {
        return vm.call_value(f, o, &[]);
    }
    n_obj_to_string(vm, o, 0, 0)
}
fn n_array_to_locale(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> Nv {
    let o = array_this(vm, this)?;
    rooted(vm, |vm| {
        vm.roots.push(o);
        join(vm, o, ",".into(), true)
    })
}
fn n_push(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let o = array_this(vm, this)?;
    // the ordinary case: an extensible array and no property that could intercept the write
    if !vm.heap.obj(o.handle()).non_ext {
        let special_elems = vm.heap.obj(o.handle()).shape == DICT;
        let vals: Vec<Value> = (0..c).map(|i| vm.regs[b + i]).collect();
        if !special_elems {
            if let Kind::Array(a) = &mut vm.heap.obj_mut(o.handle()).kind {
                a.extend(vals);
                return Ok(Value::num(a.len() as f64));
            }
        }
    }
    let mut n = vm.len_of(o)?;
    for i in 0..c {
        let v = vm.regs[b + i];
        vm.set_idx(o, n, v)?;
        n += 1;
    }
    vm.set_len(o, n)?;
    Ok(Value::num(n as f64))
}
fn n_pop(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> Nv {
    let o = array_this(vm, this)?;
    let n = vm.len_of(o)?;
    if n == 0 {
        vm.set_len(o, 0)?;
        return Ok(UNDEF);
    }
    let v = vm.get_idx(o, n - 1)?;
    vm.roots.push(v);
    let r = vm.del_idx(o, n - 1).and_then(|_| vm.set_len(o, n - 1));
    vm.roots.pop();
    r?;
    Ok(v)
}
/// move the element (or hole) at `from` to `to`
fn move_idx(vm: &mut Vm, o: Value, from: usize, to: usize) -> R<()> {
    if vm.has_idx(o, from) {
        let v = vm.get_idx(o, from)?;
        vm.set_idx(o, to, v)
    } else {
        vm.del_idx(o, to)
    }
}
/// a plain array whose elements are all ordinary: methods may work on the vector directly
fn plain_array(vm: &Vm, o: Value) -> bool {
    let ob = vm.heap.obj(o.handle());
    matches!(&ob.kind, Kind::Array(a) if !a.contains(&HOLE)) && !ob.non_ext && ob.shape != DICT
}
fn n_shift(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> Nv {
    let o = array_this(vm, this)?;
    if plain_array(vm, o) {
        if let Kind::Array(a) = &mut vm.heap.obj_mut(o.handle()).kind {
            return Ok(if a.is_empty() { UNDEF } else { a.remove(0) });
        }
    }
    let n = vm.len_of(o)?;
    if n == 0 {
        vm.set_len(o, 0)?;
        return Ok(UNDEF);
    }
    rooted(vm, |vm| {
        let first = vm.get_idx(o, 0)?;
        vm.roots.extend([o, first]);
        for k in 1..n {
            move_idx(vm, o, k, k - 1)?;
        }
        vm.del_idx(o, n - 1)?;
        vm.set_len(o, n - 1)?;
        Ok(first)
    })
}
fn n_unshift(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let o = array_this(vm, this)?;
    let new: Vec<Value> = (0..c).map(|i| vm.regs[b + i]).collect();
    if plain_array(vm, o) {
        if let Kind::Array(a) = &mut vm.heap.obj_mut(o.handle()).kind {
            a.splice(0..0, new);
            return Ok(Value::num(a.len() as f64));
        }
    }
    let n = vm.len_of(o)?;
    rooted(vm, |vm| {
        vm.roots.push(o);
        if c > 0 {
            for k in (0..n).rev() {
                move_idx(vm, o, k, k + c)?;
            }
            for (i, v) in new.iter().enumerate() {
                vm.set_idx(o, i, *v)?;
            }
        }
        vm.set_len(o, n + c)?;
        Ok(Value::num((n + c) as f64))
    })
}
fn n_reverse(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> Nv {
    let o = array_this(vm, this)?;
    if plain_array(vm, o) {
        if let Kind::Array(a) = &mut vm.heap.obj_mut(o.handle()).kind {
            a.reverse();
            return Ok(o);
        }
    }
    let n = vm.len_of(o)?;
    rooted(vm, |vm| {
        vm.roots.push(o);
        for lo in 0..n / 2 {
            let hi = n - 1 - lo;
            let (hl, hh) = (vm.has_idx(o, lo), vm.has_idx(o, hi));
            let x = if hl { vm.get_idx(o, lo)? } else { UNDEF };
            vm.roots.push(x);
            let y = if hh { vm.get_idx(o, hi)? } else { UNDEF };
            vm.roots.push(y);
            if hh {
                vm.set_idx(o, lo, y)?;
            } else if hl {
                vm.del_idx(o, lo)?;
            }
            if hl {
                vm.set_idx(o, hi, x)?;
            } else if hh {
                vm.del_idx(o, hi)?;
            }
            vm.roots.pop();
            vm.roots.pop();
        }
        Ok(o)
    })
}
/// elements `from..to` of `o`, holes preserved
fn collect_range(vm: &mut Vm, o: Value, from: usize, to: usize, out: &mut Vec<Value>) -> R<()> {
    for i in from..to {
        let x = if vm.has_idx(o, i) {
            vm.get_idx(o, i)?
        } else {
            HOLE
        };
        if x.is_heap() {
            vm.roots.push(x);
        }
        out.push(x);
        if out.len() > MAX_LEN {
            return Err(range_len());
        }
    }
    Ok(())
}
fn n_slice(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let o = array_this(vm, this)?;
    rooted(vm, |vm| {
        vm.roots.push(o);
        let n = vm.len_of(o)?;
        let (s, e) = (arg(vm, b, c, 0), arg(vm, b, c, 1));
        let from = rel(vm, s, n, 0)?;
        let to = rel(vm, e, n, n)?;
        let mut out = vec![];
        collect_range(vm, o, from, to.max(from), &mut out)?;
        Ok(vm.array_of(out))
    })
}
fn n_splice(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let o = array_this(vm, this)?;
    rooted(vm, |vm| {
        vm.roots.push(o);
        let n = vm.len_of(o)?;
        let s = arg(vm, b, c, 0);
        let start = rel(vm, s, n, 0)?;
        let del = if c == 0 {
            0
        } else if c == 1 {
            n - start
        } else {
            let dv = vm.regs[b + 1];
            integer(vm, dv)?.max(0.0).min((n - start) as f64) as usize
        };
        let ins: Vec<Value> = (2..c).map(|i| vm.regs[b + i]).collect();
        let mut removed = vec![];
        collect_range(vm, o, start, start + del, &mut removed)?;
        let removed = vm.array_of(removed);
        vm.roots.push(removed);
        if plain_array(vm, o) {
            if let Kind::Array(a) = &mut vm.heap.obj_mut(o.handle()).kind {
                if start + del <= a.len() {
                    a.splice(start..start + del, ins);
                    return Ok(removed);
                }
            }
        }
        let m = ins.len();
        if m < del {
            for k in start..n - del {
                move_idx(vm, o, k + del, k + m)?;
            }
            for k in (n - del + m..n).rev() {
                vm.del_idx(o, k)?;
            }
        } else if m > del {
            for k in (start..n - del).rev() {
                move_idx(vm, o, k + del, k + m)?;
            }
        }
        for (i, v) in ins.iter().enumerate() {
            vm.set_idx(o, start + i, *v)?;
        }
        vm.set_len(o, n - del + m)?;
        Ok(removed)
    })
}
fn n_concat(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let o = array_this(vm, this)?;
    rooted(vm, |vm| {
        vm.roots.push(o);
        let mut out = vec![];
        let mut items = vec![o];
        items.extend((0..c).map(|i| vm.regs[b + i]));
        for v in items {
            let mut spread = is_array(vm, v);
            if v.is_obj() {
                let a = vm.wk.concat_spreadable;
                let flag = vm.get_prop_slow(v, a, None)?;
                if !flag.is_undef() {
                    spread = vm.truthy(flag);
                }
            }
            if spread {
                let n = vm.len_of(v)?;
                collect_range(vm, v, 0, n, &mut out)?;
            } else {
                out.push(v);
            }
        }
        Ok(vm.array_of(out))
    })
}
fn n_fill(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let o = array_this(vm, this)?;
    rooted(vm, |vm| {
        vm.roots.push(o);
        let n = vm.len_of(o)?;
        let v = arg(vm, b, c, 0);
        let (s, e) = (arg(vm, b, c, 1), arg(vm, b, c, 2));
        let from = rel(vm, s, n, 0)?;
        let to = rel(vm, e, n, n)?;
        for i in from..to {
            vm.set_idx(o, i, v)?;
        }
        Ok(o)
    })
}
fn n_copy_within(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let o = array_this(vm, this)?;
    rooted(vm, |vm| {
        vm.roots.push(o);
        let n = vm.len_of(o)?;
        let (t, s, e) = (arg(vm, b, c, 0), arg(vm, b, c, 1), arg(vm, b, c, 2));
        let to = rel(vm, t, n, 0)?;
        let from = rel(vm, s, n, 0)?;
        let end = rel(vm, e, n, n)?;
        let count = end.saturating_sub(from).min(n - to);
        if from < to && to < from + count {
            for k in (0..count).rev() {
                move_idx(vm, o, from + k, to + k)?;
            }
        } else {
            for k in 0..count {
                move_idx(vm, o, from + k, to + k)?;
            }
        }
        Ok(o)
    })
}
fn n_at(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let o = array_this(vm, this)?;
    let n = vm.len_of(o)?;
    let k = arg(vm, b, c, 0);
    let k = integer(vm, k)?;
    let k = if k < 0.0 { k + n as f64 } else { k };
    if k < 0.0 || k >= n as f64 {
        return Ok(UNDEF);
    }
    vm.get_idx(o, k as usize)
}
fn flatten_into(
    vm: &mut Vm,
    out: &mut Vec<Value>,
    src: Value,
    depth: f64,
    map: Option<(Value, Value)>,
    level: usize,
) -> R<()> {
    if level > 500 {
        return Err("RangeError: Maximum call stack size exceeded".into());
    }
    let n = vm.len_of(src)?;
    for i in 0..n {
        if !vm.has_idx(src, i) {
            continue;
        }
        let mut x = vm.get_idx(src, i)?;
        vm.roots.push(x);
        if let Some((f, t)) = map {
            x = vm.call_value(f, t, &[x, Value::num(i as f64), src])?;
            vm.roots.push(x);
        }
        if depth > 0.0 && is_array(vm, x) {
            flatten_into(vm, out, x, depth - 1.0, None, level + 1)?;
        } else {
            out.push(x);
            if out.len() > MAX_LEN {
                return Err(range_len());
            }
        }
    }
    Ok(())
}
fn n_flat(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let o = array_this(vm, this)?;
    rooted(vm, |vm| {
        vm.roots.push(o);
        let d = arg(vm, b, c, 0);
        let depth = if d.is_undef() { 1.0 } else { integer(vm, d)? };
        let mut out = vec![];
        flatten_into(vm, &mut out, o, depth, None, 0)?;
        Ok(vm.array_of(out))
    })
}
fn n_flat_map(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let o = array_this(vm, this)?;
    rooted(vm, |vm| {
        vm.roots.push(o);
        let f = callback(vm, b, c)?;
        let t = arg(vm, b, c, 1);
        let mut out = vec![];
        flatten_into(vm, &mut out, o, 1.0, Some((f, t)), 0)?;
        Ok(vm.array_of(out))
    })
}
/// stable merge sort under a fallible comparison
fn merge_sort(
    vm: &mut Vm,
    mut src: Vec<Value>,
    mut greater: impl FnMut(&mut Vm, Value, Value) -> R<bool>,
) -> R<Vec<Value>> {
    let n = src.len();
    let mut width = 1;
    while width < n {
        let mut dst = Vec::with_capacity(n);
        let mut i = 0;
        while i < n {
            let mid = (i + width).min(n);
            let hi = (i + 2 * width).min(n);
            let (mut l, mut r) = (i, mid);
            while l < mid && r < hi {
                if greater(vm, src[l], src[r])? {
                    dst.push(src[r]);
                    r += 1;
                } else {
                    dst.push(src[l]);
                    l += 1;
                }
            }
            dst.extend_from_slice(&src[l..mid]);
            dst.extend_from_slice(&src[r..hi]);
            i += 2 * width;
        }
        src = dst;
        width *= 2;
    }
    Ok(src)
}
fn n_sort(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let cmp = arg(vm, b, c, 0);
    if !cmp.is_undef() && !vm.is_fn(cmp) {
        return Err(
            "TypeError: The comparison function must be either a function or undefined".into(),
        );
    }
    let o = array_this(vm, this)?;
    rooted(vm, |vm| {
        vm.roots.push(o);
        let n = vm.len_of(o)?;
        let (mut defined, mut undefs) = (vec![], 0);
        for i in 0..n {
            if vm.has_idx(o, i) {
                let x = vm.get_idx(o, i)?;
                if x.is_undef() {
                    undefs += 1;
                } else {
                    vm.roots.push(x);
                    defined.push(x);
                }
            }
        }
        let sorted = if cmp.is_undef() {
            let mut keys = Vec::with_capacity(defined.len());
            for v in &defined {
                keys.push((vm.to_str_r(*v)?, *v));
            }
            keys.sort_by(|a, b| a.0.cmp_units(&b.0));
            keys.into_iter().map(|k| k.1).collect()
        } else {
            merge_sort(vm, defined, |vm, x, y| {
                let r = vm.call_value(cmp, UNDEF, &[x, y])?;
                Ok(vm.to_num_r(r)? > 0.0)
            })?
        };
        let m: usize = sorted.len();
        for (i, v) in sorted.into_iter().enumerate() {
            vm.set_idx(o, i, v)?;
        }
        for i in m..m + undefs {
            vm.set_idx(o, i, UNDEF)?;
        }
        for i in m + undefs..n {
            vm.del_idx(o, i)?;
        }
        Ok(o)
    })
}
fn n_array_from(vm: &mut Vm, _t: Value, b: usize, c: usize) -> Nv {
    let mut src = arg(vm, b, c, 0);
    let f = arg(vm, b, c, 1);
    let t = arg(vm, b, c, 2);
    if !f.is_undef() && !vm.is_fn(f) {
        return Err(
            "TypeError: Array.from: when provided, the second argument must be a function".into(),
        );
    }
    if src.is_undef() || src.is_null() {
        return Err("TypeError: Array.from requires an array-like object".into());
    }
    let iterable = {
        let a = vm.wk.iterator;
        let m = vm.get_prop_slow(src, a, None)?;
        !m.is_undef() && !m.is_null()
    };
    rooted(vm, |vm| {
        let mut out = vec![];
        let map = |vm: &mut Vm, x: Value, out: &mut Vec<Value>| -> R<()> {
            let x = if f.is_undef() {
                x
            } else {
                vm.call_value(f, t, &[x, Value::num(out.len() as f64)])?
            };
            vm.roots.push(x);
            out.push(x);
            Ok(())
        };
        if iterable {
            // `iterate` restores `roots` on return: collect into a rooted array, not the root list
            let list = vm.new_array(vec![]);
            vm.roots.push(list);
            vm.iterate(src, |vm, x| {
                let i = match &vm.heap.obj(list.handle()).kind {
                    Kind::Array(a) => a.len(),
                    _ => 0,
                };
                let x = if f.is_undef() {
                    x
                } else {
                    vm.call_value(f, t, &[x, Value::num(i as f64)])?
                };
                if let Kind::Array(a) = &mut vm.heap.obj_mut(list.handle()).kind {
                    a.push(x);
                }
                Ok(())
            })?;
            return Ok(list);
        }
        if !src.is_obj() {
            src = vm.wrap(src);
        }
        vm.roots.push(src);
        for i in 0..vm.len_of(src)? {
            let x = vm.get_idx(src, i)?;
            map(vm, x, &mut out)?;
        }
        Ok(vm.array_of(out))
    })
}
fn n_array_of(vm: &mut Vm, _t: Value, b: usize, c: usize) -> Nv {
    let v: Vec<Value> = (0..c).map(|i| vm.regs[b + i]).collect();
    Ok(vm.new_array(v))
}

// ----- Number / Boolean / String primitives -----
pub(super) fn n_number_ctor(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let n = if c == 0 {
        Value::int(0)
    } else {
        let v = vm.regs[b];
        Value::num(vm.to_num_r(v)?)
    };
    construct_box(vm, this, vm.number_proto, n)
}
pub(super) fn n_boolean_ctor(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let v = Value::bool(c > 0 && vm.truthy(vm.regs[b]));
    construct_box(vm, this, vm.boolean_proto, v)
}
pub(super) fn n_string_ctor(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let v = if c == 0 {
        vm.new_string("")
    } else {
        let v = vm.regs[b];
        // `String(sym)` is the one explicit conversion a symbol allows; `new String(sym)` still throws
        let s = if v.is_sym() && !boxing(vm, this, vm.string_proto) {
            vm.to_jsstr(v)
        } else {
            vm.to_str_r(v)?
        };
        vm.new_string(s)
    };
    construct_box(vm, this, vm.string_proto, v)
}
/// is this call a `new X(..)`: `this` is a fresh object inheriting from X.prototype
fn boxing(vm: &Vm, this: Value, proto: Value) -> bool {
    this.is_obj()
        && vm.heap.obj(this.handle()).proto == proto.handle()
        && vm.heap.obj(this.handle()).slots.is_empty()
}
/// `new X(v)` (a fresh object inheriting from X.prototype) boxes; a plain call returns the primitive
fn construct_box(vm: &mut Vm, this: Value, proto: Value, prim: Value) -> Nv {
    if boxing(vm, this, proto) {
        vm.box_into(this, prim);
        return Ok(this);
    }
    Ok(prim)
}
fn this_prim(vm: &mut Vm, this: Value, kind: fn(Value) -> bool, what: &str) -> Nv {
    let v = if this.is_obj() {
        vm.boxed(this).unwrap_or(this)
    } else {
        this
    };
    if kind(v) {
        return Ok(v);
    }
    // the prototypes are themselves a zero/false/empty wrapper
    if this == vm.number_proto && what == "Number" {
        return Ok(Value::int(0));
    }
    if this == vm.boolean_proto && what == "Boolean" {
        return Ok(FALSE);
    }
    if this == vm.string_proto && what == "String" {
        return Ok(vm.new_string(""));
    }
    Err(format!(
        "TypeError: {}.prototype method requires that 'this' be a {}",
        what, what
    ))
}
fn this_number(vm: &mut Vm, this: Value) -> R<f64> {
    Ok(this_prim(vm, this, |v| v.is_num(), "Number")?.as_f64())
}
fn n_num_value_of(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> Nv {
    this_prim(vm, this, |v| v.is_num(), "Number")
}
fn n_bool_value_of(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> Nv {
    this_prim(vm, this, |v| v == TRUE || v == FALSE, "Boolean")
}
fn n_bool_to_string(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> Nv {
    let v = n_bool_value_of(vm, this, 0, 0)?;
    ret_str(vm, if v == TRUE { "true" } else { "false" })
}
fn n_str_value_of(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> Nv {
    this_prim(vm, this, |v| v.is_str(), "String")
}
fn n_num_to_string(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let n = this_number(vm, this)?;
    let rv = arg(vm, b, c, 0);
    let radix = if rv.is_undef() {
        10.0
    } else {
        integer(vm, rv)?
    };
    if !(2.0..=36.0).contains(&radix) {
        return Err("RangeError: toString() radix must be between 2 and 36".into());
    }
    let radix = radix as u32;
    if radix == 10 || !n.is_finite() {
        let s = vm.to_string(Value::num(n));
        return ret_str(vm, s);
    }
    let neg = n < 0.0;
    let mut ip = n.abs().trunc();
    let mut fp = n.abs() - ip;
    let mut digs = vec![];
    if ip == 0.0 {
        digs.push('0');
    }
    while ip > 0.0 {
        let d = (ip % radix as f64) as u32;
        digs.push(std::char::from_digit(d, radix).unwrap_or('0'));
        ip = (ip / radix as f64).trunc();
    }
    digs.reverse();
    let mut s: String = digs.into_iter().collect();
    if fp > 0.0 {
        s.push('.');
        let mut n = 0;
        while fp > 0.0 && n < 52 {
            fp *= radix as f64;
            let d = fp.trunc() as u32;
            s.push(std::char::from_digit(d, radix).unwrap_or('0'));
            fp -= d as f64;
            n += 1;
        }
    }
    if neg {
        s.insert(0, '-');
    }
    ret_str(vm, s)
}
fn n_num_locale(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> Nv {
    let n = this_number(vm, this)?;
    let s = vm.to_string(Value::num(n));
    ret_str(vm, s)
}
fn n_to_fixed(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let n = this_number(vm, this)?;
    let dv = arg(vm, b, c, 0);
    let d = integer(vm, dv)?;
    if !(0.0..=100.0).contains(&d) {
        return Err("RangeError: toFixed() digits argument must be between 0 and 100".into());
    }
    if !n.is_finite() || n.abs() >= 1e21 {
        let s = vm.to_string(Value::num(n));
        return ret_str(vm, s);
    }
    let n = if n == 0.0 { 0.0 } else { n };
    ret_str(vm, format!("{:.*}", d as usize, n))
}
/// (mantissa digits, decimal exponent) of |n| rounded to `p` significant digits
fn sci(n: f64, p: usize) -> (String, i32) {
    let s = format!("{:.*e}", p - 1, n.abs());
    let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
    (m.replace('.', ""), e.parse().unwrap_or(0))
}
fn exp_form(neg: bool, m: &str, e: i32) -> String {
    let (head, tail) = m.split_at(1);
    format!(
        "{}{}{}{}e{}{}",
        if neg { "-" } else { "" },
        head,
        if tail.is_empty() { "" } else { "." },
        tail,
        if e < 0 { '-' } else { '+' },
        e.abs()
    )
}
fn n_to_exponential(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let n = this_number(vm, this)?;
    let dv = arg(vm, b, c, 0);
    let d = integer(vm, dv)?;
    if !n.is_finite() {
        let s = vm.to_string(Value::num(n));
        return ret_str(vm, s);
    }
    if !(0.0..=100.0).contains(&d) {
        return Err("RangeError: toExponential() argument must be between 0 and 100".into());
    }
    let (m, e) = if dv.is_undef() {
        let s = format!("{:e}", n.abs());
        let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
        (m.replace('.', ""), e.parse().unwrap_or(0))
    } else {
        sci(n, d as usize + 1)
    };
    ret_str(vm, exp_form(n < 0.0, &m, e))
}
fn n_to_precision(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let n = this_number(vm, this)?;
    let pv = arg(vm, b, c, 0);
    if pv.is_undef() {
        let s = vm.to_string(Value::num(n));
        return ret_str(vm, s);
    }
    let p = integer(vm, pv)?;
    if !n.is_finite() {
        let s = vm.to_string(Value::num(n));
        return ret_str(vm, s);
    }
    if !(1.0..=100.0).contains(&p) {
        return Err("RangeError: toPrecision() argument must be between 1 and 100".into());
    }
    let p = p as usize;
    let (m, e) = sci(n, p);
    let e = if n == 0.0 { 0 } else { e };
    let neg = n < 0.0;
    let s = if e < -6 || e >= p as i32 {
        exp_form(neg, &m, e)
    } else {
        let body = if e >= 0 {
            let at = e as usize + 1;
            if at == p {
                m
            } else {
                format!("{}.{}", &m[..at], &m[at..])
            }
        } else {
            format!("0.{}{}", "0".repeat((-e - 1) as usize), m)
        };
        format!("{}{}", if neg { "-" } else { "" }, body)
    };
    ret_str(vm, s)
}
fn n_is_safe_integer(vm: &mut Vm, _t: Value, b: usize, c: usize) -> Nv {
    let v = arg(vm, b, c, 0);
    Ok(Value::bool(
        v.is_num() && v.as_f64().fract() == 0.0 && v.as_f64().abs() <= 9007199254740991.0,
    ))
}
fn n_str_at(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let s = this_str(vm, this)?;
    let k = arg(vm, b, c, 0);
    let k = integer(vm, k)?;
    let k = if k < 0.0 { k + s.len() as f64 } else { k };
    if k < 0.0 || k >= s.len() as f64 {
        return Ok(UNDEF);
    }
    ret_str(vm, s.slice(k as usize, k as usize + 1))
}
fn trim_side(vm: &mut Vm, this: Value, start: bool) -> Nv {
    let s = this_str(vm, this)?;
    let u = s.units();
    let space = |x: &u16| crate::jsstr::is_space(*x);
    let (a, b) = if start {
        (u.iter().position(|x| !space(x)).unwrap_or(u.len()), u.len())
    } else {
        (0, u.iter().rposition(|x| !space(x)).map_or(0, |i| i + 1))
    };
    ret_str(vm, s.slice(a, b))
}
fn n_trim_start(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> Nv {
    trim_side(vm, this, true)
}
fn n_trim_end(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> Nv {
    trim_side(vm, this, false)
}
/// code-unit order (no locale data)
fn n_locale_compare(vm: &mut Vm, this: Value, b: usize, c: usize) -> Nv {
    let s = this_str(vm, this)?;
    let t = arg(vm, b, c, 0);
    let t = vm.to_str_r(t)?;
    Ok(Value::int(s.cmp_units(&t) as i32))
}

// ----- Math -----
macro_rules! math1 {
    ($($n:ident => $f:expr),* $(,)?) => {$(
        fn $n(vm: &mut Vm, _t: Value, b: usize, c: usize) -> Nv {
            let v = arg(vm, b, c, 0);
            let x = vm.to_num_r(v)?;
            let f: fn(f64) -> f64 = $f;
            Ok(Value::num(f(x)))
        }
    )*};
}
math1!(n_log2 => f64::log2, n_log10 => f64::log10, n_log1p => f64::ln_1p, n_expm1 => f64::exp_m1,
    n_cbrt => f64::cbrt, n_tan => f64::tan, n_asin => f64::asin, n_acos => f64::acos, n_atan => f64::atan,
    n_sinh => f64::sinh, n_cosh => f64::cosh, n_tanh => f64::tanh, n_asinh => f64::asinh,
    n_acosh => f64::acosh, n_atanh => |x| if x == 0.0 { x } else { x.atanh() },
    n_fround => |x| x as f32 as f64);
fn n_clz32(vm: &mut Vm, _t: Value, b: usize, c: usize) -> Nv {
    let v = arg(vm, b, c, 0);
    Ok(Value::int((vm.to_i32_r(v)? as u32).leading_zeros() as i32))
}
fn n_imul(vm: &mut Vm, _t: Value, b: usize, c: usize) -> Nv {
    let (x, y) = (arg(vm, b, c, 0), arg(vm, b, c, 1));
    let (x, y) = (vm.to_i32_r(x)?, vm.to_i32_r(y)?);
    Ok(Value::int(x.wrapping_mul(y)))
}
fn n_hypot(vm: &mut Vm, _t: Value, b: usize, c: usize) -> Nv {
    let mut acc = 0.0f64;
    let mut inf = false;
    for i in 0..c {
        let v = vm.regs[b + i];
        let x = vm.to_num_r(v)?;
        inf |= x.is_infinite();
        acc = acc.hypot(x);
    }
    Ok(Value::num(if inf { f64::INFINITY } else { acc }))
}

// ----- JSON -----
struct Ser {
    ind: Vec<u16>,
    replacer: Value,
    keys: Option<Vec<JsString>>,
    stack: Vec<u32>,
}
/// SerializeJSONProperty; false = the value has no JSON form
fn ser(
    vm: &mut Vm,
    s: &mut Ser,
    holder: Value,
    key: Value,
    v: Value,
    cur: &[u16],
    out: &mut Vec<u16>,
) -> R<bool> {
    let mark = vm.roots.len();
    let r = ser_inner(vm, s, holder, key, v, cur, out);
    vm.roots.truncate(mark);
    r
}
fn ser_inner(
    vm: &mut Vm,
    s: &mut Ser,
    holder: Value,
    key: Value,
    mut v: Value,
    cur: &[u16],
    out: &mut Vec<u16>,
) -> R<bool> {
    vm.roots.extend([holder, key, v]);
    if v.is_obj() {
        let a = vm.intern("toJSON");
        let tj = vm.get_prop_slow(v, a, None)?;
        if vm.is_fn(tj) {
            v = vm.call_value(tj, v, &[key])?;
            vm.roots.push(v);
        }
    }
    if s.replacer != UNDEF {
        v = vm.call_value(s.replacer, holder, &[key, v])?;
        vm.roots.push(v);
    }
    if let Some(p) = vm.boxed(v) {
        v = if p.is_num() {
            Value::num(vm.to_num_r(v)?)
        } else if p.is_str() {
            let t = vm.to_str_r(v)?;
            vm.new_string(t)
        } else {
            p
        };
    }
    if v.is_null() {
        put(out, "null");
    } else if v == TRUE {
        put(out, "true");
    } else if v == FALSE {
        put(out, "false");
    } else if v.is_num() {
        if v.as_f64().is_finite() {
            put(out, &vm.to_string(v));
        } else {
            put(out, "null");
        }
    } else if v.is_str() {
        let t = vm.to_jsstr(v);
        quote(&t, out);
    } else if !v.is_obj() || vm.is_fn(v) {
        return Ok(false);
    } else {
        let h = v.handle();
        if s.stack.contains(&h) {
            return Err("TypeError: Converting circular structure to JSON".into());
        }
        if s.stack.len() > 200 {
            return Err("RangeError: Maximum call stack size exceeded".into());
        }
        s.stack.push(h);
        let inner = [cur, &s.ind[..]].concat();
        let arr = is_array(vm, v);
        put(out, if arr { "[" } else { "{" });
        let mut first = true;
        let keys: Vec<JsString> = if arr {
            (0..vm.len_of(v)?).map(|i| i.to_string().into()).collect()
        } else if let Some(k) = &s.keys {
            k.clone()
        } else {
            vm.key_names_r(v, false)?
        };
        for k in keys {
            let a = vm.intern_js(&k);
            let x = vm.get_prop_slow(v, a, None)?;
            let mark = out.len();
            if !first {
                put(out, ",");
            }
            if !s.ind.is_empty() {
                put(out, "\n");
                out.extend_from_slice(&inner);
            }
            if !arr {
                quote(&k, out);
                put(out, ":");
                if !s.ind.is_empty() {
                    put(out, " ");
                }
            }
            let kv = vm.new_string(k);
            if ser(vm, s, v, kv, x, &inner, out)? {
                first = false;
            } else if arr {
                put(out, "null");
                first = false;
            } else {
                out.truncate(mark);
            }
            if out.len() > 1 << 26 {
                return Err("RangeError: Invalid string length".into());
            }
        }
        if !first && !s.ind.is_empty() {
            put(out, "\n");
            out.extend_from_slice(cur);
        }
        put(out, if arr { "]" } else { "}" });
        s.stack.pop();
    }
    Ok(true)
}
fn n_json_stringify(vm: &mut Vm, _t: Value, b: usize, c: usize) -> Nv {
    let v = arg(vm, b, c, 0);
    let rep = arg(vm, b, c, 1);
    let mut sp = arg(vm, b, c, 2);
    rooted(vm, |vm| {
        let mut s = Ser {
            ind: vec![],
            replacer: UNDEF,
            keys: None,
            stack: vec![],
        };
        if vm.is_fn(rep) {
            s.replacer = rep;
        } else if is_array(vm, rep) {
            let mut keys: Vec<JsString> = vec![];
            for i in 0..vm.len_of(rep)? {
                let x = vm.get_idx(rep, i)?;
                let wrapped = vm.boxed(x).map_or(false, |p| p.is_str() || p.is_num());
                if x.is_str() || x.is_num() || wrapped {
                    let k = vm.to_str_r(x)?;
                    if !keys.contains(&k) {
                        keys.push(k);
                    }
                }
            }
            s.keys = Some(keys);
        }
        if let Some(p) = vm.boxed(sp) {
            sp = if p.is_num() {
                Value::num(vm.to_num_r(sp)?)
            } else if p.is_str() {
                let t = vm.to_str_r(sp)?;
                vm.new_string(t)
            } else {
                sp
            };
        }
        s.ind = if sp.is_num() {
            vec![u16::from(b' '); sp.as_f64().clamp(0.0, 10.0) as usize]
        } else if sp.is_str() {
            vm.to_jsstr(sp).units().into_iter().take(10).collect()
        } else {
            vec![]
        };
        let root = vm.new_object();
        let empty = vm.new_string("");
        let a = vm.intern("");
        vm.set_prop(root, a, v);
        let mut out = vec![];
        Ok(if ser(vm, &mut s, root, empty, v, &[], &mut out)? {
            vm.new_string(JsString::from_units(&out))
        } else {
            UNDEF
        })
    })
}
fn internalize(vm: &mut Vm, holder: Value, key: Value, reviver: Value, depth: usize) -> Nv {
    if depth > 500 {
        return Err("RangeError: Maximum call stack size exceeded".into());
    }
    let atom = vm.key_atom(key);
    let v = vm.get_prop_slow(holder, atom, None)?;
    vm.roots.extend([v, key]);
    if v.is_obj() {
        let keys: Vec<JsString> = if is_array(vm, v) {
            (0..vm.len_of(v)?).map(|i| i.to_string().into()).collect()
        } else {
            vm.key_names_r(v, false)?
        };
        for k in keys {
            let kv = vm.new_string(k.clone());
            let x = internalize(vm, v, kv, reviver, depth + 1)?;
            let a = vm.intern_js(&k);
            if x.is_undef() {
                vm.delete_own(v.handle(), a);
            } else if has_own_key(vm, v, a).map_or(false, |f| f & (F_NOCFG | F_RO) != 0) {
                // CreateDataProperty on a fixed property fails silently
            } else {
                vm.roots.push(x);
                vm.set_prop_slow(v, a, x, None)?;
            }
        }
    }
    vm.call_value(reviver, holder, &[key, v])
}
fn n_json_parse(vm: &mut Vm, _t: Value, b: usize, c: usize) -> Nv {
    let text = arg(vm, b, c, 0);
    let rev = arg(vm, b, c, 1);
    rooted(vm, |vm| {
        let s = vm.to_str_r(text)?.units();
        let mut p = P { s: &s, i: 0 };
        let v = pval(vm, &mut p, 0)?;
        ws(&mut p);
        if p.i < p.s.len() {
            return Err(perr(&p));
        }
        if !vm.is_fn(rev) {
            return Ok(v);
        }
        let root = vm.new_object();
        let empty = vm.new_string("");
        let a = vm.intern("");
        vm.set_prop(root, a, v);
        vm.roots.push(root);
        internalize(vm, root, empty, rev, 0)
    })
}

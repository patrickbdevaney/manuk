//! Builtin library natives (FL.D1.1.a.e): Function.prototype, Object.prototype/statics, Array, String,
//! Number, Math, JSON, globals. Higher-order and collection builtins live in prelude.js (JS on top of
//! these). Natives read their callee from `regs[b-2]` (calls place callee, this, args contiguously).
use super::*;

/// relative index argument (slice/splice style): negative counts from the end, clamped to 0..=len
fn rel(vm: &mut Vm, v: Value, len: usize, dflt: usize) -> usize {
    if v.is_undef() {
        return dflt;
    }
    let n = vm.to_num(v);
    let n = if n.is_nan() { 0.0 } else { n.trunc() };
    if n < 0.0 {
        (len as f64 + n).max(0.0) as usize
    } else {
        n.min(len as f64) as usize
    }
}
fn items(vm: &Vm, this: Value) -> R<Vec<Value>> {
    if this.is_obj() {
        if let Kind::Array(a) = &vm.heap.obj(this.handle()).kind {
            return Ok(a.clone());
        }
    }
    Err("TypeError: Array method called on a non-array".into())
}
fn set_items(vm: &mut Vm, this: Value, v: Vec<Value>) {
    if let Kind::Array(a) = &mut vm.heap.obj_mut(this.handle()).kind {
        *a = v;
    }
}
fn this_str(vm: &mut Vm, this: Value) -> R<JsString> {
    if this.is_undef() || this.is_null() {
        return Err("TypeError: String method called on null or undefined".into());
    }
    Ok(vm.to_jsstr(this))
}
fn s_arg(vm: &mut Vm, b: usize, c: usize, i: usize) -> JsString {
    let v = arg(vm, b, c, i);
    vm.to_jsstr(v)
}
fn ret_str(vm: &mut Vm, s: impl Into<JsString>) -> R<Value> {
    Ok(vm.new_string(s))
}
fn same_value_zero(vm: &mut Vm, a: Value, b: Value) -> bool {
    if a.is_num() && b.is_num() {
        let (x, y) = (a.as_f64(), b.as_f64());
        return x == y || (x.is_nan() && y.is_nan());
    }
    vm.strict_eq(a, b)
}

impl Vm {
    pub(super) fn method(&mut self, o: Value, name: &str, f: Native) {
        let nf = self.native(f);
        self.methods.insert(self.natives.len() as u32 - 1);
        let a = self.intern(name);
        self.define_own(o.handle(), a, nf, F_NOENUM);
    }
    pub(super) fn hide(&mut self, o: Value, name: &str, v: Value) {
        let a = self.intern(name);
        self.define_own(o.handle(), a, v, F_NOENUM);
    }
    pub(super) fn init_builtins(&mut self) {
        let (ap, sp, op, g) = (
            self.array_proto,
            self.string_proto,
            self.object_proto,
            self.global,
        );
        let fp = self.new_object();
        self.heap.obj_mut(fp.handle()).proto = op.handle();
        self.function_proto = fp;
        let np = self.new_object();
        self.number_proto = np;
        let bp = self.new_object();
        self.boolean_proto = bp;
        self.roots.extend([fp, np, bp]);
        // existing natives become non-enumerable
        for o in [ap, sp] {
            for k in self.own_keys(o.handle(), true) {
                let a = self.intern_js(&k);
                if let Some(v) = self.lookup(o.handle(), a) {
                    self.define_own(o.handle(), a, v, F_NOENUM);
                }
            }
        }
        let globalthis = self.intern("globalThis");
        self.define_own(g.handle(), globalthis, g, F_NOENUM);
        for (n, f) in [
            ("call", n_fn_call as Native),
            ("apply", n_fn_apply),
            ("bind", n_fn_bind),
            ("toString", n_fn_to_string),
        ] {
            self.method(fp, n, f);
        }
        for (n, f) in [
            ("hasOwnProperty", n_has_own as Native),
            ("toString", n_obj_to_string),
            ("valueOf", n_value_of),
            ("isPrototypeOf", n_is_prototype_of),
            ("propertyIsEnumerable", n_prop_is_enum),
        ] {
            self.method(op, n, f);
        }
        let objf = self.get_global("Object").unwrap();
        for (n, f) in [
            ("assign", n_assign as Native),
            ("values", n_values),
            ("entries", n_entries),
            ("is", n_is),
            ("freeze", n_freeze),
            ("isFrozen", n_is_frozen),
            ("preventExtensions", n_identity),
            ("seal", n_identity),
        ] {
            self.method(objf, n, f);
        }
        // constructors that are also conversion functions
        for (name, f, proto) in [
            ("Array", n_array_ctor as Native, ap),
            ("String", n_string_ctor, sp),
            ("Number", n_number_ctor, np),
            ("Boolean", n_boolean_ctor, bp),
        ] {
            let c = self.native(f);
            let pa = self.a_prototype;
            self.set_prop(c, pa, proto);
            self.hide(proto, "constructor", c);
            self.set_global(name, c);
        }
        let fc = self.native(n_function_ctor);
        let pa = self.a_prototype;
        self.set_prop(fc, pa, fp);
        self.hide(fp, "constructor", fc);
        self.set_global("Function", fc);
        self.hide(op, "constructor", objf);
        let arrf = self.get_global("Array").unwrap();
        self.method(arrf, "isArray", n_is_array);
        let strf = self.get_global("String").unwrap();
        self.method(strf, "fromCharCode", n_from_char_code);
        self.method(strf, "fromCodePoint", n_from_code_point);
        let numf = self.get_global("Number").unwrap();
        for (n, f) in [
            ("isInteger", n_is_integer as Native),
            ("isFinite", n_number_is_finite),
            ("isNaN", n_number_is_nan),
        ] {
            self.method(numf, n, f);
        }
        for (n, v) in [
            ("MAX_SAFE_INTEGER", 9007199254740991.0),
            ("MIN_SAFE_INTEGER", -9007199254740991.0),
            ("EPSILON", f64::EPSILON),
            ("MAX_VALUE", f64::MAX),
            ("POSITIVE_INFINITY", f64::INFINITY),
            ("NEGATIVE_INFINITY", f64::NEG_INFINITY),
        ] {
            self.hide(numf, n, Value::num(v));
        }
        self.hide(numf, "NaN", Value::dbl(f64::NAN));
        for (n, f) in [
            ("toString", n_num_to_string as Native),
            ("toFixed", n_to_fixed),
            ("valueOf", n_value_of),
        ] {
            self.method(np, n, f);
        }
        for (n, f) in [
            ("toString", n_bool_to_string as Native),
            ("valueOf", n_value_of),
        ] {
            self.method(bp, n, f);
        }
        for (n, f) in [
            ("parseInt", n_parse_int as Native),
            ("parseFloat", n_parse_float),
            ("isNaN", n_is_nan),
            ("isFinite", n_is_finite),
        ] {
            let nf = self.native(f);
            self.hide(g, n, nf);
        }
        for (n, f) in [
            ("concat", n_concat as Native),
            ("slice", n_slice),
            ("splice", n_splice),
            ("indexOf", n_arr_index_of),
            ("lastIndexOf", n_arr_last_index_of),
            ("includes", n_arr_includes),
            ("reverse", n_reverse),
            ("shift", n_shift),
            ("unshift", n_unshift),
            ("sort", n_sort),
            ("reduce", n_reduce),
            ("reduceRight", n_reduce_right),
            ("toString", n_join_default),
        ] {
            self.method(ap, n, f);
        }
        for (n, f) in [
            ("slice", n_str_slice as Native),
            ("codePointAt", n_code_point_at),
            ("substring", n_substring),
            ("substr", n_substr),
            ("toUpperCase", n_upper),
            ("toLowerCase", n_lower),
            ("trim", n_trim),
            ("lastIndexOf", n_str_last_index_of),
            ("startsWith", n_starts_with),
            ("endsWith", n_ends_with),
            ("includes", n_str_includes),
            ("replace", n_replace),
            ("concat", n_str_concat),
            ("repeat", n_repeat),
            ("padStart", n_pad_start),
            ("padEnd", n_pad_end),
            ("toString", n_value_of),
            ("valueOf", n_value_of),
        ] {
            self.method(sp, n, f);
        }
        let math = self.get_global("Math").unwrap();
        for (n, f) in [
            ("ceil", n_ceil as Native),
            ("round", n_round),
            ("trunc", n_trunc),
            ("sign", n_sign),
            ("pow", n_pow),
            ("log", n_log),
            ("exp", n_exp),
            ("sin", n_sin),
            ("cos", n_cos),
            ("atan2", n_atan2),
            ("random", n_random),
        ] {
            self.method(math, n, f);
        }
        for (n, v) in [("PI", std::f64::consts::PI), ("E", std::f64::consts::E)] {
            self.hide(math, n, Value::dbl(v));
        }
        let json = self.new_object();
        self.method(json, "stringify", n_json_stringify);
        self.method(json, "parse", n_json_parse);
        self.set_global("JSON", json);
        for (n, f) in [
            ("%reCheck", n_re_check as Native),
            ("%reExec", n_re_exec),
            ("%reAll", n_re_all),
            ("%reSplit", n_re_split),
            ("%reExpand", n_re_expand),
        ] {
            let nf = self.native(f);
            self.hide(g, n, nf);
        }
        // prelude.js: Symbol, Map/Set/WeakMap/WeakSet, Reflect, array iteration helpers
        let src = include_str!("prelude.js");
        if let Err(e) = self.eval(src) {
            panic!("ownjs prelude failed: {}", e);
        }
    }
}

// ----- Function.prototype -----
fn n_fn_call(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let t = arg(vm, b, c, 0);
    let rest: Vec<Value> = (1..c).map(|i| vm.regs[b + i]).collect();
    vm.call_value(this, t, &rest)
}
fn n_fn_apply(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let t = arg(vm, b, c, 0);
    let a = arg(vm, b, c, 1);
    let list = if a.is_undef() || a.is_null() {
        vec![]
    } else {
        items(vm, a)
            .map_err(|_| "TypeError: CreateListFromArrayLike called on non-object".to_string())?
    };
    vm.call_value(this, t, &list)
}
fn n_fn_bind(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    if !this.is_obj()
        || !matches!(
            vm.heap.obj(this.handle()).kind,
            Kind::Func(_) | Kind::Closure(..) | Kind::Native(_)
        )
    {
        return Err("TypeError: Bind must be called on a function".into());
    }
    let t = arg(vm, b, c, 0);
    let pre: Vec<Value> = (1..c).map(|i| vm.regs[b + i]).collect();
    let pre = vm.new_array(pre);
    let bf = vm.native(n_bound_call);
    vm.hide(bf, "__bt", this);
    vm.hide(bf, "__bthis", t);
    vm.hide(bf, "__bargs", pre);
    Ok(bf)
}
fn n_bound_call(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let me = vm.regs[b - 2];
    let get = |vm: &mut Vm, n: &str| {
        let a = vm.intern(n);
        vm.lookup(me.handle(), a).unwrap_or(UNDEF)
    };
    let (t, bt, pre) = (get(vm, "__bt"), get(vm, "__bthis"), get(vm, "__bargs"));
    let mut args = items(vm, pre)?;
    args.extend((0..c).map(|i| vm.regs[b + i]));
    // `new bound()` passes a fresh object as this; keep it so constructors still work
    let use_this = if this.is_obj() && vm.heap.obj(this.handle()).proto != vm.object_proto.handle()
    {
        this
    } else {
        bt
    };
    vm.call_value(t, use_this, &args)
}
fn n_fn_to_string(vm: &mut Vm, _t: Value, _b: usize, _c: usize) -> R<Value> {
    ret_str(vm, "function () { [native code] }")
}
fn n_function_ctor(_vm: &mut Vm, _t: Value, _b: usize, _c: usize) -> R<Value> {
    Err("EvalError: Function constructor is not supported".into())
}

// ----- Object -----
fn n_has_own(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let k = arg(vm, b, c, 0);
    if this.is_str() {
        let s = vm.to_jsstr(k);
        return Ok(Value::bool(
            s == JsString::from("length")
                || canon_index(&s).map_or(false, |i| (i as usize) < vm.heap.str_len(this.handle())),
        ));
    }
    if !this.is_obj() {
        return Ok(FALSE);
    }
    if let Kind::Array(a) = &vm.heap.obj(this.handle()).kind {
        let n = a.len();
        if k.is_int() {
            return Ok(Value::bool(k.as_int() >= 0 && (k.as_int() as usize) < n));
        }
        let s = vm.to_jsstr(k);
        if s == JsString::from("length") {
            return Ok(TRUE);
        }
        if let Some(i) = canon_index(&s) {
            return Ok(Value::bool((i as usize) < n));
        }
    }
    let atom = vm.key_atom(k);
    Ok(Value::bool(
        vm.own_flags_exist(this.handle(), atom) || vm.lookup(this.handle(), atom).is_some(),
    ))
}
fn n_obj_to_string(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> R<Value> {
    let s = if this.is_undef() {
        "[object Undefined]"
    } else if this.is_null() {
        "[object Null]"
    } else if this.is_obj() {
        match vm.heap.obj(this.handle()).kind {
            Kind::Array(_) => "[object Array]",
            Kind::Func(_) | Kind::Closure(..) | Kind::Native(_) => "[object Function]",
            _ if vm.is_error(this) => "[object Error]",
            _ => "[object Object]",
        }
    } else if this.is_str() {
        "[object String]"
    } else if this.is_num() {
        "[object Number]"
    } else {
        "[object Boolean]"
    };
    ret_str(vm, s)
}
fn n_value_of(_vm: &mut Vm, this: Value, _b: usize, _c: usize) -> R<Value> {
    Ok(this)
}
fn n_identity(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    Ok(arg(vm, b, c, 0))
}
fn n_is_prototype_of(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let o = arg(vm, b, c, 0);
    if !o.is_obj() || !this.is_obj() {
        return Ok(FALSE);
    }
    let mut cur = vm.proto_of(o.handle());
    while cur != NIL {
        if cur == this.handle() {
            return Ok(TRUE);
        }
        cur = vm.proto_of(cur);
    }
    Ok(FALSE)
}
fn n_prop_is_enum(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let k = arg(vm, b, c, 0);
    let s = vm.to_jsstr(k);
    Ok(Value::bool(
        this.is_obj() && vm.own_keys(this.handle(), false).contains(&s),
    ))
}
fn n_assign(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let target = arg(vm, b, c, 0);
    if !target.is_obj() {
        return Err("TypeError: Cannot convert undefined or null to object".into());
    }
    for i in 1..c {
        let src = vm.regs[b + i];
        if src.is_obj() {
            for k in vm.own_keys(src.handle(), false) {
                let a = vm.intern_js(&k);
                let v = vm.get_prop_slow(src, a, None)?;
                vm.set_prop_slow(target, a, v, None)?;
            }
        }
    }
    Ok(target)
}
fn n_values(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let o = arg(vm, b, c, 0);
    let mut out = vec![];
    if o.is_obj() {
        for k in vm.key_names(o, false) {
            let a = vm.intern_js(&k);
            out.push(vm.get_prop_slow(o, a, None)?);
        }
    }
    Ok(vm.new_array(out))
}
fn n_entries(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let o = arg(vm, b, c, 0);
    let mut out = vec![];
    if o.is_obj() {
        for k in vm.key_names(o, false) {
            let a = vm.intern_js(&k);
            let v = vm.get_prop_slow(o, a, None)?;
            let kv = vm.new_string(k);
            out.push(vm.new_array(vec![kv, v]));
        }
    }
    Ok(vm.new_array(out))
}
fn n_is(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let (x, y) = (arg(vm, b, c, 0), arg(vm, b, c, 1));
    if x.is_num() && y.is_num() {
        let (p, q) = (x.as_f64(), y.as_f64());
        return Ok(Value::bool(
            (p.is_nan() && q.is_nan()) || (p == q && p.is_sign_negative() == q.is_sign_negative()),
        ));
    }
    Ok(Value::bool(vm.strict_eq(x, y)))
}
fn n_freeze(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let o = arg(vm, b, c, 0);
    if o.is_obj() && !matches!(vm.heap.obj(o.handle()).kind, Kind::Array(_)) {
        for k in vm.own_keys(o.handle(), true) {
            let a = vm.intern_js(&k);
            let f = vm.flag(o.handle(), a);
            if f & F_ACC == 0 {
                if let Some(v) = vm.lookup(o.handle(), a) {
                    vm.define_own(o.handle(), a, v, f | F_RO | F_NOCFG);
                }
            }
        }
    }
    Ok(o)
}
fn n_is_frozen(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let o = arg(vm, b, c, 0);
    if !o.is_obj() {
        return Ok(TRUE);
    }
    for k in vm.own_keys(o.handle(), true) {
        let a = vm.intern_js(&k);
        let f = vm.flag(o.handle(), a);
        if f & F_ACC == 0 && f & F_RO == 0 {
            return Ok(FALSE);
        }
    }
    Ok(TRUE)
}

// ----- constructors / conversions -----
fn n_array_ctor(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    if c == 1 && vm.regs[b].is_num() {
        let n = vm.regs[b].as_f64();
        if n < 0.0 || n.fract() != 0.0 || n > 4294967295.0 {
            return Err("RangeError: Invalid array length".into());
        }
        return Ok(vm.new_array(vec![UNDEF; n as usize]));
    }
    let v: Vec<Value> = (0..c).map(|i| vm.regs[b + i]).collect();
    Ok(vm.new_array(v))
}
fn n_string_ctor(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    if c == 0 {
        return ret_str(vm, "");
    }
    let v = vm.regs[b];
    let s = vm.to_jsstr(v);
    ret_str(vm, s)
}
fn n_number_ctor(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    if c == 0 {
        return Ok(Value::int(0));
    }
    let v = vm.regs[b];
    let n = vm.to_num(v);
    Ok(Value::num(n))
}
fn n_boolean_ctor(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    Ok(Value::bool(c > 0 && vm.truthy(vm.regs[b])))
}
fn n_is_array(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let v = arg(vm, b, c, 0);
    Ok(Value::bool(
        v.is_obj() && matches!(vm.heap.obj(v.handle()).kind, Kind::Array(_)) && v.handle() != NIL,
    ))
}
fn n_from_char_code(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let mut u = vec![];
    for i in 0..c {
        let v = vm.regs[b + i];
        u.push(vm.to_i32(v) as u16);
    }
    ret_str(vm, JsString::from_units(&u))
}
fn n_from_code_point(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let mut out = JsString::new();
    for i in 0..c {
        let v = vm.regs[b + i];
        let n = vm.to_num(v);
        let Some(ch) = (n.fract() == 0.0 && (0.0..=1114111.0).contains(&n)).then_some(n as u32)
        else {
            return Err(format!(
                "RangeError: Invalid code point {}",
                vm.to_string(v)
            ));
        };
        if ch < 0x10000 {
            out.push_unit(ch as u16);
        } else {
            out.push_unit((0xd800 + ((ch - 0x10000) >> 10)) as u16);
            out.push_unit((0xdc00 + ((ch - 0x10000) & 0x3ff)) as u16);
        }
    }
    ret_str(vm, out)
}
fn n_code_point_at(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let s = this_str(vm, this)?;
    let i = pos_arg(vm, b, c);
    if i < 0.0 {
        return Ok(UNDEF);
    }
    let i = i as usize;
    let Some(hi) = s.get(i) else {
        return Ok(UNDEF);
    };
    let v = match (hi, s.get(i + 1)) {
        (0xd800..=0xdbff, Some(lo @ 0xdc00..=0xdfff)) => {
            0x10000 + ((u32::from(hi) - 0xd800) << 10) + (u32::from(lo) - 0xdc00)
        }
        _ => u32::from(hi),
    };
    Ok(Value::int(v as i32))
}
fn n_is_integer(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let v = arg(vm, b, c, 0);
    Ok(Value::bool(
        v.is_num() && v.as_f64().is_finite() && v.as_f64().fract() == 0.0,
    ))
}
fn n_number_is_finite(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let v = arg(vm, b, c, 0);
    Ok(Value::bool(v.is_num() && v.as_f64().is_finite()))
}
fn n_number_is_nan(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let v = arg(vm, b, c, 0);
    Ok(Value::bool(v.is_num() && v.as_f64().is_nan()))
}
fn n_is_nan(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let v = arg(vm, b, c, 0);
    Ok(Value::bool(vm.to_num(v).is_nan()))
}
fn n_is_finite(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let v = arg(vm, b, c, 0);
    Ok(Value::bool(vm.to_num(v).is_finite()))
}
fn js_space(c: char) -> bool {
    u16::try_from(c as u32).map_or(false, crate::jsstr::is_space)
}
fn n_parse_float(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let s = s_arg(vm, b, c, 0).to_lossy();
    let t = s.trim_start_matches(js_space);
    let mut end = 0;
    let bytes = t.as_bytes();
    let (mut seen_dot, mut seen_e, mut seen_digit) = (false, false, false);
    while end < bytes.len() {
        let ch = bytes[end];
        let ok = match ch {
            b'0'..=b'9' => {
                seen_digit = true;
                true
            }
            b'+' | b'-' => end == 0 || matches!(bytes[end - 1], b'e' | b'E'),
            b'.' if !seen_dot && !seen_e => {
                seen_dot = true;
                true
            }
            b'e' | b'E' if seen_digit && !seen_e => {
                seen_e = true;
                true
            }
            _ => false,
        };
        if !ok {
            break;
        }
        end += 1;
    }
    if t[end..].is_empty() || true {
        if let Some(rest) = t.strip_prefix("Infinity") {
            let _ = rest;
            return Ok(Value::dbl(f64::INFINITY));
        }
        if let Some(rest) = t.strip_prefix("-Infinity") {
            let _ = rest;
            return Ok(Value::dbl(f64::NEG_INFINITY));
        }
    }
    // back off a dangling exponent / sign
    let mut cand = &t[..end];
    while !cand.is_empty() {
        if let Ok(n) = cand.parse::<f64>() {
            return Ok(Value::num(n));
        }
        cand = &cand[..cand.len() - 1];
    }
    Ok(Value::dbl(f64::NAN))
}
fn n_parse_int(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let s = s_arg(vm, b, c, 0).to_lossy();
    let rv = arg(vm, b, c, 1);
    let mut radix = if rv.is_undef() { 0 } else { vm.to_i32(rv) };
    let mut t = s.trim_start_matches(js_space);
    let neg = t.starts_with('-');
    if neg || t.starts_with('+') {
        t = &t[1..];
    }
    if (radix == 0 || radix == 16) && (t.starts_with("0x") || t.starts_with("0X")) {
        t = &t[2..];
        radix = 16;
    }
    if radix == 0 {
        radix = 10;
    }
    if !(2..=36).contains(&radix) {
        return Ok(Value::dbl(f64::NAN));
    }
    let mut acc = 0f64;
    let mut any = false;
    for ch in t.chars() {
        match ch.to_digit(radix as u32) {
            Some(d) => {
                acc = acc * radix as f64 + d as f64;
                any = true;
            }
            None => break,
        }
    }
    if !any {
        return Ok(Value::dbl(f64::NAN));
    }
    Ok(Value::num(if neg { -acc } else { acc }))
}
fn n_num_to_string(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let rv = arg(vm, b, c, 0);
    let radix = if rv.is_undef() { 10 } else { vm.to_i32(rv) };
    if !(2..=36).contains(&radix) {
        return Err("RangeError: toString() radix must be between 2 and 36".into());
    }
    let n = vm.to_num(this);
    if radix == 10 || !n.is_finite() {
        let s = vm.to_string(Value::num(n));
        let s = if n.is_nan() { "NaN".to_string() } else { s };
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
        digs.push(std::char::from_digit(d, radix as u32).unwrap());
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
            s.push(std::char::from_digit(d, radix as u32).unwrap());
            fp -= d as f64;
            n += 1;
        }
    }
    if neg {
        s.insert(0, '-');
    }
    ret_str(vm, s)
}
fn n_to_fixed(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let dv = arg(vm, b, c, 0);
    let d = if dv.is_undef() { 0 } else { vm.to_i32(dv) };
    if !(0..=100).contains(&d) {
        return Err("RangeError: toFixed() digits argument must be between 0 and 100".into());
    }
    let n = vm.to_num(this);
    if !n.is_finite() || n.abs() >= 1e21 {
        let s = vm.to_string(Value::num(n));
        return ret_str(vm, if n.is_nan() { "NaN".to_string() } else { s });
    }
    ret_str(vm, format!("{:.*}", d as usize, n))
}
fn n_bool_to_string(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> R<Value> {
    ret_str(vm, if this == TRUE { "true" } else { "false" })
}

// ----- Array.prototype -----
fn n_join_default(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> R<Value> {
    let s = vm.to_jsstr(this);
    ret_str(vm, s)
}
fn n_concat(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let mut out = items(vm, this)?;
    for i in 0..c {
        let v = vm.regs[b + i];
        if v.is_obj() && matches!(vm.heap.obj(v.handle()).kind, Kind::Array(_)) {
            out.extend(items(vm, v)?);
        } else {
            out.push(v);
        }
    }
    Ok(vm.new_array(out))
}
fn n_slice(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let it = items(vm, this)?;
    let (s, e) = (arg(vm, b, c, 0), arg(vm, b, c, 1));
    let from = rel(vm, s, it.len(), 0);
    let to = rel(vm, e, it.len(), it.len());
    let out = if from < to {
        it[from..to].to_vec()
    } else {
        vec![]
    };
    Ok(vm.new_array(out))
}
fn n_splice(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let mut it = items(vm, this)?;
    let n = it.len();
    let start = rel(vm, arg(vm, b, c, 0), n, 0);
    let del = if c == 0 {
        0
    } else if c == 1 {
        n - start
    } else {
        let dv = vm.regs[b + 1];
        let d = vm.to_num(dv);
        let d = if d.is_nan() { 0.0 } else { d.trunc() };
        d.max(0.0).min((n - start) as f64) as usize
    };
    let ins: Vec<Value> = (2..c).map(|i| vm.regs[b + i]).collect();
    let removed: Vec<Value> = it.splice(start..start + del, ins).collect();
    set_items(vm, this, it);
    Ok(vm.new_array(removed))
}
fn find_from(vm: &mut Vm, it: &[Value], x: Value, from: usize) -> Option<usize> {
    (from..it.len()).find(|&i| vm.strict_eq(it[i], x))
}
fn n_arr_index_of(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let it = items(vm, this)?;
    let x = arg(vm, b, c, 0);
    let from = rel(vm, arg(vm, b, c, 1), it.len(), 0);
    Ok(Value::int(
        find_from(vm, &it, x, from).map_or(-1, |i| i as i32),
    ))
}
fn n_arr_last_index_of(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let it = items(vm, this)?;
    let x = arg(vm, b, c, 0);
    for i in (0..it.len()).rev() {
        if vm.strict_eq(it[i], x) {
            return Ok(Value::int(i as i32));
        }
    }
    Ok(Value::int(-1))
}
fn n_arr_includes(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let it = items(vm, this)?;
    let x = arg(vm, b, c, 0);
    for v in it {
        if same_value_zero(vm, v, x) {
            return Ok(TRUE);
        }
    }
    Ok(FALSE)
}
fn n_reverse(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> R<Value> {
    let mut it = items(vm, this)?;
    it.reverse();
    set_items(vm, this, it);
    Ok(this)
}
fn n_shift(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> R<Value> {
    let mut it = items(vm, this)?;
    if it.is_empty() {
        return Ok(UNDEF);
    }
    let v = it.remove(0);
    set_items(vm, this, it);
    Ok(v)
}
fn n_unshift(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let mut it = items(vm, this)?;
    let new: Vec<Value> = (0..c).map(|i| vm.regs[b + i]).collect();
    it.splice(0..0, new);
    let n = it.len();
    set_items(vm, this, it);
    Ok(Value::int(n as i32))
}
fn n_sort(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let it = items(vm, this)?;
    let cmp = arg(vm, b, c, 0);
    if !cmp.is_undef()
        && !(cmp.is_obj()
            && matches!(
                vm.heap.obj(cmp.handle()).kind,
                Kind::Func(_) | Kind::Closure(..) | Kind::Native(_)
            ))
    {
        return Err(
            "TypeError: The comparison function must be either a function or undefined".into(),
        );
    }
    let (mut defined, undef): (Vec<Value>, Vec<Value>) =
        it.into_iter().partition(|v| !v.is_undef());
    // stable merge sort; the elements stay reachable through the array until the sorted copy is stored
    let mut err = None;
    let mut keys: Vec<(JsString, Value)> = vec![];
    if cmp.is_undef() {
        keys = defined.iter().map(|v| (vm.to_jsstr(*v), *v)).collect();
        keys.sort_by(|a, b| a.0.cmp_units(&b.0));
        defined = keys.into_iter().map(|k| k.1).collect();
    } else {
        let mut width = 1;
        let n = defined.len();
        let mut src = defined.clone();
        while width < n && err.is_none() {
            let mut dst = Vec::with_capacity(n);
            let mut i = 0;
            while i < n {
                let mid = (i + width).min(n);
                let hi = (i + 2 * width).min(n);
                let (mut l, mut r) = (i, mid);
                while l < mid && r < hi {
                    let res = if err.is_some() {
                        Ok(Value::int(0))
                    } else {
                        vm.call_value(cmp, UNDEF, &[src[l], src[r]])
                    };
                    let take_right = match res {
                        Ok(v) => vm.to_num(v) > 0.0,
                        Err(e) => {
                            err = Some(e);
                            false
                        }
                    };
                    if take_right {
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
        defined = src;
    }
    if let Some(e) = err {
        return Err(e);
    }
    defined.extend(undef);
    set_items(vm, this, defined);
    Ok(this)
}

// ----- String.prototype (positions are UTF-16 code units) -----
/// largest string a builtin will build
const MAX_STR: usize = 1 << 28;
fn too_long() -> String {
    "RangeError: Invalid string length".into()
}
fn n_str_slice(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let s = this_str(vm, this)?;
    let from = rel(vm, arg(vm, b, c, 0), s.len(), 0);
    let to = rel(vm, arg(vm, b, c, 1), s.len(), s.len());
    ret_str(
        vm,
        if from < to {
            s.slice(from, to)
        } else {
            JsString::new()
        },
    )
}
fn clamp_idx(vm: &mut Vm, v: Value, len: usize, dflt: usize) -> usize {
    if v.is_undef() {
        return dflt;
    }
    let n = vm.to_num(v);
    if n.is_nan() || n < 0.0 {
        0
    } else {
        n.min(len as f64) as usize
    }
}
fn n_substring(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let s = this_str(vm, this)?;
    let x = clamp_idx(vm, arg(vm, b, c, 0), s.len(), 0);
    let y = clamp_idx(vm, arg(vm, b, c, 1), s.len(), s.len());
    ret_str(vm, s.slice(x.min(y), x.max(y)))
}
fn n_substr(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let s = this_str(vm, this)?;
    let from = rel(vm, arg(vm, b, c, 0), s.len(), 0);
    let lv = arg(vm, b, c, 1);
    let l = if lv.is_undef() {
        s.len() - from
    } else {
        clamp_idx(vm, lv, s.len() - from, 0)
    };
    ret_str(vm, s.slice(from, from + l))
}
fn n_upper(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> R<Value> {
    let s = this_str(vm, this)?.map_case(true);
    ret_str(vm, s)
}
fn n_lower(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> R<Value> {
    let s = this_str(vm, this)?.map_case(false);
    ret_str(vm, s)
}
fn n_trim(vm: &mut Vm, this: Value, _b: usize, _c: usize) -> R<Value> {
    let s = this_str(vm, this)?.trim();
    ret_str(vm, s)
}
fn n_str_last_index_of(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let s = this_str(vm, this)?;
    let n = s_arg(vm, b, c, 0);
    Ok(Value::int(s.rfind(&n).map_or(-1, |i| i as i32)))
}
fn n_starts_with(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let s = this_str(vm, this)?.units();
    let n = s_arg(vm, b, c, 0).units();
    let from = clamp_idx(vm, arg(vm, b, c, 1), s.len(), 0);
    Ok(Value::bool(s[from..].starts_with(&n)))
}
fn n_ends_with(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let s = this_str(vm, this)?.units();
    let n = s_arg(vm, b, c, 0).units();
    let end = clamp_idx(vm, arg(vm, b, c, 1), s.len(), s.len());
    Ok(Value::bool(s[..end].ends_with(&n)))
}
fn n_str_includes(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let s = this_str(vm, this)?;
    let n = s_arg(vm, b, c, 0);
    Ok(Value::bool(s.find(&n, 0).is_some()))
}
fn n_replace(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let s = this_str(vm, this)?;
    let pat = arg(vm, b, c, 0);
    if pat.is_obj() {
        let rep = arg(vm, b, c, 1);
        return vm.call_global("%reReplace", &[this, pat, rep]);
    }
    let p = vm.to_jsstr(pat);
    let rep = arg(vm, b, c, 1);
    let Some(at) = s.find(&p, 0) else {
        return ret_str(vm, s);
    };
    let with = if is_callable(vm, rep) {
        let pv = vm.new_string(p.clone());
        let r = vm.call_value(rep, UNDEF, &[pv, Value::int(at as i32), this])?;
        vm.to_jsstr(r)
    } else {
        // only `$&` is substituted for a string pattern
        let r = vm.to_jsstr(rep);
        let marker = JsString::from("$&");
        let (mut out, mut from) = (JsString::new(), 0);
        while let Some(i) = r.find(&marker, from) {
            out.push_str(&r.slice(from, i));
            out.push_str(&p);
            from = i + 2;
            if out.len() > MAX_STR {
                return Err(too_long());
            }
        }
        out.push_str(&r.slice(from, r.len()));
        out
    };
    let mut out = s.slice(0, at);
    out.push_str(&with);
    out.push_str(&s.slice(at + p.len(), s.len()));
    ret_str(vm, out)
}
fn n_str_concat(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let mut s = this_str(vm, this)?;
    for i in 0..c {
        let v = vm.regs[b + i];
        s.push_str(&vm.to_jsstr(v));
        if s.len() > MAX_STR {
            return Err(too_long());
        }
    }
    ret_str(vm, s)
}
fn n_repeat(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    let s = this_str(vm, this)?;
    let nv = arg(vm, b, c, 0);
    let n = vm.to_num(nv);
    let n = if n.is_nan() { 0.0 } else { n.trunc() };
    if n < 0.0 || !n.is_finite() {
        return Err("RangeError: Invalid count value".into());
    }
    let mut out = JsString::new();
    if !s.is_empty() {
        if n * s.len() as f64 > MAX_STR as f64 {
            return Err(too_long());
        }
        for _ in 0..n as usize {
            out.push_str(&s);
        }
    }
    ret_str(vm, out)
}
fn pad(vm: &mut Vm, this: Value, b: usize, c: usize, start: bool) -> R<Value> {
    let s = this_str(vm, this)?;
    let lv = arg(vm, b, c, 0);
    let target = vm.to_num(lv).max(0.0) as usize;
    let fv = arg(vm, b, c, 1);
    let fill = if fv.is_undef() {
        JsString::from(" ")
    } else {
        vm.to_jsstr(fv)
    };
    let cur = s.len();
    if target <= cur || fill.is_empty() {
        return ret_str(vm, s);
    }
    if target > MAX_STR {
        return Err(too_long());
    }
    let fu = fill.units();
    let padu: Vec<u16> = (0..target - cur).map(|i| fu[i % fu.len()]).collect();
    let mut p = JsString::from_units(&padu);
    ret_str(
        vm,
        if start {
            p.push_str(&s);
            p
        } else {
            let mut s = s;
            s.push_str(&p);
            s
        },
    )
}
fn n_pad_start(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    pad(vm, this, b, c, true)
}
fn n_pad_end(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    pad(vm, this, b, c, false)
}

// ----- Math -----
fn math1(vm: &mut Vm, b: usize, c: usize, f: fn(f64) -> f64) -> R<Value> {
    let v = arg(vm, b, c, 0);
    let n = vm.to_num(v);
    Ok(Value::num(f(n)))
}
fn n_ceil(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    math1(vm, b, c, f64::ceil)
}
fn n_round(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    math1(vm, b, c, |x| {
        let r = (x + 0.5).floor();
        if r == 0.0 && x < 0.0 {
            -0.0
        } else {
            r
        }
    })
}
fn n_trunc(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    math1(vm, b, c, f64::trunc)
}
fn n_sign(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    math1(vm, b, c, |x| {
        if x.is_nan() || x == 0.0 {
            x
        } else {
            x.signum()
        }
    })
}
fn n_log(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    math1(vm, b, c, f64::ln)
}
fn n_exp(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    math1(vm, b, c, f64::exp)
}
fn n_sin(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    math1(vm, b, c, f64::sin)
}
fn n_cos(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    math1(vm, b, c, f64::cos)
}
fn n_pow(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let (x, y) = (arg(vm, b, c, 0), arg(vm, b, c, 1));
    let (x, y) = (vm.to_num(x), vm.to_num(y));
    Ok(Value::num(
        if y.is_nan() || (x.abs() == 1.0 && y.is_infinite()) {
            f64::NAN
        } else {
            x.powf(y)
        },
    ))
}
fn n_atan2(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let (x, y) = (arg(vm, b, c, 0), arg(vm, b, c, 1));
    let (x, y) = (vm.to_num(x), vm.to_num(y));
    Ok(Value::num(x.atan2(y)))
}
fn n_random(vm: &mut Vm, _t: Value, _b: usize, _c: usize) -> R<Value> {
    vm.rng ^= vm.rng << 13;
    vm.rng ^= vm.rng >> 7;
    vm.rng ^= vm.rng << 17;
    Ok(Value::dbl((vm.rng >> 11) as f64 / (1u64 << 53) as f64))
}

// ----- JSON -----
fn put(out: &mut Vec<u16>, s: &str) {
    out.extend(s.encode_utf16());
}
/// QuoteJSONString: a lone surrogate is written as a `\udxxx` escape
fn quote(s: &JsString, out: &mut Vec<u16>) {
    put(out, "\"");
    for r in char::decode_utf16(s.units()) {
        match r {
            Ok('"') => put(out, "\\\""),
            Ok('\\') => put(out, "\\\\"),
            Ok('\n') => put(out, "\\n"),
            Ok('\r') => put(out, "\\r"),
            Ok('\t') => put(out, "\\t"),
            Ok('\u{8}') => put(out, "\\b"),
            Ok('\u{c}') => put(out, "\\f"),
            Ok(c) if (c as u32) < 0x20 => put(out, &format!("\\u{:04x}", c as u32)),
            Ok(c) => out.extend_from_slice(c.encode_utf16(&mut [0; 2])),
            Err(e) => put(out, &format!("\\u{:04x}", e.unpaired_surrogate())),
        }
    }
    put(out, "\"");
}
fn is_callable(vm: &Vm, v: Value) -> bool {
    v.is_obj()
        && matches!(
            vm.heap.obj(v.handle()).kind,
            Kind::Func(_) | Kind::Closure(..) | Kind::Native(_)
        )
}
fn ser(
    vm: &mut Vm,
    v: Value,
    ind: &[u16],
    cur: &[u16],
    depth: usize,
    out: &mut Vec<u16>,
) -> R<bool> {
    if depth > 200 {
        return Err("TypeError: Converting circular structure to JSON".into());
    }
    let mut v = v;
    if v.is_obj() {
        let a = vm.intern("toJSON");
        let tj = vm.get_prop_slow(v, a, None)?;
        if is_callable(vm, tj) {
            v = vm.call_value(tj, v, &[])?;
            vm.roots.push(v);
        }
    }
    let r = (|| {
        if v.is_null() {
            put(out, "null");
        } else if v == TRUE {
            put(out, "true");
        } else if v == FALSE {
            put(out, "false");
        } else if v.is_num() {
            let n = v.as_f64();
            if n.is_finite() {
                put(out, &vm.to_string(v));
            } else {
                put(out, "null");
            }
        } else if v.is_str() {
            let s = vm.to_jsstr(v);
            quote(&s, out);
        } else if v.is_undef() || is_callable(vm, v) {
            return Ok(false);
        } else if let Kind::Array(_) = vm.heap.obj(v.handle()).kind {
            let it = items(vm, v)?;
            if it.is_empty() {
                put(out, "[]");
                return Ok(true);
            }
            let inner = [cur, ind].concat();
            put(out, "[");
            for (i, x) in it.iter().enumerate() {
                if i > 0 {
                    put(out, ",");
                }
                if !ind.is_empty() {
                    put(out, "\n");
                    out.extend_from_slice(&inner);
                }
                if !ser(vm, *x, ind, &inner, depth + 1, out)? {
                    put(out, "null");
                }
            }
            if !ind.is_empty() {
                put(out, "\n");
                out.extend_from_slice(cur);
            }
            put(out, "]");
        } else {
            let keys = vm.own_keys(v.handle(), false);
            let inner = [cur, ind].concat();
            put(out, "{");
            let mut first = true;
            for k in keys {
                let a = vm.intern_js(&k);
                let x = vm.get_prop_slow(v, a, None)?;
                let mark = out.len();
                if !first {
                    put(out, ",");
                }
                if !ind.is_empty() {
                    put(out, "\n");
                    out.extend_from_slice(&inner);
                }
                quote(&k, out);
                put(out, ":");
                if !ind.is_empty() {
                    put(out, " ");
                }
                if ser(vm, x, ind, &inner, depth + 1, out)? {
                    first = false;
                } else {
                    out.truncate(mark);
                }
            }
            if !first && !ind.is_empty() {
                put(out, "\n");
                out.extend_from_slice(cur);
            }
            put(out, "}");
        }
        Ok(true)
    })();
    r
}
fn n_json_stringify(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let v = arg(vm, b, c, 0);
    let sp = arg(vm, b, c, 2);
    let ind: Vec<u16> = if sp.is_num() {
        vec![u16::from(b' '); sp.as_f64().clamp(0.0, 10.0) as usize]
    } else if sp.is_str() {
        vm.to_jsstr(sp).units().into_iter().take(10).collect()
    } else {
        vec![]
    };
    let roots = vm.roots.len();
    let mut out = vec![];
    let r = ser(vm, v, &ind, &[], 0, &mut out);
    vm.roots.truncate(roots);
    Ok(if r? {
        vm.new_string(JsString::from_units(&out))
    } else {
        UNDEF
    })
}
struct P<'a> {
    s: &'a [u16],
    i: usize,
}
impl P<'_> {
    /// the unit at the cursor when it is ASCII
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).and_then(|&u| u8::try_from(u).ok())
    }
    fn starts_with(&self, w: &str) -> bool {
        w.bytes()
            .enumerate()
            .all(|(k, c)| self.s.get(self.i + k) == Some(&u16::from(c)))
    }
}
fn perr(p: &P) -> String {
    if p.i >= p.s.len() {
        "SyntaxError: Unexpected end of JSON input".into()
    } else {
        format!(
            "SyntaxError: Unexpected token {} in JSON at position {}",
            String::from_utf16_lossy(&p.s[p.i..p.i + 1]),
            p.i
        )
    }
}
fn ws(p: &mut P) {
    while matches!(p.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
        p.i += 1;
    }
}
fn pstr(p: &mut P) -> R<JsString> {
    p.i += 1;
    let mut out: Vec<u16> = vec![];
    loop {
        let Some(&ch) = p.s.get(p.i) else {
            return Err(perr(p));
        };
        match ch {
            0x22 => {
                p.i += 1;
                return Ok(JsString::from_units(&out));
            }
            0x5c => {
                p.i += 1;
                if p.i >= p.s.len() {
                    return Err(perr(p));
                }
                let e = p.peek().unwrap_or(0);
                p.i += 1;
                match e {
                    b'n' => out.push(10),
                    b't' => out.push(9),
                    b'r' => out.push(13),
                    b'b' => out.push(8),
                    b'f' => out.push(12),
                    b'/' | b'\\' | b'"' => out.push(u16::from(e)),
                    b'u' => {
                        let mut v = 0;
                        for _ in 0..4 {
                            let d = p.peek().and_then(|c| (c as char).to_digit(16));
                            v = v * 16 + d.ok_or_else(|| perr(p))?;
                            p.i += 1;
                        }
                        out.push(v as u16);
                    }
                    _ => {
                        p.i -= 1;
                        return Err(perr(p));
                    }
                }
            }
            c if c < 0x20 => return Err(perr(p)),
            c => {
                out.push(c);
                p.i += 1;
            }
        }
    }
}
fn pval(vm: &mut Vm, p: &mut P, depth: usize) -> R<Value> {
    if depth > 500 {
        return Err("RangeError: Maximum call stack size exceeded".into());
    }
    ws(p);
    if p.i >= p.s.len() {
        return Err(perr(p));
    }
    let ch = p.peek().unwrap_or(0);
    match ch {
        b'{' => {
            p.i += 1;
            let o = vm.new_object();
            vm.roots.push(o);
            ws(p);
            if p.peek() == Some(b'}') {
                p.i += 1;
                return Ok(o);
            }
            loop {
                ws(p);
                if p.peek() != Some(b'"') {
                    return Err(perr(p));
                }
                let k = pstr(p)?;
                ws(p);
                if p.peek() != Some(b':') {
                    return Err(perr(p));
                }
                p.i += 1;
                let v = pval(vm, p, depth + 1)?;
                let a = vm.intern_js(&k);
                vm.set_prop_slow(o, a, v, None)?;
                ws(p);
                match p.peek() {
                    Some(b',') => p.i += 1,
                    Some(b'}') => {
                        p.i += 1;
                        return Ok(o);
                    }
                    _ => return Err(perr(p)),
                }
            }
        }
        b'[' => {
            p.i += 1;
            let arr = vm.new_array(vec![]);
            vm.roots.push(arr);
            ws(p);
            if p.peek() == Some(b']') {
                p.i += 1;
                return Ok(arr);
            }
            loop {
                let v = pval(vm, p, depth + 1)?;
                if let Kind::Array(a) = &mut vm.heap.obj_mut(arr.handle()).kind {
                    a.push(v);
                }
                ws(p);
                match p.peek() {
                    Some(b',') => p.i += 1,
                    Some(b']') => {
                        p.i += 1;
                        return Ok(arr);
                    }
                    _ => return Err(perr(p)),
                }
            }
        }
        b'"' => {
            let s = pstr(p)?;
            let v = vm.new_string(s);
            Ok(v)
        }
        b't' if p.starts_with("true") => {
            p.i += 4;
            Ok(TRUE)
        }
        b'f' if p.starts_with("false") => {
            p.i += 5;
            Ok(FALSE)
        }
        b'n' if p.starts_with("null") => {
            p.i += 4;
            Ok(NULL)
        }
        b'-' | b'0'..=b'9' => {
            let st = p.i;
            p.i += 1;
            while matches!(
                p.peek(),
                Some(b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-')
            ) {
                p.i += 1;
            }
            let t = String::from_utf16_lossy(&p.s[st..p.i]);
            match t.parse::<f64>() {
                Ok(n)
                    if !t.ends_with('.')
                        && !(t.starts_with('0')
                            && t.len() > 1
                            && t.as_bytes()[1].is_ascii_digit()) =>
                {
                    Ok(Value::num(n))
                }
                _ => {
                    p.i = st;
                    Err(perr(p))
                }
            }
        }
        _ => Err(perr(p)),
    }
}
fn n_json_parse(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let s = s_arg(vm, b, c, 0).units();
    let mut p = P { s: &s, i: 0 };
    let roots = vm.roots.len();
    let r = pval(vm, &mut p, 0).and_then(|v| {
        ws(&mut p);
        if p.i < p.s.len() {
            Err(perr(&p))
        } else {
            Ok(v)
        }
    });
    vm.roots.truncate(roots);
    r
}

fn reduce_impl(vm: &mut Vm, this: Value, b: usize, c: usize, right: bool) -> R<Value> {
    let it = items(vm, this)?;
    let f = arg(vm, b, c, 0);
    if !is_callable(vm, f) {
        return Err(format!("TypeError: {} is not a function", vm.display(f)));
    }
    let mut order: Vec<usize> = (0..it.len()).collect();
    if right {
        order.reverse();
    }
    let mut pos = 0;
    let mut acc = if c >= 2 {
        vm.regs[b + 1]
    } else if order.is_empty() {
        return Err("TypeError: Reduce of empty array with no initial value".into());
    } else {
        pos = 1;
        it[order[0]]
    };
    let mark = vm.roots.len();
    for &i in &order[pos..] {
        vm.roots.truncate(mark);
        vm.roots.push(acc);
        let cur = vm.heap.obj(this.handle());
        let x = if let Kind::Array(a) = &cur.kind {
            a.get(i).copied().unwrap_or(UNDEF)
        } else {
            UNDEF
        };
        match vm.call_value(f, UNDEF, &[acc, x, Value::int(i as i32), this]) {
            Ok(v) => acc = v,
            Err(e) => {
                vm.roots.truncate(mark);
                return Err(e);
            }
        }
    }
    vm.roots.truncate(mark);
    Ok(acc)
}
fn n_reduce(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    reduce_impl(vm, this, b, c, false)
}
fn n_reduce_right(vm: &mut Vm, this: Value, b: usize, c: usize) -> R<Value> {
    reduce_impl(vm, this, b, c, true)
}

// ----- RegExp natives (the RegExp object and String methods are in prelude.js) -----
impl Vm {
    fn regex(&mut self, src: Value, flags: Value) -> R<Rc<crate::regex::Regex>> {
        let key = (self.to_jsstr(src), self.to_string(flags));
        if let Some(r) = self.re_cache.get(&key) {
            return Ok(Rc::clone(r));
        }
        let r = Rc::new(crate::regex::Regex::new_units(&key.0.units(), &key.1)?);
        if self.re_cache.len() >= 1000 {
            self.re_cache.clear();
        }
        self.re_cache.insert(key, Rc::clone(&r));
        Ok(r)
    }
    fn re_units(&mut self, s: Value) -> Rc<Vec<u16>> {
        if s.is_str() {
            if let Some((h, u)) = &self.re_text {
                if *h == s.handle() {
                    return Rc::clone(u);
                }
            }
        }
        let u = Rc::new(self.to_jsstr(s).units());
        if s.is_str() {
            self.re_text = Some((s.handle(), Rc::clone(&u)));
        }
        u
    }
    pub(super) fn call_global(&mut self, name: &str, args: &[Value]) -> R<Value> {
        let f = self.get_global(name).unwrap_or(UNDEF);
        self.call_value(f, UNDEF, args)
    }
    /// "/source/flags" for a RegExp object (objects have no user-level ToPrimitive here)
    pub(super) fn regexp_text(&mut self, v: Value) -> Option<JsString> {
        let (s, f) = (self.intern("%source"), self.intern("%flags"));
        let (s, f) = (self.lookup(v.handle(), s)?, self.lookup(v.handle(), f)?);
        let mut out = JsString::from("/");
        out.push_str(&self.to_jsstr(s));
        out.push_str(&"/".into());
        out.push_str(&self.to_jsstr(f));
        Some(out)
    }
    /// [group 0, group 1, ...] of a match, undefined for groups that did not take part
    fn re_groups(&mut self, text: &[u16], slots: &[usize], out: &mut Vec<Value>) {
        for g in slots.chunks(2) {
            out.push(if g[0] == usize::MAX || g[1] == usize::MAX {
                UNDEF
            } else {
                self.new_string(JsString::from_units(&text[g[0]..g[1]]))
            });
        }
    }
    /// every match in order, sharing one step budget; an empty match advances one unit
    fn re_matches(
        &mut self,
        re: &crate::regex::Regex,
        text: &[u16],
        limit: usize,
    ) -> R<Vec<Vec<usize>>> {
        let mut budget = crate::regex::Regex::budget(text.len());
        let (mut at, mut out) = (0, vec![]);
        while at <= text.len() && out.len() < limit {
            let Some(m) = re.find(text, at, &mut budget)? else {
                break;
            };
            at = m[1];
            if m[0] == m[1] {
                let pair = re.flags.unicode
                    && text.get(at).map_or(false, |c| (0xD800..0xDC00).contains(c));
                at += if pair { 2 } else { 1 };
            }
            out.push(m);
        }
        Ok(out)
    }
}
fn n_re_check(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let (s, f) = (arg(vm, b, c, 0), arg(vm, b, c, 1));
    vm.regex(s, f)?;
    Ok(UNDEF)
}
/// (source, flags, string, lastIndex) -> null | [index, end, group0, ...]
fn n_re_exec(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let (s, f) = (arg(vm, b, c, 0), arg(vm, b, c, 1));
    let re = vm.regex(s, f)?;
    let text = vm.re_units(arg(vm, b, c, 2));
    let from = vm.to_num(arg(vm, b, c, 3));
    let from = if from.is_nan() { 0.0 } else { from.max(0.0) };
    if from > text.len() as f64 {
        return Ok(NULL);
    }
    let mut budget = crate::regex::Regex::budget(text.len());
    let Some(m) = re.find(&text, from as usize, &mut budget)? else {
        return Ok(NULL);
    };
    let mut out = vec![Value::int(m[0] as i32), Value::int(m[1] as i32)];
    vm.re_groups(&text, &m, &mut out);
    Ok(vm.new_array(out))
}
/// (source, flags, string) -> [[index, textBefore, group0, ...], ..., tail]
fn n_re_all(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let (s, f) = (arg(vm, b, c, 0), arg(vm, b, c, 1));
    let re = vm.regex(s, f)?;
    let text = vm.re_units(arg(vm, b, c, 2));
    let ms = vm.re_matches(&re, &text, usize::MAX)?;
    let (mut last, mut out) = (0, vec![]);
    for m in ms {
        let pre = if m[0] > last {
            JsString::from_units(&text[last..m[0]])
        } else {
            JsString::new()
        };
        last = last.max(m[1]);
        let mut row = vec![Value::int(m[0] as i32), vm.new_string(pre)];
        vm.re_groups(&text, &m, &mut row);
        out.push(vm.new_array(row));
    }
    out.push(vm.new_string(JsString::from_units(&text[last..])));
    Ok(vm.new_array(out))
}
/// (source, flags, string, limit) -> the pieces of String.prototype.split
fn n_re_split(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let s = arg(vm, b, c, 0);
    let f = vm.to_string(arg(vm, b, c, 1)).replace('y', "");
    let f = vm.new_string(f);
    let re = vm.regex(s, f)?;
    let text = vm.re_units(arg(vm, b, c, 2));
    let lv = arg(vm, b, c, 3);
    let limit = if lv.is_undef() {
        u32::MAX as usize
    } else {
        vm.to_i32(lv) as u32 as usize
    };
    let mut budget = crate::regex::Regex::budget(text.len());
    let mut out = vec![];
    if limit == 0 {
        return Ok(vm.new_array(out));
    }
    if text.is_empty() {
        if re.find(&text, 0, &mut budget)?.is_none() {
            out.push(vm.new_string(""));
        }
        return Ok(vm.new_array(out));
    }
    // p: start of the current piece, at: where to look for the next separator
    let (mut p, mut at) = (0, 0);
    while at < text.len() {
        let Some(m) = re.find(&text, at, &mut budget)? else {
            break;
        };
        if m[0] >= text.len() {
            break;
        }
        if m[1] == p {
            at = m[0] + 1;
            continue;
        }
        out.push(vm.new_string(JsString::from_units(&text[p..m[0]])));
        vm.re_groups(&text, &m[2..], &mut out);
        if out.len() >= limit {
            out.truncate(limit);
            return Ok(vm.new_array(out));
        }
        p = m[1];
        at = if m[1] == m[0] { m[1] + 1 } else { m[1] };
    }
    out.push(vm.new_string(JsString::from_units(&text[p..])));
    Ok(vm.new_array(out))
}
/// GetSubstitution: (replacement, [index, textBefore?, group0, ...], string)
fn n_re_expand(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let rep = s_arg(vm, b, c, 0).units();
    let row = items(vm, arg(vm, b, c, 1))?;
    let text = vm.re_units(arg(vm, b, c, 2));
    let index = (vm.to_i32(row[0]) as usize).min(text.len());
    let groups = &row[2..];
    let matched = vm.to_jsstr(groups[0]).units();
    let mut out: Vec<u16> = vec![];
    let mut i = 0;
    let digit = |i: usize| {
        rep.get(i)
            .and_then(|&d| char::from_u32(d as u32))
            .and_then(|d| d.to_digit(10))
            .map(|d| d as usize)
    };
    while i < rep.len() {
        let next = rep.get(i + 1).copied().unwrap_or(0);
        if rep[i] != '$' as u16 {
            out.push(rep[i]);
            i += 1;
            continue;
        }
        i += 2;
        match char::from_u32(next as u32).unwrap_or('\0') {
            '$' => out.push('$' as u16),
            '&' => out.extend(&matched),
            '`' => out.extend(&text[..index]),
            '\'' => out.extend(&text[(index + matched.len()).min(text.len())..]),
            '0'..='9' => {
                let d = digit(i - 1).unwrap();
                let (mut n, mut used) = (d, 0);
                if let Some(e) = digit(i) {
                    if d * 10 + e >= 1 && d * 10 + e < groups.len() {
                        n = d * 10 + e;
                        used = 1;
                    }
                }
                if n >= 1 && n < groups.len() {
                    i += used;
                    if !groups[n].is_undef() {
                        out.extend(vm.to_jsstr(groups[n]).units());
                    }
                } else {
                    out.push('$' as u16);
                    i -= 1;
                }
            }
            _ => {
                out.push('$' as u16);
                i -= 1;
            }
        }
        if out.len() > 1 << 27 {
            return Err("RangeError: Invalid string length".into());
        }
    }
    ret_str(vm, JsString::from_units(&out))
}

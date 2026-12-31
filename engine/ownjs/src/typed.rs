//! ArrayBuffer and typed-array storage (FL.J1.1): element reads and writes. The constructors and methods
//! are typed.js. No DataView, BigInt kinds, detach or resize.
use super::*;

/// largest buffer a page may ask for (a hostile length must not exhaust the host)
const MAX_BYTES: usize = 1 << 28;
pub(super) const SIZES: [usize; 9] = [1, 1, 1, 2, 2, 4, 4, 4, 8];

impl Vm {
    /// element `i` of a typed array: `None` if `h` is not one, `Some(None)` if out of range
    pub(super) fn typed_get(&self, h: u32, i: usize) -> Option<Option<Value>> {
        let Kind::Typed {
            buf,
            off,
            len,
            kind,
        } = self.heap.obj(h).kind
        else {
            return None;
        };
        if i >= len as usize {
            return Some(None);
        }
        let Kind::Buffer(b) = &self.heap.obj(buf.handle()).kind else {
            return Some(None);
        };
        let at = off as usize + i * SIZES[kind as usize];
        let n2 = |at: usize| [b[at], b[at + 1]];
        let n4 = |at: usize| [b[at], b[at + 1], b[at + 2], b[at + 3]];
        let x = match kind {
            0 => b[at] as i8 as f64,
            1 | 2 => b[at] as f64,
            3 => i16::from_le_bytes(n2(at)) as f64,
            4 => u16::from_le_bytes(n2(at)) as f64,
            5 => i32::from_le_bytes(n4(at)) as f64,
            6 => u32::from_le_bytes(n4(at)) as f64,
            7 => f32::from_le_bytes(n4(at)) as f64,
            _ => {
                let mut w = [0; 8];
                w.copy_from_slice(&b[at..at + 8]);
                f64::from_le_bytes(w)
            }
        };
        Some(Some(if x.is_nan() {
            Value::dbl(f64::NAN)
        } else {
            Value::num(x)
        }))
    }
    /// write element `i`; the value is converted first, then an out-of-range index is ignored
    pub(super) fn typed_set(&mut self, h: u32, i: usize, v: Value) -> R<()> {
        let x = self.to_num_r(v)?;
        let Kind::Typed {
            buf,
            off,
            len,
            kind,
        } = self.heap.obj(h).kind
        else {
            return Ok(());
        };
        if i >= len as usize {
            return Ok(());
        }
        // ToInt32/ToUint32: modulo 2^32, the narrower kinds then truncate
        let m = if x.is_finite() {
            (x.trunc().rem_euclid(4294967296.0)) as u32
        } else {
            0
        };
        let at = off as usize + i * SIZES[kind as usize];
        let Kind::Buffer(b) = &mut self.heap.obj_mut(buf.handle()).kind else {
            return Ok(());
        };
        let mut put = |w: &[u8]| b[at..at + w.len()].copy_from_slice(w);
        match kind {
            0 | 1 => put(&[m as u8]),
            2 => put(&[if x.is_nan() {
                0
            } else {
                x.clamp(0.0, 255.0).round_ties_even() as u8
            }]),
            3 | 4 => put(&(m as u16).to_le_bytes()),
            5 | 6 => put(&m.to_le_bytes()),
            7 => put(&(x as f32).to_le_bytes()),
            _ => put(&x.to_le_bytes()),
        }
        Ok(())
    }
}

fn index(vm: &mut Vm, v: Value) -> R<usize> {
    let n = vm.to_num_r(v)?;
    let n = if n.is_nan() { 0.0 } else { n.trunc() };
    if !(0.0..=MAX_BYTES as f64).contains(&n) {
        return Err("RangeError: Invalid typed array length".into());
    }
    Ok(n as usize)
}
/// `%abInit(object, byteLength)`
pub(super) fn n_ab_init(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let (o, n) = (arg(vm, b, c, 0), arg(vm, b, c, 1));
    let n = index(vm, n)?;
    vm.heap.obj_mut(o.handle()).kind = Kind::Buffer(vec![0; n]);
    Ok(o)
}
/// `%abLength(x)`: the byte length of an ArrayBuffer, undefined for anything else
pub(super) fn n_ab_length(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let o = arg(vm, b, c, 0);
    if o.is_obj() {
        if let Kind::Buffer(x) = &vm.heap.obj(o.handle()).kind {
            return Ok(Value::num(x.len() as f64));
        }
    }
    Ok(UNDEF)
}
/// `%taInit(object, kind, buffer, byteOffset, length)`
pub(super) fn n_ta_init(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let o = arg(vm, b, c, 0);
    let kind = index(vm, arg(vm, b, c, 1))?.min(8);
    let buf = arg(vm, b, c, 2);
    let off = index(vm, arg(vm, b, c, 3))?;
    let lv = arg(vm, b, c, 4);
    let size = SIZES[kind];
    let total = match buf.is_obj().then(|| &vm.heap.obj(buf.handle()).kind) {
        Some(Kind::Buffer(x)) => x.len(),
        _ => return Err("TypeError: not an ArrayBuffer".into()),
    };
    let bad = || "RangeError: Invalid typed array offset or length".to_string();
    if off % size != 0 || off > total {
        return Err(bad());
    }
    let len = if lv.is_undef() {
        if (total - off) % size != 0 {
            return Err(bad());
        }
        (total - off) / size
    } else {
        let len = index(vm, lv)?;
        if len * size > total - off {
            return Err(bad());
        }
        len
    };
    vm.heap.obj_mut(o.handle()).kind = Kind::Typed {
        buf,
        off: off as u32,
        len: len as u32,
        kind: kind as u8,
    };
    Ok(o)
}
/// `%taInfo(x)`: `[kind, buffer, byteOffset, length]` of a typed array, undefined for anything else
pub(super) fn n_ta_info(vm: &mut Vm, _t: Value, b: usize, c: usize) -> R<Value> {
    let o = arg(vm, b, c, 0);
    if o.is_obj() {
        if let Kind::Typed {
            buf,
            off,
            len,
            kind,
        } = vm.heap.obj(o.handle()).kind
        {
            let v = vec![
                Value::int(kind as i32),
                buf,
                Value::num(off as f64),
                Value::num(len as f64),
            ];
            return Ok(vm.new_array(v));
        }
    }
    Ok(UNDEF)
}

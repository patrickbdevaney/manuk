//! NaN-boxed value: one u64. Doubles are stored as-is (hardware NaNs are all < 0xFFF9<<48);
//! the five tags below sit in the otherwise-unused negative-NaN space.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct Value(pub u64);
const SH: u32 = 48;
const T_INT: u64 = 0xFFF9;
const T_SPEC: u64 = 0xFFFA;
const T_STR: u64 = 0xFFFB;
const T_OBJ: u64 = 0xFFFC;
const T_SYM: u64 = 0xFFFD;
pub const UNDEF: Value = Value(T_SPEC << SH);
pub const NULL: Value = Value((T_SPEC << SH) | 1);
pub const FALSE: Value = Value((T_SPEC << SH) | 2);
pub const TRUE: Value = Value((T_SPEC << SH) | 3);
/// an absent array element (elision); never visible to script: every element read maps it away
pub const HOLE: Value = Value((T_SPEC << SH) | 4);
/// a `let`/`const` binding before its declaration ran; `Op::CheckTdz` turns a read into a ReferenceError
pub const UNINIT: Value = Value((T_SPEC << SH) | 5);
impl Value {
    #[inline(always)]
    pub fn int(i: i32) -> Value {
        Value((T_INT << SH) | (i as u32 as u64))
    }
    #[inline(always)]
    pub fn dbl(d: f64) -> Value {
        if d.is_nan() {
            Value(0x7FF8_0000_0000_0000)
        } else {
            Value(d.to_bits())
        }
    }
    /// double that is integral and fits i32 (and is not -0) is stored as int, so ints keep flowing.
    #[inline(always)]
    pub fn num(d: f64) -> Value {
        // range test first: outside i32 (and NaN) skips the saturating f64->i32 cast entirely
        if d >= -2147483648.0 && d <= 2147483647.0 {
            let i = d as i32;
            if i as f64 == d && (i != 0 || d.to_bits() == 0) {
                return Value::int(i);
            }
        }
        Value::dbl(d)
    }
    #[inline(always)]
    pub fn bool(b: bool) -> Value {
        if b {
            TRUE
        } else {
            FALSE
        }
    }
    #[inline(always)]
    pub fn str(h: u32) -> Value {
        Value((T_STR << SH) | h as u64)
    }
    #[inline(always)]
    pub fn obj(h: u32) -> Value {
        Value((T_OBJ << SH) | h as u64)
    }
    /// a symbol is its property-key atom (see symbol.rs)
    #[inline(always)]
    pub fn sym(atom: u32) -> Value {
        Value((T_SYM << SH) | atom as u64)
    }
    #[inline(always)]
    pub fn is_sym(self) -> bool {
        self.tag() == T_SYM
    }
    #[inline(always)]
    pub fn tag(self) -> u64 {
        self.0 >> SH
    }
    #[inline(always)]
    pub fn is_int(self) -> bool {
        self.tag() == T_INT
    }
    #[inline(always)]
    pub fn is_dbl(self) -> bool {
        self.0 < (T_INT << SH)
    }
    #[inline(always)]
    pub fn is_num(self) -> bool {
        self.0 < (T_SPEC << SH)
    }
    #[inline(always)]
    pub fn is_str(self) -> bool {
        self.tag() == T_STR
    }
    #[inline(always)]
    pub fn is_obj(self) -> bool {
        self.tag() == T_OBJ
    }
    #[inline(always)]
    pub fn as_int(self) -> i32 {
        self.0 as u32 as i32
    }
    #[inline(always)]
    pub fn handle(self) -> u32 {
        self.0 as u32
    }
    #[inline(always)]
    pub fn as_f64(self) -> f64 {
        if self.is_int() {
            self.as_int() as f64
        } else {
            f64::from_bits(self.0)
        }
    }
    #[inline(always)]
    pub fn is_undef(self) -> bool {
        self == UNDEF
    }
    #[inline(always)]
    pub fn is_null(self) -> bool {
        self == NULL
    }
    #[inline(always)]
    pub fn is_heap(self) -> bool {
        self.is_str() || self.is_obj()
    }
}

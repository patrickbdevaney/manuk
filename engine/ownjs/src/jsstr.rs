//! A JavaScript string: a sequence of UTF-16 code units (lone surrogates included). Strings whose units are
//! all below 256 are stored one byte per unit; the form is canonical (`Wide` always holds a unit >= 256), so
//! derived equality and hashing are string equality.
use std::cmp::Ordering;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum JsString {
    Latin1(Vec<u8>),
    Wide(Vec<u16>),
}

/// ECMAScript WhiteSpace and LineTerminator code units (`trim`, StringToNumber, `parseInt`).
pub fn is_space(u: u16) -> bool {
    matches!(
        u,
        0x09..=0x0D | 0x20 | 0xA0 | 0x1680 | 0x2000..=0x200A | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000 | 0xFEFF
    )
}

impl JsString {
    pub fn new() -> JsString {
        JsString::Latin1(Vec::new())
    }
    pub fn with_capacity(n: usize) -> JsString {
        JsString::Latin1(Vec::with_capacity(n))
    }
    pub fn from_units(u: &[u16]) -> JsString {
        if u.iter().all(|&c| c < 256) {
            JsString::Latin1(u.iter().map(|&c| c as u8).collect())
        } else {
            JsString::Wide(u.to_vec())
        }
    }
    #[inline]
    pub fn len(&self) -> usize {
        match self {
            JsString::Latin1(b) => b.len(),
            JsString::Wide(w) => w.len(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// the code unit at `i`
    #[inline]
    pub fn get(&self, i: usize) -> Option<u16> {
        match self {
            JsString::Latin1(b) => b.get(i).map(|&c| c as u16),
            JsString::Wide(w) => w.get(i).copied(),
        }
    }
    pub fn units(&self) -> Vec<u16> {
        match self {
            JsString::Latin1(b) => b.iter().map(|&c| c as u16).collect(),
            JsString::Wide(w) => w.clone(),
        }
    }
    /// code points; a lone surrogate is its own value
    pub fn code_points(&self) -> Vec<u32> {
        char::decode_utf16(self.units())
            .map(|r| r.map_or_else(|e| e.unpaired_surrogate() as u32, |c| c as u32))
            .collect()
    }
    /// for Rust-side text (messages, number parsing): a lone surrogate becomes U+FFFD
    pub fn to_lossy(&self) -> String {
        match self {
            JsString::Latin1(b) if b.is_ascii() => String::from_utf8_lossy(b).into_owned(),
            JsString::Latin1(b) => b.iter().map(|&c| c as char).collect(),
            JsString::Wide(w) => String::from_utf16_lossy(w),
        }
    }
    #[inline]
    pub fn push_str(&mut self, o: &JsString) {
        match (&mut *self, o) {
            (JsString::Latin1(a), JsString::Latin1(b)) => a.extend_from_slice(b),
            (JsString::Wide(a), JsString::Wide(b)) => a.extend_from_slice(b),
            (JsString::Wide(a), JsString::Latin1(b)) => a.extend(b.iter().map(|&c| c as u16)),
            (JsString::Latin1(_), JsString::Wide(b)) => {
                let mut w = self.units();
                w.extend_from_slice(b);
                *self = JsString::Wide(w);
            }
        }
    }
    pub fn push_unit(&mut self, u: u16) {
        match self {
            JsString::Latin1(a) if u < 256 => a.push(u as u8),
            JsString::Wide(a) => a.push(u),
            JsString::Latin1(_) => {
                let mut w = self.units();
                w.push(u);
                *self = JsString::Wide(w);
            }
        }
    }
    /// units `a..b` (the caller keeps `a <= b <= len`)
    pub fn slice(&self, a: usize, b: usize) -> JsString {
        match self {
            JsString::Latin1(x) => JsString::Latin1(x[a..b].to_vec()),
            JsString::Wide(x) => JsString::from_units(&x[a..b]),
        }
    }
    /// first unit index `>= from` where `n` occurs
    pub fn find(&self, n: &JsString, from: usize) -> Option<usize> {
        let (h, n) = (self.units(), n.units());
        if from > h.len() {
            return None;
        }
        if n.is_empty() {
            return Some(from);
        }
        h[from..]
            .windows(n.len())
            .position(|w| w == n.as_slice())
            .map(|i| i + from)
    }
    /// last unit index where `n` occurs
    pub fn rfind(&self, n: &JsString) -> Option<usize> {
        let (h, n) = (self.units(), n.units());
        if n.len() > h.len() {
            return None;
        }
        (0..=h.len() - n.len())
            .rev()
            .find(|&i| h[i..i + n.len()] == n[..])
    }
    pub fn trim(&self) -> JsString {
        let u = self.units();
        let a = u.iter().position(|&c| !is_space(c)).unwrap_or(u.len());
        let b = u.iter().rposition(|&c| !is_space(c)).map_or(a, |i| i + 1);
        self.slice(a, b.max(a))
    }
    /// Unicode case mapping, context rules included (Final_Sigma); lone surrogates pass through
    pub fn map_case(&self, upper: bool) -> JsString {
        let mut out = Vec::with_capacity(self.len());
        let mut run = String::new();
        let flush = |run: &mut String, out: &mut Vec<u16>| {
            let m = if upper {
                run.to_uppercase()
            } else {
                run.to_lowercase()
            };
            out.extend(m.encode_utf16());
            run.clear();
        };
        for r in char::decode_utf16(self.units()) {
            match r {
                Ok(c) => run.push(c),
                Err(e) => {
                    flush(&mut run, &mut out);
                    out.push(e.unpaired_surrogate());
                }
            }
        }
        flush(&mut run, &mut out);
        JsString::from_units(&out)
    }
    /// lexicographic order by code unit (the `<` operator and default `sort`)
    pub fn cmp_units(&self, o: &JsString) -> Ordering {
        match (self, o) {
            (JsString::Latin1(a), JsString::Latin1(b)) => a.cmp(b),
            _ => self.units().cmp(&o.units()),
        }
    }
}

impl Default for JsString {
    fn default() -> JsString {
        JsString::new()
    }
}
impl From<String> for JsString {
    fn from(s: String) -> JsString {
        if s.is_ascii() {
            return JsString::Latin1(s.into_bytes());
        }
        JsString::from(s.as_str())
    }
}
impl From<&str> for JsString {
    fn from(s: &str) -> JsString {
        if s.is_ascii() {
            return JsString::Latin1(s.as_bytes().to_vec());
        }
        JsString::from_units(&s.encode_utf16().collect::<Vec<_>>())
    }
}
impl std::fmt::Display for JsString {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_lossy())
    }
}

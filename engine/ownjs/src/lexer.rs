#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    Num(f64),
    Str(String),
    Ident(String),
    /// (pattern, flags)
    Regex(String, String),
    Kw(&'static str),
    P(&'static str),
    Eof,
}
#[derive(Debug, Clone)]
pub struct Token {
    pub t: Tok,
    pub nl: bool,
}
const KW: &[&str] = &[
    "var",
    "let",
    "const",
    "function",
    "return",
    "if",
    "else",
    "for",
    "while",
    "do",
    "break",
    "continue",
    "true",
    "false",
    "null",
    "this",
    "typeof",
    "throw",
    "try",
    "catch",
    "finally",
    "new",
    "instanceof",
    "in",
    "delete",
    "switch",
    "case",
    "default",
    "void",
    "debugger",
    "undefined_",
];
// longest first
const PUNCT: &[&str] = &[
    ">>>=", "===", "!==", ">>>", "<<=", ">>=", "&&", "||", "==", "!=", "<=", ">=", "++", "--",
    "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<", ">>", "{", "}", "(", ")", "[", "]", ";",
    ",", ".", "?", ":", "=", "<", ">", "+", "-", "*", "/", "%", "&", "|", "^", "!", "~",
];
pub fn lex(src: &str) -> Result<Vec<Token>, String> {
    let b = src.as_bytes();
    let (mut i, mut nl) = (0, false);
    let mut out = vec![];
    while i < b.len() {
        let c = b[i];
        if c == b'\n' || c == b'\r' {
            nl = true;
            i += 1;
            continue;
        }
        if c.is_ascii_whitespace() || c == 0x0b {
            i += 1;
            continue;
        }
        if c >= 0x80 {
            // ES5 white space (U+00A0, U+FEFF, Zs) and the line terminators U+2028 / U+2029
            let u = src[i..].chars().next().unwrap();
            if u == '\u{feff}' || u.is_whitespace() && u != '\u{85}' {
                nl |= u == '\u{2028}' || u == '\u{2029}';
                i += u.len_utf8();
                continue;
            }
        }
        if c == b'/' && b.get(i + 1) == Some(&b'/') {
            i = src[i..]
                .find(['\n', '\r', '\u{2028}', '\u{2029}'])
                .map_or(b.len(), |n| i + n);
            continue;
        }
        if c == b'/' && b.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                if b[i] == b'\n'
                    || b[i] == b'\r'
                    || src.as_bytes()[i..].starts_with("\u{2028}".as_bytes())
                {
                    nl = true;
                }
                i += 1;
            }
            i += 2;
            continue;
        }
        let t;
        if c == b'/' && regex_allowed(&out) {
            let (pat, flags, end) = lex_regex(src, i)?;
            i = end;
            t = Tok::Regex(pat, flags);
        } else if c.is_ascii_digit()
            || (c == b'.' && b.get(i + 1).map_or(false, |d| d.is_ascii_digit()))
        {
            let (n, end) = lex_number(src, i)?;
            i = end;
            t = Tok::Num(n);
        } else if c == b'"' || c == b'\'' {
            let (s, end) = lex_string(src, i)?;
            i = end;
            t = Tok::Str(s);
        } else if c.is_ascii_alphabetic() || c == b'_' || c == b'$' {
            let s = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$') {
                i += 1;
            }
            let w = &src[s..i];
            t = match KW.iter().find(|k| **k == w) {
                Some(k) => Tok::Kw(k),
                None => Tok::Ident(w.to_string()),
            };
        } else {
            let p = PUNCT
                .iter()
                .find(|p| src[i..].starts_with(**p))
                .ok_or_else(|| format!("unexpected character {:?}", c as char))?;
            i += p.len();
            t = Tok::P(p);
        }
        out.push(Token { t, nl });
        nl = false;
    }
    out.push(Token {
        t: Tok::Eof,
        nl: true,
    });
    Ok(out)
}
/// Numeric literal at `src[start]`: decimal, `0x` / `0o` / `0b`, legacy octal (`017`), `_` separators.
/// Returns the value and the end offset.
fn lex_number(src: &str, start: usize) -> Result<(f64, usize), String> {
    let b = src.as_bytes();
    let bad = |e: usize| format!("SyntaxError: bad number {}", &src[start..e.min(src.len())]);
    // consume digits of `radix`, with single separators between two digits
    let digits = |i: &mut usize, radix: u32, sep: bool, out: &mut String| -> bool {
        let mut n = 0;
        while let Some(&c) = b.get(*i) {
            if (c as char).is_digit(radix) {
                out.push(c as char);
                n += 1;
            } else if !(c == b'_'
                && sep
                && n > 0
                && b.get(*i + 1)
                    .map_or(false, |d| (*d as char).is_digit(radix)))
            {
                break;
            }
            *i += 1;
        }
        n > 0
    };
    let mut i = start;
    let mut text = String::new();
    let radix = match (b[i], b.get(i + 1)) {
        (b'0', Some(b'x' | b'X')) => 16,
        (b'0', Some(b'o' | b'O')) => 8,
        (b'0', Some(b'b' | b'B')) => 2,
        _ => 10,
    };
    let value;
    if radix != 10 {
        i += 2;
        if !digits(&mut i, radix, true, &mut text) {
            return Err(bad(i + 1));
        }
        value = text.chars().fold(0.0, |v, c| {
            v * radix as f64 + c.to_digit(radix).unwrap() as f64
        });
    } else if b[i] == b'0' && b.get(i + 1).map_or(false, |d| d.is_ascii_digit()) {
        // legacy `017` is octal unless it contains 8 or 9; no separators, no fraction for the octal form
        digits(&mut i, 10, false, &mut text);
        if text.bytes().all(|d| d < b'8') {
            value = text.bytes().fold(0.0, |v, d| v * 8.0 + (d - b'0') as f64);
        } else {
            i = decimal_tail(b, i, &mut text, &digits, false).ok_or_else(|| bad(i + 2))?;
            value = text.parse().map_err(|_| bad(i))?;
        }
    } else {
        // `0_1` is not a separator position: a lone leading zero takes none
        if b[i] != b'.' {
            let sep = b[i] != b'0';
            digits(&mut i, 10, sep, &mut text);
        }
        i = decimal_tail(b, i, &mut text, &digits, true).ok_or_else(|| bad(i + 2))?;
        value = text.parse().map_err(|_| bad(i))?;
    }
    // a numeric literal may not run into an identifier or another digit (`3in`, `0b12`, `1_`)
    if b.get(i).map_or(false, |c| {
        c.is_ascii_alphanumeric() || *c == b'_' || *c == b'$'
    }) {
        return Err(bad(i + 1));
    }
    Ok((value, i))
}
/// Fraction and exponent of a decimal literal, appended to `text`
fn decimal_tail(
    b: &[u8],
    mut i: usize,
    text: &mut String,
    digits: &dyn Fn(&mut usize, u32, bool, &mut String) -> bool,
    sep: bool,
) -> Option<usize> {
    if b.get(i) == Some(&b'.') {
        text.push('.');
        i += 1;
        digits(&mut i, 10, sep, text);
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        text.push('e');
        i += 1;
        if let Some(&c @ (b'+' | b'-')) = b.get(i) {
            text.push(c as char);
            i += 1;
        }
        if !digits(&mut i, 10, sep, text) {
            return None;
        }
    }
    Some(i)
}
/// String literal at the opening quote `src[start]`. Returns the value and the end offset.
fn lex_string(src: &str, start: usize) -> Result<(String, usize), String> {
    let quote = src.as_bytes()[start] as char;
    let mut it = src[start + 1..].char_indices().peekable();
    let mut s = String::new();
    // exactly `n` hex digits
    let hex =
        |it: &mut std::iter::Peekable<std::str::CharIndices>, n: u32| -> Result<u32, String> {
            let mut v = 0;
            for _ in 0..n {
                let d = it
                    .next()
                    .and_then(|(_, c)| c.to_digit(16))
                    .ok_or("SyntaxError: invalid hexadecimal escape sequence")?;
                v = v * 16 + d;
            }
            Ok(v)
        };
    loop {
        let (at, c) = it.next().ok_or("SyntaxError: unterminated string")?;
        if c == quote {
            return Ok((s, start + 1 + at + 1));
        }
        if c == '\n' || c == '\r' {
            return Err("SyntaxError: unterminated string".into());
        }
        if c != '\\' {
            s.push(c);
            continue;
        }
        let (_, e) = it.next().ok_or("SyntaxError: unterminated string")?;
        match e {
            'n' => s.push('\n'),
            't' => s.push('\t'),
            'r' => s.push('\r'),
            'b' => s.push('\u{8}'),
            'f' => s.push('\u{c}'),
            'v' => s.push('\u{b}'),
            // line continuation contributes nothing
            '\n' | '\u{2028}' | '\u{2029}' => {}
            '\r' => {
                it.next_if(|(_, c)| *c == '\n');
            }
            // `\0` and the legacy (sloppy-mode) octal escapes `\1`..`\377`
            '0'..='7' => {
                let mut v = e as u32 - '0' as u32;
                let more = if v <= 3 { 2 } else { 1 };
                for _ in 0..more {
                    match it.next_if(|(_, c)| c.is_digit(8)) {
                        Some((_, d)) => v = v * 8 + d as u32 - '0' as u32,
                        None => break,
                    }
                }
                s.push(char::from_u32(v).unwrap_or('\u{fffd}'));
            }
            'x' => s.push(char::from_u32(hex(&mut it, 2)?).unwrap_or('\u{fffd}')),
            'u' => {
                let mut v = hex(&mut it, 4)?;
                // a \uD8xx\uDCxx pair is one code point (strings are UTF-8 until FL.J1.d.b)
                if (0xd800..0xdc00).contains(&v) {
                    let mut ahead = it.clone();
                    if ahead.next().map(|x| x.1) == Some('\\')
                        && ahead.next().map(|x| x.1) == Some('u')
                    {
                        if let Ok(lo @ 0xdc00..=0xdfff) = hex(&mut ahead, 4) {
                            v = 0x10000 + ((v - 0xd800) << 10) + (lo - 0xdc00);
                            it = ahead;
                        }
                    }
                }
                s.push(char::from_u32(v).unwrap_or('\u{fffd}'));
            }
            o => s.push(o),
        }
    }
}
/// `/` starts a regex literal unless the previous token can end an expression.
fn regex_allowed(out: &[Token]) -> bool {
    let Some(last) = out.last() else {
        return true;
    };
    let after_dot = out.len() > 1 && out[out.len() - 2].t == Tok::P(".");
    match &last.t {
        Tok::P(p) => !matches!(*p, ")" | "]" | "++" | "--"),
        Tok::Kw(k) => !after_dot && !matches!(*k, "this" | "true" | "false" | "null"),
        _ => false,
    }
}
/// `src[start]` is the opening `/`; returns (pattern, flags, end offset)
fn lex_regex(src: &str, start: usize) -> Result<(String, String, usize), String> {
    let b = src.as_bytes();
    let (mut i, mut in_class) = (start + 1, false);
    loop {
        match b.get(i) {
            None | Some(b'\n') | Some(b'\r') => {
                return Err("unterminated regular expression".into())
            }
            Some(b'\\') => i += 1,
            Some(b'[') => in_class = true,
            Some(b']') => in_class = false,
            Some(b'/') if !in_class => break,
            _ => {}
        }
        i += 1;
    }
    let pat = src[start + 1..i].to_string();
    i += 1;
    let f = i;
    while i < b.len() && b[i].is_ascii_alphabetic() {
        i += 1;
    }
    Ok((pat, src[f..i].to_string(), i))
}

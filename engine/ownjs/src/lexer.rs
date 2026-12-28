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
        if c == b'\n' {
            nl = true;
            i += 1;
            continue;
        }
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == b'/' && b.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                if b[i] == b'\n' {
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
            let s = i;
            if c == b'0' && matches!(b.get(i + 1), Some(b'x') | Some(b'X')) {
                i += 2;
                while i < b.len() && b[i].is_ascii_hexdigit() {
                    i += 1;
                }
                t = Tok::Num(
                    u64::from_str_radix(&src[s + 2..i], 16).map_err(|e| e.to_string())? as f64,
                );
            } else {
                while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
                    i += 1;
                }
                if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
                    i += 1;
                    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
                        i += 1;
                    }
                    while i < b.len() && b[i].is_ascii_digit() {
                        i += 1;
                    }
                }
                t = Tok::Num(
                    src[s..i]
                        .parse::<f64>()
                        .map_err(|_| format!("bad number {}", &src[s..i]))?,
                );
            }
        } else if c == b'"' || c == b'\'' {
            i += 1;
            let mut s = String::new();
            loop {
                let ch = *b.get(i).ok_or("unterminated string")?;
                if ch == c {
                    i += 1;
                    break;
                }
                if ch == b'\\' {
                    i += 1;
                    match *b.get(i).ok_or("bad escape")? {
                        b'n' => s.push('\n'),
                        b't' => s.push('\t'),
                        b'r' => s.push('\r'),
                        b'0' => s.push('\0'),
                        b'b' => s.push('\u{8}'),
                        b'f' => s.push('\u{c}'),
                        b'v' => s.push('\u{b}'),
                        b'x' => {
                            let h = src.get(i + 1..i + 3).ok_or("bad \\x")?;
                            s.push(u8::from_str_radix(h, 16).map_err(|e| e.to_string())? as char);
                            i += 2;
                        }
                        b'u' => {
                            let h = src.get(i + 1..i + 5).ok_or("bad \\u")?;
                            s.push(
                                char::from_u32(
                                    u32::from_str_radix(h, 16).map_err(|e| e.to_string())?,
                                )
                                .unwrap_or('\u{fffd}'),
                            );
                            i += 4;
                        }
                        o => s.push(o as char),
                    }
                    i += 1;
                } else {
                    let ch_s = src[i..].chars().next().unwrap();
                    s.push(ch_s);
                    i += ch_s.len_utf8();
                }
            }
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

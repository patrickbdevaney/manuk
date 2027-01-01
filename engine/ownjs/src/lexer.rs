use crate::jsstr::JsString;

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    Num(f64),
    Str(JsString),
    Ident(String),
    /// `#name`, including the `#`
    Private(String),
    /// a reserved word spelled with a `\u` escape: a valid property name, never a keyword or binding
    EscKw(&'static str),
    /// (pattern, flags)
    Regex(String, String),
    Template(Box<Template>),
    Kw(&'static str),
    P(&'static str),
    Eof,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Template {
    /// `None`: the part has an escape that is only allowed (as `undefined`) in a tagged template
    pub cooked: Vec<Option<JsString>>,
    pub raw: Vec<JsString>,
    /// the tokens of each `${...}`, ending in `Eof`
    pub subs: Vec<Vec<Token>>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub t: Tok,
    pub nl: bool,
    /// an identifier spelled with `\u` escapes: it cannot be `static`, `get`, `set` or `async`
    pub esc: bool,
    /// a legacy octal literal or escape (`017`, `08`, `"\1"`, `"\8"`): an early error in strict code
    pub legacy: bool,
}
fn keyword(w: &str) -> Option<&'static str> {
    Some(match w {
        "var" => "var",
        "let" => "let",
        "const" => "const",
        "function" => "function",
        "return" => "return",
        "if" => "if",
        "else" => "else",
        "for" => "for",
        "while" => "while",
        "do" => "do",
        "break" => "break",
        "continue" => "continue",
        "true" => "true",
        "false" => "false",
        "null" => "null",
        "this" => "this",
        "typeof" => "typeof",
        "throw" => "throw",
        "try" => "try",
        "catch" => "catch",
        "finally" => "finally",
        "new" => "new",
        "instanceof" => "instanceof",
        "in" => "in",
        "delete" => "delete",
        "switch" => "switch",
        "case" => "case",
        "default" => "default",
        "void" => "void",
        "debugger" => "debugger",
        "with" => "with",
        "class" => "class",
        "extends" => "extends",
        "super" => "super",
        "undefined_" => "undefined_",
        _ => return None,
    })
}
/// the longest punctuator that starts `s`
fn punct(s: &[u8]) -> Option<&'static str> {
    let at = |i: usize| s.get(i).copied().unwrap_or(0);
    Some(match (at(0), at(1), at(2), at(3)) {
        (b'>', b'>', b'>', b'=') => ">>>=",
        (b'.', b'.', b'.', _) => "...",
        (b'=', b'=', b'=', _) => "===",
        (b'!', b'=', b'=', _) => "!==",
        (b'>', b'>', b'>', _) => ">>>",
        (b'<', b'<', b'=', _) => "<<=",
        (b'>', b'>', b'=', _) => ">>=",
        (b'=', b'>', _, _) => "=>",
        (b'&', b'&', _, _) => "&&",
        (b'|', b'|', _, _) => "||",
        (b'=', b'=', _, _) => "==",
        (b'!', b'=', _, _) => "!=",
        (b'<', b'=', _, _) => "<=",
        (b'>', b'=', _, _) => ">=",
        (b'+', b'+', _, _) => "++",
        (b'-', b'-', _, _) => "--",
        (b'+', b'=', _, _) => "+=",
        (b'-', b'=', _, _) => "-=",
        (b'*', b'=', _, _) => "*=",
        (b'/', b'=', _, _) => "/=",
        (b'%', b'=', _, _) => "%=",
        (b'&', b'=', _, _) => "&=",
        (b'|', b'=', _, _) => "|=",
        (b'^', b'=', _, _) => "^=",
        (b'<', b'<', _, _) => "<<",
        (b'>', b'>', _, _) => ">>",
        (b'{', _, _, _) => "{",
        (b'}', _, _, _) => "}",
        (b'(', _, _, _) => "(",
        (b')', _, _, _) => ")",
        (b'[', _, _, _) => "[",
        (b']', _, _, _) => "]",
        (b';', _, _, _) => ";",
        (b',', _, _, _) => ",",
        (b'.', _, _, _) => ".",
        (b'?', _, _, _) => "?",
        (b':', _, _, _) => ":",
        (b'=', _, _, _) => "=",
        (b'<', _, _, _) => "<",
        (b'>', _, _, _) => ">",
        (b'+', _, _, _) => "+",
        (b'-', _, _, _) => "-",
        (b'*', _, _, _) => "*",
        (b'/', _, _, _) => "/",
        (b'%', _, _, _) => "%",
        (b'&', _, _, _) => "&",
        (b'|', _, _, _) => "|",
        (b'^', _, _, _) => "^",
        (b'!', _, _, _) => "!",
        (b'~', _, _, _) => "~",
        _ => return None,
    })
}
pub fn lex(src: &str) -> Result<Vec<Token>, String> {
    Ok(lex_from(src, 0, false)?.0)
}
/// Tokens from `src[start]`. With `sub`, stop at the `}` that closes a template substitution and return its offset.
fn lex_from(src: &str, start: usize, sub: bool) -> Result<(Vec<Token>, usize), String> {
    let b = src.as_bytes();
    let (mut i, mut nl, mut depth) = (start, false, 0usize);
    // ~8 source bytes per token; growing from empty re-copies the whole stream a dozen times
    let mut out = Vec::with_capacity(if sub { 8 } else { b.len() / 8 + 8 });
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
        if sub && c == b'}' && depth == 0 {
            out.push(Token {
                t: Tok::Eof,
                nl: true,
                esc: false,
                legacy: false,
            });
            return Ok((out, i));
        }
        let t;
        let (mut esc, mut legacy) = (false, false);
        if c == b'`' {
            let (tpl, end) = lex_template(src, i)?;
            i = end;
            t = Tok::Template(Box::new(tpl));
        } else if c == b'/' && regex_allowed(&out) {
            let (pat, flags, end) = lex_regex(src, i)?;
            i = end;
            t = Tok::Regex(pat, flags);
        } else if c.is_ascii_digit()
            || (c == b'.' && b.get(i + 1).map_or(false, |d| d.is_ascii_digit()))
        {
            let (n, end) = lex_number(src, i)?;
            legacy = c == b'0' && b.get(i + 1).map_or(false, |d| d.is_ascii_digit());
            i = end;
            t = Tok::Num(n);
        } else if c == b'"' || c == b'\'' {
            let (s, end) = lex_string(src, i)?;
            // `esc` on a string: a directive spelled with a backslash is never `use strict`
            let raw = &b[i..end];
            esc = raw.contains(&b'\\');
            legacy = legacy_escape(raw);
            i = end;
            t = Tok::Str(s);
        } else if c == b'#' {
            let (w, _, end) = lex_ident(src, i + 1)?;
            i = end;
            t = Tok::Private(format!("#{}", w));
        } else if c.is_ascii_alphabetic() || matches!(c, b'_' | b'$' | b'\\') || c >= 0x80 {
            let (w, escaped, end) = lex_ident(src, i)?;
            i = end;
            esc = escaped;
            t = match keyword(&w) {
                Some(k) if escaped => Tok::EscKw(k),
                Some(k) => Tok::Kw(k),
                None => Tok::Ident(w),
            };
        } else {
            let p =
                punct(&b[i..]).ok_or_else(|| format!("unexpected character {:?}", c as char))?;
            i += p.len();
            match p {
                "{" => depth += 1,
                "}" => depth = depth.saturating_sub(1),
                _ => {}
            }
            t = Tok::P(p);
        }
        out.push(Token { t, nl, esc, legacy });
        nl = false;
    }
    if sub {
        return Err("SyntaxError: unterminated template literal".into());
    }
    out.push(Token {
        t: Tok::Eof,
        nl: true,
        esc: false,
        legacy: false,
    });
    Ok((out, i))
}
/// `\1`..`\9`, or `\0` followed by a digit, in the source of a string literal
fn legacy_escape(raw: &[u8]) -> bool {
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'\\' {
            match raw.get(i + 1) {
                Some(b'1'..=b'9') => return true,
                Some(b'0') if raw.get(i + 2).map_or(false, |d| d.is_ascii_digit()) => return true,
                _ => i += 1,
            }
        }
        i += 1;
    }
    false
}
/// Template literal at the opening backquote `src[start]`. Returns it and the end offset.
fn lex_template(src: &str, start: usize) -> Result<(Template, usize), String> {
    let mut t = Template {
        cooked: vec![],
        raw: vec![],
        subs: vec![],
    };
    let mut at = start + 1;
    loop {
        let mut it = src[at..].char_indices().peekable();
        let (mut cooked, mut bad) = (JsString::new(), false);
        let (end, more) = loop {
            let (i, c) = it
                .next()
                .ok_or("SyntaxError: unterminated template literal")?;
            match c {
                '`' => break (i, false),
                '$' if it.next_if(|x| x.1 == '{').is_some() => break (i, true),
                '\r' => {
                    it.next_if(|x| x.1 == '\n');
                    push_char(&mut cooked, '\n');
                }
                '\\' => {
                    let (_, e) = it
                        .next()
                        .ok_or("SyntaxError: unterminated template literal")?;
                    let after = it.clone();
                    // legacy octal escapes are not allowed in templates
                    let octal = e.is_digit(10)
                        && (e != '0' || it.peek().map_or(false, |x| x.1.is_ascii_digit()));
                    if octal || escape(&mut it, e, &mut cooked).is_err() {
                        bad = true;
                        it = after;
                    }
                }
                c => push_char(&mut cooked, c),
            }
        };
        let mut raw = JsString::new();
        for c in src[at..at + end]
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .chars()
        {
            push_char(&mut raw, c);
        }
        t.raw.push(raw);
        t.cooked.push((!bad).then_some(cooked));
        if !more {
            return Ok((t, at + end + 1));
        }
        let (toks, close) = lex_from(src, at + end + 2, true)?;
        t.subs.push(toks);
        at = close + 1;
    }
}
fn push_char(s: &mut JsString, c: char) {
    for &u in c.encode_utf16(&mut [0; 2]).iter() {
        s.push_unit(u);
    }
}
/// ID_Start / ID_Continue, approximated with the Unicode properties std exposes (plus Other_ID_Start and
/// the combining-mark and connector blocks).
fn id_start(c: char) -> bool {
    c.is_alphabetic()
        || matches!(
            c,
            '$' | '_' | '\u{2118}' | '\u{212e}' | '\u{309b}' | '\u{309c}'
        )
}
fn id_part(c: char) -> bool {
    id_start(c)
        || c.is_alphanumeric()
        || matches!(c,
            '\u{200c}' | '\u{200d}' | '\u{300}'..='\u{36f}' | '\u{483}'..='\u{487}' | '\u{591}'..='\u{5bd}'
            | '\u{610}'..='\u{61a}' | '\u{64b}'..='\u{669}' | '\u{900}'..='\u{963}' | '\u{1ab0}'..='\u{1aff}'
            | '\u{1dc0}'..='\u{1dff}' | '\u{203f}' | '\u{2040}' | '\u{2054}' | '\u{20d0}'..='\u{20ff}'
            | '\u{3099}' | '\u{309a}' | '\u{fe20}'..='\u{fe2f}' | '\u{fe33}' | '\u{fe34}' | '\u{fe4d}'..='\u{fe4f}'
            | '\u{ff3f}' | '\u{e0100}'..='\u{e01ef}')
}
/// IdentifierName at `src[start]`, with `\uXXXX` / `\u{...}` escapes. Returns (name, had an escape, end).
fn lex_ident(src: &str, start: usize) -> Result<(String, bool, usize), String> {
    // plain ASCII names (nearly all of them) are one slice
    let b = src.as_bytes();
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$';
    if b.get(start)
        .map_or(false, |&c| word(c) && !c.is_ascii_digit())
    {
        let mut end = start + 1;
        while b.get(end).map_or(false, |&c| word(c)) {
            end += 1;
        }
        if b.get(end).map_or(true, |&c| c < 0x80 && c != b'\\') {
            return Ok((src[start..end].to_string(), false, end));
        }
    }
    let mut name = String::new();
    let (mut i, mut escaped) = (start, false);
    loop {
        let Some(mut c) = src[i..].chars().next() else {
            break;
        };
        let mut next = i + c.len_utf8();
        if c == '\\' {
            let bad = "SyntaxError: invalid escape sequence in identifier";
            let mut it = src[next..].char_indices().peekable();
            if it.next().map(|x| x.1) != Some('u') {
                return Err(bad.into());
            }
            let v = unicode_escape(&mut it)?;
            c = char::from_u32(v).ok_or(bad)?;
            if !(if name.is_empty() {
                id_start(c)
            } else {
                id_part(c)
            }) {
                return Err(bad.into());
            }
            next += it.peek().map_or(src.len() - next, |x| x.0);
            escaped = true;
        } else if !(if name.is_empty() {
            id_start(c)
        } else {
            id_part(c)
        }) {
            break;
        }
        name.push(c);
        i = next;
    }
    if name.is_empty() {
        let c = src[start..].chars().next().unwrap_or(' ');
        return Err(format!("SyntaxError: unexpected character {:?}", c));
    }
    Ok((name, escaped, i))
}
type Chars<'a> = std::iter::Peekable<std::str::CharIndices<'a>>;
/// exactly `n` hex digits
fn hex(it: &mut Chars, n: u32) -> Result<u32, String> {
    let mut v = 0;
    for _ in 0..n {
        let d = it
            .next()
            .and_then(|(_, c)| c.to_digit(16))
            .ok_or("SyntaxError: invalid hexadecimal escape sequence")?;
        v = v * 16 + d;
    }
    Ok(v)
}
/// what follows `\u`: `XXXX` (one code unit) or `{X...}` (a code point up to 0x10FFFF)
fn unicode_escape(it: &mut Chars) -> Result<u32, String> {
    if it.next_if(|x| x.1 == '{').is_none() {
        return hex(it, 4);
    }
    let bad = "SyntaxError: invalid Unicode escape sequence";
    let (mut v, mut n) = (0u32, 0);
    loop {
        let (_, c) = it.next().ok_or(bad)?;
        if c == '}' && n > 0 {
            return Ok(v);
        }
        v = v * 16 + c.to_digit(16).ok_or(bad)?;
        n += 1;
        if v > 0x10ffff {
            return Err(bad.into());
        }
    }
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
fn lex_string(src: &str, start: usize) -> Result<(JsString, usize), String> {
    let quote = src.as_bytes()[start] as char;
    let mut it = src[start + 1..].char_indices().peekable();
    let mut s = JsString::new();
    loop {
        let (at, c) = it.next().ok_or("SyntaxError: unterminated string")?;
        if c == quote {
            return Ok((s, start + 1 + at + 1));
        }
        if c == '\n' || c == '\r' {
            return Err("SyntaxError: unterminated string".into());
        }
        if c != '\\' {
            push_char(&mut s, c);
            continue;
        }
        let (_, e) = it.next().ok_or("SyntaxError: unterminated string")?;
        escape(&mut it, e, &mut s)?;
    }
}
/// the escape sequence whose first character after the backslash is `e`
fn escape(it: &mut Chars, e: char, s: &mut JsString) -> Result<(), String> {
    match e {
        'n' => s.push_unit(10),
        't' => s.push_unit(9),
        'r' => s.push_unit(13),
        'b' => s.push_unit(8),
        'f' => s.push_unit(12),
        'v' => s.push_unit(11),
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
            s.push_unit(v as u16);
        }
        'x' => s.push_unit(hex(it, 2)? as u16),
        'u' => {
            let v = unicode_escape(it)?;
            // a `\uXXXX` escape may be a lone surrogate: it is kept as that code unit
            match char::from_u32(v) {
                Some(c) => push_char(s, c),
                None => s.push_unit(v as u16),
            }
        }
        o => push_char(s, o),
    }
    Ok(())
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

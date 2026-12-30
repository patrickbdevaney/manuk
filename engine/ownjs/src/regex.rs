//! Backtracking regular-expression engine for ownjs (FL.D1.1.a.d): flags g i m s u y, classes, anchors,
//! greedy/lazy quantifiers, captures, backreferences and lookahead. Page text is untrusted (I6): the
//! matcher uses an explicit backtrack stack (no recursion on input length), every unit of work is
//! charged to a step budget, and pattern nesting / program size are capped. Exceeding a cap is an
//! error, never a hang. Matching is over UTF-16 code units, so indices are JS indices.
//! Not supported (SyntaxError): named groups, lookbehind, flags d and v, \p{..}.

const MAX_PATTERN: usize = 100_000;
const MAX_NEST: usize = 200;
const MAX_PROG: usize = 100_000;
const MAX_STACK: usize = 2_000_000;
const NONE: usize = usize::MAX;

#[derive(Clone, Copy, Default)]
pub struct Flags {
    pub global: bool,
    pub ignore_case: bool,
    pub multiline: bool,
    pub dot_all: bool,
    pub unicode: bool,
    pub sticky: bool,
}
pub fn parse_flags(s: &str) -> Result<Flags, String> {
    let mut f = Flags::default();
    for c in s.chars() {
        let slot = match c {
            'g' => &mut f.global,
            'i' => &mut f.ignore_case,
            'm' => &mut f.multiline,
            's' => &mut f.dot_all,
            'u' => &mut f.unicode,
            'y' => &mut f.sticky,
            _ => {
                return Err(format!(
                    "SyntaxError: Invalid regular expression flags '{}'",
                    s
                ))
            }
        };
        if *slot {
            return Err(format!(
                "SyntaxError: Invalid regular expression flags '{}'",
                s
            ));
        }
        *slot = true;
    }
    Ok(f)
}

/// sorted-or-not list of inclusive code point ranges
struct Set {
    neg: bool,
    ranges: Vec<(u32, u32)>,
}
#[derive(Clone, Copy)]
enum Atom {
    Char(u32),
    Any,
    Set(u32),
}
enum Node {
    Atom(Atom),
    Start,
    End,
    WordB(bool),
    Group(Box<Node>, Option<usize>),
    Seq(Vec<Node>),
    Alt(Vec<Node>),
    Repeat {
        node: Box<Node>,
        min: u32,
        max: Option<u32>,
        greedy: bool,
        caps: (usize, usize),
    },
    Look(bool, Box<Node>),
    Backref(usize),
}
#[derive(Clone, Copy)]
enum Inst {
    One(Atom),
    Start,
    End,
    WordB(bool),
    /// try the first target, backtrack into the second
    Split(u32, u32),
    Jmp(u32),
    Save(u32),
    /// fail if no input was consumed since the matching `Save` (empty loop iteration)
    Progress(u32),
    Reset(u32, u32),
    /// quantified single-unit atom: one backtrack entry however long the run
    Run {
        atom: Atom,
        min: u32,
        max: u32,
        greedy: bool,
    },
    /// body follows, ends in Match; the field is where to continue afterwards
    Look(bool, u32),
    Backref(u32),
    Match,
}

pub struct Regex {
    prog: Vec<Inst>,
    sets: Vec<Set>,
    ncaps: usize,
    nslots: usize,
    pub flags: Flags,
}

fn builtin_set(c: char) -> Vec<(u32, u32)> {
    let r: &[(u32, u32)] = match c.to_ascii_lowercase() {
        'd' => &[(48, 57)],
        'w' => &[(48, 57), (65, 90), (95, 95), (97, 122)],
        _ => &[
            (9, 13),
            (32, 32),
            (160, 160),
            (0x1680, 0x1680),
            (0x2000, 0x200A),
            (0x2028, 0x2029),
            (0x202F, 0x202F),
            (0x205F, 0x205F),
            (0x3000, 0x3000),
            (0xFEFF, 0xFEFF),
        ],
    };
    if c.is_ascii_lowercase() {
        return r.to_vec();
    }
    let mut out = vec![];
    let mut lo = 0;
    for &(a, b) in r {
        if a > lo {
            out.push((lo, a - 1));
        }
        lo = b + 1;
    }
    out.push((lo, 0x10FFFF));
    out
}

struct Parser {
    p: Vec<u32>,
    i: usize,
    unicode: bool,
    total_caps: usize,
    ncaps: usize,
    depth: usize,
    sets: Vec<Set>,
}
type P<T> = Result<T, &'static str>;
impl Parser {
    fn peek(&self) -> Option<char> {
        self.p
            .get(self.i)
            .map(|c| char::from_u32(*c).unwrap_or('\u{fffd}'))
    }
    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn alt(&mut self) -> P<Node> {
        let mut alts = vec![self.seq()?];
        while self.eat('|') {
            alts.push(self.seq()?);
        }
        Ok(if alts.len() == 1 {
            alts.pop().unwrap()
        } else {
            Node::Alt(alts)
        })
    }
    fn seq(&mut self) -> P<Node> {
        let mut v = vec![];
        while !matches!(self.peek(), None | Some('|') | Some(')')) {
            let before = self.ncaps;
            let atom = self.atom()?;
            let q = self.quantifier()?;
            v.push(match q {
                None => atom,
                Some((min, max)) => {
                    if matches!(atom, Node::Start | Node::End | Node::WordB(_)) {
                        return Err("Nothing to repeat");
                    }
                    let greedy = !self.eat('?');
                    Node::Repeat {
                        node: Box::new(atom),
                        min,
                        max,
                        greedy,
                        caps: (before, self.ncaps),
                    }
                }
            });
        }
        Ok(Node::Seq(v))
    }
    fn number(&mut self) -> Option<u32> {
        let mut n: Option<u32> = None;
        while let Some(d) = self.peek().and_then(|c| c.to_digit(10)) {
            n = Some(n.unwrap_or(0).saturating_mul(10).saturating_add(d));
            self.i += 1;
        }
        n
    }
    /// `{n}` / `{n,}` / `{n,m}` at the cursor; anything else leaves the cursor alone (`{` is literal)
    fn brace(&mut self) -> Option<(u32, Option<u32>)> {
        let save = self.i;
        if self.eat('{') {
            if let Some(min) = self.number() {
                let max = if self.eat(',') {
                    self.number()
                } else {
                    Some(min)
                };
                if self.eat('}') {
                    return Some((min, max));
                }
            }
        }
        self.i = save;
        None
    }
    fn quantifier(&mut self) -> P<Option<(u32, Option<u32>)>> {
        let q = if self.eat('*') {
            (0, None)
        } else if self.eat('+') {
            (1, None)
        } else if self.eat('?') {
            (0, Some(1))
        } else if let Some(q) = self.brace() {
            q
        } else {
            return Ok(None);
        };
        if q.1.map_or(false, |m| m < q.0) {
            return Err("numbers out of order in {} quantifier");
        }
        Ok(Some(q))
    }
    fn atom(&mut self) -> P<Node> {
        let c = self.p[self.i];
        self.i += 1;
        Ok(match char::from_u32(c).unwrap_or('\u{fffd}') {
            '^' => Node::Start,
            '$' => Node::End,
            '.' => Node::Atom(Atom::Any),
            '*' | '+' | '?' => return Err("Nothing to repeat"),
            '{' => {
                self.i -= 1;
                if self.brace().is_some() {
                    return Err("Nothing to repeat");
                }
                self.i += 1;
                Node::Atom(Atom::Char(c))
            }
            '(' => {
                self.depth += 1;
                if self.depth > MAX_NEST {
                    return Err("too deeply nested");
                }
                let mut look = None;
                let mut cap = None;
                if self.eat('?') {
                    if self.eat('=') {
                        look = Some(false);
                    } else if self.eat('!') {
                        look = Some(true);
                    } else if !self.eat(':') {
                        return Err("Invalid group");
                    }
                } else {
                    self.ncaps += 1;
                    cap = Some(self.ncaps);
                }
                let body = self.alt()?;
                if !self.eat(')') {
                    return Err("Unterminated group");
                }
                self.depth -= 1;
                match look {
                    Some(neg) => Node::Look(neg, Box::new(body)),
                    None => Node::Group(Box::new(body), cap),
                }
            }
            ')' => return Err("Unmatched ')'"),
            '[' => self.class()?,
            '\\' => match self.peek() {
                None => return Err("\\ at end of pattern"),
                Some('b') => {
                    self.i += 1;
                    Node::WordB(false)
                }
                Some('B') => {
                    self.i += 1;
                    Node::WordB(true)
                }
                Some('1'..='9') => {
                    let save = self.i;
                    let n = self.number().unwrap() as usize;
                    if n <= self.total_caps {
                        Node::Backref(n)
                    } else if self.unicode {
                        return Err("Invalid escape");
                    } else {
                        self.i = save;
                        self.escape_node()?
                    }
                }
                _ => self.escape_node()?,
            },
            _ => Node::Atom(Atom::Char(c)),
        })
    }
    fn escape_node(&mut self) -> P<Node> {
        Ok(match self.escape(false)? {
            Ok(c) => Node::Atom(Atom::Char(c)),
            Err(ranges) => Node::Atom(self.set(false, ranges)),
        })
    }
    fn set(&mut self, neg: bool, ranges: Vec<(u32, u32)>) -> Atom {
        self.sets.push(Set { neg, ranges });
        Atom::Set((self.sets.len() - 1) as u32)
    }
    fn hex(&mut self, n: usize) -> Option<u32> {
        let mut v = 0;
        for k in 0..n {
            let d = char::from_u32(*self.p.get(self.i + k)?)?.to_digit(16)?;
            v = v * 16 + d;
        }
        self.i += n;
        Some(v)
    }
    /// after a backslash: Ok(code point) or Err(ranges of a class escape)
    fn escape(&mut self, in_class: bool) -> P<Result<u32, Vec<(u32, u32)>>> {
        let c = *self.p.get(self.i).ok_or("\\ at end of pattern")?;
        self.i += 1;
        let ch = char::from_u32(c).unwrap_or('\u{fffd}');
        Ok(Ok(match ch {
            'd' | 'D' | 's' | 'S' | 'w' | 'W' => return Ok(Err(builtin_set(ch))),
            'n' => 10,
            'r' => 13,
            't' => 9,
            'f' => 12,
            'v' => 11,
            'b' if in_class => 8,
            '0'..='7' => {
                // \0 and (without u) legacy octal
                let mut v = c - 48;
                if !self.unicode {
                    while let Some(d) = self.peek().and_then(|c| c.to_digit(8)) {
                        if v * 8 + d > 255 {
                            break;
                        }
                        v = v * 8 + d;
                        self.i += 1;
                    }
                }
                v
            }
            'x' => self.hex(2).unwrap_or('x' as u32),
            'u' => {
                if self.unicode && self.eat('{') {
                    let mut v: u32 = 0;
                    while let Some(d) = self.peek().and_then(|c| c.to_digit(16)) {
                        v = v.saturating_mul(16).saturating_add(d);
                        self.i += 1;
                    }
                    if !self.eat('}') || v > 0x10FFFF {
                        return Err("Invalid Unicode escape");
                    }
                    v
                } else {
                    self.hex(4).unwrap_or('u' as u32)
                }
            }
            'c' => match self.peek().filter(|c| c.is_ascii_alphabetic()) {
                Some(l) => {
                    self.i += 1;
                    l as u32 % 32
                }
                None => {
                    self.i -= 1;
                    '\\' as u32
                }
            },
            'p' | 'P' if self.unicode => return Err("\\p{..} is not supported"),
            'k' => return Err("named groups are not supported"),
            _ => c,
        }))
    }
    fn class_atom(&mut self) -> P<Result<u32, Vec<(u32, u32)>>> {
        let c = *self.p.get(self.i).ok_or("Unterminated character class")?;
        self.i += 1;
        if c == '\\' as u32 {
            self.escape(true)
        } else {
            Ok(Ok(c))
        }
    }
    fn class(&mut self) -> P<Node> {
        let neg = self.eat('^');
        let mut r = vec![];
        loop {
            if self.eat(']') {
                break;
            }
            let a = self.class_atom()?;
            if self.peek() == Some('-') && self.p.get(self.i + 1).map_or(false, |c| *c != 93) {
                self.i += 1;
                let b = self.class_atom()?;
                match (a, b) {
                    (Ok(a), Ok(b)) => {
                        if b < a {
                            return Err("Range out of order in character class");
                        }
                        r.push((a, b));
                    }
                    (a, b) => {
                        // a class escape as a range end: all three are members
                        for x in [a, Ok('-' as u32), b] {
                            match x {
                                Ok(c) => r.push((c, c)),
                                Err(s) => r.extend(s),
                            }
                        }
                    }
                }
            } else {
                match a {
                    Ok(c) => r.push((c, c)),
                    Err(s) => r.extend(s),
                }
            }
        }
        Ok(Node::Atom(self.set(neg, r)))
    }
}

/// `x` and `(?:x)` for a single-unit x: quantifying it needs one backtrack entry, not one per unit
fn bare_atom(n: &Node) -> Option<Atom> {
    match n {
        Node::Atom(a) => Some(*a),
        Node::Group(b, None) => bare_atom(b),
        Node::Seq(v) if v.len() == 1 => bare_atom(&v[0]),
        _ => None,
    }
}

struct Compiler {
    prog: Vec<Inst>,
    nslots: usize,
    unicode: bool,
}
impl Compiler {
    fn emit(&mut self, i: Inst) -> P<usize> {
        if self.prog.len() >= MAX_PROG {
            return Err("regular expression too large");
        }
        self.prog.push(i);
        Ok(self.prog.len() - 1)
    }
    fn split(&mut self, at: usize, body: usize, exit: usize, greedy: bool) {
        let (b, e) = (body as u32, exit as u32);
        self.prog[at] = if greedy {
            Inst::Split(b, e)
        } else {
            Inst::Split(e, b)
        };
    }
    fn node(&mut self, n: Node) -> P<()> {
        match n {
            Node::Atom(a) => {
                self.emit(Inst::One(a))?;
            }
            Node::Start => {
                self.emit(Inst::Start)?;
            }
            Node::End => {
                self.emit(Inst::End)?;
            }
            Node::WordB(neg) => {
                self.emit(Inst::WordB(neg))?;
            }
            Node::Backref(k) => {
                self.emit(Inst::Backref(k as u32))?;
            }
            Node::Group(b, None) => self.node(*b)?,
            Node::Group(b, Some(k)) => {
                self.emit(Inst::Save(2 * k as u32))?;
                self.node(*b)?;
                self.emit(Inst::Save(2 * k as u32 + 1))?;
            }
            Node::Seq(v) => {
                for x in v {
                    self.node(x)?;
                }
            }
            Node::Alt(v) => {
                let n = v.len();
                let mut jumps = vec![];
                for (k, x) in v.into_iter().enumerate() {
                    if k + 1 < n {
                        let s = self.emit(Inst::Jmp(0))?;
                        self.node(x)?;
                        jumps.push(self.emit(Inst::Jmp(0))?);
                        let next = self.prog.len();
                        self.split(s, s + 1, next, true);
                    } else {
                        self.node(x)?;
                    }
                }
                let end = self.prog.len() as u32;
                for j in jumps {
                    self.prog[j] = Inst::Jmp(end);
                }
            }
            Node::Look(neg, b) => {
                let at = self.emit(Inst::Look(neg, 0))?;
                self.node(*b)?;
                self.emit(Inst::Match)?;
                self.prog[at] = Inst::Look(neg, self.prog.len() as u32);
            }
            Node::Repeat {
                node,
                min,
                max,
                greedy,
                caps,
            } => {
                if let Some(a) = bare_atom(&node) {
                    if !self.unicode {
                        self.emit(Inst::Run {
                            atom: a,
                            min,
                            max: max.unwrap_or(u32::MAX),
                            greedy,
                        })?;
                        return Ok(());
                    }
                }
                self.repeat(*node, min, max, greedy, caps)?;
            }
        }
        Ok(())
    }
    /// general quantifier: the body is emitted once per mandatory / optional copy
    fn repeat(
        &mut self,
        node: Node,
        min: u32,
        max: Option<u32>,
        greedy: bool,
        caps: (usize, usize),
    ) -> P<()> {
        if min > 1000 || max.map_or(false, |m| m - min > 1000) {
            return Err("regular expression too large");
        }
        let reset = Inst::Reset(2 * caps.0 as u32 + 2, 2 * caps.1 as u32 + 2);
        let mark = self.nslots as u32;
        self.nslots += 1;
        // the body is re-emitted from a shared instruction slice, so nested quantifiers stay linear
        let skip = self.emit(Inst::Jmp(0))?;
        let from = self.prog.len();
        self.node(node)?;
        let body: Vec<Inst> = self.prog.split_off(from);
        self.prog.truncate(skip);
        let copy = |c: &mut Compiler| -> P<()> {
            if caps.1 > caps.0 {
                c.emit(reset)?;
            }
            // jump targets are absolute: relocate them by the distance this copy moved
            let delta = c.prog.len() as isize - from as isize;
            let mv = |t: u32| (t as isize + delta) as u32;
            for ins in &body {
                c.emit(match *ins {
                    Inst::Split(a, b) => Inst::Split(mv(a), mv(b)),
                    Inst::Jmp(a) => Inst::Jmp(mv(a)),
                    Inst::Look(n, a) => Inst::Look(n, mv(a)),
                    x => x,
                })?;
            }
            Ok(())
        };
        for _ in 0..min {
            copy(self)?;
        }
        match max {
            None => {
                let s = self.emit(Inst::Jmp(0))?;
                self.emit(Inst::Save(mark))?;
                copy(self)?;
                self.emit(Inst::Progress(mark))?;
                self.emit(Inst::Jmp(s as u32))?;
                let end = self.prog.len();
                self.split(s, s + 1, end, greedy);
            }
            Some(max) => {
                let mut splits = vec![];
                for _ in min..max {
                    splits.push(self.emit(Inst::Jmp(0))?);
                    self.emit(Inst::Save(mark))?;
                    copy(self)?;
                    self.emit(Inst::Progress(mark))?;
                }
                let end = self.prog.len();
                for s in splits {
                    self.split(s, s + 1, end, greedy);
                }
            }
        }
        Ok(())
    }
}

impl Regex {
    pub fn new(pattern: &str, flags: &str) -> Result<Regex, String> {
        Regex::new_units(&pattern.encode_utf16().collect::<Vec<_>>(), flags)
    }
    /// `pattern` as UTF-16 code units (lone surrogates allowed)
    pub fn new_units(pattern: &[u16], flags: &str) -> Result<Regex, String> {
        let flags = parse_flags(flags)?;
        Regex::build(pattern, flags).map_err(|e| {
            let shown = String::from_utf16_lossy(&pattern[..pattern.len().min(80)]);
            format!(
                "SyntaxError: Invalid regular expression: /{}/: {}",
                shown, e
            )
        })
    }
    fn build(pattern: &[u16], flags: Flags) -> P<Regex> {
        if pattern.len() > MAX_PATTERN {
            return Err("regular expression too large");
        }
        let p: Vec<u32> = if flags.unicode {
            char::decode_utf16(pattern.iter().copied())
                .map(|r| r.map_or_else(|e| e.unpaired_surrogate() as u32, |c| c as u32))
                .collect()
        } else {
            pattern.iter().map(|&u| u as u32).collect()
        };
        // backreferences need the group count up front
        let (mut total, mut in_class, mut k) = (0, false, 0);
        while k < p.len() {
            match char::from_u32(p[k]).unwrap_or('\0') {
                '\\' => k += 1,
                '[' => in_class = true,
                ']' => in_class = false,
                '(' if !in_class && p.get(k + 1) != Some(&('?' as u32)) => total += 1,
                _ => {}
            }
            k += 1;
        }
        let mut ps = Parser {
            p,
            i: 0,
            unicode: flags.unicode,
            total_caps: total,
            ncaps: 0,
            depth: 0,
            sets: vec![],
        };
        let tree = ps.alt()?;
        if ps.i < ps.p.len() {
            return Err("Unmatched ')'");
        }
        let ncaps = ps.ncaps + 1;
        let mut c = Compiler {
            prog: vec![],
            nslots: 2 * ncaps,
            unicode: flags.unicode,
        };
        c.node(tree)?;
        c.emit(Inst::Match)?;
        Ok(Regex {
            prog: c.prog,
            sets: ps.sets,
            ncaps,
            nslots: c.nslots,
            flags,
        })
    }

    /// First match at or after `from` (only at `from` when sticky). Returns 2 slots per group,
    /// `usize::MAX` for a group that did not take part. `budget` is the remaining step allowance.
    pub fn find(
        &self,
        text: &[u16],
        from: usize,
        budget: &mut u64,
    ) -> Result<Option<Vec<usize>>, String> {
        let mut m = Matcher {
            re: self,
            text,
            slots: vec![NONE; self.nslots],
            stack: vec![],
            budget,
        };
        let first = match self.prog[0] {
            Inst::One(Atom::Char(c)) if !self.flags.ignore_case && c < 0x10000 => Some(c as u16),
            _ => None,
        };
        let anchored =
            matches!(self.prog[0], Inst::Start) && !self.flags.multiline || self.flags.sticky;
        let mut at = from;
        while at <= text.len() {
            if first.map_or(true, |c| text.get(at) == Some(&c)) {
                m.stack.clear();
                if let Some(end) = m.run(0, at)? {
                    let mut s = m.slots;
                    s.truncate(2 * self.ncaps);
                    s[0] = at;
                    s[1] = end;
                    return Ok(Some(s));
                }
            }
            if anchored {
                break;
            }
            m.charge(1)?;
            at += if self.flags.unicode {
                m.read(at).map_or(1, |x| x.1)
            } else {
                1
            };
        }
        Ok(None)
    }
    /// default step allowance for one JS-level operation over `len` units
    pub fn budget(len: usize) -> u64 {
        10_000_000 + 30 * len as u64
    }
}
enum Back {
    Alt(usize, usize),
    Restore(u32, usize),
    /// greedy run: retry at `hi`, then `hi - 1`, down to `lo`
    Run(usize, usize, usize),
    /// lazy run at instruction `pc`: take one more unit at `sp` (`n` taken so far)
    Lazy(usize, usize, u32),
}
struct Matcher<'a> {
    re: &'a Regex,
    text: &'a [u16],
    slots: Vec<usize>,
    stack: Vec<Back>,
    budget: &'a mut u64,
}
const LIMIT: &str = "RangeError: regular expression step limit exceeded";
fn line_term(c: u32) -> bool {
    matches!(c, 10 | 13 | 0x2028 | 0x2029)
}
fn upper(c: u32) -> u32 {
    let Some(ch) = char::from_u32(c) else {
        return c;
    };
    let mut it = ch.to_uppercase();
    match (it.next(), it.next()) {
        (Some(u), None) if !(c >= 128 && (u as u32) < 128) => u as u32,
        _ => c,
    }
}
fn lower(c: u32) -> u32 {
    let Some(ch) = char::from_u32(c) else {
        return c;
    };
    let mut it = ch.to_lowercase();
    match (it.next(), it.next()) {
        (Some(l), None) => l as u32,
        _ => c,
    }
}
impl<'a> Matcher<'a> {
    fn charge(&mut self, n: u64) -> Result<(), String> {
        if *self.budget < n {
            *self.budget = 0;
            return Err(LIMIT.into());
        }
        *self.budget -= n;
        Ok(())
    }
    fn read(&self, sp: usize) -> Option<(u32, usize)> {
        let a = *self.text.get(sp)? as u32;
        if self.re.flags.unicode && (0xD800..0xDC00).contains(&a) {
            if let Some(&b) = self.text.get(sp + 1) {
                if (0xDC00..0xE000).contains(&b) {
                    return Some((0x10000 + ((a - 0xD800) << 10) + (b as u32 - 0xDC00), 2));
                }
            }
        }
        Some((a, 1))
    }
    fn one(&self, atom: Atom, sp: usize) -> Option<usize> {
        let (c, w) = self.read(sp)?;
        let f = self.re.flags;
        let ok = match atom {
            Atom::Char(x) => x == c || f.ignore_case && upper(x) == upper(c),
            Atom::Any => f.dot_all || !line_term(c),
            Atom::Set(k) => {
                let s = &self.re.sets[k as usize];
                let has = |c: u32| s.ranges.iter().any(|&(a, b)| c >= a && c <= b);
                let mut hit = has(c);
                if !hit && f.ignore_case {
                    let u = upper(c);
                    let l = lower(c);
                    hit = has(u) || upper(l) == u && has(l);
                }
                hit != s.neg
            }
        };
        ok.then_some(sp + w)
    }
    fn word(&self, sp: usize) -> bool {
        self.text.get(sp).map_or(false, |&c| {
            c < 128 && (c == 95 || (c as u8).is_ascii_alphanumeric())
        })
    }
    fn push(&mut self, b: Back) -> Result<(), String> {
        if self.stack.len() >= MAX_STACK {
            return Err(LIMIT.into());
        }
        self.stack.push(b);
        Ok(())
    }
    fn set_slot(&mut self, k: u32, v: usize) -> Result<(), String> {
        let old = self.slots[k as usize];
        self.push(Back::Restore(k, old))?;
        self.slots[k as usize] = v;
        Ok(())
    }
    /// run from `pc` at `sp`; Some(end) on reaching Match. Recurses only for lookahead nesting.
    fn run(&mut self, mut pc: usize, mut sp: usize) -> Result<Option<usize>, String> {
        let re = self.re;
        let floor = self.stack.len();
        loop {
            self.charge(1)?;
            let mut ok = true;
            match re.prog[pc] {
                Inst::Match => return Ok(Some(sp)),
                Inst::One(a) => match self.one(a, sp) {
                    Some(n) => sp = n,
                    None => ok = false,
                },
                Inst::Start => {
                    ok = sp == 0 || re.flags.multiline && line_term(self.text[sp - 1] as u32)
                }
                Inst::End => {
                    ok = sp == self.text.len()
                        || re.flags.multiline && line_term(self.text[sp] as u32)
                }
                Inst::WordB(neg) => ok = ((sp > 0 && self.word(sp - 1)) != self.word(sp)) != neg,
                Inst::Split(a, b) => {
                    self.push(Back::Alt(b as usize, sp))?;
                    pc = a as usize;
                    continue;
                }
                Inst::Jmp(a) => {
                    pc = a as usize;
                    continue;
                }
                Inst::Save(k) => self.set_slot(k, sp)?,
                Inst::Progress(k) => ok = self.slots[k as usize] != sp,
                Inst::Reset(a, b) => {
                    for k in a..b {
                        if self.slots[k as usize] != NONE {
                            self.set_slot(k, NONE)?;
                        }
                    }
                }
                Inst::Run {
                    atom,
                    min,
                    max,
                    greedy,
                } => {
                    let want = if greedy { max } else { min };
                    let mut n = 0;
                    let start = sp;
                    while n < want {
                        match self.one(atom, sp) {
                            Some(x) => sp = x,
                            None => break,
                        }
                        n += 1;
                    }
                    self.charge(n as u64)?;
                    if n < min {
                        ok = false;
                    } else if greedy {
                        if n > min {
                            self.push(Back::Run(pc + 1, start + min as usize, sp - 1))?;
                        }
                    } else if min < max {
                        self.push(Back::Lazy(pc, sp, n))?;
                    }
                }
                Inst::Look(neg, after_pc) => {
                    let saved = self.slots.clone();
                    self.charge(saved.len() as u64)?;
                    let depth = self.stack.len();
                    let found = self.run(pc + 1, sp)?.is_some();
                    self.stack.truncate(depth);
                    let after = std::mem::replace(&mut self.slots, saved);
                    ok = found != neg;
                    if found && !neg {
                        for (k, v) in after.into_iter().enumerate() {
                            if self.slots[k] != v {
                                self.set_slot(k as u32, v)?;
                            }
                        }
                    }
                    if ok {
                        pc = after_pc as usize;
                        continue;
                    }
                }
                Inst::Backref(k) => {
                    let (a, b) = (self.slots[2 * k as usize], self.slots[2 * k as usize + 1]);
                    if a != NONE && b != NONE && b >= a {
                        let n = b - a;
                        self.charge(n as u64)?;
                        ok = sp + n <= self.text.len()
                            && (0..n).all(|i| {
                                let (x, y) = (self.text[a + i] as u32, self.text[sp + i] as u32);
                                x == y || re.flags.ignore_case && upper(x) == upper(y)
                            });
                        if ok {
                            sp += n;
                        }
                    }
                }
            }
            if ok {
                pc += 1;
                continue;
            }
            // backtrack
            loop {
                if self.stack.len() <= floor {
                    return Ok(None);
                }
                self.charge(1)?;
                match self.stack.pop().unwrap() {
                    Back::Restore(k, v) => self.slots[k as usize] = v,
                    Back::Alt(p, s) => {
                        pc = p;
                        sp = s;
                        break;
                    }
                    Back::Run(p, lo, hi) => {
                        if hi > lo {
                            self.stack.push(Back::Run(p, lo, hi - 1));
                        }
                        pc = p;
                        sp = hi;
                        break;
                    }
                    Back::Lazy(p, s, n) => {
                        let Inst::Run { atom, max, .. } = re.prog[p] else {
                            unreachable!()
                        };
                        if let Some(x) = self.one(atom, s) {
                            if n + 1 < max {
                                self.stack.push(Back::Lazy(p, x, n + 1));
                            }
                            pc = p + 1;
                            sp = x;
                            break;
                        }
                    }
                }
            }
        }
    }
}

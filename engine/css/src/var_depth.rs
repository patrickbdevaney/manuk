//! W7.S5.t.css_parse.20261211.a.a: a bound on the depth that only appears at computed-value time.
//!
//! `--b: calc(var(--a))` is shallow text, so [`crate::bound_nesting`] keeps it, but Stylo puts the
//! value of `--a` inside it and then parses and computes the result recursively: a chain of forty
//! such links, a hundred `calc(` each, overflowed the stack. Its walk along the chain recurses once
//! per link too. Stylo is not ours to change (invariant I2), so the declarations it is handed are
//! analysed first: each custom property gets a worst-case nesting depth and chain length over every
//! declaration of its name, whichever element it applies to, and a declaration that would go past
//! [`MAX_SUBSTITUTED_NESTING`] or [`MAX_VAR_CHAIN`] has its value replaced by `initial`, so the
//! `var()`s that use it take their fallback, as they do for any invalid property.
//!
//! The over-approximation: names that refer to each other in a cycle, where the cycle goes through a
//! block (`--a: calc(var(--b))`, `--b: calc(var(--a))`), count as unbounded, because declarations on
//! alternating elements would add a level at every step down the tree. A property that refers only to
//! itself is a cycle in CSS and substitutes nothing, so it is not counted.

use cssparser::{Parser, ParserInput, Token};
use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

/// The deepest nesting substitution may build. Stylo recurses once per level.
pub const MAX_SUBSTITUTED_NESTING: usize = 512;
/// The most custom properties that may be chained through `var()`.
pub const MAX_VAR_CHAIN: usize = 1024;

/// One `--name: value` found in a piece of CSS text.
#[derive(Debug)]
pub(crate) struct VarDecl {
    name: Arc<str>,
    value: Range<usize>,
    /// Blocks nested inside the value.
    depth: usize,
    /// Each `var()` in the value: the name, and the number of blocks around it.
    refs: Vec<(Arc<str>, usize)>,
}

/// The custom-property declarations of `css`, which must already be through `bound_nesting`
/// (this walk recurses once per block).
pub(crate) fn scan(css: &str) -> Vec<VarDecl> {
    // A custom property name is written `--…`, unless it is escaped.
    let mut decls = Vec::new();
    if css.contains("--") || css.contains('\\') {
        let mut input = ParserInput::new(css);
        walk(&mut Parser::new(&mut input), &mut decls);
    }
    decls
}

#[derive(Default)]
struct Block {
    depth: usize,
    refs: Vec<(Arc<str>, usize)>,
}

enum State {
    /// Where a declaration may begin.
    Start,
    /// After a `--name` that began a statement.
    Name(Arc<str>),
    Value(VarDecl),
    Other,
}

fn walk(input: &mut Parser<'_, '_>, decls: &mut Vec<VarDecl>) -> Block {
    let mut all = Block::default();
    let mut state = State::Start;
    loop {
        let before = input.position().byte_index();
        let Ok(token) = input.next_including_whitespace_and_comments().cloned() else {
            break;
        };
        match token {
            Token::WhiteSpace(_) | Token::Comment(_) => {}
            Token::Semicolon => {
                close(&mut state, before, decls);
                state = State::Start;
            }
            Token::Delim('!') => {
                close(&mut state, before, decls);
                state = State::Other;
            }
            Token::Colon if matches!(state, State::Name(_)) => {
                if let State::Name(name) = std::mem::replace(&mut state, State::Other) {
                    let at = input.position().byte_index();
                    state = State::Value(VarDecl {
                        name,
                        value: at..at,
                        depth: 0,
                        refs: Vec::new(),
                    });
                }
            }
            Token::Function(_)
            | Token::ParenthesisBlock
            | Token::SquareBracketBlock
            | Token::CurlyBracketBlock => {
                let is_var = matches!(&token, Token::Function(f) if f.eq_ignore_ascii_case("var"));
                let mut inner = Block::default();
                let mut name = None;
                // The closure consumes the whole block and never fails.
                let _ = input.parse_nested_block(|block| {
                    if is_var {
                        let start = block.state();
                        if let Ok(Token::Ident(n)) = block.next() {
                            if n.starts_with("--") {
                                name = Some(Arc::<str>::from(n.as_ref()));
                            }
                        }
                        block.reset(&start);
                    }
                    inner = walk(block, decls);
                    Ok::<_, cssparser::ParseError<'_, ()>>(())
                });
                let depth = inner.depth + 1;
                let mut refs = inner.refs;
                for r in &mut refs {
                    r.1 += 1;
                }
                if let Some(name) = name {
                    refs.push((name, 0));
                }
                match &mut state {
                    State::Value(d) => {
                        d.depth = d.depth.max(depth);
                        d.refs.extend(refs.iter().cloned());
                    }
                    // A rule's block ends its statement.
                    _ if token == Token::CurlyBracketBlock => state = State::Start,
                    _ => state = State::Other,
                }
                all.depth = all.depth.max(depth);
                all.refs.append(&mut refs);
            }
            Token::Ident(ref name) if matches!(state, State::Start) && name.starts_with("--") => {
                state = State::Name(Arc::from(name.as_ref()));
            }
            _ => {
                if !matches!(state, State::Value(_)) {
                    state = State::Other;
                }
            }
        }
    }
    close(&mut state, input.position().byte_index(), decls);
    all
}

fn close(state: &mut State, end: usize, decls: &mut Vec<VarDecl>) {
    if matches!(state, State::Value(_)) {
        if let State::Value(mut d) = std::mem::replace(state, State::Other) {
            d.value.end = end;
            decls.push(d);
        }
    }
}

/// The worst case for one custom property name.
#[derive(Clone, Copy, Default)]
struct Cost {
    nesting: usize,
    chain: usize,
}

/// The worst cases over a document's declarations.
pub(crate) struct VarBound<'a> {
    cost: HashMap<&'a str, Cost>,
}

impl<'a> VarBound<'a> {
    /// `None` when every declaration stays within the limits, which is the ordinary page.
    pub(crate) fn new(decls: impl Iterator<Item = &'a VarDecl> + Clone) -> Option<Self> {
        if decls.clone().all(|d| d.refs.is_empty()) {
            return None;
        }
        let bound = Self::solve(decls.clone());
        decls.clone().any(|d| bound.too_deep(d)).then_some(bound)
    }

    /// Tarjan's strongly connected components, on an explicit stack (the chains this is for are the
    /// ones that overflow a recursive walk). Components come out referenced-first, so each is costed
    /// from already-costed ones.
    fn solve(decls: impl Iterator<Item = &'a VarDecl>) -> Self {
        let mut ids: HashMap<&'a str, usize> = HashMap::new();
        let mut names: Vec<&'a str> = Vec::new();
        let mut id = |name: &'a str, names: &mut Vec<&'a str>| {
            *ids.entry(name).or_insert_with(|| {
                names.push(name);
                names.len() - 1
            })
        };
        let mut depth: Vec<usize> = Vec::new();
        let mut edges: Vec<Vec<(usize, usize)>> = Vec::new();
        for d in decls {
            let from = id(&d.name, &mut names);
            let refs: Vec<(usize, usize)> = d
                .refs
                .iter()
                .map(|(n, at)| (id(n, &mut names), *at))
                .collect();
            depth.resize(names.len(), 0);
            edges.resize(names.len(), Vec::new());
            depth[from] = depth[from].max(d.depth);
            edges[from].extend(refs.into_iter().filter(|&(to, _)| to != from));
        }

        const UNSEEN: usize = usize::MAX;
        let n = names.len();
        let (mut index, mut low) = (vec![UNSEEN; n], vec![0; n]);
        let mut component = vec![UNSEEN; n];
        let mut costs: Vec<Cost> = Vec::new();
        let (mut stack, mut count) = (Vec::new(), 0);
        for root in 0..n {
            if index[root] != UNSEEN {
                continue;
            }
            // (node, next edge to look at)
            let mut work = vec![(root, 0)];
            while let Some(&mut (v, ref mut next)) = work.last_mut() {
                if *next == 0 && index[v] == UNSEEN {
                    index[v] = count;
                    low[v] = count;
                    count += 1;
                    stack.push(v);
                }
                if let Some(&(to, _)) = edges[v].get(*next) {
                    *next += 1;
                    if index[to] == UNSEEN {
                        work.push((to, 0));
                    } else if component[to] == UNSEEN {
                        low[v] = low[v].min(index[to]);
                    }
                    continue;
                }
                work.pop();
                if let Some(&(parent, _)) = work.last() {
                    low[parent] = low[parent].min(low[v]);
                }
                if low[v] != index[v] {
                    continue;
                }
                let at = stack.iter().rposition(|&m| m == v).unwrap_or(0);
                let members = stack.split_off(at);
                let this = costs.len();
                for &m in &members {
                    component[m] = this;
                }
                let mut cost = Cost::default();
                let mut unbounded = false;
                for &m in &members {
                    cost.nesting = cost.nesting.max(depth[m]);
                    for &(to, around) in &edges[m] {
                        if component[to] == this {
                            unbounded |= around > 0;
                        } else {
                            let c: Cost = costs[component[to]];
                            cost.nesting = cost.nesting.max(c.nesting.saturating_add(around));
                            cost.chain = cost.chain.max(c.chain);
                        }
                    }
                }
                if unbounded {
                    cost.nesting = usize::MAX;
                }
                cost.chain = cost.chain.saturating_add(members.len());
                costs.push(cost);
            }
        }
        let cost = names
            .iter()
            .enumerate()
            .map(|(i, name)| (*name, costs[component[i]]))
            .collect();
        Self { cost }
    }

    fn too_deep(&self, d: &VarDecl) -> bool {
        d.refs.iter().any(|(name, around)| {
            let c = self.cost.get(&**name).copied().unwrap_or_default();
            *name != d.name
                && (c.nesting.saturating_add(*around) > MAX_SUBSTITUTED_NESTING
                    || c.chain >= MAX_VAR_CHAIN)
        })
    }

    /// `css` with the value of every too-deep declaration replaced by `initial`. `decls` is
    /// `scan(css)`.
    pub(crate) fn rewrite<'c>(&self, css: &'c str, decls: &[VarDecl]) -> Cow<'c, str> {
        let mut cuts: Vec<Range<usize>> = decls
            .iter()
            .filter(|d| self.too_deep(d))
            .map(|d| d.value.clone())
            .collect();
        if cuts.is_empty() {
            return Cow::Borrowed(css);
        }
        // Declarations are recorded as they end, so one inside another's value comes first.
        cuts.sort_by_key(|c| (c.start, std::cmp::Reverse(c.end)));
        let mut out = String::with_capacity(css.len());
        let mut kept = 0;
        for cut in cuts {
            if cut.start < kept {
                continue;
            }
            out.push_str(&css[kept..cut.start]);
            out.push_str("initial");
            kept = cut.end;
        }
        out.push_str(&css[kept..]);
        Cow::Owned(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounded(css: &str) -> String {
        let decls = scan(css);
        match VarBound::new(decls.iter()) {
            Some(b) => b.rewrite(css, &decls).into_owned(),
            None => css.to_string(),
        }
    }

    fn chain(links: usize, per_link: usize) -> String {
        let mut css = String::from(":root{--a0:1px");
        for i in 1..=links {
            let (open, close) = ("calc(".repeat(per_link), ")".repeat(per_link));
            css += &format!(";--a{i}:{open}var(--a{}){close}", i - 1);
        }
        css + "}"
    }

    #[test]
    fn ordinary_chains_are_untouched() {
        for css in [
            chain(5, 100),
            chain(500, 0),
            ".a{--x:var(--y)}.b{--y:var(--x, calc(1px))}".into(),
            "a{--x:calc(var(--x) + 1px)}".into(),
            "a{--x:{y};color:red}.--foo:hover{width:var(--x)}".into(),
        ] {
            assert_eq!(bounded(&css), css);
        }
    }

    #[test]
    fn links_past_the_nesting_bound_become_initial() {
        let out = bounded(&chain(40, 100));
        assert!(
            out.contains("--a5:calc("),
            "500 levels are within the bound"
        );
        for i in 6..=40 {
            assert!(out.contains(&format!("--a{i}:initial")), "--a{i}");
        }
    }

    #[test]
    fn long_chains_and_growing_cycles_are_cut() {
        let out = bounded(&chain(100_000, 0));
        assert!(out.contains(&format!("--a{}:initial", MAX_VAR_CHAIN)));
        assert!(out.contains(&format!("--a{}:var(", MAX_VAR_CHAIN - 1)));
        let cycle = ".a{--x:calc(var(--y)) !important}.b{--y:calc(var(--x))}";
        assert_eq!(bounded(cycle), ".a{--x:initial!important}.b{--y:initial}");
    }

    /// Every spelling Stylo reads as a `var()` link is one here.
    #[test]
    fn escapes_case_comments_and_fallbacks_are_links() {
        for link in [
            "calc(VAR(--a0))",
            "calc(v\\61r( /**/ --a0))",
            "calc(var(--nope, calc(var(--a0))))",
        ] {
            let css = format!(
                "p{{--a0:{}{};\\2d -a1:{link}}}",
                "(".repeat(MAX_SUBSTITUTED_NESTING),
                ")".repeat(MAX_SUBSTITUTED_NESTING),
            );
            assert!(bounded(&css).ends_with(":initial}"), "{link}");
        }
    }
}

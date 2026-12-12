//! W7.H9.a: spellcheck for text fields — a bundled en-US word list, no network, no OS service.
//!
//! The list (`data/en-US.txt`, ~100k lowercase words from Debian's `american-english`, SCOWL-derived)
//! is compiled into the binary, so a page's text never leaves the process to be checked. Opt out
//! with `MANUK_SPELLCHECK=0` (privacy: nothing is checked, nothing is underlined).
//!
//! Policy: a word is *accepted* if its lowercase form is listed, if it is ALL-CAPS (acronyms), or if
//! it contains a digit/underscore (identifiers, codes). Only alphabetic runs (with inner `'`) are
//! checked; URLs and e-mail addresses are skipped.

use std::collections::HashSet;
use std::sync::OnceLock;

static WORDS: &str = include_str!("../data/en-US.txt");

fn dict() -> &'static HashSet<&'static str> {
    static D: OnceLock<HashSet<&'static str>> = OnceLock::new();
    D.get_or_init(|| WORDS.lines().filter(|l| !l.is_empty()).collect())
}

/// `false` when the user opted out of spellchecking.
pub fn enabled() -> bool {
    std::env::var("MANUK_SPELLCHECK")
        .map(|v| v != "0")
        .unwrap_or(true)
}

/// Is this single word spelled correctly?
pub fn is_correct(word: &str) -> bool {
    let w = word.trim_matches('\'');
    if w.chars().count() < 2 {
        return true;
    }
    if w.chars().any(|c| c.is_ascii_digit() || c == '_') {
        return true;
    }
    if w.chars().all(|c| !c.is_lowercase()) {
        return true; // ACRONYM
    }
    let lower = w.to_lowercase();
    if dict().contains(lower.as_str()) {
        return true;
    }
    // Possessive: "dog's" is fine when "dog" is.
    lower
        .strip_suffix("'s")
        .map(|b| dict().contains(b))
        .unwrap_or(false)
}

/// Byte ranges of the *misspelled* words in `text`.
pub fn misspelled(text: &str) -> Vec<std::ops::Range<usize>> {
    if !enabled() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let flush = |s: usize, e: usize, out: &mut Vec<std::ops::Range<usize>>| {
        let tok = &text[s..e];
        let before = text[..s].chars().next_back();
        let after = text[e..].chars().next();
        // Skip URL / e-mail / path-ish tokens: glued to `/ @ . : _ -` on a non-space neighbour is only
        // checked when the neighbour is plain punctuation we can split on.
        let glued = |c: Option<char>| matches!(c, Some('/' | '@' | ':' | '_' | '\\' | '#'));
        // The whitespace-delimited chunk holding the token: a URL / address / dotted host is not prose.
        let cs = text[..s]
            .rfind(char::is_whitespace)
            .map(|i| i + 1)
            .unwrap_or(0);
        let ce = text[e..]
            .find(char::is_whitespace)
            .map(|i| e + i)
            .unwrap_or(text.len());
        let chunk = &text[cs..ce];
        let codey = chunk.contains("://") || chunk.contains('@') || chunk.starts_with("www.");
        if !codey && !glued(before) && !glued(after) && !is_correct(tok) {
            out.push(s..e);
        }
    };
    for (i, c) in text.char_indices() {
        let part = c.is_alphanumeric() || c == '\'' || c == '_';
        match (part, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                flush(s, i, &mut out);
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        flush(s, text.len(), &mut out);
    }
    out
}

/// Up to `max` corrections for `word`: edit-distance-1 candidates in the dictionary, transpositions
/// first (the commonest typo), case of the first letter preserved.
pub fn suggest(word: &str, max: usize) -> Vec<String> {
    let lower: Vec<char> = word.to_lowercase().chars().collect();
    let cap = word
        .chars()
        .next()
        .map(|c| c.is_uppercase())
        .unwrap_or(false);
    let mut cands: Vec<String> = Vec::new();
    let mut push = |v: &[char], cands: &mut Vec<String>| {
        let s: String = v.iter().collect();
        if dict().contains(s.as_str()) && s != word.to_lowercase() && !cands.contains(&s) {
            cands.push(s);
        }
    };
    for i in 0..lower.len().saturating_sub(1) {
        let mut v = lower.clone();
        v.swap(i, i + 1);
        push(&v, &mut cands);
    }
    for i in 0..lower.len() {
        let mut v = lower.clone();
        v.remove(i);
        push(&v, &mut cands);
    }
    for i in 0..lower.len() {
        for c in 'a'..='z' {
            let mut v = lower.clone();
            v[i] = c;
            push(&v, &mut cands);
        }
    }
    for i in 0..=lower.len() {
        for c in 'a'..='z' {
            let mut v = lower.clone();
            v.insert(i, c);
            push(&v, &mut cands);
        }
    }
    cands.truncate(max);
    if cap {
        for c in &mut cands {
            let mut it = c.chars();
            if let Some(f) = it.next() {
                *c = f.to_uppercase().chain(it).collect();
            }
        }
    }
    cands
}

/// A squiggle rectangle `(x, y, w, h)`, absolute to the same origin as `x0`/`baseline`.
pub type Underline = (f32, f32, f32, f32);

/// Underline rectangles for the misspelled words of a single-line run drawn at `x0` with its
/// `baseline`. `measure` returns the advance width of a string in the run's font; the rect for a word
/// spans `measure(prefix)` .. `measure(prefix+word)`. Correct words yield nothing.
pub fn underline_rects(
    text: &str,
    x0: f32,
    baseline: f32,
    measure: &dyn Fn(&str) -> f32,
) -> Vec<(std::ops::Range<usize>, Underline)> {
    misspelled(text)
        .into_iter()
        .map(|r| {
            let xs = x0 + measure(&text[..r.start]);
            let xe = x0 + measure(&text[..r.end]);
            (r, (xs, baseline + 1.5, (xe - xs).max(1.0), 1.5))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn teh_is_misspelled_and_the_is_not() {
        assert!(!is_correct("teh"));
        assert!(is_correct("the"));
        assert!(is_correct("The"));
        assert!(is_correct("NASA"));
        assert!(is_correct("abc123"));
        assert!(is_correct("dog's"));
    }

    #[test]
    fn suggestions_fix_a_transposition() {
        assert_eq!(suggest("teh", 5).first().map(String::as_str), Some("the"));
        assert_eq!(suggest("Teh", 1), vec!["The".to_string()]);
    }

    /// The underline is painted under the misspelled word only: a fixed 10px-per-char font makes the
    /// geometry exact. "teh" starts after "the " (4 chars = 40px) and is 30px wide.
    #[test]
    fn underline_rect_sits_under_the_misspelled_word_only() {
        let m = |s: &str| s.chars().count() as f32 * 10.0;
        let u = underline_rects("the teh cat", 100.0, 50.0, &m);
        assert_eq!(u.len(), 1, "only 'teh' is wrong: {u:?}");
        assert_eq!(&"the teh cat"[u[0].0.clone()], "teh");
        let (x, y, w, h) = u[0].1;
        assert_eq!((x, w), (140.0, 30.0));
        assert!(y > 50.0 && h > 0.0, "below the baseline");
        assert!(underline_rects("the cat sat", 0.0, 0.0, &m).is_empty());
    }

    #[test]
    fn urls_and_emails_are_not_flagged() {
        assert!(
            misspelled("see https://exmple.zz/qwxz and bobx@exmple.zz www.exmple.zz").is_empty()
        );
        assert_eq!(misspelled("qwxz").len(), 1);
    }
}

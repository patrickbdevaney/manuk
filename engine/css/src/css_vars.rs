//! `var(--x, fallback)` substitution over a computed custom-property list. Pure string work, so it
//! lives outside the `stylo`-gated cascade: the inline-SVG path in manuk-page calls it in every build.

/// Substitute every `var(--x, fallback)` in `v` from the element's computed custom properties
/// (whose own `var()`s Stylo has already resolved). `None` if one has neither a value nor a fallback.
pub fn resolve_vars(
    v: &str,
    props: &[(std::sync::Arc<str>, std::sync::Arc<str>)],
    depth: u32,
) -> Option<String> {
    if depth > 16 {
        return None;
    }
    let mut out = String::new();
    let mut rest = v;
    while let Some(i) = rest.find("var(") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 4..];
        let (mut open, mut comma, mut close) = (0u32, None, None);
        for (k, c) in after.char_indices() {
            match c {
                '(' => open += 1,
                ')' if open == 0 => {
                    close = Some(k);
                    break;
                }
                ')' => open -= 1,
                ',' if open == 0 && comma.is_none() => comma = Some(k),
                _ => {}
            }
        }
        let close = close?;
        let name = after[..comma.unwrap_or(close)].trim();
        match props.iter().find(|(k, _)| &**k == name) {
            Some((_, val)) => out.push_str(val),
            None => out.push_str(&resolve_vars(
                after[comma? + 1..close].trim(),
                props,
                depth + 1,
            )?),
        }
        // A pathological chain of tokens must not grow without bound.
        if out.len() > 1 << 16 {
            return None;
        }
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    Some(out)
}

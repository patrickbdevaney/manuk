// W7.H3.a.a.a — most of EasyList/EasyPrivacy is plain `||host^` / `||host^$third-party` blocking or
// `##.class` / `###id` hiding. The `adblock` engine spends ~7 MB resident on the full lists; those
// rules need only a sorted table of 64-bit hashes. `build.rs` splits the pinned lists with this file
// (shared, so both sides hash alike), and the blocker asks `adblock` about everything else, including
// every exception.

/// FNV-1a, 64-bit: stable across builds and targets (the table is written at build time).
pub fn host_hash(host: &str) -> u64 {
    host.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// `Some((host, third_party_only))` when `line` is exactly a plain hostname block rule. Anything
/// else (exceptions, paths, wildcards, other options, odd host spellings) stays with `adblock`.
pub fn plain_host_rule(line: &str) -> Option<(&str, bool)> {
    let body = line.trim_end().strip_prefix("||")?;
    let (host, third) = match body.strip_suffix("^$third-party") {
        Some(h) => (h, true),
        None => (body.strip_suffix('^')?, false),
    };
    let edge = |c: Option<char>| c.is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    let ok = host.contains('.')
        && edge(host.chars().next())
        && edge(host.chars().last())
        && host.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'_')
        });
    ok.then_some((host, third))
}

/// `Some(".name" | "#name")` when `line` is exactly a generic class or id hiding rule. Domain-scoped
/// rules, `#@#` exceptions and compound selectors stay with `adblock`.
pub fn simple_generic_rule(line: &str) -> Option<&str> {
    let sel = line.trim_end().strip_prefix("##")?;
    let name = sel.strip_prefix('.').or_else(|| sel.strip_prefix('#'))?;
    let ok = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_' || c == '-')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    ok.then_some(sel)
}

/// Is `key` in `table` (sorted little-endian u64 hashes)?
pub fn table_has(table: &[u8], key: &str) -> bool {
    let at = |i: usize| u64::from_le_bytes(table[i * 8..i * 8 + 8].try_into().unwrap());
    let want = host_hash(key);
    let (mut lo, mut hi) = (0, table.len() / 8);
    while lo < hi {
        let mid = (lo + hi) / 2;
        match at(mid).cmp(&want) {
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid,
            std::cmp::Ordering::Equal => return true,
        }
    }
    false
}

/// Is `host`, or a parent domain of it, in `table`?
pub fn table_has_suffix(table: &[u8], host: &str) -> bool {
    let mut rest = host;
    loop {
        if table_has(table, rest) {
            return true;
        }
        match rest.split_once('.') {
            Some((_, parent)) => rest = parent,
            None => return false,
        }
    }
}

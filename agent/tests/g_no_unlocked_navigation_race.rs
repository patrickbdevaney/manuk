//! W7.H5.1.a.b.a gate: no integration binary may run two page-navigating tests unlocked.
//!
//! `manuk_net::set_top_level_document` writes a **process-global** flag that decides whether a
//! `file:` URL may be read. Two tests in one binary run on parallel threads, so one navigating to
//! `data:`/`http(s):` can flip the flag between another's `file:` navigation and its check:
//! `blocked: not a loadable document`. The lib binary serialises on `PAGE_LOADS`; integration
//! binaries are separate processes and get no such lock. This reads their source and fails if a
//! binary has 2+ tests, names a navigating API, and some test takes no lock.
//!
//! A text check, so it errs towards red: a lock taken inside a helper is reported as missing.
//! Not seen: navigation reached only through a helper in another file.

/// APIs that reach `set_top_level_document`.
const NAVIGATES: [&str; 6] = [
    "AgentBrowser",
    ".navigate(",
    "fetch_",
    "prefetch_",
    "set_top_level_document",
    "run_task",
];

/// `Some(why)` when `src` could race the flag.
fn violation(src: &str) -> Option<String> {
    let code: Vec<&str> = src
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with("//"))
        .collect();
    let is_test = |l: &str| l.starts_with("#[test") || l.starts_with("#[tokio::test");
    let starts: Vec<usize> = (0..code.len()).filter(|&i| is_test(code[i])).collect();
    if starts.len() < 2 {
        return None;
    }
    let api = NAVIGATES
        .iter()
        .find(|a| code.iter().any(|l| l.contains(*a)))?;
    let unlocked = starts.iter().enumerate().any(|(n, &from)| {
        let to = starts.get(n + 1).copied().unwrap_or(code.len());
        !code[from..to]
            .iter()
            .any(|l| l.contains(".lock()") || l.contains(".blocking_lock()"))
    });
    unlocked.then(|| format!("{} tests, uses `{api}`, not all lock", starts.len()))
}

#[test]
fn no_integration_binary_navigates_from_two_unlocked_tests() {
    // The detector must be able to say no.
    let racy = "#[test]\nfn a() { b.navigate(u) }\n#[test]\nfn b() { fetch_html(u) }\n";
    let half = "#[test]\nfn a() { L.lock(); b.navigate(u) }\n#[test]\nfn b() { b.navigate(u) }\n";
    let locked = "#[test]\nfn a() { L.lock(); b.navigate(u) }\n#[test]\nfn b() { L.lock(); }\n";
    assert!(violation(racy).is_some());
    assert!(violation(half).is_some());
    assert!(violation(locked).is_none());

    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests");
    let mut seen = 0;
    let mut bad = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        // This file names the APIs as strings and has one test.
        if path.extension().is_some_and(|e| e == "rs") {
            seen += 1;
            if let Some(why) = violation(&std::fs::read_to_string(&path).unwrap()) {
                bad.push(format!("{}: {why}", path.display()));
            }
        }
    }
    assert!(seen > 50, "read only {seen} test files from {dir}");
    assert!(
        bad.is_empty(),
        "share one lock across these tests, or keep one navigating test per binary:\n{}",
        bad.join("\n")
    );
}

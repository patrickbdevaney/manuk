//! W3.9.a: origin sets enforced below the MCP hub. The hub judges what the *agent* asks for; this
//! judges what the *page* asks for (subresources, redirect hops, fetch/XHR, form POSTs, frames).
//! Every request passes `send_raw`, which asks [`check`] first, so a refused URL never reaches a
//! socket (W4.D1: WebSocket upgrades too, judged as a write: frames carry data out). Empty set = unrestricted. `MANUK_SCOPE_MUTATE=1` disables the check (gate mutation; only in a `--features gate-mutation` build).

use std::sync::Mutex;

use url::Url;

#[derive(Default)]
struct Scope {
    read: Vec<String>,
    write: Vec<String>,
    refused: Vec<String>,
}

static SCOPE: Mutex<Scope> = Mutex::new(Scope {
    read: Vec::new(),
    write: Vec::new(),
    refused: Vec::new(),
});

/// REVIEW.1.a: the test-only gate-mutation seam. True iff built with the non-default `gate-mutation` feature
/// AND the named env var is set. Without the feature it is a constant `false`: the env var is never read.
#[cfg(feature = "gate-mutation")]
pub fn mutant(var: &str) -> bool {
    std::env::var_os(var).is_some()
}
#[cfg(not(feature = "gate-mutation"))]
#[inline(always)]
pub fn mutant(_var: &str) -> bool {
    false
}

fn origin(url: &str) -> Option<String> {
    let u = Url::parse(url.trim()).ok()?;
    let h = u.host_str()?;
    // W4.D1: a WebSocket is the same origin as its http(s) twin.
    let scheme = match u.scheme() {
        "ws" => "http",
        "wss" => "https",
        s => s,
    };
    Some(match u.port() {
        Some(p) => format!("{scheme}://{}:{p}", h.to_ascii_lowercase()),
        None => format!("{scheme}://{}", h.to_ascii_lowercase()),
    })
}

fn in_set(set: &[String], url: &str) -> bool {
    set.is_empty()
        || origin(url).is_some_and(|o| set.iter().any(|s| origin(s).as_deref() == Some(&o)))
}

/// Install the read (GET/HEAD/OPTIONS) and write (POST/PUT/...) origin sets for this process.
pub fn set(read: &[String], write: &[String]) {
    let mut s = SCOPE.lock().unwrap();
    s.read = read.to_vec();
    s.write = write.to_vec();
}

/// Is any origin set installed?
pub fn active() -> bool {
    let s = SCOPE.lock().unwrap();
    !(s.read.is_empty() && s.write.is_empty())
}

/// The write set (WebSocket frames carry data out, so a socket is judged as a write). Empty = unrestricted.
pub fn write_set() -> Vec<String> {
    SCOPE.lock().unwrap().write.clone()
}

/// The union of the read and write sets (deduplicated); empty = unrestricted.
pub fn allowed_origins() -> Vec<String> {
    let s = SCOPE.lock().unwrap();
    if s.read.is_empty() && s.write.is_empty() {
        return Vec::new();
    }
    let mut v = s.read.clone();
    for w in &s.write {
        if !v.contains(w) {
            v.push(w.clone());
        }
    }
    v
}

/// Judge one outgoing request. `Err` carries the refusal text (also logged).
pub fn check(method: &str, url: &str) -> Result<(), String> {
    if !matches!(url.split(':').next(), Some("http" | "https" | "ws" | "wss")) {
        return Ok(()); // data:/blob:/about: never leave the process
    }
    let mut s = SCOPE.lock().unwrap();
    if s.read.is_empty() && s.write.is_empty() {
        return Ok(());
    }
    let safe = matches!(
        method.to_ascii_uppercase().as_str(),
        "GET" | "HEAD" | "OPTIONS"
    );
    let (set, kind) = if safe {
        (&s.read, "read")
    } else {
        (&s.write, "write")
    };
    if in_set(set, url) || mutant("MANUK_SCOPE_MUTATE") {
        return Ok(());
    }
    let msg = format!("origin not in {kind} set: {method} {url}");
    eprintln!("manuk-net: REFUSED {msg}");
    s.refused.push(msg.clone());
    Err(msg)
}

/// Refusals so far (for tests and the hub's observe note).
pub fn refusals() -> Vec<String> {
    SCOPE.lock().unwrap().refused.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gates_by_method_and_origin() {
        set(&["http://a.test".into()], &["http://a.test".into()]);
        assert!(check("GET", "http://a.test/x").is_ok());
        assert!(check("GET", "http://evil.test/x").is_err());
        assert!(check("POST", "http://evil.test/x").is_err());
        assert!(check("GET", "data:text/plain,hi").is_ok());
        assert!(check("WS", "ws://a.test/s").is_ok());
        assert!(check("WS", "ws://evil.test/s").is_err());
        set(&[], &[]);
        assert!(check("GET", "http://evil.test/x").is_ok());
    }
}

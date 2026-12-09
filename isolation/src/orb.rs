//! Opaque Response Blocking (broker side). A renderer that asks for a cross-site subresource must not receive a
//! response that only a cross-origin *reader* (fetch/XHR) could use: HTML, XML, JSON. Those bytes are what a
//! compromised renderer would steal (Spectre-style reads or plain memory scraping); images, scripts and styles are
//! what a page legitimately embeds and pass. Subset of the Fetch "ORB" algorithm: MIME-type + sniff, no-sniff.

/// Verdict for one cross-site response.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Orb {
    Allow,
    Block,
}

fn mime_essence(ct: &str) -> String {
    ct.split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

fn is_json_mime(m: &str) -> bool {
    m == "application/json" || m == "text/json" || m.ends_with("+json")
}
fn is_xml_mime(m: &str) -> bool {
    (m == "text/xml" || m == "application/xml" || m.ends_with("+xml")) && m != "image/svg+xml"
}

fn trim_ws(b: &[u8]) -> &[u8] {
    let mut s = 0;
    // UTF-8 BOM, then ASCII whitespace
    if b.starts_with(&[0xEF, 0xBB, 0xBF]) {
        s = 3;
    }
    while s < b.len() && matches!(b[s], b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
        s += 1;
    }
    &b[s..]
}

fn sniff_html_xml(body: &[u8]) -> bool {
    let b = trim_ws(&body[..body.len().min(1024)]);
    if b.starts_with(b"<?xml") {
        return true;
    }
    let lower: Vec<u8> = b.iter().take(32).map(|c| c.to_ascii_lowercase()).collect();
    for tag in [
        &b"<!doctype html"[..],
        b"<html",
        b"<head",
        b"<body",
        b"<script",
        b"<iframe",
        b"<h1",
        b"<div",
        b"<p",
        b"<table",
        b"<a",
        b"<style",
        b"<title",
        b"<b",
        b"<br",
        b"<font",
        b"<img",
        b"<!--",
    ] {
        if lower.starts_with(tag) {
            return true;
        }
    }
    false
}

/// JSON that a script would not parse as JS: `{"`, `[` after the parser-breaker prefix `)]}'` is also JSON-ish.
fn sniff_json(body: &[u8]) -> bool {
    let b = trim_ws(&body[..body.len().min(1024)]);
    b.starts_with(b"{\"")
        || b.starts_with(b"{ \"")
        || b.starts_with(b")]}'")
        || b.starts_with(b"[{")
        || b.starts_with(b"[\"")
        || b.starts_with(b"{}")
}

/// Decide whether a cross-site subresource response may reach the renderer.
/// `content_type`/`nosniff` come from the response headers; `status` 206 with a text type is blocked as in the spec.
pub fn decide(content_type: Option<&str>, nosniff: bool, status: u16, body: &[u8]) -> Orb {
    let m = content_type.map(mime_essence).unwrap_or_default();
    if m.is_empty() && !nosniff {
        return if sniff_html_xml(body) || sniff_json(body) {
            Orb::Block
        } else {
            Orb::Allow
        };
    }
    if m == "text/html" || is_xml_mime(&m) || is_json_mime(&m) {
        return Orb::Block;
    }
    let embeddable = m.starts_with("image/")
        || m.starts_with("audio/")
        || m.starts_with("video/")
        || m == "text/css"
        || m.contains("javascript")
        || m.contains("ecmascript")
        || m == "font/woff2"
        || m == "font/woff"
        || m.starts_with("font/")
        || m == "application/font-woff"
        || m == "application/wasm";
    if embeddable {
        return Orb::Allow;
    }
    if nosniff {
        // no-sniff with a type that is not an embeddable one: nothing may reinterpret it as readable data.
        return Orb::Block;
    }
    if status == 206 && m.starts_with("text/") {
        return Orb::Block;
    }
    if m.starts_with("text/") || m.is_empty() {
        // text/plain, text/csv, unlabelled: only the HTML/XML/JSON look-alikes are blocked.
        if sniff_html_xml(body) || sniff_json(body) {
            return Orb::Block;
        }
    }
    Orb::Allow
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn blocks_readable_types_allows_embeddable() {
        assert_eq!(
            decide(Some("text/html; charset=utf-8"), false, 200, b"<p>x"),
            Orb::Block
        );
        assert_eq!(
            decide(Some("application/json"), false, 200, b"{}"),
            Orb::Block
        );
        assert_eq!(
            decide(Some("application/ld+json"), false, 200, b"x"),
            Orb::Block
        );
        assert_eq!(decide(Some("text/xml"), false, 200, b"x"), Orb::Block);
        assert_eq!(
            decide(Some("image/svg+xml"), false, 200, b"<svg/>"),
            Orb::Allow
        );
        assert_eq!(
            decide(Some("image/png"), false, 200, b"\x89PNG"),
            Orb::Allow
        );
        assert_eq!(
            decide(Some("text/javascript"), false, 200, b"var a"),
            Orb::Allow
        );
        assert_eq!(decide(Some("text/css"), false, 200, b"a{}"), Orb::Allow);
        assert_eq!(
            decide(Some("text/plain"), false, 200, b"  <!DOCTYPE html><p>"),
            Orb::Block
        );
        assert_eq!(decide(Some("text/plain"), false, 200, b"hello"), Orb::Allow);
        assert_eq!(decide(None, false, 200, b"{\"secret\":1}"), Orb::Block);
        assert_eq!(decide(None, false, 200, b"var x=1"), Orb::Allow);
        assert_eq!(
            decide(Some("application/octet-stream"), true, 200, b"x"),
            Orb::Block
        );
    }
}

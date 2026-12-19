//! FL.P1.2.a: the WebMCP tool listing of a document that runs no script, computed from the DOM with no
//! JS realm. It must equal, byte for byte, `JSON.stringify(__manukWebmcp.list())` of `mcp/src/webmcp.js`
//! on that page (the gate compares them on script-less form fixtures), so every rule below mirrors the
//! bridge's `labelOf` / `formFields` / `formSchema` / `formName`. Anything the bridge would decide with
//! computed style (a description that could match page text, which may be hidden) or with JS object
//! quirks returns `None`, and the caller keeps the realm path. Descriptions stay untrusted (I6).
//! `MANUK_WEBMCP_NATIVE_MUTATE=no-placeholder` drops one field rule (the gate's red case).

use manuk_dom::{Dom, NodeData, NodeId};

fn js_ws(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}
fn js_trim(s: &str) -> &str {
    s.trim_matches(js_ws)
}
fn u16len(s: &str) -> usize {
    s.encode_utf16().count()
}
fn q(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}
fn index_like(k: &str) -> bool {
    !k.is_empty() && k.bytes().all(|b| b.is_ascii_digit())
}
fn invisible(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{2062}'..='\u{2064}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
}

struct Prop {
    kind: &'static str,
    en: Option<Vec<String>>,
    desc: Option<String>,
}

fn attr<'a>(d: &'a Dom, n: NodeId, k: &str) -> Option<&'a str> {
    d.element(n).and_then(|e| e.attr(k))
}
fn nonempty<'a>(d: &'a Dom, n: NodeId, k: &str) -> Option<&'a str> {
    attr(d, n, k).filter(|v| !v.is_empty())
}

fn input_type(d: &Dom, n: NodeId) -> String {
    const KNOWN: &[&str] = &[
        "hidden",
        "text",
        "search",
        "tel",
        "url",
        "email",
        "password",
        "date",
        "month",
        "week",
        "time",
        "datetime-local",
        "number",
        "range",
        "color",
        "checkbox",
        "radio",
        "file",
        "submit",
        "image",
        "reset",
        "button",
    ];
    let t = attr(d, n, "type").unwrap_or("").to_ascii_lowercase();
    if KNOWN.contains(&t.as_str()) {
        t
    } else {
        "text".into()
    }
}

fn label_of(d: &Dom, f: NodeId, mutate: bool) -> String {
    if let Some(a) = nonempty(d, f, "aria-label") {
        return a.to_string();
    }
    if let Some(id) = nonempty(d, f, "id") {
        let root = d.root();
        if let Some(l) = d
            .descendants(root)
            .find(|&l| d.tag_name(l) == Some("label") && attr(d, l, "for") == Some(id))
        {
            return js_trim(&d.text_content(l)).to_string();
        }
    }
    let mut p = d.parent(f);
    while let Some(a) = p {
        if d.tag_name(a) == Some("label") {
            return js_trim(&d.text_content(a)).to_string();
        }
        p = d.parent(a);
    }
    if !mutate {
        if let Some(v) = nonempty(d, f, "placeholder") {
            return v.to_string();
        }
    }
    nonempty(d, f, "name")
        .or_else(|| nonempty(d, f, "id"))
        .unwrap_or("")
        .to_string()
}

/// `None` = only the bridge can answer.
pub fn list(d: &Dom) -> Option<String> {
    let mutate = std::env::var("MANUK_WEBMCP_NATIVE_MUTATE").is_ok_and(|v| v == "no-placeholder");
    let root = d.root();
    let mut forms: Vec<NodeId> = vec![];
    let mut ctrls: Vec<(NodeId, NodeId)> = vec![]; // (form, control) in tree order
    let mut texts: Vec<String> = vec![];
    // First pass: forms (document.forms order) and bail-outs.
    for n in d.descendants(root) {
        match d.node(n).data {
            NodeData::Text(ref t) => {
                let t = js_trim(t);
                if u16len(t) >= 8 {
                    texts.push(t.to_lowercase());
                }
            }
            NodeData::Element(ref e) => {
                if e.namespace.is_some() {
                    continue;
                }
                match e.name.as_str() {
                    "template" => return None,
                    "form" => {
                        if e.attr("toolname").is_some() {
                            return None;
                        }
                        forms.push(n);
                    }
                    _ => {}
                }
                if e.attr("data-manuk-webmcp").is_some() {
                    return None;
                }
            }
            _ => {}
        }
    }
    for n in d.descendants(root) {
        let Some(e) = d.element(n) else { continue };
        if e.namespace.is_some() || !matches!(e.name.as_str(), "input" | "select" | "textarea") {
            continue;
        }
        // The engine's `form.elements` is the form's DESCENDANT listed controls (collections_js.rs
        // `listedControls`): a `form=` attribute does not move a control, so neither does it here.
        let mut p = d.parent(n);
        while let Some(a) = p {
            if d.tag_name(a) == Some("form") {
                break;
            }
            p = d.parent(a);
        }
        let owner = p;
        if let Some(o) = owner {
            ctrls.push((o, n));
        }
    }
    let mut out: Vec<String> = vec![];
    for (i, &form) in forms.iter().enumerate() {
        let name = format!(
            "fill_form_{}",
            nonempty(d, form, "id")
                .or_else(|| nonempty(d, form, "name"))
                .map(str::to_string)
                .unwrap_or_else(|| i.to_string())
        );
        let mut keys: Vec<String> = vec![];
        let mut props: Vec<Prop> = vec![];
        let mut required: Vec<String> = vec![];
        for &(_, f) in ctrls.iter().filter(|(o, _)| *o == form) {
            let tag = d.tag_name(f)?;
            let ty = if tag == "input" {
                input_type(d, f)
            } else {
                tag.to_string()
            };
            if matches!(
                ty.as_str(),
                "submit" | "button" | "reset" | "image" | "hidden"
            ) {
                continue;
            }
            let Some(k) = nonempty(d, f, "name").or_else(|| nonempty(d, f, "id")) else {
                continue;
            };
            if d.element(f)?.attr("disabled").is_some() {
                continue;
            }
            if index_like(k) || k == "__proto__" {
                return None;
            }
            if let Some(at) = keys.iter().position(|x| x == k) {
                if ty == "radio" {
                    props[at]
                        .en
                        .as_mut()?
                        .push(attr(d, f, "value").unwrap_or("").to_string());
                }
                continue;
            }
            let mut p = match tag {
                "select" => {
                    let opts = d
                        .descendants(f)
                        .filter(|&o| {
                            d.tag_name(o) == Some("option")
                                && d.parent(o).is_some_and(|p| {
                                    p == f
                                        || (d.tag_name(p) == Some("optgroup")
                                            && d.parent(p) == Some(f))
                                })
                        })
                        .map(|o| match attr(d, o, "value") {
                            Some(v) => v.to_string(),
                            None => d
                                .text_content(o)
                                .split_ascii_whitespace()
                                .collect::<Vec<_>>()
                                .join(" "),
                        })
                        .collect();
                    Prop {
                        kind: "string",
                        en: Some(opts),
                        desc: None,
                    }
                }
                _ if ty == "checkbox" => Prop {
                    kind: "boolean",
                    en: None,
                    desc: None,
                },
                _ if ty == "radio" => Prop {
                    kind: "string",
                    en: Some(vec![attr(d, f, "value").unwrap_or("").to_string()]),
                    desc: None,
                },
                _ if ty == "number" || ty == "range" => Prop {
                    kind: "number",
                    en: None,
                    desc: None,
                },
                _ => Prop {
                    kind: "string",
                    en: None,
                    desc: None,
                },
            };
            let l = label_of(d, f, mutate);
            if !l.is_empty() {
                p.desc = Some(l);
            }
            keys.push(k.to_string());
            props.push(p);
            if d.element(f)?.attr("required").is_some() {
                required.push(k.to_string());
            }
        }
        if keys.is_empty() {
            continue;
        }
        let mut sch = String::from("{\"type\":\"object\",\"properties\":{");
        let submit = "{\"type\":\"boolean\",\"description\":\"also submit the form after filling (default false)\"}";
        let mut first = true;
        for (k, p) in keys.iter().zip(&props) {
            if !first {
                sch.push(',');
            }
            first = false;
            sch += &format!("{}:{{\"type\":\"{}\"", q(k), p.kind);
            if let Some(en) = &p.en {
                sch += &format!(
                    ",\"enum\":[{}]",
                    en.iter().map(|s| q(s)).collect::<Vec<_>>().join(",")
                );
            }
            if let Some(ds) = &p.desc {
                sch += &format!(",\"description\":{}", q(ds));
            }
            sch.push('}');
        }
        if keys.iter().any(|k| k == "submit") {
            return None;
        }
        if !first {
            sch.push(',');
        }
        sch += &format!("\"submit\":{submit}}},\"required\":[");
        sch += &required.iter().map(|s| q(s)).collect::<Vec<_>>().join(",");
        sch += "]}";
        let desc = format!(
            "Fill the fields of the form #{}{}",
            nonempty(d, form, "id")
                .map(str::to_string)
                .unwrap_or_else(|| (i + 1).to_string()),
            nonempty(d, form, "action")
                .map(|a| format!(" (action {a})"))
                .unwrap_or_default()
        );
        // Taint: the bridge judges the name and description against paint-hidden text. Without computed
        // style, any page text that could match either one sends the page to the bridge.
        for s in [&desc, &name] {
            if !s.is_ascii() {
                return None;
            }
            let dl = s.to_lowercase();
            let dt = js_trim(&dl);
            if dl.chars().any(invisible) {
                return None;
            }
            for h in &texts {
                if dl.contains(h.as_str()) || (u16len(h) > 20 && u16len(dt) > 8 && h.contains(dt)) {
                    return None;
                }
            }
        }
        out.push(format!(
            "{{\"name\":{},\"description\":{},\"inputSchema\":{},\"source\":\"synthesized\",\"annotations\":{{}}}}",
            q(&name),
            q(&desc),
            sch
        ));
    }
    Some(format!("[{}]", out.join(",")))
}

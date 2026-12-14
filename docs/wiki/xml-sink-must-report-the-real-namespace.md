# The XML sink must report each element's real namespace

`DOMParser.parseFromString(feed, 'application/xml')` returned a `parsererror` for every well-formed document whose elements carry an `xmlns` (Atom, RSS 1.0, SVG strings), e.g. the Rust blog feed crates.io's news card reads. Cause: xml5ever closes an element by comparing the end tag's (namespace, local) with `TreeSink::elem_name` of every open element. `ArenaSink::elem_name` answered the HTML namespace for everything except SVG/MathML, so with a default `xmlns` nothing matched: `</title>` popped nothing and the next end tag reported "Current node doesn't match tag". The `stop_parsing ... not implemented` line is only a log warning, not the cause.

Fix: `ArenaSink::new_xml()` keeps a NodeId -> Namespace map filled in `create_element`; `elem_name` returns the exact namespace in XML mode. The HTML sink is unchanged. Genuinely mismatched end tags still produce a parsererror.

Gate: engine/page/tests/w7h53ab_atom_feed.rs (red with `parse_xml` back on `ArenaSink::new()`).

Run the gate with the JS feature on: `cargo test -p manuk-page --features spidermonkey --test w7h53ab_atom_feed`. Without `spidermonkey` the page's scripts never run, so the test reads the `-` placeholder and fails whether or not the fix is present. Verified red with `parse_xml` reverted to `ArenaSink::new()` (`expected perr:0, got: -`) and green with the fix (1 passed).

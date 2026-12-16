# An executed `<script src>` element keeps no child nodes

> Landed USABLE.0.a.b. Gate: `engine/page/tests/g_external_script_has_no_children.rs` (red with `MANUK_SCRIPT_TEXT_CHILD=1`).

## The mechanism

The host fetches a `<script src>` body and places it in the element as a text child so `collect_inline_scripts` can read it.
Chrome's element has `textContent === ""` after execution. `drop_external_script_text` (dom_bindings.rs) removes the children once the
script has run, for scripts in the `external_scripts` set only (inline scripts keep their text, as in Chrome).

## Why it matters

React/Next hydrating `<head>` compares a live script element with its virtual node and throws a hydration mismatch when the live
element still has a child; the retry re-creates the head each pass (login.yahoo.com: unbounded memory, 0 px page).

## What this does not fix, measured

login.yahoo.com still paints nothing after this (3/3 scorecard runs engine-blank, cold 7 s): its CMP throws "Required
oath:guce:consent-host meta tag is not present" although the meta is in the served head and `querySelector` finds it on a static
page; the lookup fails *during* hydration. twitch.tv (kpsdk `fp` script `TypeError: e(...) is null` reading `TextEncoder`) is
blank because the page does not converge inside the 5 s task budget (789 tasks), not because of that one throw. Follow-ups
USABLE.0.a.b.a and USABLE.0.a.b.b in docs/sprint/GRAPH.tsv.

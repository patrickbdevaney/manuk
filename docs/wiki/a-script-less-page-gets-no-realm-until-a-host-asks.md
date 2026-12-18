# A script-less page gets no JS realm until a host asks for one

> Landed FL.P1.2. Gate: `bench/conc/fl_p1_2_ab.py 3 200` (script-less tiny form page, lazy vs `MANUK_LAZY_REALM=0`, same
> release `manuk-mcp`, interleaved, chrome_ver=145.0.7632.116): navigate p50 1.20 [1.17-1.22] ms lazy vs 18.71 [18.29-18.80] ms
> eager (latency half PASS; red with `--mutate=eager`: gap -1.5 ms). PSS at N=5 did NOT move (16.23 vs 16.38 MB): see below.
> Test: `manuk-agent` `tests/g_fl_p1_2_lazy_realm.rs` (red with `MANUK_LAZY_REALM_MUTATE=never` on the onclick click, and with
> `MANUK_LAZY_REALM=0` on "no realm at load").

## The mechanism

The engine already declined a realm for a document with no `<script>` and no `on…` attribute (`needs_script_context` in
`manuk-page`). The MCP server defeated that on every page: it sets the WebMCP bridge as the agent's init script, and
`build_loaded` spliced it in as a `<script>`, so every page "had script" and paid the ~9-17 ms realm build (16 event-loop
preludes, the 330 KB window prelude, native bindings).

Now `build_loaded` runs a conservative TEXT test (`html_runs_no_script`: no `<script`, `srcdoc`, `javascript:`, no `on…=`
token, no `on…` token inside a tag). If the page provably runs no script, the bridge is not spliced and the engine builds no
realm. The first host eval (`eval_value`, `probe_eval`, which is how `webmcp_list`/`webmcp_call` reach the bridge) calls
`Page::ensure_script_context`, which builds the realm over the document as it stands and then runs the init script in it.
If the text test is ever wrong the engine still builds the realm (its predicate is the authority) and `build_loaded` runs
the init script late, so the bridge is never missing.

Pages with an `onclick` (or any `on…` attribute) or any script are unchanged: eager realm, bridge first, same event order.

## What it does not do (yet)

The MCP server polls `webmcp_list` after every call. On a page whose form signature (`webmcp_static_key`) is new, that poll
evaluates the bridge, which builds the realm anyway. So an agent's FIRST visit to a script-less page with a `<form>` still
pays the realm (in the poll, not in `load_async`); later navigates with the same form signature do not. That is why PSS at
N=5 (one navigate per agent) did not move. Listing a script-less page's synthesized `fill_form_*` tools natively, without
a realm, is FL.P1.2.a.

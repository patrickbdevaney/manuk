# A static NodeList still has `item()`

`querySelectorAll`, `document.forms/images/links/scripts`, `getElementsByName` and `select.options` are
native JS Arrays in this engine (live collections are proxies from `collections_js.rs`). An Array has
no `item()`, so `list.item(i)` threw a TypeError.

Who calls it: Griffel, the CSS-in-JS runtime under Fluent UI, walks
`head.querySelectorAll('[data-make-styles-bucket]')` with `.item(y)` to place a new `<style>`. The throw
lands in a React error boundary, which only `console.error`s it: no window error, no
unhandledrejection, `#root` left empty (login.live.com, W7.H1.b.a.a).

Mechanism: `collections_js.rs` installs one `__nodeListItem` function per global;
`define_node_list_item` in `sm/dom_bindings.rs` defines it non-enumerable on every node Array. Do not
put it on `Array.prototype`: libraries treat "has `item`" as "is a NodeList".

**Finding a silent blank SPA:** wrap `console.error` in a local copy of the page. Error listeners alone
see nothing when a boundary swallows the exception.

Gate: `engine/page/tests/g_static_nodelist_item.rs`. Still open: these are `Array.isArray` true and not
`instanceof NodeList`.

# A frame is its own realm, with its own geometry, modules and custom elements

> Landed W7.H4.b.a.a (Speedometer 3.1 first completes on the engine: score 4.24 ± 0.10 on the dev build, chrome_ver=145.0.7632.116).
> Gates: `scripts/iframe-module-gate.py` (module, custom-element, dirty-value and parent-drives-frame cases, all lines Chrome's),
> `scripts/iframe-win-gate.py`, `scripts/iframe-dispatch-gate.py`.

## Every way a benchmark runner found the frame to be second-class

- **Modules.** A frame's `<script type=module>` imports are fetched before its scripts run (`prepare_frame` extracts the import map and
  prefetches the module graph); without it evaluation fails with "module record has unexpected status: New".
- **Reflector identity.** A node's wrapper is cached per global by the *current realm's* document, not by the installed `CURRENT_DOM`:
  a microtask in a frame otherwise made a second wrapper and `insertBefore` said "not a child".
- **Geometry from outside.** `SCROLL_GEOM` and the rect maps belong to the top document. A frame node read while another document is
  installed goes through `layout_rect_in` / the frame rect hook (rects, `offset*`, `client*`, `getComputedStyle` width).
- **Globals from outside.** `contentWindow.someGlobal` reads the frame global's own non-builtin properties.

## Custom elements react at the mutation

`define`, `createElement`, `importNode`, insertion, removal, `innerHTML` and `attachShadow` trees upgrade, connect and disconnect
synchronously. Upgrade is `Object.setPrototypeOf(el, ctor.prototype)`, never copied descriptors: copying made own properties that
ReactiveElement (Lit) then clobbered. The wrappers in `collections_js.rs` are inert until a first `define`.

## Traps that looked like framework bugs

- Removing the `value` attribute must not erase a typed value (dirty value flag; React does exactly this inside `input`).
- `innerHTML` of a `<script>`/`<style>` serialises its text verbatim; escaping broke Handlebars templates.
- An `EventTarget` subclass is `instanceof` its own class only, and its listeners work although it is not a node.
- `clientTop`/`clientLeft` missing made chart mouse maths `NaN`.
- `performance.now()` advances inside one task (real time plus skipped virtual time).

## Still missing

SVG element geometry (`ownerSVGElement`, `createSVGPoint`, a real `getBoundingClientRect` on `<rect>`), `Range.getClientRects`,
and `MouseEvent.pageX` (hard-coded 0).

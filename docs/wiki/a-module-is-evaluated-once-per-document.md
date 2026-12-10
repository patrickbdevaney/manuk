# A module is evaluated once per document, so the module registry lives per document

W7.H5.3.a. crates.io (SvelteKit) painted an empty `<main>`: `can't access property "nodes", n is null`, then
Svelte's `missing_context`. The cause was not Svelte and not the DOM: **the shared Svelte runtime chunk
(`chunks/ZFwS8PsW.js`) was evaluated twice**, once for `entry/start` and again for `entry/app`.

## Why the page component saw a null active effect

Svelte keeps its "currently running effect" in a module-level `var`. Two evaluations of one chunk are two
unrelated variables. The router (instance 1) ran effects; the page component imported instance 2, where the
variable was still `null`. Every template function then read `null.nodes`.

## Why there were two instances

The host's module cache (`ESM_MODULE_REGISTRY`, keyed by resolved url) is what makes a url compile once. It
was emptied at every script pass: inside `set_module_graph_sources` (a document re-seeds, and module code
runs *before* the first deferred pass) and at the end of the deferred pass. A page keeps importing after the
pass (`import("entry/app")` after its first await), so the late `import()` found an empty cache and
compiled the whole closure again.

## The rule

The registry's lifetime is the **document's realm**: emptied where a realm is built
(`PageContext::load`) and on `Page::drop`, never per pass. Found with a local proxy that patched the served
chunk to log which module evaluation each `$` call belonged to (`INST 1`, `INST 2`); no engine-side symptom
named it.

Gates: `engine/page/tests/w7h53a_module_single_instance.rs` (a late `import()` must see the instance the
static graph evaluated; red with the old per-pass clear: `late-saw=2 evals=2`).

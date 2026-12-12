# A frame's listeners live in the frame's own JS realm, and a frame can be navigated from script

Speedometer 3.1 sat at step 1 ("1 / 174") on the engine because the runner drives each workload through one iframe from the PARENT: `frameInput.dispatchEvent(new Event('change'))`, `frameCheckbox.click()`, then `frame.src = <next workload>`. Two engine gaps, found with reduced fixtures (tests/fixtures/iframe-dispatch):

1. **Parent-driven events reached no listener.** Each child `Page` has its own `PageContext` global holding its own `__listeners`. The parent's reflector for a frame node ran `__dispatchEvent` in the PARENT global, found an empty table, and did nothing (`TypeError: checkboxes[i] is undefined` followed inside a timer, so the step never finished). Fix (dom_bindings.rs): `PageContext::load` registers its global by arena address (`FRAME_GLOBALS`, dropped in `Drop`); `el_dispatch_event` / `el_click` call `__dispatchEvent` inside the owning realm (`dispatch_in_owning_realm`), with `CURRENT_DOM` switched to the frame's arena so a node the parent created in the frame lands in the frame's `__nodes`, not in a `__nodes_<addr>` map nobody reads.
2. **`frame.src = ...` after the frame loaded never navigated.** `pending_iframes` treated "already in `iframes`" as done; `iframes` holds the post-redirect URL, so it cannot tell "loaded" from "re-pointed". `Page::frame_requested` records the resolved `src` last asked for; a different `src` is a navigation (and fires `load` again). `settle_async` now also runs `fetch_and_load_iframes` each slice, because a navigation made by script after load had no other pump.

Remaining stall (not fixed): the 3rd workload (TodoMVC-WebComponents, step 6) - events dispatched into custom-element shadow roots of a frame.

Gate: scripts/iframe-dispatch-gate.py (red on HEAD before the change: `r=none`; red with `--child` swapping in a child with no listener script).

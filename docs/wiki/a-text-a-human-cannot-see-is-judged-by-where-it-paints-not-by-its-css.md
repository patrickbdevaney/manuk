# A text a human cannot see is judged by where it paints, not by its CSS

The injection shield (`agent/src/shield.rs`) sorts every text run into seen / withheld from the laid-out fragment tree. The
hiding tricks that matter are not one property: opacity, visibility, offscreen, zero size, tiny font, camouflage, **and**
clip-path, overflow clip, scale(0), an opaque box painted over the text, content-visibility.

Mechanisms that were wrong and are now pinned by `mcp/tests/leakage.rs` (45 canaries, 30 Chrome-visible controls):
* `visibility` inherits but a descendant can switch it back on, so the hidden reason ENDS at a visible box/element.
* An accessible name is built from all descendant text: pruning the hidden child is not enough, scrub its words from the parent's name.
* Contrast against a gradient is judged against every stop; against a `url()` image it is not judged at all.
* The agent's cascade is `MinimalCascade`, not Stylo (agent/Cargo.toml says why): a property only Stylo maps is invisible to the
  shield. `clip-path` and `content-visibility` were exactly that, and an engine-only fix had no effect until the minimal cascade parsed them.
* Text under an overlay is withheld only for NON-interactive text: `act` names a covered target in its refusal, which needs it listed.

# Text ARIA leaves unnamed must still reach the agent, in reading order (DRIVE.1)

**Symptom.** A feed built from `<li>Item 45: amber</li>` observed as a bare `# Feed` heading, and
`extract` returned `Price: today$48` for `Price: <b>$48</b> today`.

**Why the first happened.** An agent observation lists *named* nodes. ARIA gives `listitem`, `term`,
`definition` and a `div` with mixed children no name from content, and Chrome names them `""` too, so
the engine's tree is right. Chrome's tree also has StaticText children; ours has none. The words were
in no node's name. The fix is in the observation layer (`agent/src/lib.rs` `fill_text`), not in
`manuk-a11y`: the plain tree (hit testing, `resolve`, Chrome node-match) is unchanged.

- Fill only a node that has a text node of its own. Inline phrasing children (`b`, `span`, `em`, …)
  with no name and no interaction merge into the line and are not listed again.
- Skip text an ancestor's name already carries, and never fill under a link or button.
- Hidden words stay out: unlisted elements contribute nothing, and the session scrubs shield-withheld
  runs from names.

**Why the second happened.** `Page::visible_text` and the shield sort runs into DOM order (for floats
and abspos boxes) keyed by each run's **element**. A block's bare runs share the block's key, which is
lower than any inline child's, so all of them sorted first. `RunKeyer` keys by the run's **text node**
(`TextFragment::origin`), and keeps a `::after` run behind the text it follows.

**Gates.** `mcp/tests/loose_text.rs` (mutant `MANUK_LOOSE_MUTATE=off`), and
`manuk-page` `visible_text_reads_inline_and_out_of_flow_text_in_dom_order`.

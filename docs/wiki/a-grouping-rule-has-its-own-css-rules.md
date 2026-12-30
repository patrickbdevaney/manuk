# A grouping rule has its own `cssRules`, and a rule keeps its identity

`__ruleList` (engine/js/src/sm/event_loop.rs) is the one live `CSSRuleList` over a block of rule
text. The sheet, a constructed `CSSStyleSheet` and every `@media`/`@supports`/`@layer`/
`@container`/`@scope`/`@starting-style` rule use it, so a nested `insertRule` rewrites the
element's text and reaches the cascade like any other write.

- A rule reads and writes through a slot holding its current index; `insertRule`/`deleteRule`
  shift the slots. CSS-in-JS runtimes hold rule objects across inserts.
- A sheet is told apart from a rule by `ownerNode`/`replaceSync`, not by `cssRules`.
- Found on disneyplus.com (Stitches), which painted blank. Gate:
  engine/page/tests/fl_h16a_grouping_rule_cssrules.rs.
- Page exceptions are logged under the `page.console` tracing target:
  `RUST_LOG=page.console=info manuk render --gui-path <url>`. A `manuk_js` filter hides them.

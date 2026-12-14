# `cqw`/`cqh`/`cqi`/`cqb`/`cqmin`/`cqmax` under the servo Stylo build

## The gap

Stylo 0.19 parses the container-query length units only under its `gecko` feature (`values/specified/length.rs`: `"cqw" if !in_page_rule && cfg!(feature = "gecko")`). In the servo build the **whole declaration** is invalid and vanishes. github.com's hero `<video>` laid out 0x0 because of it. Misdiagnosis to avoid: a literal `4rem` beside the unit behaves the same (the rule is dropped, an earlier one wins); only a `var()` spelling shows `width: auto`.

Patching Stylo is ruled out (I2). Our cascade also calls `compute_for_declarations` with no element, so Stylo's own container lookup would find no container even if it parsed the unit.

## The mechanism

`engine/css/src/cq_units.rs` rewrites a number plus cq unit in a declaration VALUE to `calc(N * var(--manuk-cqw,1vw))` (or `--manuk-cqh`, `1vh`). On the sized re-pass, the children and `::before`/`::after` of every measured query container get `--manuk-cqw`/`--manuk-cqh` declared (1% of its content box; height only for `container-type: size`). Inheritance then does the nearest-container and per-axis lookup; the `var()` fallback is the spec's no-container viewport fallback.

- The rewrite must skip selectors (`.w-\[50cqw\]`), preludes, strings, comments and unquoted `url()`. It tells them apart by how a segment ends: `{` means prelude.
- `@supports`, `CSS.supports()` and the CSSOM setter use the viewport twin (`5cqw` -> `5vw`) instead: a `var()` value would make anything look valid.
- `needs_container_pass` runs the sized pass for `@container` OR cq units beside a declared container. It replaced the `@container` substring test in `engine/page` and the cascade's `pre_pass`.

## Gate

`engine/page/tests/w7h8eaaa_cq_units.rs` (no injection: 512 where 200 is right) and `w7h8eaa_hero_video.rs::real_github_rules_give_video_a_box` (no rewrite: 0x0). Real site: `scripts/w7h8ea-gui-video.py --pages h35 --runs 3`.

## Not covered

One sized pass: a container whose own width is in cq units is measured from the viewport fallback first, so its descendants read that (256 where Chrome gives 100). A custom property holding a cq unit resolves where it is declared, not where it is used. Vertical writing modes.

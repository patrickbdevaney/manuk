# FL.H1.3 — low-ink cohort: image-box census, one mechanism fixed

## Census (first 1280x720 viewport)
`scripts/fl-h13-census.py`, raw rows in `census.tsv`: the same JS in Chrome (manuk-mcp `--backend chrome`) and in
manuk (`MANUK_RENDER_EVAL`, run after load). `img` = loaded images; `bg` = elements with a url() background.
The counts say what is in the box tree after load, not what reached the pixels (h75 below is the difference).

| site | Chrome 145.0.7632.116 | manuk (HEAD 80ee8f36b) |
|---|---|---|
| h04 | img 1 (2k px) | img 1 (0k px), svg 4 (11k px), bg 1 (0k px) |
| h15 | img 34 (194k px), svg 17 (14k px) | none |
| h17 | img 1 (921k px), svg 1 (2k px) | img 2 (3k px), bg 1 (921k px) |
| h35 | img 1 (14k px), svg 7 (353k px), video 1 (212k px) | svg 5 (2k px), video 1 (212k px) |
| h41 | none | bg 1 (5k px) |
| h53 | n/a (probe refused) | img 2 (9k px) |
| h74 | img 7 (42k px), svg 1 (0k px), canvas 1 (921k px) | img 1 (2k px), canvas 1 (921k px), bg 1 (921k px) |
| h75 | img 25 (922k px), svg 2 (1k px), bg 1 (0k px) | img 25 (922k px), svg 2 (1k px) |
| h76 | img 3 (13k px) | svg 1 (0k px), canvas 1 (921k px) |
| h82 | iframe 1 (23k px) | none |
| h92 | svg 5 (11k px), bg 6 (15k px) | svg 3 (7k px) |

## Cause per site (one each; there is no cause shared by several sites)

| site | cause | evidence |
|---|---|---|
| h75 openstreetmap | **tiles loaded and laid out but never painted: a `load` handler's class write got no restyle. FIXED** | census equal (25 img both); fixtures; A/B below |
| h04 startpage | reference wall: Chrome shows "Access Suspended", manuk the real page | PNG pair |
| h41 bankofamerica | reference wall: Chrome shows "Access Denied" | PNG pair |
| h35 github | already usable 3/3 before the fix | band, A/B off arm |
| h92 yandex | manuk's content blocker removes the cookie banner Chrome shows (deliberate) | `MANUK_CONTENT_BLOCK=0` paints it |
| h53 instagram | 42 `data:` URL scripts never run; with them run, `window.DOMStringMap` is missing; with both, the app stays `content-visibility:hidden` | `data-url-scripts.patch`, FL.H1.3.a |
| h17 login.live | manuk is served/builds an older sign-in design (card top-left) | PNG pair; cause unknown |
| h82 google travel | manuk lands on Google's verification/unsupported-browser path | census title, stderr; cause unknown |
| h15 dailymotion | engine-blank: event loop hits its task ceiling | stderr |
| h74 google maps | canvas/WebGL map tiles not drawn | PNG pair |
| h76 apple maps | grid-line ink and control icons; D=2.0 | PNG pair; cause unknown |

## The fix
`Page::relayout` restyled only when the node count or style sources changed, then cleared all dirty bits, so an
attribute write (class, style) made between cascades was lost. It now counts dirty nodes; `fire_lifecycle` relayouts
when a load handler wrote attributes without reading geometry. Red control: `MANUK_NO_ATTR_RESTYLE=1`.

## Paired 3-run A/B (`ab.tsv`, corpus `corpus.tsv`, one binary, shared Chrome references, chrome_ver=145.0.7632.116)
Arms ran one after the other (fix first), not interleaved; cold_s is not comparable between them.
- h75: off degraded 3/3 (D=18.0 ink 0.10) -> fix usable 3/3 (D=13.4 ink 0.86).
- 10 controls (h01 h06 h11 h21 h30 h44 h47 h58 h66 h79, every k-th of the usable-3/3 sites): usable 3/3 in both arms.
- Other cohort sites: same class in both arms.

## Gate verdict: NOT MET
Required >= 3 of the 11 usable in 3/3; got 2 (h35, which was already usable, and h75). The other clauses pass:
table, 0/10 controls worse, fixture red -> green (`engine/page/tests/fl_h13_attr_restyle.rs`).

## FL.H1.3.a: h53 instagram (`a-scorecard.tsv`)
Three gaps on one boot path: `data:` URL scripts, `window.DOMStringMap`, and `CSS.supports('content-visibility',
'hidden')` answering false, so instagram's own `removeProperty('content-visibility')` was skipped.
h53: degraded 3/3 (ink ratio 0.04, `ab.tsv`) -> usable 3/3 (D 12.4-13.0, ink ratio 1.09). The 10 controls are usable
3/3 (compared with the `ab.tsv` fix arm, not re-run side by side). h53 cold start went from 6.4-6.6 s on the splash to
15.9-17.3 s with the app booting. Still visibly different from Chrome: clipped logo, missing input and button
rounding. chrome_ver=145.0.7632.116.


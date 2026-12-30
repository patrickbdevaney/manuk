# FL.H1.3.b — h17 login.live and h82 google travel

## The test that selects the old page: the User-Agent string, read by the server
Neither site runs a script or feature test for this; the HTML that arrives is already different.
`ua-probe.sh` (plain HTTP, no JS, 3 runs) -> `ua-probe.tsv`, strings in `ua-variants.tsv`.

| User-Agent | google.com/travel/ | login.live.com bundle |
|---|---|---|
| manuk (with or without the extra `;`) | `/travel/flights/unsupported` | `login_v2` (old) |
| Manuk + `Chrome/145` alone | unsupported | `login-fluent_v2` |
| Manuk + `(KHTML, like Gecko)` alone | unsupported | `login_v2` |
| AppleWebKit + Chrome, then `Manuk/1.0.0` | flights | `login-fluent_v2` |
| Firefox | flights | `login-fluent_v2` |
| `Gecko/20100101` + Manuk | flights (1 of 3 `sgsync` interstitial) | `login_v2` |
| Chrome | flights (2 of 3 `sgsync`) | `login-fluent_v2` |

`sgsync` is a cookie-sync page that runs script before going on; this probe cannot follow it.
Manuk's User-Agent is honest by policy (`engine/net/src/lib.rs`, `user_agent`), so it was not changed. Serving the new
pages would need a browser-compatibility token, which is an owner decision.

## The engine gap: the old pages were also drawn wrong
Chrome 145.0.7632.116 sent manuk's User-Agent gets the same old pages and scores **usable** on both
(h17 D=4.8 ink 0.52, h82 D=7.6 ink 0.57, one capture each). So the old page alone does not explain `degraded`.

- h17: `#outer` is `position:absolute; display:table` over the viewport, `#middle` a `table-cell` with
  `vertical-align:middle`. `layout_abs` never ran the table algorithm, so the cell was 440x455 instead of 1280x720 and
  the card sat at the top-left. **Fixed** (`Ctx::abs_table_content`).
  Test: `an_absolutely_positioned_table_stretches_its_cell_to_a_definite_size` (manuk-layout); with the new branch
  disabled it fails with cell 400x100 instead of 800x600.
- h82: manuk draws the upgrade page's text like Chrome, but the balloon illustration at the top right is cut at y=150
  and drawn differently (ink 0.48). Not fixed: FL.H1.3.b.a.

## 3-run result (`ab.tsv`, chrome_ver=145.0.7632.116)
- h17: degraded 3/3 (D=9.1 ink 0.48, `../h13/ab.tsv`, both arms) -> **usable 3/3** (D=6.5 ink 0.55).
- h82: degraded 3/3, unchanged (one run ink 0.16).
- 10 controls of FL.H1.3 (h01 h06 h11 h21 h30 h44 h47 h58 h66 h79): usable 3/3. No off arm was re-run beside them.

Also seen, not fixed: an in-flow table ignores a percentage height (`height:100%` in a 600px block gives the content
height; Chrome gives 600). FL.H1.3.b.b.

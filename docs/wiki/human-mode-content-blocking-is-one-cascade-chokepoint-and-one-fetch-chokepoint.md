# Human-mode content blocking: one fetch chokepoint, one cascade chokepoint, off everywhere else

*W7.H3. EasyList + EasyPrivacy (pinned under `engine/net/data/`) on Brave's `adblock` engine, default ON in the GUI human view, OFF for agent/headless/tests.*

## The rule

`manuk_net::humanblock` is a process-global switch (`set_enabled`), flipped on only by `gui::run` and `render --gui-path` (opt out `MANUK_CONTENT_BLOCK=0`). **Network:** `fetch_scoped` refuses a
page-initiated request the lists match (a request with no initiator = top-level navigation is never blocked). **Cosmetic:** the hide sheet (`selector{display:none!important}`, one rule per selector so one
unparseable selector cannot void a list) is appended LAST at `cascade_styles_inner`, because the page has ~10 cascade call sites and only that function is common to all of them. The document URL reaches it
through `Dom::document_url`, set in `Page::from_dom`.

## What not to do

Do not add the sheet in `sheets_of`/`initial_sheets_with_external`: the first Page::load cascade does not go through `sheets_of`, and the first attempt hid nothing. The `adblock` Engine is not `Send`: one
thread owns it and answers over a channel. Page content stays untrusted: filter lists never see page-controlled state beyond class/id tokens.

## Measured

39/40 fixture conformance; same-HEAD scorecard A/B in `docs/sprint/w7/HUMAN-SCORECARD.md` (W7.H3): usable count 13-14 ON vs 14 OFF (a correctly hidden house-ad banner scores as divergence against an unblocked Chrome reference).

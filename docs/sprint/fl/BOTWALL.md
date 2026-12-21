# FL.H3.1 — bot-wall classification, paired against headless Chrome (chrome_ver=145.0.7632.116)

Census row: FL.H3 mechanism #1 (`docs/sprint/fl/MECHANISMS.md`) named six sites as server bot walls
(h10 apnews, h14 twitch, h20 amazon, h22 etsy, h36 stackoverflow, h43 paypal). The test: is each site walled for
**headless Chrome from the same host too**? If Chrome gets the challenge, the site is `noref` (no usable reference;
classification corrected, engine untouched). If Chrome gets the real page, the site moves to the engine-fix list
with the difference named. The rubric is untouched: `engine-blank` is still checked before `noref`.

## Method (one paired run, same host, same session)

* Script: `scripts/fl-h31-botwall.sh` (run from the repo root). Each site gets `target/release/manuk render <url>
  --width 1280 --height 720` (title from the `Rendered:` line, height from `content height`) and then
  `chrome --headless=new --no-sandbox --disable-gpu --incognito --dump-dom <url>` from Chrome for Testing 145.0.7632.116.
  A `curl -sI` header probe is recorded as vendor evidence only (curl is not an engine path).
* Raw run: `docs/sprint/fl/botwall/run2-raw.tsv`; manuk stdout `botwall/<id>.manuk.txt`; Chrome DOM
  `botwall/<id>.chrome.html.gz`.
* Checker: `scripts/fl-h31-botwall-check.py` (reads the Chrome DOMs). A Chrome capture is **walled** iff it has a
  challenge-vendor marker (cf-chl, challenge-platform, "Just a moment", captcha-delivery/datadome, awsWafCookieDomainList,
  gokuProps, x-kpsdk) AND fewer than 60 visible words. Output: `botwall/check.tsv`, exit 0 with `mismatches=0`.
* Red proof: `python3 -I scripts/fl-h31-botwall-check.py --force-verdict h14=noref` marks twitch as `noref`, prints
  `MISMATCH` and exits 1. The gate goes red when a verdict disagrees with the Chrome capture.

## Result

| id | site | vendor (Chrome-side evidence) | Chrome capture | Chrome walled? | manuk title / height (this run) | verdict |
|---|---|---|---|---|---|---|
| h10 | apnews.com | Cloudflare (`cf-chl`, `challenge-platform`, "Just a moment...", 47 visible words) | challenge page, title "Just a moment..." | **yes** | "Associated Press News: Breaking News, Latest Headlines and Videos \| AP News" / 16166 px | **noref** |
| h20 | amazon.com | AWS WAF (`awsWafCookieDomainList`, `gokuProps`; `AwsWafIntegration` script) | 2007-byte WAF shell, no title, 0 visible words | **yes** | URL as title / 24 px (script `ReferenceError: AwsWafIntegration is not defined`) | **noref** |
| h22 | etsy.com | DataDome (`captcha-delivery`, `x-datadome: protected`) | challenge shell, title "etsy.com" | **yes** | "etsy.com" / 46 px | **noref** |
| h36 | stackoverflow.com | Cloudflare (`cf-chl`, "Just a moment...") | challenge page, title "Just a moment..." | **yes** | "Just a moment..." / 720 px | **noref** |
| h43 | paypal.com/signin | DataDome (`datadome` script, `x-datadome: protected`) | challenge shell, title "paypal.com" | **yes** | "paypal.com" / 50 px | **noref** |
| h14 | twitch.tv | Kasada (`x-kpsdk` fp script on `k.twitchcdn.net`), **not** a wall for Chrome | **real Twitch home page**: title "Twitch", 315 KB, 284 visible words ("Live Channels", "Log In", "Sign Up") | **no** | "Twitch" / 720 px (viewport only) | **engine-fix** |

Counts against the census: of the six, **five are walled for Chrome too** (noref, classification stands). The census
bot-wall count of six drops to five; twitch is an engine defect, not a server wall. This corrects the MECHANISMS row, which
is not edited here.

### Engine-fix: h14 twitch — the difference named

Chrome renders the page; manuk does not. `manuk render https://www.twitch.tv/ --gui-path` (this run) prints:

* `a page <script> threw error=TypeError: can't access property "TextEncoder", e(...) is null at
  https://k.twitchcdn.net/.../fp?x-kpsdk-v=j-1.2.1124 inline#7`. Chrome renders the page from the same script (its console
  was not captured, so "no error" is inferred from the rendered DOM, not observed).
* `settle wall budget spent — the remaining dynamic scripts are not run ran=7`
* `page fetches exceeded the load budget — settling with what arrived round=1`

The plain `manuk render` (no `--gui-path`) run shows 720 px and no script error in stderr, so the failure is only visible on
the `--gui-path` path. The follow-up is FL.H3.1.a (a new graph row).

## Caveats (said once)

* **One run.** Live sites move. h10 and h36 are load-dependent on the manuk side: the census capture of apnews was
  "Just a moment..." at 5 s, and this run rendered the real AP page (16166 px). The Chrome side was a challenge both times.
  The verdicts above concern the **Chrome** side, which is what makes a reference unusable.
* The manuk-side title for amazon is the URL (no `<title>`); the 24 px render is the WAF shell, so the engine is walled too
  in effect. This is recorded as noref, not as an engine bug.
* No SCOREBOARD row. These are diagnosis numbers at one time, not a benchmark claim.

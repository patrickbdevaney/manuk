# USABLE.0.b.a — trigger of the amazon h20 interstitial (2026-12-16)

Named cause: **Amazon's AWS WAF JavaScript challenge.** Amazon answers a document request that carries the
standard `Accept` / `Accept-Language` headers with HTTP **202** and a challenge page (`awsWafCookieDomainList`,
`challenge.js` from `*.token.awswaf.com`; the page calls `AwsWafIntegration.getToken()` then
`window.location.reload()`). A browser that runs that script obtains a token and gets the real page. Manuk does
not run the challenge in its probe path, and does not present it as a challenge either.

Not the cause: the User-Agent. Chrome's UA and Manuk's UA produce the same response when the headers are the same.

## Evidence (all `chrome_ver=145.0.7632.116`; raw rows in `USABLE0ba-probe.tsv`)

| request | status | bytes | result |
|---|---|---|---|
| curl default UA, no Accept | 503 | 2671 | "Sorry! Something went wrong!" page |
| Manuk UA, no Accept | 202 | 0 | empty |
| Chrome UA, no Accept | 202 | 0 | empty |
| Chrome UA + Accept + Accept-Language | 202 | 2007 | AWS WAF challenge |
| Manuk UA + engine default Accept / Accept-Language / Accept-Encoding (3 replays) | 202 | 2007 | AWS WAF challenge (fixture `USABLE0ba-amazon-waf-202.html`) |
| `manuk render` x5 today | — | — | 5/5 identical: 435 px, "Click the button below to continue shopping" page |
| scorecard USABLE0b, 3 runs (2026-12-14) | — | — | 2 runs interstitial, 1 blank |

The engine's default header set (`engine/net/src/lib.rs:3028-3034`) is the one that gets the challenge. The
cookie jar probe (two requests, Chrome headers) set no cookie, so no token is obtained without running the script.

## What is not established

- The render path ends on the "Continue shopping" page, not on the challenge page, in 5/5 renders today. I did
  not trace whether that is the engine executing `challenge.js`, reloading, and getting Amazon's post-token page
  (or a different response), nor why 1 of 3 scorecard runs was blank. This is what follow-up USABLE.0.b.a.a must
  settle before choosing a fix.
- Only the engine's default header set was replayed with curl. The engine's TLS and HTTP/2 stack was not compared.

## Policy consequence

The constitution and F2 forbid solving or bypassing hard walls. Running the challenge script to get a token would be
close to that line, so the follow-up leans toward detecting the challenge and showing the honest F2 interstitial. That is a
recommendation for USABLE.0.b.a.a, not a decision made here.

## Check

`scripts/usable_h20_trigger.py --check` exits 0 on the recorded fixture and the probe row. Red proof: with
`--body` pointing at Amazon's 503 page it exits 1 (`FAIL: body classified as 'other'`).

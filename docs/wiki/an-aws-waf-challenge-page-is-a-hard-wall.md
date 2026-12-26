# An AWS WAF challenge page is a hard wall, not a page

amazon.com answers the engine's default headers with `202` + a ~2 KB body whose only job is to run
`challenge.js` from an `*.awswaf.com` host (marker `awsWafCookieDomainList`). Manuk does not solve
challenges (Constitution), so before this the render ended on a "Continue shopping" stub that looked
like a broken site.

`detect_aws_waf_challenge(status, body)` in `engine/page/src/lib.rs` (status 202 AND the marker AND
`challenge.js` AND `.awswaf.com/`) is checked in `fetch_document` (GUI/prefetch path) and
`fetch_streaming_page` (default `manuk render` path; first 16 KB of the raw body is kept for it).
On a hit the page is the F2 honest interstitial (`HardWall::AwsWafChallenge`). Unit test
`aws_waf_challenge_detected_and_interstitial_is_honest` goes red if the marker check is removed.

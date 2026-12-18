# A matching nonce authorizes a `<script src>` on any host

> Landed USABLE.1.e. Gate: `scripts/human-scorecard.py` on h36 (stackoverflow.com) alone, 3 runs, chrome_ver=145.0.7632.116:
> engine-blank 0/3 with the fix (dominant colour share 0.929-0.932, blank is >= 0.995); engine-blank 3/3 with the pre-fix
> binary. Unit test: `manuk-net` `csp::tests::a_matching_nonce_authorizes_a_script_src_on_any_host`.

## The mechanism

stackoverflow.com answers a non-browser client with Cloudflare's managed challenge (`cf-mitigated: challenge`, HTTP 403,
"Just a moment..."). With JavaScript on, its `<body>` is empty: the only visible markup is inside `<noscript>`. Everything
on screen is drawn by a script that an inline bootstrap appends at runtime, `/cdn-cgi/challenge-platform/...`, after it
sets `script.nonce`.

The page's CSP names no host for that loader:

    script-src 'nonce-…' 'unsafe-eval' https://challenges.cloudflare.com

manuk checked a `<script src>` against the policy's URL sources only, so the same-origin `/cdn-cgi/…` load was blocked
("CSP blocked a dynamically added <script src>"), nothing ran, and the page painted blank in under a second.

CSP3 §6.6.2.2 (script-src pre-request check): a script element whose nonce matches a `'nonce-…'` source of a policy is
allowed by that policy **whatever its URL**. `Csp::allows_script_url_with_nonce` adds that; both `<script src>` paths in
`manuk-page` (the parse-time fetch and the dynamically added script) pass the element's `nonce` attribute. A missing, empty
or wrong nonce falls back to the URL check, so nothing that was blocked before is allowed without a matching nonce.

## What it does not do

The page still shows the challenge, not stackoverflow's content: it is the same interstitial headless Chrome gets (the
harness has no Chrome reference for h36, so the site scores `noref`, not usable). Passing the challenge is not a goal.

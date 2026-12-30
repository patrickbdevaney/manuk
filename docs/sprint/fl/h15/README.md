# FL.H1.5: engine-blank h23 walmart, h54 tiktok, h78 mapquest (2026-12-30)

Before (h1-census) / after (`render --gui-path`, 3 runs, runs.tsv), visible words:

| site | Chrome wall check, same minute | before | after | gate (>=200) |
|---|---|---|---|---|
| h23 walmart | served, 539 words | 0 (census), 17 today | 482 482 482 | met |
| h54 tiktok | served, 268 words | 0 | 107 93 97 | NOT met |
| h78 mapquest | AWS WAF challenge, 0 words | 315 (census) | 316 316 270 | met |

First script error on walmart and tiktok: `getRandomValues` TypeMismatchError. The shim read
`constructor.name`, so a `Uint8Array` subclass was rejected. h78 was not blank in manuk at all.

Tiktok now paints nav, tabs and 3 video cards. Still failing in it: `m.text is not a function`,
`N(...) is undefined` (`.toString`), and the load budget runs out (40 s budget: 116 words). FL.H1.5.a.

Red proof: with the old shim `engine/page/tests/g_crypto.rs` reads `subclass:false fakeThrow:false`.

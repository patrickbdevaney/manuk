# FL.H3.3.c — h15 dailymotion: the named mechanism (chrome_ver=145.0.7632.116, 2026-12-22)

Three renders of `manuk render https://www.dailymotion.com/ --gui-path` (release binary, logs `r1.log r2.log r3.log` here):

| run | console | load budget / fetch | content height | visible_words | wall |
|---|---|---|---|---|---|
| 1 | none (script never ran) | `manuk_net: timed out after 8.0s` fetching `static.neon-ssr.dailymotion.com/.../app.7af4…js`, "external script fetch failed" | 13 px | 0 | 11.9 s |
| 2 | `[Apollo] Could not create client, retrying... SyntaxError: JSON.parse: unexpected character at line 1 column 1` x4, then page redirects itself to `/us?retry`, same error x3 | no budget hit | 1261 px | 45 | 13.8 s |
| 3 | same as run 2 | no budget hit | 1261 px | 45 | 13.4 s |

## Two mechanisms, one of them engine-side

1. **Run 1 (13 px, "hit the fetch load budget"): a network timeout of the one script that boots the app** (8 s per-request
   cap, `MANUK_NET_TIMEOUT_MS`). Transient, load/network dependent; not an engine defect. This is the "varies run to run" case in AB.md.
2. **Runs 2 and 3 (the stable degraded state): the OAuth token request is sent with a lowercase method.** The page does
   `fetch(CORE_AUTH_ENDPOINT /* oauth2.dailymotion.com/v2/token */, {method:"post", body: grant_type=client_credentials…})`
   (app.js, `v={headers:{…urlencoded},method:"post"}`). Fetch's "normalize a method" byte-uppercases
   DELETE/GET/HEAD/OPTIONS/POST/PUT; manuk put the literal `post` on the wire.
   Evidence (a fetch-wrapping probe page run through manuk): `post https://oauth2.dailymotion.com/v2/token -> 400 ct=text/html len=915`;
   every following `POST api.dailymotion.com/v1/graphql -> 401 text/html`. `curl -X post` to the token endpoint = 400 text/html,
   `curl -X POST` (same body, Chrome or manuk UA) = 200 application/json. So `res.json()` correctly rejected on an HTML body
   (the FL.H3.3 json() guard was never the bug) and Apollo never got a token → no client → 45 words, then `/us?retry`.

Fix: `fetch()` and `XMLHttpRequest.open()` normalise those six methods (PATCH/custom untouched), engine/js/src/sm/event_loop.rs.
Gate: engine/page/tests/g_h33c_fetch_method_normalized.rs (RED before: wire methods `post`, `Put`, `post`).
Follow-up FL.H3.3.c.a re-measures h15 with the scorecard (the page may still be degraded for other causes).

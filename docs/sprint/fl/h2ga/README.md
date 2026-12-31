# FL.H2.g.a: a sandboxed tab's subresource fetches overlap

chrome_ver=145.0.7632.116. Sandboxed-tab path only (the default on Linux).

## Gate
`isolation/tests/parallel_fetch.rs`: page with 5 scripts, each held 1 s by the server, loaded in a `manuk-renderer`:
1.12 s with 5 requests on the server at once. Control in the same test (broker serves one request at a time, as before):
5.08 s, 1 at once. All manuk-isolation tests pass (seam, seam_fetch, seam_state included).

## Live task
`live-new.tsv`: t072 notion.so read+scroll 3/3 (load average 58-72). FL.H2.g measured 0/3 on the same task with serial
fetches (load average 34-156): a different session, not an interleaved control arm.

## Not covered
Page `fetch()` uses the streaming pair, which the renderer still drains with blocking calls (FL.H2.g.a.a, not measured).

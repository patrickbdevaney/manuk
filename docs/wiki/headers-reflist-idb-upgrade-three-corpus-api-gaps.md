# Three Web API gaps the corpus pages hit: mutable Headers, `relList`, late `createObjectStore`

**Headers.** The `Headers` object on `Response`/`Request` was read-only (`get/has/forEach/iterator`).
proton's cache layer calls `new Response(..).headers.set(..)`, which threw and surfaced as unhandled
rejections. It now has `append/set/delete`; `clone()` copies the current pairs, so a clone's headers do
not alias the original's.

**relList.** `link/a/area.relList` was undefined; irs.gov's loader reads `link.relList.supports('preload')`
and died. `__mkClassList(el, attr, supported)` is now generic over the attribute, with a per-attribute
view cache so `relList` and `classList` don't collide. `supports()` answers from a small vocabulary
(link vs a/area); `classList.supports` still throws.

**IndexedDB upgrade.** (1) A versionchange transaction's scope is every store of the database, including
ones created after it started, so `tx.objectStore('x')` right after `createObjectStore('x')` works.
(2) The upgrade window closed on `queueMicrotask`, which runs ahead of native promise jobs here, so
`upgrade(db){ await ..; db.createObjectStore(..) }` (the `idb` library) threw InvalidStateError and the
store never existed (mastodon: "no object store named ..."). It now closes four native promise hops later.

**Not a gap.** `json()` on a non-JSON body already rejects with SyntaxError (fixture g_h33_fetch_json_nonjson
is green before and after); h15 dailymotion's failure has another cause.

Gates: engine/page/tests/g_h33_*.rs (run with `--features stylo,spidermonkey`; without it Page::load runs
no script and every claim reads "-").

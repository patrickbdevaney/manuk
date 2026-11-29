# A closed page must let go of its decoded images before the next one loads

*W7.P2. One engine process walking rfc > w3c > mdn > a 15-node form ended at 99-126 MB; the form alone is 32 MB.*

## The gap

`canvas::reset()` ("forget every canvas ... one per tab per navigation is a leak with a straight face") had no caller. Every decoded image a page published for `drawImage` stayed in the
thread-local `RAW_SOURCES` (one `Rc` per bitmap) and `SOURCES` (a premultiplied copy) until a later page happened to publish the same node id at the same size. Measured with a live-allocation
tracker: ~28 MB of decoded RGBA of previous pages alive under a tiny page. Separately `AgentBrowser` kept the old `Page` through the whole load of the new one, so the peak was old + new.

## The rule

**Drop the old document, clear the thread-local per-document tables (layout memo, canvas/image sources) and `malloc_trim` BEFORE building the next one**, on the path where nothing keeps the old page.
`MANUK_DROP_BEFORE_LOAD=0` restores the old order. A trim *after* the load does not lower a peak that is reached during the load (measured: no change).

## What not to do

Do not call `manuk_js::reset_canvases` while any page on the thread is live (an iframe's child page shares the thread-locals); the agent calls it only after dropping its own page. Numbers and the holder table:
`docs/sprint/w7/p2/ATTRIBUTION.md`; gate `bench/conc/w7_p2_check.py` (FAILs with `--mutate`).

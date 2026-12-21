# Engine budget caps raised (FL.H3.5)

Three truncating caps starved pages that legitimately exceed them (MECHANISMS.md mechanism 5):

| cap | old | new | site that hit it |
|---|---|---|---|
| fetches performed per pump round (`MAX_PER_ROUND`, engine/page/src/lib.rs) | 40 | 160 | gitlab queued 84 |
| module-graph pre-fetch (engine/page/src/lib.rs) | 512 | 2048 | gitlab |
| on-demand `import()` modules (`MAX_ON_DEMAND_MODULES`, dom_bindings.rs) | 256 | 1024 | github x47 |

All three are truncations, so a page at or under the old cap performs the identical request sequence (replay hashes unchanged); only pages that were being cut change. Settle wall budget is deliberately NOT changed: it is the time promise (g_settle_respects_the_budget).

Gate: `g_fetch_round_cap` (100 fetches in one tick; red on the old build: 40 served).

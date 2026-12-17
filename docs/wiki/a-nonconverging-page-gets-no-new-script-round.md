# A page that already gave up gets no new dynamic-script round

> Landed USABLE.1.a.b.a. Gate: `engine/page/tests/g_drain_bounds_the_page.rs` (now in `scripts/verify.sh`; red with the
> between-rounds check and the entry check disabled: 4 scripts executed, 9 give-ups; the entry check alone disabled: 2 executed, 5 give-ups; green: 1 executed, 3 give-ups).

## What had rotted

1. `fetch_and_run_dynamic_scripts` is called from two sites (`finish_loading`'s dynamic phase and its post-fetch
   settle) and **reset the give-up flag at its top**. The between-rounds check therefore bounded one call, not the
   navigation: the second call started a fresh round for a page the first had already declared non-converging.
2. The gate counted HTTP requests served. Since PERF.1.2.b.b the round loop **prefetches** the next script while the
   current one runs, so a served request is not a round started. The gate now counts scripts that *executed* (each chain
   script stamps its index on `#d`).

## The fix

The flag is scoped to the navigation (`load_async`, `from_prefetched_inner` reset it); `fetch_and_run_dynamic_scripts`
returns at once if the page has already given up. Do not reintroduce a reset inside the round loop's entry.

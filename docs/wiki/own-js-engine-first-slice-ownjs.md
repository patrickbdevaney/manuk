# Our own JS engine, first slice (`engine/ownjs`): shapes + inline caches on a register VM, no unsafe

> Landed FL.J1. Gate: `python3 -I bench/own-js/run.py --runs 3` (chrome_ver=145.0.7632.116): >= 5x Boa 0.22 on 4 of 4 cold kernels
> (worst-band 5.8x-41x), checksums equal SpiderMonkey's and V8's. Not wired into any front-end; no test262 number. Full write-up: `docs/sprint/fl/OWN-JS.md`.

## The mechanism
- `Value` is a NaN-boxed `u64` (doubles verbatim; int32, specials, string and object handles in the negative-NaN space). Integral doubles are
  normalised to int32 (`Value::num`) so integer loops never leave the int path.
- Compiler (`compiler.rs`) emits a register bytecode. A call places `[callee, this, args…]` in consecutive temporaries and the callee frame starts at
  the `this` slot: no argument copy. Loops are inverted and compare+branch is fused.
- Objects are `(shape, slots)`; shapes form a transition tree keyed by interned property atoms. Each property-access instruction owns an inline cache
  `(shape, slot, new_shape)` (add-property transitions included); arrays get a prototype IC for `push/pop/join`. Past 128 properties an object becomes a dictionary.
- The heap is an index-addressed cell vector with a precise mark-sweep collector (`gc.rs`). Collection happens only at instruction boundaries where every live value is in a
  register, so natives never need to root temporaries. Strings are ropes (`s += x` is O(1)); flatten and mark are iterative because `+=` loops build left-deep ropes 20k tall.
- The whole crate is `#![forbid(unsafe_code)]`: handles are indices. The price is a bounds check per register access.

## Limits that matter to the next person
Closures are a compile error (capture of an outer local is rejected, never miscompiled); no try/catch, `new`, prototypes, regexp, Unicode strings (length is UTF-8 bytes).
Loses to every JIT tier (SM baseline 1.9x-2.5x faster on the compute kernels, V8/SM full 5.6x-16x). Ties SM interpreter-only on string build, beats it 2.9x-4.0x on the other three.

# A typed array is known by its internal slot, not `constructor.name`

`crypto.getRandomValues` must accept every integer TypedArray, including subclasses (`Buffer`
polyfills, `class X extends Uint8Array`), and reject look-alike objects. `constructor.name` is
page-controlled and gets both wrong: it blanked walmart.com (React error #423) and tiktok.com.

Read the brand through `%TypedArray%.prototype`'s `Symbol.toStringTag` getter, captured at boot:
it returns the slot's type name for a real typed array of any realm or subclass, else `undefined`.
Use it for any host shim that dispatches on a BufferSource's type.

Gate: `engine/page/tests/g_crypto.rs` (`subclass:true`, `fakeThrow:true`). Node FL.H1.5.

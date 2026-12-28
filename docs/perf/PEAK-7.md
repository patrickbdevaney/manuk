# PEAK.7 — runtime SIMD dispatch (RGBA8 -> premultiplied)

Kernel: `engine/paint/src/simd.rs` (`premultiply_rgba`), the engine-owned loop behind tiny-skia's `premultiply_u8`
(3.0-3.2% of main-thread samples in docs/perf/CPU-PROFILE.md). Binary stays baseline x86-64; AVX2 body is
`#[target_feature]` + `is_x86_feature_detected!`; `MANUK_NO_SIMD=1` forces the scalar path. aarch64 (NEON is baseline)
uses the auto-vectorised scalar loop; `cargo check -p manuk-paint --target aarch64-apple-darwin` passes.

Gate evidence (Ryzen 9 5900X, 2048x2048 RGBA, 9 runs, `cargo test -p manuk-paint --release simd::bench -- --ignored --nocapture`):

| path | min ms | med ms | max ms |
|---|---|---|---|
| scalar | 10.44 | 10.86 | 22.46 |
| avx2 (selected) | 3.27 | 4.08 | 5.03 |

Bands do not overlap. Both paths are compared bit-for-bit against tiny-skia's `premultiply()` for all 65536 (colour,alpha)
pairs plus a scalar tail (`simd::tests`). Red control: changing the AVX2 rounding constant 128 -> 127 fails 2 tests.
Not done here: qemu-x86_64 `-cpu qemu64` run (qemu-user is not installed on this box) — follow-up PEAK.7.a.

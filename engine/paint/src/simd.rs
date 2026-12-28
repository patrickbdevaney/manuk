//! PEAK.7: runtime-dispatched SIMD for the RGBA8 -> premultiplied conversion (`premultiplied()` in lib.rs; PEAK.1
//! lists tiny-skia's `premultiply_u8` at 3.0-3.2% of main-thread samples, and this loop is the engine-owned caller).
//!
//! The distributed binary keeps the baseline x86-64 target: the AVX2 body is compiled with
//! `#[target_feature(enable = "avx2")]` and only entered after `is_x86_feature_detected!`. Every path computes exactly
//! tiny-skia's `premultiply_u8` (`(c*a+128)` then `(p + (p>>8)) >> 8`, alpha 255 passes through unchanged), and the
//! tests compare all of them bit-for-bit against tiny-skia itself. On aarch64 NEON is part of the baseline target, so
//! the scalar loop is auto-vectorised there and no runtime branch is needed.

/// Which implementation `premultiply_rgba` will use on this CPU (for logs and tests).
pub fn premultiply_path() -> &'static str {
    if forced_scalar() {
        return "scalar(forced)";
    }
    #[cfg(target_arch = "x86_64")]
    if std::is_x86_feature_detected!("avx2") {
        return "avx2";
    }
    "scalar"
}

fn forced_scalar() -> bool {
    use std::sync::OnceLock;
    static F: OnceLock<bool> = OnceLock::new();
    *F.get_or_init(|| std::env::var_os("MANUK_NO_SIMD").is_some())
}

#[inline]
fn pm(c: u8, a: u8) -> u8 {
    let p = u32::from(c) * u32::from(a) + 128;
    ((p + (p >> 8)) >> 8) as u8
}

/// Scalar reference: straight RGBA8 `src` -> premultiplied RGBA8 `dst` (same length, multiple of 4).
pub fn premultiply_rgba_scalar(src: &[u8], dst: &mut [u8]) {
    for (s, d) in src.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
        let a = s[3];
        if a == 255 {
            d.copy_from_slice(s);
        } else {
            d[0] = pm(s[0], a);
            d[1] = pm(s[1], a);
            d[2] = pm(s[2], a);
            d[3] = a;
        }
    }
}

/// Straight RGBA8 -> premultiplied RGBA8, picking the widest path this CPU supports at runtime.
pub fn premultiply_rgba(src: &[u8], dst: &mut [u8]) {
    assert_eq!(src.len(), dst.len());
    #[cfg(target_arch = "x86_64")]
    if !forced_scalar() && std::is_x86_feature_detected!("avx2") {
        // SAFETY: AVX2 availability was just checked.
        unsafe { premultiply_rgba_avx2(src, dst) };
        return;
    }
    premultiply_rgba_scalar(src, dst);
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn premultiply_rgba_avx2(src: &[u8], dst: &mut [u8]) {
    use std::arch::x86_64::*;
    let n = src.len() & !31; // 8 pixels per iteration
    let zero = _mm256_setzero_si256();
    let c128 = _mm256_set1_epi16(128);
    // Word 3 of every 4-word pixel group is alpha: keep it as-is.
    let keep_a = _mm256_set_epi16(-1, 0, 0, 0, -1, 0, 0, 0, -1, 0, 0, 0, -1, 0, 0, 0);
    let mut i = 0;
    while i < n {
        let v = _mm256_loadu_si256(src.as_ptr().add(i) as *const __m256i);
        let half = |x: __m256i| {
            // Broadcast each pixel's alpha word across its group (lo: words 0-3, hi: words 4-7 of each lane).
            let a = _mm256_shufflehi_epi16::<0xFF>(_mm256_shufflelo_epi16::<0xFF>(x));
            let p = _mm256_add_epi16(_mm256_mullo_epi16(x, a), c128);
            let r = _mm256_srli_epi16::<8>(_mm256_add_epi16(p, _mm256_srli_epi16::<8>(p)));
            // alpha word stays the original; alpha==255 is a fixed point of the formula (checked in tests).
            _mm256_or_si256(_mm256_andnot_si256(keep_a, r), _mm256_and_si256(keep_a, x))
        };
        let lo = half(_mm256_unpacklo_epi8(v, zero));
        let hi = half(_mm256_unpackhi_epi8(v, zero));
        _mm256_storeu_si256(
            dst.as_mut_ptr().add(i) as *mut __m256i,
            _mm256_packus_epi16(lo, hi),
        );
        i += 32;
    }
    premultiply_rgba_scalar(&src[n..], &mut dst[n..]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reference(src: &[u8]) -> Vec<u8> {
        src.chunks_exact(4)
            .flat_map(|c| {
                let p = tiny_skia::ColorU8::from_rgba(c[0], c[1], c[2], c[3]).premultiply();
                [p.red(), p.green(), p.blue(), p.alpha()]
            })
            .collect()
    }

    /// Every (colour, alpha) pair, in odd-sized buffers so the vector body and the scalar tail both run.
    fn exhaustive() -> Vec<u8> {
        let mut v = Vec::new();
        for a in 0..=255u8 {
            for c in 0..=255u8 {
                v.extend_from_slice(&[c, 255 - c, c ^ 0x5A, a]);
            }
        }
        v.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]); // 3 extra pixels: tail
        v
    }

    #[test]
    fn scalar_matches_tiny_skia() {
        let s = exhaustive();
        let mut d = vec![0; s.len()];
        premultiply_rgba_scalar(&s, &mut d);
        assert_eq!(d, reference(&s));
    }

    #[test]
    fn dispatched_matches_tiny_skia() {
        let s = exhaustive();
        let mut d = vec![0; s.len()];
        premultiply_rgba(&s, &mut d);
        assert_eq!(d, reference(&s), "path {}", premultiply_path());
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn avx2_matches_tiny_skia_when_present() {
        if !std::is_x86_feature_detected!("avx2") {
            return;
        }
        let s = exhaustive();
        let mut d = vec![0; s.len()];
        unsafe { premultiply_rgba_avx2(&s, &mut d) };
        assert_eq!(d, reference(&s));
    }
}

#[cfg(test)]
mod bench {
    /// `cargo test -p manuk-paint --release simd::bench -- --ignored --nocapture`: per-path kernel time on 4 MP.
    #[test]
    #[ignore]
    fn kernel_time() {
        let n = 2048 * 2048 * 4;
        let src: Vec<u8> = (0..n as u32)
            .map(|i| (i.wrapping_mul(2654435761) >> 24) as u8)
            .collect();
        let mut d = vec![0u8; n];
        for (name, f) in [
            (
                "scalar",
                super::premultiply_rgba_scalar as fn(&[u8], &mut [u8]),
            ),
            ("dispatch", super::premultiply_rgba as fn(&[u8], &mut [u8])),
        ] {
            let mut ms = Vec::new();
            for _ in 0..9 {
                let t = std::time::Instant::now();
                f(std::hint::black_box(&src), &mut d);
                std::hint::black_box(&d);
                ms.push(t.elapsed().as_secs_f64() * 1e3);
            }
            ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
            println!(
                "{name} ({}): min {:.2} ms med {:.2} ms max {:.2} ms",
                super::premultiply_path(),
                ms[0],
                ms[4],
                ms[8]
            );
        }
    }
}

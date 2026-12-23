// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! The int8 matrix product every convolution but the stem is: signed 8-bit weights by 7-bit
//! activations (0 to 127), summed exactly in i32.
//!
//! Built with WebAssembly's relaxed SIMD it is `i32x4.relaxed_dot_i8x16_i7x16_add_s`, which
//! is one dot-product instruction on an ARM or x86 CPU that has one (SDOT, VPDPBUSD) and a
//! multiply-add pair on one that has not; the activations being 7 bits is what makes every
//! lowering give the same exact sum. Built with plain SIMD it is `i32x4.dot_i16x8_s` on the
//! bytes widened, at about a fifth of the speed. Natively (the tests) it is plain loops.

/// Output channels a weight block holds, and k values a group.
pub const BLOCK: usize = 4;
pub const KGROUP: usize = 4;

/// The weights `w` ([o][k], o a multiple of 8, k of 4) packed for [`gemm`]: blocks of four
/// channels, each group of four k values as 16 bytes, channel by channel.
pub fn pack(w: &[i8], o: usize, k: usize) -> Vec<i8> {
    assert!(o % (2 * BLOCK) == 0 && k % KGROUP == 0 && w.len() == o * k);
    let mut out = vec![0; o * k];
    for m in 0..o {
        for kk in 0..k {
            out[(m / BLOCK) * BLOCK * k + (kk / KGROUP) * BLOCK * KGROUP + (m % BLOCK) * KGROUP + kk % KGROUP] = w[m * k + kk];
        }
    }
    out
}

/// `out[p * o + m]` = the sum over k of weight (m, k) times `b[p * k + k]`, for every one of
/// `n` pixels (a multiple of 4) and `o` channels; `a` from [`pack`], each `b` at most 127.
pub fn gemm(a: &[i8], b: &[u8], out: &mut [i32], o: usize, k: usize, n: usize) {
    assert!(o % (2 * BLOCK) == 0 && k % KGROUP == 0 && n % 4 == 0);
    assert!(a.len() == o * k && b.len() >= n * k && out.len() >= n * o);
    debug_assert!(b[..n * k].iter().all(|&v| v <= 127));
    // SAFETY: the lengths are checked above, and every load and store below is within them.
    unsafe { kernel(a.as_ptr(), b.as_ptr(), out.as_mut_ptr(), o, k, n) }
}

#[cfg(all(target_arch = "wasm32", target_feature = "relaxed-simd"))]
unsafe fn kernel(a: *const i8, b: *const u8, out: *mut i32, o: usize, k: usize, n: usize) {
    use core::arch::wasm32::*;
    let mut p = 0;
    while p < n {
        let rows = [b.add(p * k), b.add((p + 1) * k), b.add((p + 2) * k), b.add((p + 3) * k)];
        let mut m = 0;
        while m < o {
            let (a0, a1) = (a.add(m * k), a.add((m + BLOCK) * k));
            let mut acc = [i32x4_splat(0); 8];
            let mut g = 0;
            while g < k {
                let w0 = v128_load(a0.add(g * BLOCK) as *const v128);
                let w1 = v128_load(a1.add(g * BLOCK) as *const v128);
                for j in 0..4 {
                    let x = i32x4_splat((rows[j].add(g) as *const i32).read_unaligned());
                    acc[j] = i32x4_relaxed_dot_i8x16_i7x16_add(w0, x, acc[j]);
                    acc[4 + j] = i32x4_relaxed_dot_i8x16_i7x16_add(w1, x, acc[4 + j]);
                }
                g += KGROUP;
            }
            for j in 0..4 {
                v128_store(out.add((p + j) * o + m) as *mut v128, acc[j]);
                v128_store(out.add((p + j) * o + m + BLOCK) as *mut v128, acc[4 + j]);
            }
            m += 2 * BLOCK;
        }
        p += 4;
    }
}

#[cfg(all(target_arch = "wasm32", target_feature = "simd128", not(target_feature = "relaxed-simd")))]
unsafe fn kernel(a: *const i8, b: *const u8, out: *mut i32, o: usize, k: usize, n: usize) {
    use core::arch::wasm32::*;
    let mut p = 0;
    while p < n {
        let rows = [b.add(p * k), b.add((p + 1) * k), b.add((p + 2) * k), b.add((p + 3) * k)];
        let mut m = 0;
        while m < o {
            let (a0, a1) = (a.add(m * k), a.add((m + BLOCK) * k));
            // Per pixel and block: lanes (ch0 k01, ch0 k23, ch1 k01, ch1 k23) and the same for ch2, ch3.
            let mut lo = [i32x4_splat(0); 8];
            let mut hi = [i32x4_splat(0); 8];
            let mut g = 0;
            while g < k {
                let w0 = v128_load(a0.add(g * BLOCK) as *const v128);
                let w1 = v128_load(a1.add(g * BLOCK) as *const v128);
                let w = [i16x8_extend_low_i8x16(w0), i16x8_extend_high_i8x16(w0), i16x8_extend_low_i8x16(w1), i16x8_extend_high_i8x16(w1)];
                for j in 0..4 {
                    let x = u16x8_extend_low_u8x16(v128_load32_zero(rows[j].add(g) as *const u32));
                    let x = i64x2_shuffle::<0, 0>(x, x);
                    lo[j] = i32x4_add(lo[j], i32x4_dot_i16x8(w[0], x));
                    hi[j] = i32x4_add(hi[j], i32x4_dot_i16x8(w[1], x));
                    lo[4 + j] = i32x4_add(lo[4 + j], i32x4_dot_i16x8(w[2], x));
                    hi[4 + j] = i32x4_add(hi[4 + j], i32x4_dot_i16x8(w[3], x));
                }
                g += KGROUP;
            }
            for j in 0..8 {
                let sum = i32x4_add(i32x4_shuffle::<0, 2, 4, 6>(lo[j], hi[j]), i32x4_shuffle::<1, 3, 5, 7>(lo[j], hi[j]));
                v128_store(out.add((p + j % 4) * o + m + (j / 4) * BLOCK) as *mut v128, sum);
            }
            m += 2 * BLOCK;
        }
        p += 4;
    }
}

#[cfg(not(all(target_arch = "wasm32", target_feature = "simd128")))]
unsafe fn kernel(a: *const i8, b: *const u8, out: *mut i32, o: usize, k: usize, n: usize) {
    for p in 0..n {
        for m in 0..o {
            let block = a.add((m / BLOCK) * BLOCK * k + (m % BLOCK) * KGROUP);
            let mut sum = 0i32;
            for g in (0..k).step_by(KGROUP) {
                for t in 0..KGROUP {
                    sum += *block.add(g * BLOCK + t) as i32 * *b.add(p * k + g + t) as i32;
                }
            }
            *out.add(p * o + m) = sum;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_product_is_the_plain_sum_over_k() {
        let (o, k, n) = (16, 36, 8);
        let w: Vec<i8> = (0..o * k).map(|i| ((i * 37 + 11) % 256) as u8 as i8).collect();
        let b: Vec<u8> = (0..n * k).map(|i| ((i * 53 + 7) % 128) as u8).collect();
        let mut out = vec![0; n * o];
        gemm(&pack(&w, o, k), &b, &mut out, o, k, n);
        for p in 0..n {
            for m in 0..o {
                let want: i32 = (0..k).map(|kk| w[m * k + kk] as i32 * b[p * k + kk] as i32).sum();
                assert_eq!(out[p * o + m], want, "pixel {p} channel {m}");
            }
        }
    }
}

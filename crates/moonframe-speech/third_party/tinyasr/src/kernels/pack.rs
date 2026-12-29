/// `rr` (1..=4) activation rows x one panel (8 outputs) in the `sdot` layout -> t[row][output], portable (the layout
/// is built only for the aarch64 `sdot` path, which has its own loop: `neon::panel4`; this keeps other targets compiling).
#[cfg(not(target_arch = "aarch64"))]
#[allow(clippy::too_many_arguments)]
fn tile4(rr: usize, int4: bool, a: &[i8], sa: &[f32], w: &[u8], sw: &[f32], k: usize, g: usize, t: &mut [[f32; 8]; 4]) {
    let ng = k / g;
    assert!((1..=4).contains(&rr) && a.len() >= rr * k && sa.len() >= rr * ng);
    assert!(w.len() >= k * if int4 { 4 } else { 8 } && sw.len() >= ng * 8 && g % 16 == 0 && k % g == 0);
    for r in 0..rr {
        for o in 0..8 {
            let mut f = 0f32;
            for c in 0..ng {
                let mut d = 0i32;
                for kk in c * g..(c + 1) * g {
                    let (b, hi) = place(Lay::Dot4, int4, o, kk);
                    let v = if int4 { (if hi { w[b] & 0xf0 } else { w[b] << 4 }) as i8 } else { w[b] as i8 };
                    d += a[r * k + kk] as i32 * v as i32;
                }
                f += d as f32 * (sw[c * 8 + o] * sa[r * ng + c]);
            }
            t[r][o] = f;
        }
    }
}

/// Rows of `a` (k each) -> int8 per `g` values, interleaved in row pairs; lane scales in the order of the kernel's
/// 2 x 2 blocks (MMLA_LANES).
fn pack_act(a: &[f32], m: usize, k: usize, g: usize) -> Act {
    let pairs = m.div_ceil(2);
    let ng = k / g;
    let mut q = if m % 2 == 0 { crate::pool::any_i8(pairs * 2 * k) } else { crate::pool::zeros_i8(pairs * 2 * k) };
    let mut s = if m % 2 == 0 { crate::pool::any(pairs * ng * 4) } else { crate::pool::zeros(pairs * ng * 4) };
    for p in 0..pairs {
        let r0 = 2 * p;
        let dst = &mut q[p * 2 * k..(p + 1) * 2 * k];
        if r0 + 1 < m {
            let r1 = r0 + 1;
            for c in 0..ng {
                let x0 = &a[r0 * k + c * g..r0 * k + (c + 1) * g];
                let x1 = &a[r1 * k + c * g..r1 * k + (c + 1) * g];
                let max0 = absmax(x0);
                let max1 = absmax(x1);
                let inv0 = if max0 > 0.0 { 127.0 / max0 } else { 0.0 };
                let inv1 = if max1 > 0.0 { 127.0 / max1 } else { 0.0 };
                for st in 0..g / 8 {
                    let o = (c * g / 8 + st) * 16;
                    let (d0, d1) = dst[o..o + 16].split_at_mut(8);
                    quant8(&x0[st * 8..st * 8 + 8], inv0, d0);
                    quant8(&x1[st * 8..st * 8 + 8], inv1, d1);
                }
                let sv = &mut s[(p * ng + c) * 4..(p * ng + c + 1) * 4];
                let (s0, s1) = (max0 / 127.0, max1 / 127.0);
                sv[0] = s0;
                sv[1] = s0;
                sv[2] = s1;
                sv[3] = s1;
            }
        } else {
            for c in 0..ng {
                let x = &a[r0 * k + c * g..r0 * k + (c + 1) * g];
                let max = absmax(x);
                let inv = if max > 0.0 { 127.0 / max } else { 0.0 };
                for st in 0..g / 8 {
                    let o = (c * g / 8 + st) * 16;
                    quant8(&x[st * 8..st * 8 + 8], inv, &mut dst[o..o + 8]);
                }
                let sv = &mut s[(p * ng + c) * 4..(p * ng + c + 1) * 4];
                let s0 = max / 127.0;
                sv[0] = s0;
                sv[1] = s0;
            }
        }
    }
    Act { q, s }
}

/// Rows of `a` (k each) -> plain int8 rows (m x k) and one scale per row and group (m x k / g): the `sdot` path's
/// activations, quantized exactly as `pack_act` does.
fn pack_rows(a: &[f32], m: usize, k: usize, g: usize) -> (Vec<i8>, Vec<f32>) {
    let ng = k / g;
    let mut q = crate::pool::any_i8(m * k);
    let mut s = crate::pool::any(m * ng);
    for r in 0..m {
        for c in 0..ng {
            let x = &a[r * k + c * g..r * k + (c + 1) * g];
            let max = absmax(x);
            let inv = if max > 0.0 { 127.0 / max } else { 0.0 };
            #[cfg(target_arch = "aarch64")]
            {
                let dst = &mut q[r * k + c * g..r * k + (c + 1) * g];
                quant_group_neon(x, inv, dst);
            }
            #[cfg(not(target_arch = "aarch64"))]
            for st in 0..g / 8 {
                let o = r * k + c * g + st * 8;
                quant8(&x[st * 8..st * 8 + 8], inv, &mut q[o..o + 8]);
            }
            s[r * ng + c] = max / 127.0;
        }
    }
    (q, s)
}

#[cfg(target_arch = "aarch64")]
#[inline(always)]
#[allow(unsafe_code)]
fn quant_group_neon(x: &[f32], inv: f32, out: &mut [i8]) {
    use core::arch::aarch64::*;
    assert!(x.len() == out.len() && x.len() % 16 == 0);
    // SAFETY: NEON is mandatory on aarch64; slices have identical lengths divisible by 16 (asserted).
    unsafe {
        let v = vdupq_n_f32(inv);
        let mut xp = x.as_ptr();
        let mut op = out.as_mut_ptr();
        let end = xp.add(x.len());
        while xp < end {
            let a0 = vcvtaq_s32_f32(vmulq_f32(vld1q_f32(xp), v));
            let a1 = vcvtaq_s32_f32(vmulq_f32(vld1q_f32(xp.add(4)), v));
            let a2 = vcvtaq_s32_f32(vmulq_f32(vld1q_f32(xp.add(8)), v));
            let a3 = vcvtaq_s32_f32(vmulq_f32(vld1q_f32(xp.add(12)), v));
            let h0 = vcombine_s16(vqmovn_s32(a0), vqmovn_s32(a1));
            let h1 = vcombine_s16(vqmovn_s32(a2), vqmovn_s32(a3));
            vst1q_s8(op, vcombine_s8(vqmovn_s16(h0), vqmovn_s16(h1)));
            xp = xp.add(16);
            op = op.add(16);
        }
    }
}

/// `pack_act` at 16-bit precision: row r of `a` becomes the pair (hi, lo) of int8 rows (`quant16`), their lane scales
/// 255 s and s with s = max / 32512.
fn pack_act16(a: &[f32], m: usize, k: usize, g: usize) -> Act {
    let ng = k / g;
    let mut q = crate::pool::any_i8(m * 2 * k);
    let mut s = crate::pool::any(m * ng * 4);
    for r in 0..m {
        let dst = &mut q[r * 2 * k..(r + 1) * 2 * k];
        for c in 0..ng {
            let x = &a[r * k + c * g..r * k + (c + 1) * g];
            let max = absmax(x);
            let inv = if max > 0.0 { W16 / max } else { 0.0 };
            for st in 0..g / 8 {
                let o = (c * g / 8 + st) * 16;
                let (hi, lo) = dst[o..o + 16].split_at_mut(8);
                quant16(&x[st * 8..st * 8 + 8], inv, hi, lo);
            }
            let sv = &mut s[(r * ng + c) * 4..(r * ng + c + 1) * 4];
            for (l, &(ri, _)) in MMLA_LANES.iter().enumerate() {
                sv[l] = max / W16 * if ri == 0 { 255.0 } else { 1.0 };
            }
        }
    }
    Act { q, s }
}

/// `pack_rows` at 16-bit precision: row r of `a` becomes rows 2r (hi) and 2r + 1 (lo), as `pack_act16`.
fn pack_rows16(a: &[f32], m: usize, k: usize, g: usize) -> (Vec<i8>, Vec<f32>) {
    let ng = k / g;
    let mut q = crate::pool::any_i8(2 * m * k);
    let mut s = crate::pool::any(2 * m * ng);
    for r in 0..m {
        let (hi, lo) = q[2 * r * k..(2 * r + 2) * k].split_at_mut(k);
        for c in 0..ng {
            let x = &a[r * k + c * g..r * k + (c + 1) * g];
            let max = absmax(x);
            let inv = if max > 0.0 { W16 / max } else { 0.0 };
            for st in 0..g / 8 {
                let o = c * g + st * 8;
                quant16(&x[st * 8..st * 8 + 8], inv, &mut hi[o..o + 8], &mut lo[o..o + 8]);
            }
            s[2 * r * ng + c] = 255.0 * max / W16;
            s[(2 * r + 1) * ng + c] = max / W16;
        }
    }
    (q, s)
}

/// The largest 16-bit activation code: 127 * 255 + 127 (two digits in -127..=127, base 255).
const W16: f32 = 32512.0;

/// 8 values times `inv` (at most 32512 in size) as v ~ 255 hi + lo, both in -127..=127 (so every integer kernel takes
/// them as it takes `quant8`'s): hi = round(v / 255), lo = round(v - 255 hi).
#[inline(always)]
fn quant16(x: &[f32], inv: f32, hi: &mut [i8], lo: &mut [i8]) {
    assert!(x.len() >= 8 && hi.len() >= 8 && lo.len() >= 8);
    #[cfg(target_arch = "aarch64")]
    #[allow(unsafe_code)]
    // SAFETY: NEON is mandatory on aarch64; x, hi and lo hold 8 values (asserted).
    unsafe {
        use core::arch::aarch64::*;
        let (iv, b, ib, lim) = (vdupq_n_f32(inv), vdupq_n_f32(255.0), vdupq_n_f32(1.0 / 255.0), vdupq_n_s32(127));
        let mut h = [vdupq_n_s32(0); 2];
        let mut l = [vdupq_n_s32(0); 2];
        for i in 0..2 {
            let v = vmulq_f32(vld1q_f32(x.as_ptr().add(4 * i)), iv);
            let hv = vcvtaq_s32_f32(vmulq_f32(v, ib));
            let lv = vcvtaq_s32_f32(vfmsq_f32(v, vcvtq_f32_s32(hv), b));
            h[i] = hv;
            l[i] = vmaxq_s32(vminq_s32(lv, lim), vnegq_s32(lim));
        }
        vst1_s8(hi.as_mut_ptr(), vqmovn_s16(vcombine_s16(vqmovn_s32(h[0]), vqmovn_s32(h[1]))));
        vst1_s8(lo.as_mut_ptr(), vqmovn_s16(vcombine_s16(vqmovn_s32(l[0]), vqmovn_s32(l[1]))));
    }
    #[cfg(not(target_arch = "aarch64"))]
    for i in 0..8 {
        let v = x[i] * inv;
        let h = (v * (1.0 / 255.0)).round();
        hi[i] = h as i8;
        lo[i] = (v - 255.0 * h).round().clamp(-127.0, 127.0) as i8;
    }
}

#[inline(always)]
fn absmax(x: &[f32]) -> f32 {
    #[cfg(target_arch = "aarch64")]
    #[allow(unsafe_code)]
    // SAFETY: NEON is mandatory on aarch64; chunks_exact(16) and chunks_exact(8) guarantee valid slices.
    unsafe {
        use core::arch::aarch64::*;
        let mut m0 = vdupq_n_f32(0.0);
        let mut m1 = vdupq_n_f32(0.0);
        let mut m2 = vdupq_n_f32(0.0);
        let mut m3 = vdupq_n_f32(0.0);
        let mut it = x.chunks_exact(16);
        for c in &mut it {
            let p = c.as_ptr();
            m0 = vmaxnmq_f32(m0, vabsq_f32(vld1q_f32(p)));
            m1 = vmaxnmq_f32(m1, vabsq_f32(vld1q_f32(p.add(4))));
            m2 = vmaxnmq_f32(m2, vabsq_f32(vld1q_f32(p.add(8))));
            m3 = vmaxnmq_f32(m3, vabsq_f32(vld1q_f32(p.add(12))));
        }
        let rem = it.remainder();
        if rem.len() >= 8 {
            let p = rem.as_ptr();
            m0 = vmaxnmq_f32(m0, vabsq_f32(vld1q_f32(p)));
            m1 = vmaxnmq_f32(m1, vabsq_f32(vld1q_f32(p.add(4))));
        }
        let m = vmaxnmq_f32(vmaxnmq_f32(m0, m1), vmaxnmq_f32(m2, m3));
        return vmaxnmvq_f32(m);
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    return wasm::absmax(x);
    #[cfg(not(any(target_arch = "aarch64", all(target_arch = "wasm32", target_feature = "simd128"))))]
    {
        // 16 independent lanes so the reduction vectorizes (max is exact in any order); `v > m` skips NaN as `max` does,
        // and is one instruction
        let mut m = [0f32; 16];
        let mut it = x.chunks_exact(16);
        for c in &mut it {
            for l in 0..16 {
                let v = c[l].abs();
                m[l] = if v > m[l] { v } else { m[l] };
            }
        }
        for c in it.remainder().chunks_exact(8) {
            for l in 0..8 {
                let v = c[l].abs();
                m[l] = if v > m[l] { v } else { m[l] };
            }
        }
        m.iter().fold(0f32, |a, &b| a.max(b))
    }
}

/// 8 values times `inv`, rounded half away from zero, to int8.
#[inline(always)]
fn quant8(x: &[f32], inv: f32, out: &mut [i8]) {
    #[cfg(target_arch = "aarch64")]
    #[allow(unsafe_code)]
    // SAFETY: NEON is mandatory on aarch64; x and out hold 8 values (asserted).
    unsafe {
        use core::arch::aarch64::*;
        assert!(x.len() >= 8 && out.len() >= 8);
        let v = vdupq_n_f32(inv);
        let a = vcvtaq_s32_f32(vmulq_f32(vld1q_f32(x.as_ptr()), v));
        let b = vcvtaq_s32_f32(vmulq_f32(vld1q_f32(x.as_ptr().add(4)), v));
        vst1_s8(out.as_mut_ptr(), vqmovn_s16(vcombine_s16(vqmovn_s32(a), vqmovn_s32(b))));
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    {
        wasm::quant8(x, inv, out);
        return;
    }
    #[cfg(not(any(target_arch = "aarch64", all(target_arch = "wasm32", target_feature = "simd128"))))]
    for (v, o) in x[..8].iter().zip(out[..8].iter_mut()) {
        let r = v * inv;
        *o = (r + if r >= 0.0 { 0.5 } else { -0.5 }) as i8; // round half away from zero
    }
}

/// One kernel call: rp (1, 2) row pairs x the 4 output pairs of one panel, 2 x 2 blocks of f32 into t[row pair][pair].
#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn tile(path: Path, rp: usize, int4: bool, a: &[i8], sa: &[f32], w: &[u8], sw: &[f32], k: usize, g: usize, t: &mut [[[f32; 4]; 4]; RPMAX]) {
    let ng = k / g;
    assert!((1..=RPMAX).contains(&rp) && (rp <= 2 || path == Path::Mmla) && a.len() >= rp * 2 * k && sa.len() >= rp * ng * 4);
    assert!(w.len() >= k * if int4 { 4 } else { 8 } && sw.len() >= ng * 8 && g % 16 == 0 && k % g == 0);
    match path {
        #[cfg(target_arch = "aarch64")]
        Path::Mmla | Path::Neon => {
            #[allow(unsafe_code)]
            // SAFETY: the path was picked for this CPU's features (`path`); every read stays inside the slices asserted
            // above (row pair r: a[r*2k + 0..2k], sa[r*ng*4 + 0..ng*4]; the panel: w[0..k*8 or k*4], sw[0..ng*8]).
            unsafe {
                macro_rules! go {
                    ($f:ident) => {
                        match (rp, int4) {
                            (2, true) => neon::$f::<2, true>(a.as_ptr(), sa.as_ptr(), w.as_ptr(), sw.as_ptr(), k, g, t),
                            (2, false) => neon::$f::<2, false>(a.as_ptr(), sa.as_ptr(), w.as_ptr(), sw.as_ptr(), k, g, t),
                            (_, true) => neon::$f::<1, true>(a.as_ptr(), sa.as_ptr(), w.as_ptr(), sw.as_ptr(), k, g, t),
                            (_, false) => neon::$f::<1, false>(a.as_ptr(), sa.as_ptr(), w.as_ptr(), sw.as_ptr(), k, g, t),
                        }
                    };
                }
                match path {
                    Path::Mmla if rp == 4 => {
                        if int4 {
                            neon::mmla::<4, true>(a.as_ptr(), sa.as_ptr(), w.as_ptr(), sw.as_ptr(), k, g, t)
                        } else {
                            neon::mmla::<4, false>(a.as_ptr(), sa.as_ptr(), w.as_ptr(), sw.as_ptr(), k, g, t)
                        }
                    }
                    Path::Mmla => go!(mmla),
                    _ => go!(plain),
                }
            }
        }
        #[cfg(all(target_arch = "arm", any(target_os = "android", target_os = "linux")))]
        Path::Neon => {
            #[allow(unsafe_code)]
            // SAFETY: as above; ARMv7 NEON is enabled.
            unsafe {
                match (rp, int4) {
                    (2, true) => neon_arm::plain::<2, true>(a.as_ptr(), sa.as_ptr(), w.as_ptr(), sw.as_ptr(), k, g, t),
                    (2, false) => neon_arm::plain::<2, false>(a.as_ptr(), sa.as_ptr(), w.as_ptr(), sw.as_ptr(), k, g, t),
                    (_, true) => neon_arm::plain::<1, true>(a.as_ptr(), sa.as_ptr(), w.as_ptr(), sw.as_ptr(), k, g, t),
                    (_, false) => neon_arm::plain::<1, false>(a.as_ptr(), sa.as_ptr(), w.as_ptr(), sw.as_ptr(), k, g, t),
                }
            }
        }
        #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
        Path::Wasm => {
            #[allow(unsafe_code)]
            // SAFETY: as above.
            unsafe {
                match (rp, int4) {
                    (2, true) => wasm::tile::<2, true>(a.as_ptr(), sa.as_ptr(), w.as_ptr(), sw.as_ptr(), k, g, t),
                    (2, false) => wasm::tile::<2, false>(a.as_ptr(), sa.as_ptr(), w.as_ptr(), sw.as_ptr(), k, g, t),
                    (_, true) => wasm::tile::<1, true>(a.as_ptr(), sa.as_ptr(), w.as_ptr(), sw.as_ptr(), k, g, t),
                    (_, false) => wasm::tile::<1, false>(a.as_ptr(), sa.as_ptr(), w.as_ptr(), sw.as_ptr(), k, g, t),
                }
            }
        }
        _ => tile_scalar(rp, int4, a, sa, w, sw, k, g, t),
    }
}

/// The integer product in plain Rust, same layout and lane order (MMLA_LANES).
#[allow(clippy::too_many_arguments)]
fn tile_scalar(rp: usize, int4: bool, a: &[i8], sa: &[f32], w: &[u8], sw: &[f32], k: usize, g: usize, t: &mut [[[f32; 4]; 4]; RPMAX]) {
    let ng = k / g;
    let wv = |o: usize, kk: usize| -> i32 {
        let base = (o / 2) * 16 + (o % 2) * 8 + kk % 8;
        if int4 {
            let b = w[base + (kk / 16) * 64];
            (if (kk / 8) % 2 == 0 { b << 4 } else { b & 0xf0 }) as i8 as i32
        } else {
            w[base + (kk / 8) * 64] as i8 as i32
        }
    };
    for r in 0..rp {
        for pp in 0..4 {
            for (lane, &(ri, oi)) in MMLA_LANES.iter().enumerate() {
                let o = 2 * pp + oi;
                let mut f = 0f32;
                for c in 0..ng {
                    let mut d = 0i32;
                    for kk in c * g..(c + 1) * g {
                        d += a[r * 2 * k + (kk / 8) * 16 + ri * 8 + kk % 8] as i32 * wv(o, kk);
                    }
                    f += d as f32 * (sa[(r * ng + c) * 4 + lane] * sw[c * 8 + o]);
                }
                t[r][pp][lane] = f;
            }
        }
    }
}

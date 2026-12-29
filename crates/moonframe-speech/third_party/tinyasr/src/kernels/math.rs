/// exp for x <= ~88 via 2^x = 2^i * 2^f with a degree-5 polynomial (rel. err ~2e-7).
/// Branch-free so loops over it vectorize, unlike the libm call.
#[inline(always)]
#[allow(clippy::approx_constant)] // polynomial coefficients, not ln 2
pub fn exp(x: f32) -> f32 {
    let t = (x * core::f32::consts::LOG2_E).clamp(-126.0, 126.0);
    #[cfg(not(target_arch = "x86_64"))]
    let i = t.floor();
    // floor without SSE4.1 (a libm call): t rounded to an integer by adding and taking away 1.5 * 2^23 (exact for
    // |t| < 2^22), one less if that rounded up; the same bits (for t = -0, f below is the same 0)
    #[cfg(target_arch = "x86_64")]
    let i = {
        let r = (t + 12_582_912.0) - 12_582_912.0;
        if r > t { r - 1.0 } else { r }
    };
    let f = t - i;
    let p = 1.0 + f * (0.693_147_2 + f * (0.240_226_5 + f * (0.055_504_11 + f * (0.009_618_129 + f * 0.001_333_355))));
    // 2^i: the biased exponent i + 127 (an integer in 1..=253) read off the mantissa of i + 127 + 2^23, which is exact;
    // the same bits as `(i as i32 + 127) << 23`, but a saturating float -> int cast does not vectorize
    f32::from_bits(((i + 127.0 + 8_388_608.0).to_bits() - 0x4b00_0000) << 23) * p
}

/// ln for x > 0 (normal): x = m 2^e with m in [sqrt(1/2), sqrt 2), ln m = 2 atanh(s), s = (m - 1) / (m + 1), as an odd
/// series to s^11 (|s| < 0.172: rel. err < 1e-8). Branch-free so loops over it vectorize, unlike the libm call.
#[inline(always)]
pub fn ln(x: f32) -> f32 {
    let b = x.to_bits();
    // exponent relative to sqrt(1/2), so the mantissa lands in [sqrt(1/2), sqrt 2)
    let e = ((b.wrapping_sub(0x3f35_04f3)) as i32) >> 23;
    let m = f32::from_bits(b.wrapping_sub((e as u32) << 23));
    let s = (m - 1.0) / (m + 1.0);
    let z = s * s;
    let p = 2.0 + z * (0.666_666_7 + z * (0.4 + z * (0.285_714_3 + z * (0.222_222_2 + z * 0.181_818_2))));
    e as f32 * core::f32::consts::LN_2 + s * p
}

/// Shared NEON core for `swoosh` (`a=1, b=1`) and `swash` (`a=0.25, b=4, shift=1, c=0.07831542`),
/// processing 16 values (4 vectors in lockstep) at a time; trailing `< 16` values use scalar fallback.
#[cfg(target_arch = "aarch64")]
#[allow(unsafe_code, clippy::approx_constant)]
fn swoosh_affine4(x: &mut [f32], a: f32, b: f32, shift: f32, c: f32) {
    use core::arch::aarch64::*;
    // SAFETY: NEON is mandatory on aarch64; every access is within x's bounds.
    unsafe {
        let f = |v: f32| vdupq_n_f32(v);
        let v_a = f(a);
        let v_b = f(b);
        let v_nshift = f(-shift);
        let v_nc = f(-c);
        let v_008 = f(0.08);
        let v_zero = f(0.0);
        let v_nlog2e = f(-core::f32::consts::LOG2_E);
        let v_n126 = f(-126.0);
        let v_127 = vdupq_n_s32(127);

        let n = x.len();
        let n16 = n / 16 * 16;
        let mut p = x.as_mut_ptr();
        let end16 = p.add(n16);
        while p < end16 {
            let v0 = vld1q_f32(p);
            let v1 = vld1q_f32(p.add(4));
            let v2 = vld1q_f32(p.add(8));
            let v3 = vld1q_f32(p.add(12));

            let y0 = vfmaq_f32(v_nshift, v0, v_b);
            let y1 = vfmaq_f32(v_nshift, v1, v_b);
            let y2 = vfmaq_f32(v_nshift, v2, v_b);
            let y3 = vfmaq_f32(v_nshift, v3, v_b);

            let t0 = vmaxq_f32(vmulq_f32(vabsq_f32(y0), v_nlog2e), v_n126);
            let t1 = vmaxq_f32(vmulq_f32(vabsq_f32(y1), v_nlog2e), v_n126);
            let t2 = vmaxq_f32(vmulq_f32(vabsq_f32(y2), v_nlog2e), v_n126);
            let t3 = vmaxq_f32(vmulq_f32(vabsq_f32(y3), v_nlog2e), v_n126);

            let i0 = vrndmq_f32(t0);
            let i1 = vrndmq_f32(t1);
            let i2 = vrndmq_f32(t2);
            let i3 = vrndmq_f32(t3);

            let fr0 = vsubq_f32(t0, i0);
            let fr1 = vsubq_f32(t1, i1);
            let fr2 = vsubq_f32(t2, i2);
            let fr3 = vsubq_f32(t3, i3);

            let mut p0 = f(0.001_333_355);
            let mut p1 = p0;
            let mut p2 = p0;
            let mut p3 = p0;
            for k in [0.009_618_129, 0.055_504_11, 0.240_226_5, 0.693_147_2, 1.0] {
                let ck = f(k);
                p0 = vfmaq_f32(ck, p0, fr0);
                p1 = vfmaq_f32(ck, p1, fr1);
                p2 = vfmaq_f32(ck, p2, fr2);
                p3 = vfmaq_f32(ck, p3, fr3);
            }

            let e0 = vmulq_f32(vreinterpretq_f32_s32(vshlq_n_s32::<23>(vaddq_s32(vcvtq_s32_f32(i0), v_127))), p0);
            let e1 = vmulq_f32(vreinterpretq_f32_s32(vshlq_n_s32::<23>(vaddq_s32(vcvtq_s32_f32(i1), v_127))), p1);
            let e2 = vmulq_f32(vreinterpretq_f32_s32(vshlq_n_s32::<23>(vaddq_s32(vcvtq_s32_f32(i2), v_127))), p2);
            let e3 = vmulq_f32(vreinterpretq_f32_s32(vshlq_n_s32::<23>(vaddq_s32(vcvtq_s32_f32(i3), v_127))), p3);

            let mut q0 = f(-0.006_452_612_6);
            let mut q1 = q0;
            let mut q2 = q0;
            let mut q3 = q0;
            for k in [0.036_084_52, -0.095_322_49, 0.167_647_85, -0.240_730_76, 0.331_798_26, -0.499_874_06, 0.999_996_4] {
                let ck = f(k);
                q0 = vfmaq_f32(ck, q0, e0);
                q1 = vfmaq_f32(ck, q1, e1);
                q2 = vfmaq_f32(ck, q2, e2);
                q3 = vfmaq_f32(ck, q3, e3);
            }

            let sp0 = vfmaq_f32(vmaxq_f32(y0, v_zero), e0, q0);
            let sp1 = vfmaq_f32(vmaxq_f32(y1, v_zero), e1, q1);
            let sp2 = vfmaq_f32(vmaxq_f32(y2, v_zero), e2, q2);
            let sp3 = vfmaq_f32(vmaxq_f32(y3, v_zero), e3, q3);

            vst1q_f32(p, vfmsq_f32(vfmaq_f32(v_nc, v_a, sp0), v_008, v0));
            vst1q_f32(p.add(4), vfmsq_f32(vfmaq_f32(v_nc, v_a, sp1), v_008, v1));
            vst1q_f32(p.add(8), vfmsq_f32(vfmaq_f32(v_nc, v_a, sp2), v_008, v2));
            vst1q_f32(p.add(12), vfmsq_f32(vfmaq_f32(v_nc, v_a, sp3), v_008, v3));
            p = p.add(16);
        }
    }
    let n16 = x.len() / 16 * 16;
    for v in &mut x[n16..] {
        let y = b * *v - shift;
        let sp = y.max(0.0) + ln(1.0 + exp(-y.abs()));
        *v = a * sp - 0.08 * *v - c;
    }
}

/// `swoosh` (model.rs) on NEON / WASM SIMD128: softplus(v - shift) - 0.08 v - c. x.len() a multiple of 4.
#[cfg(any(target_arch = "aarch64", all(target_arch = "wasm32", target_feature = "simd128")))]
pub fn swoosh4(x: &mut [f32], shift: f32, c: f32) {
    assert!(x.len() % 4 == 0);
    #[cfg(target_arch = "aarch64")]
    swoosh_affine4(x, 1.0, 1.0, shift, c);
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    wasm::swoosh_affine4(x, 1.0, 1.0, shift, c);
}

/// `swash` (zapformer.rs) on NEON / WASM SIMD128: 0.25 * softplus(4*v - 1.0) - 0.08*v - 0.07831542.
#[cfg(any(target_arch = "aarch64", all(target_arch = "wasm32", target_feature = "simd128")))]
pub fn swash4(x: &mut [f32]) {
    assert!(x.len() % 4 == 0);
    #[cfg(target_arch = "aarch64")]
    swoosh_affine4(x, 0.25, 4.0, 1.0, 0.078_315_42);
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    wasm::swoosh_affine4(x, 0.25, 4.0, 1.0, 0.078_315_42);
}

/// `silu` (zapformer.rs) on WASM SIMD128: v / (1 + exp(-v)).
#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
pub fn silu4(x: &mut [f32]) {
    assert!(x.len() % 4 == 0);
    wasm::logistic4(x, true);
}

/// `sigmoid` in place, vectorized on aarch64 NEON and WASM SIMD128: 1 / (1 + exp(-v)).
pub fn sigmoid_inplace(x: &mut [f32]) {
    #[cfg(target_arch = "aarch64")]
    {
        logistic_neon(x, false);
        return;
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    {
        let n4 = x.len() / 4 * 4;
        wasm::logistic4(&mut x[..n4], false);
        for v in &mut x[n4..] {
            *v = sigmoid(*v);
        }
        return;
    }
    #[cfg(not(any(target_arch = "aarch64", all(target_arch = "wasm32", target_feature = "simd128"))))]
    for v in x.iter_mut() {
        *v = sigmoid(*v);
    }
}

/// `silu` (zapformer.rs) on NEON, 16 values (4 vectors in lockstep) at a time: v / (1 + exp(-v)).
#[cfg(target_arch = "aarch64")]
pub fn silu4(x: &mut [f32]) {
    assert!(x.len() % 4 == 0);
    logistic_neon(x, true);
}

#[cfg(target_arch = "aarch64")]
#[inline(never)]
#[allow(unsafe_code, clippy::approx_constant)]
fn logistic_neon(x: &mut [f32], mul_x: bool) {
    use core::arch::aarch64::*;
    // SAFETY: NEON is mandatory on aarch64; every access is within x's bounds.
    unsafe {
        let f = |v: f32| vdupq_n_f32(v);
        let v_nlog2e = f(-core::f32::consts::LOG2_E);
        let v_126 = f(126.0);
        let v_n126 = f(-126.0);
        let v_127 = vdupq_n_s32(127);
        let v_one = f(1.0);

        let n = x.len();
        let n16 = n / 16 * 16;
        let mut p = x.as_mut_ptr();
        let end16 = p.add(n16);
        while p < end16 {
            let v0 = vld1q_f32(p);
            let v1 = vld1q_f32(p.add(4));
            let v2 = vld1q_f32(p.add(8));
            let v3 = vld1q_f32(p.add(12));

            let t0 = vmaxq_f32(vminq_f32(vmulq_f32(v0, v_nlog2e), v_126), v_n126);
            let t1 = vmaxq_f32(vminq_f32(vmulq_f32(v1, v_nlog2e), v_126), v_n126);
            let t2 = vmaxq_f32(vminq_f32(vmulq_f32(v2, v_nlog2e), v_126), v_n126);
            let t3 = vmaxq_f32(vminq_f32(vmulq_f32(v3, v_nlog2e), v_126), v_n126);

            let i0 = vrndmq_f32(t0);
            let i1 = vrndmq_f32(t1);
            let i2 = vrndmq_f32(t2);
            let i3 = vrndmq_f32(t3);

            let fr0 = vsubq_f32(t0, i0);
            let fr1 = vsubq_f32(t1, i1);
            let fr2 = vsubq_f32(t2, i2);
            let fr3 = vsubq_f32(t3, i3);

            let mut p0 = f(0.001_333_355);
            let mut p1 = p0;
            let mut p2 = p0;
            let mut p3 = p0;
            for k in [0.009_618_129, 0.055_504_11, 0.240_226_5, 0.693_147_2, 1.0] {
                let ck = f(k);
                p0 = vfmaq_f32(ck, p0, fr0);
                p1 = vfmaq_f32(ck, p1, fr1);
                p2 = vfmaq_f32(ck, p2, fr2);
                p3 = vfmaq_f32(ck, p3, fr3);
            }

            let e0 = vmulq_f32(vreinterpretq_f32_s32(vshlq_n_s32::<23>(vaddq_s32(vcvtq_s32_f32(i0), v_127))), p0);
            let e1 = vmulq_f32(vreinterpretq_f32_s32(vshlq_n_s32::<23>(vaddq_s32(vcvtq_s32_f32(i1), v_127))), p1);
            let e2 = vmulq_f32(vreinterpretq_f32_s32(vshlq_n_s32::<23>(vaddq_s32(vcvtq_s32_f32(i2), v_127))), p2);
            let e3 = vmulq_f32(vreinterpretq_f32_s32(vshlq_n_s32::<23>(vaddq_s32(vcvtq_s32_f32(i3), v_127))), p3);

            let (n0, n1, n2, n3) = if mul_x { (v0, v1, v2, v3) } else { (v_one, v_one, v_one, v_one) };
            vst1q_f32(p, vdivq_f32(n0, vaddq_f32(v_one, e0)));
            vst1q_f32(p.add(4), vdivq_f32(n1, vaddq_f32(v_one, e1)));
            vst1q_f32(p.add(8), vdivq_f32(n2, vaddq_f32(v_one, e2)));
            vst1q_f32(p.add(12), vdivq_f32(n3, vaddq_f32(v_one, e3)));
            p = p.add(16);
        }
    }
    let n16 = x.len() / 16 * 16;
    for v in &mut x[n16..] {
        *v = if mul_x { *v * sigmoid(*v) } else { sigmoid(*v) };
    }
}

/// Grouped 1D conv (group size 4) with ReLU for the decoder:
/// `w` is packed as `(d / 4) * k1 * 16` where for group `g`, tap `k`, input `i in 0..4`, the 4 floats are `o = 4*g + 0..4`.
/// `rows` is `k1` consecutive rows of length `d`, starting at the desired time offset.
/// Writes `out[0..d] = relu(sum_{k,i} w[g,k,i,o] * rows[k*d + 4*g + i])`.
pub fn dec_conv_g4(w: &[f32], rows: &[f32], d: usize, k1: usize, out: &mut [f32]) {
    assert!(d % 4 == 0 && out.len() >= d && rows.len() >= k1 * d && w.len() >= (d / 4) * k1 * 16);
    #[cfg(target_arch = "aarch64")]
    #[allow(unsafe_code)]
    // SAFETY: NEON is mandatory on aarch64; all slice lengths are asserted above.
    unsafe {
        use core::arch::aarch64::*;
        let zero = vdupq_n_f32(0.0);
        let ng = d / 4;
        let wp0 = w.as_ptr();
        let rp0 = rows.as_ptr();
        let op = out.as_mut_ptr();
        for g in 0..ng {
            let mut acc = zero;
            let mut wp = wp0.add(g * k1 * 16);
            let mut rp = rp0.add(g * 4);
            for _ in 0..k1 {
                let x = vld1q_f32(rp);
                let w0 = vld1q_f32(wp);
                let w1 = vld1q_f32(wp.add(4));
                let w2 = vld1q_f32(wp.add(8));
                let w3 = vld1q_f32(wp.add(12));
                acc = vfmaq_laneq_f32::<0>(acc, w0, x);
                acc = vfmaq_laneq_f32::<1>(acc, w1, x);
                acc = vfmaq_laneq_f32::<2>(acc, w2, x);
                acc = vfmaq_laneq_f32::<3>(acc, w3, x);
                wp = wp.add(16);
                rp = rp.add(d);
            }
            vst1q_f32(op.add(g * 4), vmaxq_f32(acc, zero));
        }
        return;
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    {
        wasm::dec_conv_g4(w, rows, d, k1, out);
        return;
    }
    #[cfg(not(any(target_arch = "aarch64", all(target_arch = "wasm32", target_feature = "simd128"))))]
    {
        let ng = d / 4;
        for g in 0..ng {
            let mut acc = [0.0f32; 4];
            for k in 0..k1 {
                let x = &rows[k * d + g * 4..k * d + g * 4 + 4];
                let wb = (g * k1 + k) * 16;
                for i in 0..4 {
                    let xi = x[i];
                    for l in 0..4 {
                        acc[l] += w[wb + i * 4 + l] * xi;
                    }
                }
            }
            for l in 0..4 {
                out[g * 4 + l] = acc[l].max(0.0);
            }
        }
    }
}

/// In-place softmax over `x`, vectorized on aarch64 (4 vectors in lockstep).
pub fn softmax_inplace(x: &mut [f32]) {
    if x.is_empty() {
        return;
    }
    #[cfg(target_arch = "aarch64")]
    #[allow(unsafe_code, clippy::approx_constant)]
    // SAFETY: NEON is mandatory on aarch64; all accesses are within x's bounds.
    unsafe {
        use core::arch::aarch64::*;
        let n = x.len();
        let n16 = n / 16 * 16;
        let ptr = x.as_mut_ptr();
        // 1. max
        let mut m0 = vdupq_n_f32(f32::MIN);
        let mut m1 = m0;
        let mut m2 = m0;
        let mut m3 = m0;
        let mut p = ptr;
        let end16 = ptr.add(n16);
        while p < end16 {
            m0 = vmaxq_f32(m0, vld1q_f32(p));
            m1 = vmaxq_f32(m1, vld1q_f32(p.add(4)));
            m2 = vmaxq_f32(m2, vld1q_f32(p.add(8)));
            m3 = vmaxq_f32(m3, vld1q_f32(p.add(12)));
            p = p.add(16);
        }
        let mut max = vmaxvq_f32(vmaxq_f32(vmaxq_f32(m0, m1), vmaxq_f32(m2, m3)));
        for &v in &x[n16..] {
            if v > max {
                max = v;
            }
        }
        // 2. exp(v - max) and sum
        let f = |v: f32| vdupq_n_f32(v);
        let v_max = f(max);
        let v_log2e = f(core::f32::consts::LOG2_E);
        let v_n126 = f(-126.0);
        let v_127 = vdupq_n_s32(127);
        let mut s0 = f(0.0);
        let mut s1 = s0;
        let mut s2 = s0;
        let mut s3 = s0;
        p = ptr;
        while p < end16 {
            let v0 = vsubq_f32(vld1q_f32(p), v_max);
            let v1 = vsubq_f32(vld1q_f32(p.add(4)), v_max);
            let v2 = vsubq_f32(vld1q_f32(p.add(8)), v_max);
            let v3 = vsubq_f32(vld1q_f32(p.add(12)), v_max);
            let t0 = vmaxq_f32(vmulq_f32(v0, v_log2e), v_n126);
            let t1 = vmaxq_f32(vmulq_f32(v1, v_log2e), v_n126);
            let t2 = vmaxq_f32(vmulq_f32(v2, v_log2e), v_n126);
            let t3 = vmaxq_f32(vmulq_f32(v3, v_log2e), v_n126);
            let i0 = vrndmq_f32(t0);
            let i1 = vrndmq_f32(t1);
            let i2 = vrndmq_f32(t2);
            let i3 = vrndmq_f32(t3);
            let fr0 = vsubq_f32(t0, i0);
            let fr1 = vsubq_f32(t1, i1);
            let fr2 = vsubq_f32(t2, i2);
            let fr3 = vsubq_f32(t3, i3);
            let mut p0 = f(0.001_333_355);
            let mut p1 = p0;
            let mut p2 = p0;
            let mut p3 = p0;
            for k in [0.009_618_129, 0.055_504_11, 0.240_226_5, 0.693_147_2, 1.0] {
                let ck = f(k);
                p0 = vfmaq_f32(ck, p0, fr0);
                p1 = vfmaq_f32(ck, p1, fr1);
                p2 = vfmaq_f32(ck, p2, fr2);
                p3 = vfmaq_f32(ck, p3, fr3);
            }
            let e0 = vmulq_f32(vreinterpretq_f32_s32(vshlq_n_s32::<23>(vaddq_s32(vcvtq_s32_f32(i0), v_127))), p0);
            let e1 = vmulq_f32(vreinterpretq_f32_s32(vshlq_n_s32::<23>(vaddq_s32(vcvtq_s32_f32(i1), v_127))), p1);
            let e2 = vmulq_f32(vreinterpretq_f32_s32(vshlq_n_s32::<23>(vaddq_s32(vcvtq_s32_f32(i2), v_127))), p2);
            let e3 = vmulq_f32(vreinterpretq_f32_s32(vshlq_n_s32::<23>(vaddq_s32(vcvtq_s32_f32(i3), v_127))), p3);
            vst1q_f32(p, e0);
            vst1q_f32(p.add(4), e1);
            vst1q_f32(p.add(8), e2);
            vst1q_f32(p.add(12), e3);
            s0 = vaddq_f32(s0, e0);
            s1 = vaddq_f32(s1, e1);
            s2 = vaddq_f32(s2, e2);
            s3 = vaddq_f32(s3, e3);
            p = p.add(16);
        }
        let mut sum = vaddvq_f32(vaddq_f32(vaddq_f32(s0, s1), vaddq_f32(s2, s3)));
        for v in &mut x[n16..] {
            let e = exp(*v - max);
            *v = e;
            sum += e;
        }
        // 3. normalize
        let inv = 1.0 / sum;
        let v_inv = f(inv);
        p = ptr;
        while p < end16 {
            vst1q_f32(p, vmulq_f32(vld1q_f32(p), v_inv));
            vst1q_f32(p.add(4), vmulq_f32(vld1q_f32(p.add(4)), v_inv));
            vst1q_f32(p.add(8), vmulq_f32(vld1q_f32(p.add(8)), v_inv));
            vst1q_f32(p.add(12), vmulq_f32(vld1q_f32(p.add(12)), v_inv));
            p = p.add(16);
        }
        for v in &mut x[n16..] {
            *v *= inv;
        }
        return;
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    {
        wasm::softmax_inplace(x);
        return;
    }
    #[cfg(not(any(target_arch = "aarch64", all(target_arch = "wasm32", target_feature = "simd128"))))]
    {
        let mut m = [f32::MIN; 8];
        for c in x.chunks(8) {
            for (m, v) in m.iter_mut().zip(c) {
                *m = m.max(*v);
            }
        }
        let max = m.iter().copied().fold(f32::MIN, f32::max);
        x.iter_mut().for_each(|v| *v = exp(*v - max));
        let mut s = [0f32; 8];
        for c in x.chunks(8) {
            for (s, v) in s.iter_mut().zip(c) {
                *s += v;
            }
        }
        let inv = 1.0 / s.iter().sum::<f32>();
        x.iter_mut().for_each(|v| *v *= inv);
    }
}

/// Exact GELU in place, vectorized on aarch64 (4 vectors in lockstep): 0.5 x (1 + erf(x / sqrt 2)).
pub fn gelu_inplace(x: &mut [f32]) {
    #[cfg(target_arch = "aarch64")]
    #[allow(unsafe_code, clippy::approx_constant)]
    // SAFETY: NEON is mandatory on aarch64; all accesses are within x's bounds.
    unsafe {
        use core::arch::aarch64::*;
        let n = x.len();
        let n16 = n / 16 * 16;
        let ptr = x.as_mut_ptr();
        let f = |v: f32| vdupq_n_f32(v);
        let v_inv_sqrt2 = f(core::f32::consts::FRAC_1_SQRT_2);
        let v_p = f(0.327_591_1);
        let v_one = f(1.0);
        let v_half = f(0.5);
        let v_nlog2e = f(-core::f32::consts::LOG2_E);
        let v_n126 = f(-126.0);
        let v_127 = vdupq_n_s32(127);
        let v_sign = vdupq_n_u32(0x8000_0000);

        let mut p = ptr;
        let end16 = ptr.add(n16);
        while p < end16 {
            let x0 = vld1q_f32(p);
            let x1 = vld1q_f32(p.add(4));
            let x2 = vld1q_f32(p.add(8));
            let x3 = vld1q_f32(p.add(12));

            let z0 = vmulq_f32(x0, v_inv_sqrt2);
            let z1 = vmulq_f32(x1, v_inv_sqrt2);
            let z2 = vmulq_f32(x2, v_inv_sqrt2);
            let z3 = vmulq_f32(x3, v_inv_sqrt2);

            let az0 = vabsq_f32(z0);
            let az1 = vabsq_f32(z1);
            let az2 = vabsq_f32(z2);
            let az3 = vabsq_f32(z3);

            let t0 = vdivq_f32(v_one, vfmaq_f32(v_one, v_p, az0));
            let t1 = vdivq_f32(v_one, vfmaq_f32(v_one, v_p, az1));
            let t2 = vdivq_f32(v_one, vfmaq_f32(v_one, v_p, az2));
            let t3 = vdivq_f32(v_one, vfmaq_f32(v_one, v_p, az3));

            // exp(-z^2)
            let et0 = vmaxq_f32(vmulq_f32(vmulq_f32(z0, z0), v_nlog2e), v_n126);
            let et1 = vmaxq_f32(vmulq_f32(vmulq_f32(z1, z1), v_nlog2e), v_n126);
            let et2 = vmaxq_f32(vmulq_f32(vmulq_f32(z2, z2), v_nlog2e), v_n126);
            let et3 = vmaxq_f32(vmulq_f32(vmulq_f32(z3, z3), v_nlog2e), v_n126);
            let ei0 = vrndmq_f32(et0);
            let ei1 = vrndmq_f32(et1);
            let ei2 = vrndmq_f32(et2);
            let ei3 = vrndmq_f32(et3);
            let ef0 = vsubq_f32(et0, ei0);
            let ef1 = vsubq_f32(et1, ei1);
            let ef2 = vsubq_f32(et2, ei2);
            let ef3 = vsubq_f32(et3, ei3);
            let mut ep0 = f(0.001_333_355);
            let mut ep1 = ep0;
            let mut ep2 = ep0;
            let mut ep3 = ep0;
            for k in [0.009_618_129, 0.055_504_11, 0.240_226_5, 0.693_147_2, 1.0] {
                let ck = f(k);
                ep0 = vfmaq_f32(ck, ep0, ef0);
                ep1 = vfmaq_f32(ck, ep1, ef1);
                ep2 = vfmaq_f32(ck, ep2, ef2);
                ep3 = vfmaq_f32(ck, ep3, ef3);
            }
            let e0 = vmulq_f32(vreinterpretq_f32_s32(vshlq_n_s32::<23>(vaddq_s32(vcvtq_s32_f32(ei0), v_127))), ep0);
            let e1 = vmulq_f32(vreinterpretq_f32_s32(vshlq_n_s32::<23>(vaddq_s32(vcvtq_s32_f32(ei1), v_127))), ep1);
            let e2 = vmulq_f32(vreinterpretq_f32_s32(vshlq_n_s32::<23>(vaddq_s32(vcvtq_s32_f32(ei2), v_127))), ep2);
            let e3 = vmulq_f32(vreinterpretq_f32_s32(vshlq_n_s32::<23>(vaddq_s32(vcvtq_s32_f32(ei3), v_127))), ep3);

            // poly(t)
            let mut q0 = f(1.061_405_4);
            let mut q1 = q0;
            let mut q2 = q0;
            let mut q3 = q0;
            for k in [-1.453_152, 1.421_413_7, -0.284_496_74, 0.254_829_6] {
                let ck = f(k);
                q0 = vfmaq_f32(ck, q0, t0);
                q1 = vfmaq_f32(ck, q1, t1);
                q2 = vfmaq_f32(ck, q2, t2);
                q3 = vfmaq_f32(ck, q3, t3);
            }
            let erf0 = vfmsq_f32(v_one, vmulq_f32(t0, q0), e0);
            let erf1 = vfmsq_f32(v_one, vmulq_f32(t1, q1), e1);
            let erf2 = vfmsq_f32(v_one, vmulq_f32(t2, q2), e2);
            let erf3 = vfmsq_f32(v_one, vmulq_f32(t3, q3), e3);

            // copysign(erf, z) via sign bit of z
            let s0 = vreinterpretq_f32_u32(veorq_u32(vreinterpretq_u32_f32(erf0), vandq_u32(vreinterpretq_u32_f32(z0), v_sign)));
            let s1 = vreinterpretq_f32_u32(veorq_u32(vreinterpretq_u32_f32(erf1), vandq_u32(vreinterpretq_u32_f32(z1), v_sign)));
            let s2 = vreinterpretq_f32_u32(veorq_u32(vreinterpretq_u32_f32(erf2), vandq_u32(vreinterpretq_u32_f32(z2), v_sign)));
            let s3 = vreinterpretq_f32_u32(veorq_u32(vreinterpretq_u32_f32(erf3), vandq_u32(vreinterpretq_u32_f32(z3), v_sign)));

            vst1q_f32(p, vmulq_f32(vmulq_f32(v_half, x0), vaddq_f32(v_one, s0)));
            vst1q_f32(p.add(4), vmulq_f32(vmulq_f32(v_half, x1), vaddq_f32(v_one, s1)));
            vst1q_f32(p.add(8), vmulq_f32(vmulq_f32(v_half, x2), vaddq_f32(v_one, s2)));
            vst1q_f32(p.add(12), vmulq_f32(vmulq_f32(v_half, x3), vaddq_f32(v_one, s3)));
            p = p.add(16);
        }
        for v in &mut x[n16..] {
            let z = *v * core::f32::consts::FRAC_1_SQRT_2;
            let t = 1.0 / (1.0 + 0.327_591_1 * z.abs());
            let poly = t * (0.254_829_6 + t * (-0.284_496_74 + t * (1.421_413_7 + t * (-1.453_152 + t * 1.061_405_4))));
            let erf = 1.0 - poly * exp(-z * z);
            *v = 0.5 * *v * (1.0 + if z < 0.0 { -erf } else { erf });
        }
        return;
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    {
        wasm::gelu_inplace(x);
        return;
    }
    #[cfg(not(any(target_arch = "aarch64", all(target_arch = "wasm32", target_feature = "simd128"))))]
    for v in x.iter_mut() {
        let z = *v * core::f32::consts::FRAC_1_SQRT_2;
        let t = 1.0 / (1.0 + 0.327_591_1 * z.abs());
        let poly = t * (0.254_829_6 + t * (-0.284_496_74 + t * (1.421_413_7 + t * (-1.453_152 + t * 1.061_405_4))));
        let erf = 1.0 - poly * exp(-z * z);
        *v = 0.5 * *v * (1.0 + if z < 0.0 { -erf } else { erf });
    }
}

/// Sum of `x[i] * x[i]`, vectorized (4 NEON accumulators on aarch64, 8-lane array elsewhere).
#[inline(always)]
pub fn sum_sq(x: &[f32]) -> f32 {
    #[cfg(target_arch = "aarch64")]
    #[allow(unsafe_code)]
    // SAFETY: NEON is mandatory on aarch64; all accesses stay within x's bounds.
    unsafe {
        use core::arch::aarch64::*;
        let n = x.len();
        let n16 = n / 16 * 16;
        let ptr = x.as_ptr();
        let mut s0 = vdupq_n_f32(0.0);
        let mut s1 = s0;
        let mut s2 = s0;
        let mut s3 = s0;
        let mut p = ptr;
        let end16 = ptr.add(n16);
        while p < end16 {
            let v0 = vld1q_f32(p);
            let v1 = vld1q_f32(p.add(4));
            let v2 = vld1q_f32(p.add(8));
            let v3 = vld1q_f32(p.add(12));
            s0 = vfmaq_f32(s0, v0, v0);
            s1 = vfmaq_f32(s1, v1, v1);
            s2 = vfmaq_f32(s2, v2, v2);
            s3 = vfmaq_f32(s3, v3, v3);
            p = p.add(16);
        }
        let mut sum = vaddvq_f32(vaddq_f32(vaddq_f32(s0, s1), vaddq_f32(s2, s3)));
        for &v in &x[n16..] {
            sum += v * v;
        }
        return sum;
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    return wasm::sum_sq(x);
    #[cfg(not(any(target_arch = "aarch64", all(target_arch = "wasm32", target_feature = "simd128"))))]
    {
        let mut s = [0.0f32; 8];
        for c in x.chunks(8) {
            for (a, &v) in s.iter_mut().zip(c) {
                *a += v * v;
            }
        }
        s.iter().sum()
    }
}

/// Sum of `(x[i] - b[i])^2`, vectorized (4 NEON accumulators on aarch64, 8-lane array elsewhere).
#[inline(always)]
pub fn sum_diff_sq(x: &[f32], b: &[f32]) -> f32 {
    assert!(x.len() == b.len());
    #[cfg(target_arch = "aarch64")]
    #[allow(unsafe_code)]
    // SAFETY: NEON is mandatory on aarch64; x and b have identical length (asserted).
    unsafe {
        use core::arch::aarch64::*;
        let n = x.len();
        let n16 = n / 16 * 16;
        let mut xp = x.as_ptr();
        let mut bp = b.as_ptr();
        let end16 = xp.add(n16);
        let mut s0 = vdupq_n_f32(0.0);
        let mut s1 = s0;
        let mut s2 = s0;
        let mut s3 = s0;
        while xp < end16 {
            let d0 = vsubq_f32(vld1q_f32(xp), vld1q_f32(bp));
            let d1 = vsubq_f32(vld1q_f32(xp.add(4)), vld1q_f32(bp.add(4)));
            let d2 = vsubq_f32(vld1q_f32(xp.add(8)), vld1q_f32(bp.add(8)));
            let d3 = vsubq_f32(vld1q_f32(xp.add(12)), vld1q_f32(bp.add(12)));
            s0 = vfmaq_f32(s0, d0, d0);
            s1 = vfmaq_f32(s1, d1, d1);
            s2 = vfmaq_f32(s2, d2, d2);
            s3 = vfmaq_f32(s3, d3, d3);
            xp = xp.add(16);
            bp = bp.add(16);
        }
        let mut sum = vaddvq_f32(vaddq_f32(vaddq_f32(s0, s1), vaddq_f32(s2, s3)));
        for (&v, &bv) in x[n16..].iter().zip(&b[n16..]) {
            let d = v - bv;
            sum += d * d;
        }
        return sum;
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    return wasm::sum_diff_sq(x, b);
    #[cfg(not(any(target_arch = "aarch64", all(target_arch = "wasm32", target_feature = "simd128"))))]
    {
        let mut s = [0.0f32; 8];
        for (xc, bc) in x.chunks(8).zip(b.chunks(8)) {
            for ((a, &v), &bv) in s.iter_mut().zip(xc).zip(bc) {
                let d = v - bv;
                *a += d * d;
            }
        }
        s.iter().sum()
    }
}

/// LayerNorm (eps 1e-5) over each row of length `d` in `x`, vectorized on aarch64.
pub fn layer_norm_inplace(x: &mut [f32], d: usize, w: &[f32], b: &[f32]) {
    assert!(w.len() == d && b.len() == d);
    let inv_d = 1.0 / d as f32;
    #[cfg(target_arch = "aarch64")]
    #[allow(unsafe_code)]
    // SAFETY: NEON is mandatory on aarch64; every row has length d == w.len() == b.len().
    unsafe {
        use core::arch::aarch64::*;
        let d16 = d / 16 * 16;
        let wp = w.as_ptr();
        let bp = b.as_ptr();
        for r in x.chunks_exact_mut(d) {
            let rp = r.as_mut_ptr();
            let mut s0 = vdupq_n_f32(0.0);
            let mut s1 = s0;
            let mut s2 = s0;
            let mut s3 = s0;
            let mut p = rp as *const f32;
            let end16 = p.add(d16);
            while p < end16 {
                s0 = vaddq_f32(s0, vld1q_f32(p));
                s1 = vaddq_f32(s1, vld1q_f32(p.add(4)));
                s2 = vaddq_f32(s2, vld1q_f32(p.add(8)));
                s3 = vaddq_f32(s3, vld1q_f32(p.add(12)));
                p = p.add(16);
            }
            let mut sum = vaddvq_f32(vaddq_f32(vaddq_f32(s0, s1), vaddq_f32(s2, s3)));
            for &v in &r[d16..] {
                sum += v;
            }
            let mean = sum * inv_d;
            let v_mean = vdupq_n_f32(mean);
            let mut q0 = vdupq_n_f32(0.0);
            let mut q1 = q0;
            let mut q2 = q0;
            let mut q3 = q0;
            p = rp as *const f32;
            while p < end16 {
                let a0 = vsubq_f32(vld1q_f32(p), v_mean);
                let a1 = vsubq_f32(vld1q_f32(p.add(4)), v_mean);
                let a2 = vsubq_f32(vld1q_f32(p.add(8)), v_mean);
                let a3 = vsubq_f32(vld1q_f32(p.add(12)), v_mean);
                q0 = vfmaq_f32(q0, a0, a0);
                q1 = vfmaq_f32(q1, a1, a1);
                q2 = vfmaq_f32(q2, a2, a2);
                q3 = vfmaq_f32(q3, a3, a3);
                p = p.add(16);
            }
            let mut var = vaddvq_f32(vaddq_f32(vaddq_f32(q0, q1), vaddq_f32(q2, q3)));
            for &v in &r[d16..] {
                let t = v - mean;
                var += t * t;
            }
            let inv = 1.0 / (var * inv_d + 1e-5).sqrt();
            let v_inv = vdupq_n_f32(inv);
            let mut mp = rp;
            let mut wq = wp;
            let mut bq = bp;
            let end_m = rp.add(d16);
            while mp < end_m {
                let a0 = vmulq_f32(vsubq_f32(vld1q_f32(mp), v_mean), v_inv);
                let a1 = vmulq_f32(vsubq_f32(vld1q_f32(mp.add(4)), v_mean), v_inv);
                let a2 = vmulq_f32(vsubq_f32(vld1q_f32(mp.add(8)), v_mean), v_inv);
                let a3 = vmulq_f32(vsubq_f32(vld1q_f32(mp.add(12)), v_mean), v_inv);
                vst1q_f32(mp, vfmaq_f32(vld1q_f32(bq), a0, vld1q_f32(wq)));
                vst1q_f32(mp.add(4), vfmaq_f32(vld1q_f32(bq.add(4)), a1, vld1q_f32(wq.add(4))));
                vst1q_f32(mp.add(8), vfmaq_f32(vld1q_f32(bq.add(8)), a2, vld1q_f32(wq.add(8))));
                vst1q_f32(mp.add(12), vfmaq_f32(vld1q_f32(bq.add(12)), a3, vld1q_f32(wq.add(12))));
                mp = mp.add(16);
                wq = wq.add(16);
                bq = bq.add(16);
            }
            for ((v, &wv), &bv) in r[d16..].iter_mut().zip(&w[d16..]).zip(&b[d16..]) {
                *v = (*v - mean) * inv * wv + bv;
            }
        }
        return;
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    {
        wasm::layer_norm_inplace(x, d, inv_d, w, b);
        return;
    }
    #[cfg(not(any(target_arch = "aarch64", all(target_arch = "wasm32", target_feature = "simd128"))))]
    for r in x.chunks_exact_mut(d) {
        let mean = r.iter().sum::<f32>() * inv_d;
        let var = r.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() * inv_d;
        let inv = 1.0 / (var + 1e-5).sqrt();
        for ((v, w), b) in r.iter_mut().zip(w).zip(b) {
            *v = (*v - mean) * inv * w + b;
        }
    }
}

/// Runs `f` (inlined) with this CPU's vector extensions on, so the loops in it that LLVM vectorizes use them (x86-64:
/// AVX / AVX2 / AVX-512, detected at run time). The same operations per value: the same bits.
#[inline(always)]
pub fn vector<R>(f: impl FnOnce() -> R) -> R {
    #[cfg(target_arch = "x86_64")]
    {
        #[target_feature(enable = "avx")]
        fn avx<R>(f: impl FnOnce() -> R) -> R {
            f()
        }
        #[target_feature(enable = "avx2,fma")]
        fn avx2<R>(f: impl FnOnce() -> R) -> R {
            f()
        }
        #[target_feature(enable = "avx512f,avx512bw,avx512dq,avx512vl,avx2,fma")]
        fn avx512<R>(f: impl FnOnce() -> R) -> R {
            f()
        }
        #[allow(unsafe_code)]
        // SAFETY: the level was detected on this CPU (`x86`).
        match x86() {
            X86::Avx512 => return unsafe { avx512(f) },
            X86::Avx2 => return unsafe { avx2(f) },
            X86::Avx => return unsafe { avx(f) },
            X86::Sse2 => {}
        }
    }
    f()
}

/// x = f(x) for every value, vectorized (`vector`).
#[inline(always)]
pub fn map(x: &mut [f32], f: impl Fn(f32) -> f32) {
    vector(#[inline(always)] || x.iter_mut().for_each(|v| *v = f(*v)));
}

/// log(sum(e^v)) of v with its maximum m (the exponentials vectorized, summed in order).
#[inline(always)]
pub fn log_sum_exp(v: &[f32], m: f32) -> f32 {
    let mut e = vec![0f32; v.len()];
    vector(#[inline(always)] || e.iter_mut().zip(v).for_each(|(e, x)| *e = exp(x - m)));
    m + e.iter().sum::<f32>().ln()
}

#[inline(always)]
pub fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + exp(-x))
}

#[inline(always)]
pub fn tanh(x: f32) -> f32 {
    1.0 - 2.0 / (exp(2.0 * x) + 1.0)
}

// ---------------------------------------------------------------------------------------------- integer weights
//
// `Quant`: weights as int4 (two per byte, as in the file) or int8 codes with one f32 scale per `group` weights of a row,
// repacked at load into panels of 8 output rows that every integer kernel reads directly:
//
// - a panel is k-major; for every 8 k (int8) it holds 4 vectors of 16 bytes, one per pair of outputs (2p, 2p + 1):
//   [output 2p: k..k+8 | output 2p+1: k..k+8] - the operand layout of `smmla` (i8mm), also used by the `sdot`,
//   plain NEON and wasm kernels;
// - int4: one 16-byte vector per pair for every 16 k: its low nibbles are the 8 k-step at k, its high nibbles the one at
//   k + 8 (two's complement nibbles). The kernels unpack `v << 4` and `v & 0xf0`: the weights times 16 (exact int8), so
//   int4 scales are stored / 16;
// - scales: per panel, per group, 8 f32 (one per output).
//
// Activations are quantized per call to int8 per row and per group (`pack_act`), interleaved the same way in pairs of
// rows, so one 16-byte load is [row 2r: k..k+8 | row 2r+1: k..k+8]. A kernel call computes 2 x 2 output blocks for 1 to
// 4 row pairs x the 4 output pairs of a panel; int32 sums are scaled into f32 at every group end.
//
// The `sdot` path (dotprod without i8mm) has its own panel layout instead (`lay4`, chosen at load): for every 4 k, two
// 16-byte vectors of 4 outputs x those 4 k ([o0: k..k+4 | o1 | o2 | o3], then o4..o7) - the operand of `sdot` by
// element, which multiplies them by 4 k of one activation row (a lane) into the 4 outputs' sums. int4: one vector per
// 4 outputs and 8 k, low nibbles the 4 k at k, high nibbles those at k + 4. Activations: plain int8 rows (`pack_rows`).

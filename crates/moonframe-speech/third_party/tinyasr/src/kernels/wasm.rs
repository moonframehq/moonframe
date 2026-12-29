#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
#[allow(unsafe_code, clippy::needless_range_loop)]
mod wasm {
    use core::arch::wasm32::*;

    /// 2 x 2 block accumulators [r0 o0, r0 o1, r1 o0, r1 o1], one i32x4 each, summed across their lanes at the end.
    #[derive(Clone, Copy)]
    struct Blk(v128, v128, v128, v128);

    impl Blk {
        #[inline(always)]
        fn zero() -> Blk {
            Blk(i32x4_splat(0), i32x4_splat(0), i32x4_splat(0), i32x4_splat(0))
        }
        /// Two 8-k steps: a = [row 0 | row 1], x = the same halves swapped, w = [output 0 | output 1], per step.
        /// Widening multiplies (smull / pmullw), two steps' int16 products added (|a| <= 127, |w| <= 128: no
        /// overflow), then widened pairwise into the int32 sums.
        #[inline(always)]
        fn mac2(&mut self, a0: v128, x0: v128, w0: v128, a1: v128, x1: v128, w1: v128) {
            let d00 = i16x8_add(i16x8_extmul_low_i8x16(a0, w0), i16x8_extmul_low_i8x16(a1, w1));
            let d11 = i16x8_add(i16x8_extmul_high_i8x16(a0, w0), i16x8_extmul_high_i8x16(a1, w1));
            let d10 = i16x8_add(i16x8_extmul_low_i8x16(x0, w0), i16x8_extmul_low_i8x16(x1, w1));
            let d01 = i16x8_add(i16x8_extmul_high_i8x16(x0, w0), i16x8_extmul_high_i8x16(x1, w1));
            self.0 = i32x4_add(self.0, i32x4_extadd_pairwise_i16x8(d00));
            self.1 = i32x4_add(self.1, i32x4_extadd_pairwise_i16x8(d01));
            self.2 = i32x4_add(self.2, i32x4_extadd_pairwise_i16x8(d10));
            self.3 = i32x4_add(self.3, i32x4_extadd_pairwise_i16x8(d11));
        }
        /// [r0 o0, r0 o1, r1 o0, r1 o1] (MMLA_LANES)
        #[inline(always)]
        fn sum(&self) -> v128 {
            let u = i32x4_add(i32x4_shuffle::<0, 4, 2, 6>(self.0, self.1), i32x4_shuffle::<1, 5, 3, 7>(self.0, self.1));
            let v = i32x4_add(i32x4_shuffle::<0, 4, 2, 6>(self.2, self.3), i32x4_shuffle::<1, 5, 3, 7>(self.2, self.3));
            i32x4_add(i32x4_shuffle::<0, 1, 4, 5>(u, v), i32x4_shuffle::<2, 3, 6, 7>(u, v))
        }
    }

    #[inline(always)]
    fn swap(v: v128) -> v128 {
        i64x2_shuffle::<1, 0>(v, v)
    }

    /// int4 on relaxed SIMD: `i32x4.relaxed_dot_i8x16_i7x16_add_s` (sdot / pmaddubsw-like). Its second operand is
    /// exact on every engine only with the top bit clear (0..=127), so the weights go in + 8 (0..=15) and 8 x the sum
    /// of the activations comes off (`sum`). d = [r0 o0, r0 o0, r1 o1, r1 o1] (a: [row 0 | row 1] x w: [output 0 |
    /// output 1], 4-k halves), x = the same with the rows swapped: [r1 o0, r1 o0, r0 o1, r0 o1].
    #[cfg(target_feature = "relaxed-simd")]
    #[derive(Clone, Copy)]
    struct Dot(v128, v128);

    #[cfg(target_feature = "relaxed-simd")]
    impl Dot {
        #[inline(always)]
        fn zero() -> Dot {
            Dot(i32x4_splat(0), i32x4_splat(0))
        }
        #[inline(always)]
        fn mac(&mut self, a: v128, x: v128, w: v128) {
            self.0 = i32x4_relaxed_dot_i8x16_i7x16_add(a, w, self.0);
            self.1 = i32x4_relaxed_dot_i8x16_i7x16_add(x, w, self.1);
        }
        /// [r0 o0, r0 o1, r1 o0, r1 o1] (MMLA_LANES), x 16: the sums with the weights x 16 as `Blk` makes them. sa:
        /// the activations' sums [r0, r0, r1, r1] (4-k halves), the same dot with ones.
        #[inline(always)]
        fn sum(&self, sa: v128) -> v128 {
            let (d, x) = (i32x4_sub(self.0, i32x4_shl(sa, 3)), i32x4_sub(self.1, i32x4_shl(swap(sa), 3)));
            let e = i32x4_shuffle::<0, 2, 4, 6>(d, x); // r0o0 r1o1 r1o0 r0o1 (first halves)
            let o = i32x4_shuffle::<1, 3, 5, 7>(d, x);
            let s = i32x4_add(e, o);
            i32x4_shl(i32x4_shuffle::<0, 3, 2, 1>(s, s), 4)
        }
    }

    #[inline(always)]
    pub(super) fn fmadd(a: v128, b: v128, c: v128) -> v128 {
        #[cfg(target_feature = "relaxed-simd")]
        {
            f32x4_relaxed_madd(a, b, c)
        }
        #[cfg(not(target_feature = "relaxed-simd"))]
        {
            f32x4_add(f32x4_mul(a, b), c)
        }
    }

    #[inline(always)]
    fn hsum(v: v128) -> f32 {
        let s = f32x4_add(v, i32x4_shuffle::<2, 3, 0, 1>(v, v));
        let s = f32x4_add(s, i32x4_shuffle::<1, 0, 3, 2>(s, s));
        f32x4_extract_lane::<0>(s)
    }

    #[inline(always)]
    fn hmax(v: v128) -> f32 {
        let m = f32x4_pmax(v, i32x4_shuffle::<2, 3, 0, 1>(v, v));
        let m = f32x4_pmax(m, i32x4_shuffle::<1, 0, 3, 2>(m, m));
        f32x4_extract_lane::<0>(m)
    }

    /// Vectorized `exp(v)` for 4 floats (clamped to [-126, 126] in log2 domain, degree-5 minimax polynomial).
    #[inline(always)]
    #[allow(clippy::approx_constant)]
    fn exp4(v: v128) -> v128 {
        let t = f32x4_pmax(f32x4_pmin(f32x4_mul(v, f32x4_splat(core::f32::consts::LOG2_E)), f32x4_splat(126.0)), f32x4_splat(-126.0));
        let i = f32x4_floor(t);
        let fr = f32x4_sub(t, i);
        let mut p = f32x4_splat(0.001_333_355);
        for k in [0.009_618_129, 0.055_504_11, 0.240_226_5, 0.693_147_2, 1.0] {
            p = fmadd(p, fr, f32x4_splat(k));
        }
        let pow2 = i32x4_shl(i32x4_add(i32x4_trunc_sat_f32x4(i), i32x4_splat(127)), 23);
        f32x4_mul(pow2, p)
    }

    #[inline(always)]
    pub(super) fn absmax(x: &[f32]) -> f32 {
        // SAFETY: simd128 is enabled; chunks_exact(16) and remainder >= 8 guarantee valid pointers.
        unsafe {
            let mut m0 = f32x4_splat(0.0);
            let mut m1 = m0;
            let mut m2 = m0;
            let mut m3 = m0;
            let mut it = x.chunks_exact(16);
            for c in &mut it {
                let p = c.as_ptr();
                m0 = f32x4_pmax(m0, f32x4_abs(v128_load(p as *const v128)));
                m1 = f32x4_pmax(m1, f32x4_abs(v128_load(p.add(4) as *const v128)));
                m2 = f32x4_pmax(m2, f32x4_abs(v128_load(p.add(8) as *const v128)));
                m3 = f32x4_pmax(m3, f32x4_abs(v128_load(p.add(12) as *const v128)));
            }
            let rem = it.remainder();
            if rem.len() >= 8 {
                let p = rem.as_ptr();
                m0 = f32x4_pmax(m0, f32x4_abs(v128_load(p as *const v128)));
                m1 = f32x4_pmax(m1, f32x4_abs(v128_load(p.add(4) as *const v128)));
            }
            hmax(f32x4_pmax(f32x4_pmax(m0, m1), f32x4_pmax(m2, m3)))
        }
    }

    #[inline(always)]
    pub(super) fn quant8(x: &[f32], inv: f32, out: &mut [i8]) {
        assert!(x.len() >= 8 && out.len() >= 8);
        // SAFETY: simd128 is enabled; x and out hold at least 8 elements (asserted).
        unsafe {
            let v = f32x4_splat(inv);
            let half = f32x4_splat(0.5);
            let sign = i32x4_splat(i32::MIN);
            let x0 = f32x4_mul(v128_load(x.as_ptr() as *const v128), v);
            let x1 = f32x4_mul(v128_load(x.as_ptr().add(4) as *const v128), v);
            let r0 = i32x4_trunc_sat_f32x4(f32x4_add(x0, v128_or(v128_and(x0, sign), half)));
            let r1 = i32x4_trunc_sat_f32x4(f32x4_add(x1, v128_or(v128_and(x1, sign), half)));
            let i16s = i16x8_narrow_i32x4(r0, r1);
            let i8s = i8x16_narrow_i16x8(i16s, i16s);
            v128_store64_lane::<0>(i8s, out.as_mut_ptr() as *mut u64);
        }
    }

    #[allow(clippy::approx_constant)]
    pub(super) fn swoosh_affine4(x: &mut [f32], a: f32, b: f32, shift: f32, c: f32) {
        // SAFETY: simd128 is enabled; all accesses are within x's bounds.
        unsafe {
            let v_a = f32x4_splat(a);
            let v_b = f32x4_splat(b);
            let v_shift = f32x4_splat(shift);
            let v_nc = f32x4_splat(-c);
            let v_n008 = f32x4_splat(-0.08);
            let v_zero = f32x4_splat(0.0);
            let v_one = f32x4_splat(1.0);
            let v_half = f32x4_splat(0.5);
            let v_two = f32x4_splat(2.0);
            let v_ln2 = f32x4_splat(core::f32::consts::LN_2);
            let mut p = x.as_mut_ptr();
            let end = p.add(x.len());
            while p < end {
                let v0 = v128_load(p as *const v128);
                let y = f32x4_sub(f32x4_mul(v_b, v0), v_shift);
                let e = exp4(f32x4_neg(f32x4_abs(y)));
                // ln(1 + e) for e in [0, 1]: degree-5 minimax polynomial on e / (2 + e) or direct Horner on e
                // Same Padé/rational-free 5-term ln1p via u = e / (2 + e) -> 2*u*(1 + u^2/3 + u^4/5)
                let u = f32x4_div(e, f32x4_add(v_two, e));
                let u2 = f32x4_mul(u, u);
                let poly = fmadd(u2, fmadd(u2, f32x4_splat(0.2), f32x4_splat(1.0 / 3.0)), v_one);
                let ln1p = f32x4_mul(f32x4_mul(v_two, u), poly);
                let _ = (v_half, v_ln2);
                let sp = f32x4_add(f32x4_pmax(y, v_zero), ln1p);
                let res = fmadd(v_n008, v0, fmadd(v_a, sp, v_nc));
                v128_store(p as *mut v128, res);
                p = p.add(4);
            }
        }
    }

    pub(super) fn logistic4(x: &mut [f32], mul_x: bool) {
        // SAFETY: simd128 is enabled; all accesses are within x's bounds.
        unsafe {
            let v_one = f32x4_splat(1.0);
            let mut p = x.as_mut_ptr();
            let end = p.add(x.len());
            while p < end {
                let v0 = v128_load(p as *const v128);
                let e = exp4(f32x4_neg(v0));
                let num = if mul_x { v0 } else { v_one };
                v128_store(p as *mut v128, f32x4_div(num, f32x4_add(v_one, e)));
                p = p.add(4);
            }
        }
    }

    pub(super) fn dec_conv_g4(w: &[f32], rows: &[f32], d: usize, k1: usize, out: &mut [f32]) {
        // SAFETY: simd128 is enabled; slice lengths were asserted by caller.
        unsafe {
            let zero = f32x4_splat(0.0);
            let ng = d / 4;
            let wp0 = w.as_ptr();
            let rp0 = rows.as_ptr();
            let op = out.as_mut_ptr();
            for g in 0..ng {
                let mut acc = zero;
                let mut wp = wp0.add(g * k1 * 16);
                let mut rp = rp0.add(g * 4);
                for _ in 0..k1 {
                    let x0 = f32x4_splat(*rp);
                    let x1 = f32x4_splat(*rp.add(1));
                    let x2 = f32x4_splat(*rp.add(2));
                    let x3 = f32x4_splat(*rp.add(3));
                    acc = fmadd(v128_load(wp as *const v128), x0, acc);
                    acc = fmadd(v128_load(wp.add(4) as *const v128), x1, acc);
                    acc = fmadd(v128_load(wp.add(8) as *const v128), x2, acc);
                    acc = fmadd(v128_load(wp.add(12) as *const v128), x3, acc);
                    wp = wp.add(16);
                    rp = rp.add(d);
                }
                v128_store(op.add(g * 4) as *mut v128, f32x4_pmax(acc, zero));
            }
        }
    }

    pub(super) fn softmax_inplace(x: &mut [f32]) {
        // SAFETY: simd128 is enabled; all accesses stay within x's bounds.
        unsafe {
            let n = x.len();
            let n8 = n / 8 * 8;
            let ptr = x.as_mut_ptr();
            let mut m0 = f32x4_splat(f32::MIN);
            let mut m1 = m0;
            let mut p = ptr;
            let end8 = ptr.add(n8);
            while p < end8 {
                m0 = f32x4_pmax(m0, v128_load(p as *const v128));
                m1 = f32x4_pmax(m1, v128_load(p.add(4) as *const v128));
                p = p.add(8);
            }
            let mut max = hmax(f32x4_pmax(m0, m1));
            for &v in &x[n8..] {
                if v > max {
                    max = v;
                }
            }
            let v_max = f32x4_splat(max);
            let mut s0 = f32x4_splat(0.0);
            let mut s1 = s0;
            p = ptr;
            while p < end8 {
                let e0 = exp4(f32x4_sub(v128_load(p as *const v128), v_max));
                let e1 = exp4(f32x4_sub(v128_load(p.add(4) as *const v128), v_max));
                v128_store(p as *mut v128, e0);
                v128_store(p.add(4) as *mut v128, e1);
                s0 = f32x4_add(s0, e0);
                s1 = f32x4_add(s1, e1);
                p = p.add(8);
            }
            let mut sum = hsum(f32x4_add(s0, s1));
            for v in &mut x[n8..] {
                let e = super::exp(*v - max);
                *v = e;
                sum += e;
            }
            let inv = 1.0 / sum;
            let v_inv = f32x4_splat(inv);
            p = ptr;
            while p < end8 {
                v128_store(p as *mut v128, f32x4_mul(v128_load(p as *const v128), v_inv));
                v128_store(p.add(4) as *mut v128, f32x4_mul(v128_load(p.add(4) as *const v128), v_inv));
                p = p.add(8);
            }
            for v in &mut x[n8..] {
                *v *= inv;
            }
        }
    }

    #[allow(clippy::approx_constant)]
    pub(super) fn gelu_inplace(x: &mut [f32]) {
        // SAFETY: simd128 is enabled; all accesses stay within x's bounds.
        unsafe {
            let n = x.len();
            let n4 = n / 4 * 4;
            let ptr = x.as_mut_ptr();
            let v_inv_sqrt2 = f32x4_splat(core::f32::consts::FRAC_1_SQRT_2);
            let v_p = f32x4_splat(0.327_591_1);
            let v_one = f32x4_splat(1.0);
            let v_half = f32x4_splat(0.5);
            let v_sign = i32x4_splat(i32::MIN);
            let mut p = ptr;
            let end4 = ptr.add(n4);
            while p < end4 {
                let v0 = v128_load(p as *const v128);
                let z = f32x4_mul(v0, v_inv_sqrt2);
                let az = f32x4_abs(z);
                let t = f32x4_div(v_one, fmadd(v_p, az, v_one));
                let mut poly = f32x4_splat(1.061_405_4);
                for k in [-1.453_152, 1.421_413_7, -0.284_496_74, 0.254_829_6] {
                    poly = fmadd(poly, t, f32x4_splat(k));
                }
                poly = f32x4_mul(poly, t);
                let e = exp4(f32x4_neg(f32x4_mul(az, az)));
                let erf_abs = f32x4_sub(v_one, f32x4_mul(poly, e));
                let erf = v128_or(erf_abs, v128_and(v0, v_sign));
                v128_store(p as *mut v128, f32x4_mul(f32x4_mul(v_half, v0), f32x4_add(v_one, erf)));
                p = p.add(4);
            }
            for v in &mut x[n4..] {
                let z = *v * core::f32::consts::FRAC_1_SQRT_2;
                let az = z.abs();
                let t = 1.0 / (1.0 + 0.327_591_1 * az);
                let poly = ((((1.061_405_4 * t - 1.453_152) * t + 1.421_413_7) * t - 0.284_496_74) * t + 0.254_829_6) * t;
                let erf = (1.0 - poly * super::exp(-az * az)).copysign(z);
                *v = 0.5 * *v * (1.0 + erf);
            }
        }
    }

    #[inline(always)]
    pub(super) fn sum_sq(x: &[f32]) -> f32 {
        // SAFETY: simd128 is enabled; all accesses stay within x's bounds.
        unsafe {
            let n = x.len();
            let n16 = n / 16 * 16;
            let mut p = x.as_ptr();
            let end16 = p.add(n16);
            let mut s0 = f32x4_splat(0.0);
            let mut s1 = s0;
            let mut s2 = s0;
            let mut s3 = s0;
            while p < end16 {
                let v0 = v128_load(p as *const v128);
                let v1 = v128_load(p.add(4) as *const v128);
                let v2 = v128_load(p.add(8) as *const v128);
                let v3 = v128_load(p.add(12) as *const v128);
                s0 = fmadd(v0, v0, s0);
                s1 = fmadd(v1, v1, s1);
                s2 = fmadd(v2, v2, s2);
                s3 = fmadd(v3, v3, s3);
                p = p.add(16);
            }
            let mut sum = hsum(f32x4_add(f32x4_add(s0, s1), f32x4_add(s2, s3)));
            for &v in &x[n16..] {
                sum += v * v;
            }
            sum
        }
    }

    #[inline(always)]
    pub(super) fn sum_diff_sq(x: &[f32], b: &[f32]) -> f32 {
        // SAFETY: simd128 is enabled; x and b have identical length (asserted by caller).
        unsafe {
            let n = x.len();
            let n16 = n / 16 * 16;
            let mut xp = x.as_ptr();
            let mut bp = b.as_ptr();
            let end16 = xp.add(n16);
            let mut s0 = f32x4_splat(0.0);
            let mut s1 = s0;
            let mut s2 = s0;
            let mut s3 = s0;
            while xp < end16 {
                let d0 = f32x4_sub(v128_load(xp as *const v128), v128_load(bp as *const v128));
                let d1 = f32x4_sub(v128_load(xp.add(4) as *const v128), v128_load(bp.add(4) as *const v128));
                let d2 = f32x4_sub(v128_load(xp.add(8) as *const v128), v128_load(bp.add(8) as *const v128));
                let d3 = f32x4_sub(v128_load(xp.add(12) as *const v128), v128_load(bp.add(12) as *const v128));
                s0 = fmadd(d0, d0, s0);
                s1 = fmadd(d1, d1, s1);
                s2 = fmadd(d2, d2, s2);
                s3 = fmadd(d3, d3, s3);
                xp = xp.add(16);
                bp = bp.add(16);
            }
            let mut sum = hsum(f32x4_add(f32x4_add(s0, s1), f32x4_add(s2, s3)));
            for (&v, &bv) in x[n16..].iter().zip(&b[n16..]) {
                let d = v - bv;
                sum += d * d;
            }
            sum
        }
    }

    pub(super) fn layer_norm_inplace(x: &mut [f32], d: usize, inv_d: f32, w: &[f32], b: &[f32]) {
        // SAFETY: simd128 is enabled; w.len() == d && b.len() == d asserted by caller.
        unsafe {
            let d8 = d / 8 * 8;
            let wp0 = w.as_ptr();
            let bp0 = b.as_ptr();
            for r in x.chunks_exact_mut(d) {
                let rp = r.as_mut_ptr();
                let mut s0 = f32x4_splat(0.0);
                let mut s1 = s0;
                let mut p = rp as *const f32;
                let end8 = p.add(d8);
                while p < end8 {
                    s0 = f32x4_add(s0, v128_load(p as *const v128));
                    s1 = f32x4_add(s1, v128_load(p.add(4) as *const v128));
                    p = p.add(8);
                }
                let mut sum = hsum(f32x4_add(s0, s1));
                for &v in &r[d8..] {
                    sum += v;
                }
                let mean = sum * inv_d;
                let v_mean = f32x4_splat(mean);
                let mut q0 = f32x4_splat(0.0);
                let mut q1 = q0;
                p = rp as *const f32;
                while p < end8 {
                    let a0 = f32x4_sub(v128_load(p as *const v128), v_mean);
                    let a1 = f32x4_sub(v128_load(p.add(4) as *const v128), v_mean);
                    q0 = fmadd(a0, a0, q0);
                    q1 = fmadd(a1, a1, q1);
                    p = p.add(8);
                }
                let mut var = hsum(f32x4_add(q0, q1));
                for &v in &r[d8..] {
                    let a = v - mean;
                    var += a * a;
                }
                let inv = 1.0 / (var * inv_d + 1e-5).sqrt();
                let v_inv = f32x4_splat(inv);
                let mut mp = rp;
                let mut wp = wp0;
                let mut bp = bp0;
                let end8m = rp.add(d8);
                while mp < end8m {
                    let n0 = f32x4_mul(f32x4_sub(v128_load(mp as *const v128), v_mean), v_inv);
                    let n1 = f32x4_mul(f32x4_sub(v128_load(mp.add(4) as *const v128), v_mean), v_inv);
                    v128_store(mp as *mut v128, fmadd(n0, v128_load(wp as *const v128), v128_load(bp as *const v128)));
                    v128_store(mp.add(4) as *mut v128, fmadd(n1, v128_load(wp.add(4) as *const v128), v128_load(bp.add(4) as *const v128)));
                    mp = mp.add(8);
                    wp = wp.add(8);
                    bp = bp.add(8);
                }
                for j in d8..d {
                    r[j] = (r[j] - mean) * inv * w[j] + b[j];
                }
            }
        }
    }

    /// wasm SIMD128 kernel: one row pair x two output pairs (or 2 row pairs x 2 output pairs on relaxed-simd INT4,
    /// amortizing weight loads and nibble unpacks over 4 rows), 16 k per iteration.
    pub unsafe fn tile<const RP: usize, const INT4: bool>(a: *const i8, sa: *const f32, w: *const u8, sw: *const f32, k: usize, g: usize, t: &mut [[[f32; 4]; 4]; super::RPMAX]) {
        let ng = k / g;
        let mask = i8x16_splat(0xf0u8 as i8);
        // SAFETY: the caller (`tile`) guarantees RP row pairs of 2k activations and ng x 4 scales each, and a panel.
        unsafe {
            #[cfg(target_feature = "relaxed-simd")]
            if INT4 && RP == 2 {
                let (m0f, m08, one) = (i8x16_splat(0x0f), i8x16_splat(8), i8x16_splat(1));
                let (ap0, ap1) = (a, a.add(2 * k));
                let (sap0, sap1) = (sa, sa.add(ng * 4));
                for half in 0..2 {
                    let wp = w.add(32 * half);
                    let (mut f00, mut f01) = (f32x4_splat(0.0), f32x4_splat(0.0));
                    let (mut f10, mut f11) = (f32x4_splat(0.0), f32x4_splat(0.0));
                    for c in 0..ng {
                        let (mut d00, mut d01, mut as0) = (Dot::zero(), Dot::zero(), i32x4_splat(0));
                        let (mut d10, mut d11, mut as1) = (Dot::zero(), Dot::zero(), i32x4_splat(0));
                        let mut kk = c * g;
                        while kk < (c + 1) * g {
                            let (v0, v1) = (v128_load(wp.add(kk * 4) as *const v128), v128_load(wp.add(kk * 4 + 16) as *const v128));
                            let (w0l, w0h) = (v128_xor(v128_and(v0, m0f), m08), v128_xor(u8x16_shr(v0, 4), m08));
                            let (w1l, w1h) = (v128_xor(v128_and(v1, m0f), m08), v128_xor(u8x16_shr(v1, 4), m08));
                            let (a0, a1) = (v128_load(ap0.add(kk * 2) as *const v128), v128_load(ap0.add(kk * 2 + 16) as *const v128));
                            let (x0, x1) = (swap(a0), swap(a1));
                            as0 = i32x4_relaxed_dot_i8x16_i7x16_add(a1, one, i32x4_relaxed_dot_i8x16_i7x16_add(a0, one, as0));
                            d00.mac(a0, x0, w0l);
                            d00.mac(a1, x1, w0h);
                            d01.mac(a0, x0, w1l);
                            d01.mac(a1, x1, w1h);
                            let (b0, b1) = (v128_load(ap1.add(kk * 2) as *const v128), v128_load(ap1.add(kk * 2 + 16) as *const v128));
                            let (y0, y1) = (swap(b0), swap(b1));
                            as1 = i32x4_relaxed_dot_i8x16_i7x16_add(b1, one, i32x4_relaxed_dot_i8x16_i7x16_add(b0, one, as1));
                            d10.mac(b0, y0, w0l);
                            d10.mac(b1, y1, w0h);
                            d11.mac(b0, y0, w1l);
                            d11.mac(b1, y1, w1h);
                            kk += 16;
                        }
                        let sw0 = v128_load64_splat(sw.add(c * 8 + 4 * half) as *const u64);
                        let sw1 = v128_load64_splat(sw.add(c * 8 + 4 * half + 2) as *const u64);
                        let sav0 = v128_load(sap0.add(c * 4) as *const v128);
                        f00 = fmadd(f32x4_convert_i32x4(d00.sum(as0)), f32x4_mul(sav0, sw0), f00);
                        f01 = fmadd(f32x4_convert_i32x4(d01.sum(as0)), f32x4_mul(sav0, sw1), f01);
                        let sav1 = v128_load(sap1.add(c * 4) as *const v128);
                        f10 = fmadd(f32x4_convert_i32x4(d10.sum(as1)), f32x4_mul(sav1, sw0), f10);
                        f11 = fmadd(f32x4_convert_i32x4(d11.sum(as1)), f32x4_mul(sav1, sw1), f11);
                    }
                    v128_store(t[0][2 * half].as_mut_ptr() as *mut v128, f00);
                    v128_store(t[0][2 * half + 1].as_mut_ptr() as *mut v128, f01);
                    v128_store(t[1][2 * half].as_mut_ptr() as *mut v128, f10);
                    v128_store(t[1][2 * half + 1].as_mut_ptr() as *mut v128, f11);
                }
                return;
            }
            for r in 0..RP {
                let (a, sa) = (a.add(r * 2 * k), sa.add(r * ng * 4));
                for half in 0..2 {
                    let w = w.add(32 * half);
                    let (mut f0, mut f1) = (f32x4_splat(0.0), f32x4_splat(0.0));
                    for c in 0..ng {
                        #[cfg(target_feature = "relaxed-simd")]
                        if INT4 {
                            let (mut d0, mut d1, mut asum) = (Dot::zero(), Dot::zero(), i32x4_splat(0));
                            let (m0f, m08, one) = (i8x16_splat(0x0f), i8x16_splat(8), i8x16_splat(1));
                            let mut kk = c * g;
                            while kk < (c + 1) * g {
                                let (a0, a1) = (v128_load(a.add(kk * 2) as *const v128), v128_load(a.add(kk * 2 + 16) as *const v128));
                                let (x0, x1) = (swap(a0), swap(a1));
                                asum = i32x4_relaxed_dot_i8x16_i7x16_add(a1, one, i32x4_relaxed_dot_i8x16_i7x16_add(a0, one, asum));
                                let (v0, v1) = (v128_load(w.add(kk * 4) as *const v128), v128_load(w.add(kk * 4 + 16) as *const v128));
                                // low nibbles (k .. k + 8), high nibbles (k + 8 .. k + 16): two's complement + 8
                                d0.mac(a0, x0, v128_xor(v128_and(v0, m0f), m08));
                                d0.mac(a1, x1, v128_xor(u8x16_shr(v0, 4), m08));
                                d1.mac(a0, x0, v128_xor(v128_and(v1, m0f), m08));
                                d1.mac(a1, x1, v128_xor(u8x16_shr(v1, 4), m08));
                                kk += 16;
                            }
                            let sav = v128_load(sa.add(c * 4) as *const v128);
                            let s0 = f32x4_mul(sav, v128_load64_splat(sw.add(c * 8 + 4 * half) as *const u64));
                            let s1 = f32x4_mul(sav, v128_load64_splat(sw.add(c * 8 + 4 * half + 2) as *const u64));
                            f0 = f32x4_add(f0, f32x4_mul(f32x4_convert_i32x4(d0.sum(asum)), s0));
                            f1 = f32x4_add(f1, f32x4_mul(f32x4_convert_i32x4(d1.sum(asum)), s1));
                            continue;
                        }
                        let (mut b0, mut b1) = (Blk::zero(), Blk::zero());
                        let mut kk = c * g;
                        while kk < (c + 1) * g {
                            let (a0, a1) = (v128_load(a.add(kk * 2) as *const v128), v128_load(a.add(kk * 2 + 16) as *const v128));
                            let (x0, x1) = (swap(a0), swap(a1));
                            if INT4 {
                                let (v0, v1) = (v128_load(w.add(kk * 4) as *const v128), v128_load(w.add(kk * 4 + 16) as *const v128));
                                b0.mac2(a0, x0, i8x16_shl(v0, 4), a1, x1, v128_and(v0, mask));
                                b1.mac2(a0, x0, i8x16_shl(v1, 4), a1, x1, v128_and(v1, mask));
                            } else {
                                let wp = w.add(kk * 8);
                                b0.mac2(a0, x0, v128_load(wp as *const v128), a1, x1, v128_load(wp.add(64) as *const v128));
                                b1.mac2(a0, x0, v128_load(wp.add(16) as *const v128), a1, x1, v128_load(wp.add(80) as *const v128));
                            }
                            kk += 16;
                        }
                        let sav = v128_load(sa.add(c * 4) as *const v128);
                        let s0 = f32x4_mul(sav, v128_load64_splat(sw.add(c * 8 + 4 * half) as *const u64));
                        let s1 = f32x4_mul(sav, v128_load64_splat(sw.add(c * 8 + 4 * half + 2) as *const u64));
                        f0 = f32x4_add(f0, f32x4_mul(f32x4_convert_i32x4(b0.sum()), s0));
                        f1 = f32x4_add(f1, f32x4_mul(f32x4_convert_i32x4(b1.sum()), s1));
                    }
                    v128_store(t[r][2 * half].as_mut_ptr() as *mut v128, f0);
                    v128_store(t[r][2 * half + 1].as_mut_ptr() as *mut v128, f1);
                }
            }
        }
    }
}

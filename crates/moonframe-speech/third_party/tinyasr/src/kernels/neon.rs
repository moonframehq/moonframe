#[cfg(target_arch = "aarch64")]
#[allow(unsafe_code, clippy::needless_range_loop)]
mod neon {
    use core::arch::aarch64::*;

    /// [scale of output 2p, 2p + 1] twice: the weight half of a 2 x 2 block's lane scales (both lane orders).
    #[inline(always)]
    unsafe fn wscale(sw: *const f32) -> float32x4_t {
        // SAFETY: the caller's sw points to 2 floats.
        unsafe {
            let v = vld1_f32(sw);
            vcombine_f32(v, v)
        }
    }

    /// int4 vector -> (low nibbles, high nibbles), times 16.
    #[inline(always)]
    unsafe fn unpack(v: int8x16_t) -> (int8x16_t, int8x16_t) {
        // SAFETY: register-only NEON (mandatory on aarch64).
        unsafe { (vshlq_n_s8::<4>(v), vandq_s8(v, vdupq_n_s8(0xf0u8 as i8))) }
    }

    #[inline(always)]
    unsafe fn store<const RP: usize>(accf: &[[float32x4_t; 4]; RP], t: &mut [[[f32; 4]; 4]; super::RPMAX]) {
        for r in 0..RP {
            for p in 0..4 {
                // SAFETY: t[r][p] holds 4 floats.
                unsafe { vst1q_f32(t[r][p].as_mut_ptr(), accf[r][p]) };
            }
        }
    }

    macro_rules! smmla {
        ($acc:expr, $a:expr, $w:expr) => {
            // smmla (the i8mm intrinsics are still unstable in core::arch)
            core::arch::asm!("smmla {acc:v}.4s, {a:v}.16b, {w:v}.16b", acc = inout(vreg) $acc, a = in(vreg) $a, w = in(vreg) $w, options(pure, nomem, nostack))
        };
    }
    /// i8mm: one smmla per (row pair, output pair) and 8 k gives the whole 2 x 2 block: RP row pairs x the 4 output
    /// pairs of a panel, each block's lanes in MMLA_LANES order.
    #[inline]
    #[target_feature(enable = "i8mm")]
    unsafe fn mmla_acc<const RP: usize, const INT4: bool>(a: *const i8, sa: *const f32, w: *const u8, sw: *const f32, k: usize, ng: usize, g: usize) -> [[float32x4_t; 4]; RP] {
        // SAFETY: the caller guarantees RP row pairs of 2k activations and ng x 4 scales each, and a panel, with g >= 16 and g % 16 == 0.
        unsafe {
            let mut accf = [[vdupq_n_f32(0.0); 4]; RP];
            let steps = if INT4 { g / 16 } else { g / 8 };
            if steps == 0 {
                return accf;
            }
            let mask = vdupq_n_s8(0xf0u8 as i8);
            let mut wp = w as *const i8;
            let mut a_off = 0usize;
            for c in 0..ng {
                let mut acc = [[vdupq_n_s32(0); 4]; RP];
                for _ in 0..steps {
                    if INT4 {
                        let w0 = vld1q_s8(wp);
                        let w1 = vld1q_s8(wp.add(16));
                        let w2 = vld1q_s8(wp.add(32));
                        let w3 = vld1q_s8(wp.add(48));
                        let l0 = vshlq_n_s8::<4>(w0);
                        let l1 = vshlq_n_s8::<4>(w1);
                        let l2 = vshlq_n_s8::<4>(w2);
                        let l3 = vshlq_n_s8::<4>(w3);
                        let h0 = vandq_s8(w0, mask);
                        let h1 = vandq_s8(w1, mask);
                        let h2 = vandq_s8(w2, mask);
                        let h3 = vandq_s8(w3, mask);
                        for r in 0..RP {
                            let ap = a.add(r * 2 * k + a_off);
                            let (a0, a1) = (vld1q_s8(ap), vld1q_s8(ap.add(16)));
                            smmla!(acc[r][0], a0, l0);
                            smmla!(acc[r][1], a0, l1);
                            smmla!(acc[r][2], a0, l2);
                            smmla!(acc[r][3], a0, l3);
                            smmla!(acc[r][0], a1, h0);
                            smmla!(acc[r][1], a1, h1);
                            smmla!(acc[r][2], a1, h2);
                            smmla!(acc[r][3], a1, h3);
                        }
                        wp = wp.add(64);
                        a_off += 32;
                    } else {
                        let w0 = vld1q_s8(wp);
                        let w1 = vld1q_s8(wp.add(16));
                        let w2 = vld1q_s8(wp.add(32));
                        let w3 = vld1q_s8(wp.add(48));
                        for r in 0..RP {
                            let a0 = vld1q_s8(a.add(r * 2 * k + a_off));
                            smmla!(acc[r][0], a0, w0);
                            smmla!(acc[r][1], a0, w1);
                            smmla!(acc[r][2], a0, w2);
                            smmla!(acc[r][3], a0, w3);
                        }
                        wp = wp.add(64);
                        a_off += 16;
                    }
                }
                let sw_p = sw.add(c * 8);
                let s0 = wscale(sw_p);
                let s1 = wscale(sw_p.add(2));
                let s2 = wscale(sw_p.add(4));
                let s3 = wscale(sw_p.add(6));
                for r in 0..RP {
                    let sav = vld1q_f32(sa.add((r * ng + c) * 4));
                    accf[r][0] = vfmaq_f32(accf[r][0], vcvtq_f32_s32(acc[r][0]), vmulq_f32(sav, s0));
                    accf[r][1] = vfmaq_f32(accf[r][1], vcvtq_f32_s32(acc[r][1]), vmulq_f32(sav, s1));
                    accf[r][2] = vfmaq_f32(accf[r][2], vcvtq_f32_s32(acc[r][2]), vmulq_f32(sav, s2));
                    accf[r][3] = vfmaq_f32(accf[r][3], vcvtq_f32_s32(acc[r][3]), vmulq_f32(sav, s3));
                }
            }
            accf
        }
    }

    /// `mmla_acc` into t[row pair][output pair].
    #[target_feature(enable = "i8mm")]
    pub unsafe fn mmla<const RP: usize, const INT4: bool>(a: *const i8, sa: *const f32, w: *const u8, sw: *const f32, k: usize, g: usize, t: &mut [[[f32; 4]; 4]; super::RPMAX]) {
        // SAFETY: as `mmla_acc`.
        unsafe { store(&mmla_acc::<RP, INT4>(a, sa, w, sw, k, k / g, g), t) }
    }

    /// i8mm: `pairs` row pairs x one panel of 8 outputs, 4 pairs per `mmla_acc` while they last (then 2, 1): rows 2p and
    /// 2p + 1 of the sums + bias at out + 2p * stride and one row further. The same sums as `mmla`.
    #[allow(clippy::too_many_arguments)]
    #[target_feature(enable = "i8mm")]
    pub unsafe fn panel_mm<const INT4: bool>(a: *const i8, sa: *const f32, pairs: usize, w: *const u8, sw: *const f32, k: usize, ng: usize, g: usize, bias: *const f32, out: *mut f32, stride: usize) {
        // SAFETY: the caller's: pairs of 2k codes in a and of ng x 4 scales in sa, a panel, 8 bias values, 2 * pairs
        // rows of 8 outputs.
        unsafe {
            let (b0, b1) = (vld1q_f32(bias), vld1q_f32(bias.add(4)));
            let mut p = 0;
            macro_rules! go {
                ($n:literal) => {{
                    let acc = mmla_acc::<$n, INT4>(a.add(p * 2 * k), sa.add(p * ng * 4), w, sw, k, ng, g);
                    for (r, t) in acc.iter().enumerate() {
                        // row 2p: lanes 0, 1 of every output pair; row 2p + 1: lanes 2, 3
                        let o = out.add(2 * (p + r) * stride);
                        vst1q_f32(o, vaddq_f32(vcombine_f32(vget_low_f32(t[0]), vget_low_f32(t[1])), b0));
                        vst1q_f32(o.add(4), vaddq_f32(vcombine_f32(vget_low_f32(t[2]), vget_low_f32(t[3])), b1));
                        vst1q_f32(o.add(stride), vaddq_f32(vcombine_f32(vget_high_f32(t[0]), vget_high_f32(t[1])), b0));
                        vst1q_f32(o.add(stride + 4), vaddq_f32(vcombine_f32(vget_high_f32(t[2]), vget_high_f32(t[3])), b1));
                    }
                    p += $n;
                }};
            }
            while p < pairs {
                match pairs - p {
                    4.. => go!(4),
                    2..4 => go!(2),
                    _ => go!(1),
                }
            }
        }
    }

    /// i8mm: 1 row pair x 2 panels (16 outputs) at once: reuses each activation load across both panels.
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    #[target_feature(enable = "i8mm")]
    pub unsafe fn panel_mm2<const INT4: bool>(
        a: *const i8, sa: *const f32, w0: *const u8, w1: *const u8, sw0: *const f32, sw1: *const f32,
        ng: usize, g: usize, bias: *const f32, out: *mut f32, stride: usize,
    ) {
        // SAFETY: caller guarantees 1 row pair of 2k codes and ng*4 scales, two full panels, 16 biases, and 2 rows of 16 outputs.
        unsafe {
            let mut accf0 = [vdupq_n_f32(0.0); 4];
            let mut accf1 = [vdupq_n_f32(0.0); 4];
            let steps = if INT4 { g / 16 } else { g / 8 };
            if steps == 0 {
                return;
            }
            let mask = vdupq_n_s8(0xf0u8 as i8);
            let mut wp0 = w0 as *const i8;
            let mut wp1 = w1 as *const i8;
            let mut ap = a;
            for c in 0..ng {
                let mut acc0 = [vdupq_n_s32(0); 4];
                let mut acc1 = [vdupq_n_s32(0); 4];
                for _ in 0..steps {
                    if INT4 {
                        let a0 = vld1q_s8(ap);
                        let a1 = vld1q_s8(ap.add(16));
                        let v0 = vld1q_s8(wp0);
                        let v1 = vld1q_s8(wp0.add(16));
                        let v2 = vld1q_s8(wp0.add(32));
                        let v3 = vld1q_s8(wp0.add(48));
                        smmla!(acc0[0], a0, vshlq_n_s8::<4>(v0));
                        smmla!(acc0[1], a0, vshlq_n_s8::<4>(v1));
                        smmla!(acc0[2], a0, vshlq_n_s8::<4>(v2));
                        smmla!(acc0[3], a0, vshlq_n_s8::<4>(v3));
                        smmla!(acc0[0], a1, vandq_s8(v0, mask));
                        smmla!(acc0[1], a1, vandq_s8(v1, mask));
                        smmla!(acc0[2], a1, vandq_s8(v2, mask));
                        smmla!(acc0[3], a1, vandq_s8(v3, mask));
                        let u0 = vld1q_s8(wp1);
                        let u1 = vld1q_s8(wp1.add(16));
                        let u2 = vld1q_s8(wp1.add(32));
                        let u3 = vld1q_s8(wp1.add(48));
                        smmla!(acc1[0], a0, vshlq_n_s8::<4>(u0));
                        smmla!(acc1[1], a0, vshlq_n_s8::<4>(u1));
                        smmla!(acc1[2], a0, vshlq_n_s8::<4>(u2));
                        smmla!(acc1[3], a0, vshlq_n_s8::<4>(u3));
                        smmla!(acc1[0], a1, vandq_s8(u0, mask));
                        smmla!(acc1[1], a1, vandq_s8(u1, mask));
                        smmla!(acc1[2], a1, vandq_s8(u2, mask));
                        smmla!(acc1[3], a1, vandq_s8(u3, mask));
                        wp0 = wp0.add(64);
                        wp1 = wp1.add(64);
                        ap = ap.add(32);
                    } else {
                        let a0 = vld1q_s8(ap);
                        smmla!(acc0[0], a0, vld1q_s8(wp0));
                        smmla!(acc0[1], a0, vld1q_s8(wp0.add(16)));
                        smmla!(acc0[2], a0, vld1q_s8(wp0.add(32)));
                        smmla!(acc0[3], a0, vld1q_s8(wp0.add(48)));
                        smmla!(acc1[0], a0, vld1q_s8(wp1));
                        smmla!(acc1[1], a0, vld1q_s8(wp1.add(16)));
                        smmla!(acc1[2], a0, vld1q_s8(wp1.add(32)));
                        smmla!(acc1[3], a0, vld1q_s8(wp1.add(48)));
                        wp0 = wp0.add(64);
                        wp1 = wp1.add(64);
                        ap = ap.add(16);
                    }
                }
                let sav = vld1q_f32(sa.add(c * 4));
                let swp0 = sw0.add(c * 8);
                let swp1 = sw1.add(c * 8);
                for p in 0..4 {
                    accf0[p] = vfmaq_f32(accf0[p], vcvtq_f32_s32(acc0[p]), vmulq_f32(sav, wscale(swp0.add(2 * p))));
                    accf1[p] = vfmaq_f32(accf1[p], vcvtq_f32_s32(acc1[p]), vmulq_f32(sav, wscale(swp1.add(2 * p))));
                }
            }
            let (b0, b1, b2, b3) = (vld1q_f32(bias), vld1q_f32(bias.add(4)), vld1q_f32(bias.add(8)), vld1q_f32(bias.add(12)));
            vst1q_f32(out, vaddq_f32(vcombine_f32(vget_low_f32(accf0[0]), vget_low_f32(accf0[1])), b0));
            vst1q_f32(out.add(4), vaddq_f32(vcombine_f32(vget_low_f32(accf0[2]), vget_low_f32(accf0[3])), b1));
            vst1q_f32(out.add(8), vaddq_f32(vcombine_f32(vget_low_f32(accf1[0]), vget_low_f32(accf1[1])), b2));
            vst1q_f32(out.add(12), vaddq_f32(vcombine_f32(vget_low_f32(accf1[2]), vget_low_f32(accf1[3])), b3));
            vst1q_f32(out.add(stride), vaddq_f32(vcombine_f32(vget_high_f32(accf0[0]), vget_high_f32(accf0[1])), b0));
            vst1q_f32(out.add(stride + 4), vaddq_f32(vcombine_f32(vget_high_f32(accf0[2]), vget_high_f32(accf0[3])), b1));
            vst1q_f32(out.add(stride + 8), vaddq_f32(vcombine_f32(vget_high_f32(accf1[0]), vget_high_f32(accf1[1])), b2));
            vst1q_f32(out.add(stride + 12), vaddq_f32(vcombine_f32(vget_high_f32(accf1[2]), vget_high_f32(accf1[3])), b3));
        }
    }

    /// dotprod: per (row pair, output pair) and 8 k, sdot of [r0|r1] . [o0|o1] (r0 o0, r1 o1) and of [r1|r0] . [o0|o1]
    /// (r1 o0, r0 o1), two lanes each; added pairwise at the group end: DOT_LANES. Two output pairs at a time (registers).
    macro_rules! sdot_lane {
        ($acc:expr, $w:expr, $a:expr, $l:literal) => {
            // sdot by element (vdotq_laneq_s32 is still unstable in core::arch)
            core::arch::asm!(concat!("sdot {acc:v}.4s, {w:v}.16b, {a:v}.4b[", $l, "]"), acc = inout(vreg) $acc, w = in(vreg) $w, a = in(vreg) $a, options(pure, nomem, nostack))
        };
    }

    /// dotprod, `sdot` layout: `rows` rows x one panel of 8 outputs, 8 rows per `dot4` while they last (then 4, 2, 1):
    /// row r's sums + bias at out + r * stride.
    #[allow(clippy::too_many_arguments)]
    #[target_feature(enable = "dotprod")]
    pub unsafe fn panel4<const INT4: bool>(q: *const i8, sa: *const f32, rows: usize, w: *const u8, sw: *const f32, k: usize, ng: usize, g: usize, bias: *const f32, out: *mut f32, stride: usize) {
        let mut r = 0;
        // SAFETY: the caller's: rows of k codes in q and of ng scales in sa, a panel, 8 bias values, rows of 8 outputs.
        unsafe {
            macro_rules! go {
                ($n:literal) => {{
                    dot4::<$n, INT4>(q.add(r * k), sa.add(r * ng), w, sw, k, ng, g, bias, out.add(r * stride), stride);
                    r += $n;
                }};
            }
            while r < rows {
                match rows - r {
                    8.. => go!(8),
                    4..8 => go!(4),
                    2..4 => go!(2),
                    _ => go!(1),
                }
            }
        }
    }

    /// dotprod, `sdot` layout: R (1, 2, 4, 8) rows x 8 outputs. Per 16 k: each row's 16 activations in one register,
    /// used by lane (4 k each) against 2 vectors of 4 outputs x 4 k, two k-steps' weights loaded at a time (R = 8: 16
    /// accumulators, 8 activation rows and 4 weight vectors live); one accumulator per (row, 4 outputs), lane = output.
    /// Each row's sums are the same whatever R is.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    #[target_feature(enable = "dotprod")]
    unsafe fn dot4<const R: usize, const INT4: bool>(a: *const i8, sa: *const f32, w: *const u8, sw: *const f32, k: usize, ng: usize, g: usize, bias: *const f32, out: *mut f32, stride: usize) {
        // SAFETY: the caller (`panel4`) guarantees R rows of k activations and ng scales each, a panel, 8 bias values
        // and R rows of 8 outputs.
        unsafe {
            let mut accf = [[vdupq_n_f32(0.0); 2]; R];
            let steps = g / 16;
            if steps == 0 {
                return;
            }
            let mask = vdupq_n_s8(0xf0u8 as i8);
            let mut wp = w as *const i8;
            let mut a_off = 0usize;
            for c in 0..ng {
                let mut acc = [[vdupq_n_s32(0); 2]; R];
                for _ in 0..steps {
                    let av: [int8x16_t; R] = core::array::from_fn(|r| vld1q_s8(a.add(r * k + a_off)));
                    // two k-steps (4 k each): their weights for outputs 0..4 and 4..8, against lanes $l0, $l1
                    macro_rules! half {
                        ($w0:expr, $w1:expr, $l0:literal, $l1:literal) => {
                            let (w0, w1) = ($w0, $w1);
                            for r in 0..R {
                                sdot_lane!(acc[r][0], w0.0, av[r], $l0);
                                sdot_lane!(acc[r][1], w0.1, av[r], $l0);
                            }
                            for r in 0..R {
                                sdot_lane!(acc[r][0], w1.0, av[r], $l1);
                                sdot_lane!(acc[r][1], w1.1, av[r], $l1);
                            }
                        };
                    }
                    if INT4 {
                        // per 8 k: low nibbles the 4 k at k, high nibbles those at k + 4
                        let v0 = vld1q_s8(wp);
                        let v1 = vld1q_s8(wp.add(16));
                        half!((vshlq_n_s8::<4>(v0), vshlq_n_s8::<4>(v1)), (vandq_s8(v0, mask), vandq_s8(v1, mask)), "0", "1");
                        let v2 = vld1q_s8(wp.add(32));
                        let v3 = vld1q_s8(wp.add(48));
                        half!((vshlq_n_s8::<4>(v2), vshlq_n_s8::<4>(v3)), (vandq_s8(v2, mask), vandq_s8(v3, mask)), "2", "3");
                        wp = wp.add(64);
                    } else {
                        half!((vld1q_s8(wp), vld1q_s8(wp.add(16))), (vld1q_s8(wp.add(32)), vld1q_s8(wp.add(48))), "0", "1");
                        half!((vld1q_s8(wp.add(64)), vld1q_s8(wp.add(80))), (vld1q_s8(wp.add(96)), vld1q_s8(wp.add(112))), "2", "3");
                        wp = wp.add(128);
                    }
                    a_off += 16;
                }
                let (s0, s1) = (vld1q_f32(sw.add(c * 8)), vld1q_f32(sw.add(c * 8 + 4)));
                for r in 0..R {
                    let x = *sa.add(r * ng + c);
                    accf[r][0] = vfmaq_f32(accf[r][0], vcvtq_f32_s32(acc[r][0]), vmulq_n_f32(s0, x));
                    accf[r][1] = vfmaq_f32(accf[r][1], vcvtq_f32_s32(acc[r][1]), vmulq_n_f32(s1, x));
                }
            }
            let (b0, b1) = (vld1q_f32(bias), vld1q_f32(bias.add(4)));
            for r in 0..R {
                vst1q_f32(out.add(r * stride), vaddq_f32(accf[r][0], b0));
                vst1q_f32(out.add(r * stride + 4), vaddq_f32(accf[r][1], b1));
            }
        }
    }

    /// dotprod, 2 panels (16 outputs) at once for small row counts (R = 1 or 2): reuses each activation load across both panels.
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    #[target_feature(enable = "dotprod")]
    pub unsafe fn dot4_2p<const R: usize, const INT4: bool>(
        a: *const i8, sa: *const f32, w0: *const u8, w1: *const u8, sw0: *const f32, sw1: *const f32,
        k: usize, ng: usize, g: usize, bias: *const f32, out: *mut f32, stride: usize,
    ) {
        // SAFETY: caller guarantees R rows of k activations and ng scales, two full panels, 16 bias values, and R rows of 16 outputs.
        unsafe {
            let mut accf = [[vdupq_n_f32(0.0); 4]; R];
            let steps = g / 16;
            if steps == 0 {
                return;
            }
            let mask = vdupq_n_s8(0xf0u8 as i8);
            let mut wp0 = w0 as *const i8;
            let mut wp1 = w1 as *const i8;
            let mut a_off = 0usize;
            for c in 0..ng {
                let mut acc = [[vdupq_n_s32(0); 4]; R];
                for _ in 0..steps {
                    let av: [int8x16_t; R] = core::array::from_fn(|r| vld1q_s8(a.add(r * k + a_off)));
                    macro_rules! half2 {
                        ($p0:expr, $p1:expr, $q0:expr, $q1:expr, $l0:literal, $l1:literal) => {
                            for r in 0..R {
                                sdot_lane!(acc[r][0], $p0.0, av[r], $l0);
                                sdot_lane!(acc[r][1], $p0.1, av[r], $l0);
                                sdot_lane!(acc[r][2], $q0.0, av[r], $l0);
                                sdot_lane!(acc[r][3], $q0.1, av[r], $l0);
                            }
                            for r in 0..R {
                                sdot_lane!(acc[r][0], $p1.0, av[r], $l1);
                                sdot_lane!(acc[r][1], $p1.1, av[r], $l1);
                                sdot_lane!(acc[r][2], $q1.0, av[r], $l1);
                                sdot_lane!(acc[r][3], $q1.1, av[r], $l1);
                            }
                        };
                    }
                    if INT4 {
                        let a0 = vld1q_s8(wp0);
                        let a1 = vld1q_s8(wp0.add(16));
                        let b0 = vld1q_s8(wp1);
                        let b1 = vld1q_s8(wp1.add(16));
                        half2!(
                            (vshlq_n_s8::<4>(a0), vshlq_n_s8::<4>(a1)),
                            (vandq_s8(a0, mask), vandq_s8(a1, mask)),
                            (vshlq_n_s8::<4>(b0), vshlq_n_s8::<4>(b1)),
                            (vandq_s8(b0, mask), vandq_s8(b1, mask)),
                            "0", "1"
                        );
                        let a2 = vld1q_s8(wp0.add(32));
                        let a3 = vld1q_s8(wp0.add(48));
                        let b2 = vld1q_s8(wp1.add(32));
                        let b3 = vld1q_s8(wp1.add(48));
                        half2!(
                            (vshlq_n_s8::<4>(a2), vshlq_n_s8::<4>(a3)),
                            (vandq_s8(a2, mask), vandq_s8(a3, mask)),
                            (vshlq_n_s8::<4>(b2), vshlq_n_s8::<4>(b3)),
                            (vandq_s8(b2, mask), vandq_s8(b3, mask)),
                            "2", "3"
                        );
                        wp0 = wp0.add(64);
                        wp1 = wp1.add(64);
                    } else {
                        half2!(
                            (vld1q_s8(wp0), vld1q_s8(wp0.add(16))),
                            (vld1q_s8(wp0.add(32)), vld1q_s8(wp0.add(48))),
                            (vld1q_s8(wp1), vld1q_s8(wp1.add(16))),
                            (vld1q_s8(wp1.add(32)), vld1q_s8(wp1.add(48))),
                            "0", "1"
                        );
                        half2!(
                            (vld1q_s8(wp0.add(64)), vld1q_s8(wp0.add(80))),
                            (vld1q_s8(wp0.add(96)), vld1q_s8(wp0.add(112))),
                            (vld1q_s8(wp1.add(64)), vld1q_s8(wp1.add(80))),
                            (vld1q_s8(wp1.add(96)), vld1q_s8(wp1.add(112))),
                            "2", "3"
                        );
                        wp0 = wp0.add(128);
                        wp1 = wp1.add(128);
                    }
                    a_off += 16;
                }
                let (s0, s1) = (vld1q_f32(sw0.add(c * 8)), vld1q_f32(sw0.add(c * 8 + 4)));
                let (s2, s3) = (vld1q_f32(sw1.add(c * 8)), vld1q_f32(sw1.add(c * 8 + 4)));
                for r in 0..R {
                    let x = *sa.add(r * ng + c);
                    accf[r][0] = vfmaq_f32(accf[r][0], vcvtq_f32_s32(acc[r][0]), vmulq_n_f32(s0, x));
                    accf[r][1] = vfmaq_f32(accf[r][1], vcvtq_f32_s32(acc[r][1]), vmulq_n_f32(s1, x));
                    accf[r][2] = vfmaq_f32(accf[r][2], vcvtq_f32_s32(acc[r][2]), vmulq_n_f32(s2, x));
                    accf[r][3] = vfmaq_f32(accf[r][3], vcvtq_f32_s32(acc[r][3]), vmulq_n_f32(s3, x));
                }
            }
            let (b0, b1, b2, b3) = (vld1q_f32(bias), vld1q_f32(bias.add(4)), vld1q_f32(bias.add(8)), vld1q_f32(bias.add(12)));
            for r in 0..R {
                let row = out.add(r * stride);
                vst1q_f32(row, vaddq_f32(accf[r][0], b0));
                vst1q_f32(row.add(4), vaddq_f32(accf[r][1], b1));
                vst1q_f32(row.add(8), vaddq_f32(accf[r][2], b2));
                vst1q_f32(row.add(12), vaddq_f32(accf[r][3], b3));
            }
        }
    }

    /// Plain ARMv8.0 NEON: per lane of the 2 x 2 block, smull of 8-byte halves into int16 and smlal of the next k-step
    /// into the same int16 (|a| <= 127, |w| <= 128: two products fit), then sadalp into int32; the accumulators are
    /// reduced pairwise at the group end (MMLA_LANES). Two output pairs at a time.
    #[inline(never)]
    pub unsafe fn plain<const RP: usize, const INT4: bool>(a: *const i8, sa: *const f32, w: *const u8, sw: *const f32, k: usize, g: usize, t: &mut [[[f32; 4]; 4]; super::RPMAX]) {
        let ng = k / g;
        /// Two 8-k steps (a0, w0), (a1, w1) of one 2 x 2 block.
        #[inline(always)]
        unsafe fn mac2(acc: &mut [int32x4_t; 4], a0: int8x16_t, w0: int8x16_t, a1: int8x16_t, w1: int8x16_t) {
            // SAFETY: register-only NEON (mandatory on aarch64).
            unsafe {
                let (al, ah, wl, wh) = (vget_low_s8(a0), vget_high_s8(a0), vget_low_s8(w0), vget_high_s8(w0));
                let (bl, bh, vl, vh) = (vget_low_s8(a1), vget_high_s8(a1), vget_low_s8(w1), vget_high_s8(w1));
                acc[0] = vpadalq_s16(acc[0], vmlal_s8(vmull_s8(al, wl), bl, vl));
                acc[1] = vpadalq_s16(acc[1], vmlal_s8(vmull_s8(al, wh), bl, vh));
                acc[2] = vpadalq_s16(acc[2], vmlal_s8(vmull_s8(ah, wl), bh, vl));
                acc[3] = vpadalq_s16(acc[3], vmlal_s8(vmull_s8(ah, wh), bh, vh));
            }
        }
        // SAFETY: as `mmla`.
        unsafe {
            let mut accf = [[vdupq_n_f32(0.0); 4]; RP];
            for half in 0..2 {
                for c in 0..ng {
                    let mut acc = [[[vdupq_n_s32(0); 4]; 2]; RP];
                    let mut kk = c * g;
                    while kk < (c + 1) * g {
                        for r in 0..RP {
                            let ap = a.add(r * 2 * k + kk * 2);
                            let (a0, a1) = (vld1q_s8(ap), vld1q_s8(ap.add(16)));
                            for p in 0..2 {
                                if INT4 {
                                    let (lo, hi) = unpack(vld1q_s8(w.add(kk * 4 + 32 * half + 16 * p) as *const i8));
                                    mac2(&mut acc[r][p], a0, lo, a1, hi);
                                } else {
                                    let wp = w.add(kk * 8 + 32 * half + 16 * p) as *const i8;
                                    mac2(&mut acc[r][p], a0, vld1q_s8(wp), a1, vld1q_s8(wp.add(64)));
                                }
                            }
                        }
                        kk += 16;
                    }
                    for p in 0..2 {
                        let pp = 2 * half + p;
                        let s = wscale(sw.add(c * 8 + 2 * pp));
                        for r in 0..RP {
                            let q = &acc[r][p];
                            let sum = vpaddq_s32(vpaddq_s32(q[0], q[1]), vpaddq_s32(q[2], q[3]));
                            let sc = vmulq_f32(vld1q_f32(sa.add((r * ng + c) * 4)), s);
                            accf[r][pp] = vfmaq_f32(accf[r][pp], vcvtq_f32_s32(sum), sc);
                        }
                    }
                }
            }
            store(&accf, t);
        }
    }
}

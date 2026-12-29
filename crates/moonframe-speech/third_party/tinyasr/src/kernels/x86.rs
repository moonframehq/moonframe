#[cfg(target_arch = "x86_64")]
#[allow(unsafe_code, clippy::needless_range_loop)]
mod x86 {
    use super::NR;
    use core::arch::x86_64::*;

    /// `kernel` on AVX: R rows x 16 columns in 2R ymm accumulators; product, then sum (not fused): the same bits.
    #[inline(always)]
    unsafe fn kernel_avx<const R: usize>(a: *const f32, k: usize, panel: *const f32, init: &[f32; NR], out: &mut [[f32; NR]]) {
        // SAFETY: the caller's a holds R rows of k, panel k x 16, out R rows.
        unsafe {
            let start = [_mm256_loadu_ps(init.as_ptr()), _mm256_loadu_ps(init.as_ptr().add(8))];
            let mut acc = [start; R];
            for p in 0..k {
                let b = panel.add(p * NR);
                let (b0, b1) = (_mm256_loadu_ps(b), _mm256_loadu_ps(b.add(8)));
                for r in 0..R {
                    let x = _mm256_broadcast_ss(&*a.add(r * k + p));
                    acc[r][0] = _mm256_add_ps(acc[r][0], _mm256_mul_ps(x, b0));
                    acc[r][1] = _mm256_add_ps(acc[r][1], _mm256_mul_ps(x, b1));
                }
            }
            for r in 0..R {
                _mm256_storeu_ps(out[r].as_mut_ptr(), acc[r][0]);
                _mm256_storeu_ps(out[r].as_mut_ptr().add(8), acc[r][1]);
            }
        }
    }

    /// `kernel` on AVX-512: R rows x 16 columns, one zmm accumulator per row.
    #[inline(always)]
    unsafe fn kernel_avx512<const R: usize>(a: *const f32, k: usize, panel: *const f32, init: &[f32; NR], out: &mut [[f32; NR]]) {
        // SAFETY: as `kernel_avx`.
        unsafe {
            let mut acc = [_mm512_loadu_ps(init.as_ptr()); R];
            for p in 0..k {
                let b = _mm512_loadu_ps(panel.add(p * NR));
                for r in 0..R {
                    acc[r] = _mm512_add_ps(acc[r], _mm512_mul_ps(_mm512_set1_ps(*a.add(r * k + p)), b));
                }
            }
            for r in 0..R {
                _mm512_storeu_ps(out[r].as_mut_ptr(), acc[r]);
            }
        }
    }

    /// `super::rows` with MR rows per call (fewer for the last ones).
    macro_rules! rows {
        ($name:ident, $feat:literal, $kernel:ident, $mr:literal, $($r:literal)*) => {
            #[target_feature(enable = $feat)]
            pub unsafe fn $name(a: &[f32], k: usize, panel: &[f32], init: &[f32; NR], out: &mut [f32], stride: usize, cols: usize) {
                let m = a.len() / k;
                assert!(panel.len() >= k * NR && cols <= NR && (m == 0 || out.len() >= (m - 1) * stride + cols));
                let mut tile = [[0f32; NR]; $mr];
                let mut i = 0;
                while i < m {
                    let rows = (m - i).min($mr);
                    // SAFETY: rows i..i + rows of a, the whole panel (asserted).
                    unsafe {
                        match rows {
                            $($r => $kernel::<$r>(a.as_ptr().add(i * k), k, panel.as_ptr(), init, &mut tile),)*
                            _ => unreachable!(),
                        }
                    }
                    for r in 0..rows {
                        out[(i + r) * stride..(i + r) * stride + cols].copy_from_slice(&tile[r][..cols]);
                    }
                    i += rows;
                }
            }
        };
    }
    rows!(rows_avx, "avx", kernel_avx, 6, 1 2 3 4 5 6);
    rows!(rows_avx512, "avx512f,avx512bw,avx512dq,avx512vl,avx2,fma", kernel_avx512, 12, 1 2 3 4 5 6 7 8 9 10 11 12);

    /// One 64-byte block of an integer panel (8 outputs x 8 bytes, in pairs [output 2p | output 2p + 1]) transposed:
    /// vector j holds byte 2j of outputs 0..8 (low half), byte 2j + 1 (high half).
    #[inline(always)]
    unsafe fn transpose(wp: *const u8) -> [__m128i; 4] {
        // SAFETY: the caller's wp points to 64 bytes; SSSE3 is part of every level that calls this.
        unsafe {
            let wp = wp as *const __m128i;
            // 16-bit lanes (output 2p, 2p + 1) of byte i
            let il = _mm_setr_epi8(0, 8, 1, 9, 2, 10, 3, 11, 4, 12, 5, 13, 6, 14, 7, 15);
            let q: [__m128i; 4] = core::array::from_fn(|p| _mm_shuffle_epi8(_mm_loadu_si128(wp.add(p)), il));
            // 32-bit lanes: outputs 0..4 (resp. 4..8) of bytes 0..4 and 4..8
            let (l01, h01) = (_mm_unpacklo_epi16(q[0], q[1]), _mm_unpackhi_epi16(q[0], q[1]));
            let (l23, h23) = (_mm_unpacklo_epi16(q[2], q[3]), _mm_unpackhi_epi16(q[2], q[3]));
            [_mm_unpacklo_epi32(l01, l23), _mm_unpackhi_epi32(l01, l23), _mm_unpacklo_epi32(h01, h23), _mm_unpackhi_epi32(h01, h23)]
        }
    }

    /// `Quant` times R rows with the weights widened in registers (no f32 panel), AVX2: 8 outputs (one integer panel,
    /// ymm). Per output the sum of the panel path (init, then + x * w in k order, product then sum): the same bits.
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    unsafe fn quant8_avx2<const R: usize, const INT4: bool>(a: *const f32, k: usize, w: *const u8, s: *const f32, g: usize, init: *const f32, out: *mut f32, stride: usize) {
        let ks = if INT4 { 16 } else { 8 };
        // SAFETY: the caller's a holds R rows of k, w one panel, s its scales, out R rows of 8 at `stride`.
        unsafe {
            let mask = _mm_set1_epi8(0xf0u8 as i8);
            let mut acc = [_mm256_loadu_ps(init); R];
            for b in 0..k / ks {
                let k0 = b * ks;
                let sc = _mm256_loadu_ps(s.add(k0 / g * 8));
                let t = transpose(w.add(b * 64));
                let byte = |i: usize| if i % 2 == 0 { t[i / 2] } else { _mm_unpackhi_epi64(t[i / 2], t[i / 2]) };
                let wv = |v: __m128i| _mm256_mul_ps(_mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(v)), sc);
                for h in 0..if INT4 { 2 } else { 1 } {
                    for i in 0..8 {
                        let v = byte(i);
                        let wf = wv(if !INT4 { v } else if h == 0 { _mm_and_si128(_mm_slli_epi16::<4>(v), mask) } else { _mm_and_si128(v, mask) });
                        let kk = k0 + 8 * h + i;
                        for r in 0..R {
                            acc[r] = _mm256_add_ps(acc[r], _mm256_mul_ps(_mm256_broadcast_ss(&*a.add(r * k + kk)), wf));
                        }
                    }
                }
            }
            for r in 0..R {
                _mm256_storeu_ps(out.add(r * stride), acc[r]);
            }
        }
    }

    /// As `quant8_avx2` on AVX-512: 16 outputs (two integer panels w0, w1 with scales s0, s1; zmm).
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    unsafe fn quant16_avx512<const R: usize, const INT4: bool>(a: *const f32, k: usize, w0: *const u8, w1: *const u8, s0: *const f32, s1: *const f32, g: usize, init: *const f32, out: *mut f32, stride: usize) {
        let ks = if INT4 { 16 } else { 8 };
        // SAFETY: as `quant8_avx2`, for two panels and 16 outputs.
        unsafe {
            let mask = _mm_set1_epi8(0xf0u8 as i8);
            let mut acc = [_mm512_loadu_ps(init); R];
            for b in 0..k / ks {
                let k0 = b * ks;
                let sc = _mm512_insertf32x8::<1>(_mm512_castps256_ps512(_mm256_loadu_ps(s0.add(k0 / g * 8))), _mm256_loadu_ps(s1.add(k0 / g * 8)));
                let (t0, t1) = (transpose(w0.add(b * 64)), transpose(w1.add(b * 64)));
                // byte i of outputs 0..8 (low half), 8..16 (high half)
                let byte = |i: usize| if i % 2 == 0 { _mm_unpacklo_epi64(t0[i / 2], t1[i / 2]) } else { _mm_unpackhi_epi64(t0[i / 2], t1[i / 2]) };
                let wv = |v: __m128i| _mm512_mul_ps(_mm512_cvtepi32_ps(_mm512_cvtepi8_epi32(v)), sc);
                for h in 0..if INT4 { 2 } else { 1 } {
                    for i in 0..8 {
                        let v = byte(i);
                        let wf = wv(if !INT4 { v } else if h == 0 { _mm_and_si128(_mm_slli_epi16::<4>(v), mask) } else { _mm_and_si128(v, mask) });
                        let kk = k0 + 8 * h + i;
                        for r in 0..R {
                            acc[r] = _mm512_add_ps(acc[r], _mm512_mul_ps(_mm512_set1_ps(*a.add(r * k + kk)), wf));
                        }
                    }
                }
            }
            for r in 0..R {
                _mm512_storeu_ps(out.add(r * stride), acc[r]);
            }
        }
    }

    /// `Quant` panels jp0..jp1 (of 8 outputs) times m rows into o (row r at r * stride, panel jp at (jp - jp0) * 8;
    /// whole panels: o is wide enough), bias in `init` (8 per panel), weights widened in registers.
    #[target_feature(enable = "avx2,fma")]
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn quant_avx2(q: &super::Quant, a: &[f32], m: usize, init: &[f32], jp0: usize, jp1: usize, o: &mut [f32], stride: usize) {
        let (k, g, ng, pb) = (q.k, q.group, q.k / q.group, q.panel_bytes());
        assert!(a.len() >= m * k && init.len() >= jp1 * 8 && q.w.len() >= jp1 * pb && q.s.len() >= jp1 * ng * 8 && (m == 0 || o.len() >= (m - 1) * stride + (jp1 - jp0) * 8));
        for jp in jp0..jp1 {
            let mut i = 0;
            while i < m {
                let rows = (m - i).min(8);
                // SAFETY: rows i..i + rows, panel jp, its 8 outputs of o (asserted).
                unsafe {
                    let (ap, w, s, ip, op) = (a.as_ptr().add(i * k), q.w.as_ptr().add(jp * pb), q.s.as_ptr().add(jp * ng * 8), init.as_ptr().add(jp * 8), o.as_mut_ptr().add(i * stride + (jp - jp0) * 8));
                    macro_rules! go {
                        ($($r:literal)*) => {
                            match (rows, q.int4) {
                                $(($r, true) => quant8_avx2::<$r, true>(ap, k, w, s, g, ip, op, stride),
                                ($r, false) => quant8_avx2::<$r, false>(ap, k, w, s, g, ip, op, stride),)*
                                _ => unreachable!(),
                            }
                        };
                    }
                    go!(1 2 3 4 5 6 7 8);
                }
                i += rows;
            }
        }
    }

    /// `quant_avx2` on AVX-512, two panels at a time (jp0 even; a last odd panel pairs with zero scales, so its
    /// missing outputs are zeros: o must be wide enough for whole pairs).
    #[target_feature(enable = "avx512f,avx512bw,avx512dq,avx512vl,avx2,fma")]
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn quant_avx512(q: &super::Quant, a: &[f32], m: usize, init: &[f32], jp0: usize, jp1: usize, o: &mut [f32], stride: usize) {
        let (k, g, ng, pb) = (q.k, q.group, q.k / q.group, q.panel_bytes());
        let np = q.n.div_ceil(8);
        let pairs = (jp1 - jp0).div_ceil(2);
        assert!(jp0 % 2 == 0 && jp1 <= np && a.len() >= m * k && init.len() >= jp0 * 8 + pairs * 16 && q.w.len() >= jp1 * pb && q.s.len() >= jp1 * ng * 8);
        assert!(m == 0 || o.len() >= (m - 1) * stride + pairs * 16);
        let zero = vec![0f32; ng * 8];
        for pp in 0..pairs {
            let (j0, j1) = (jp0 + 2 * pp, jp0 + 2 * pp + 1);
            let mut i = 0;
            while i < m {
                let rows = (m - i).min(8);
                // SAFETY: rows i..i + rows, panels j0 and j1 (or j0 again, with zero scales), their 16 outputs of o.
                unsafe {
                    let ap = a.as_ptr().add(i * k);
                    let (w0, s0) = (q.w.as_ptr().add(j0 * pb), q.s.as_ptr().add(j0 * ng * 8));
                    let (w1, s1) = if j1 < jp1 { (q.w.as_ptr().add(j1 * pb), q.s.as_ptr().add(j1 * ng * 8)) } else { (w0, zero.as_ptr()) };
                    let (ip, op) = (init.as_ptr().add(j0 * 8), o.as_mut_ptr().add(i * stride + 2 * pp * 8));
                    macro_rules! go {
                        ($($r:literal)*) => {
                            match (rows, q.int4) {
                                $(($r, true) => quant16_avx512::<$r, true>(ap, k, w0, w1, s0, s1, g, ip, op, stride),
                                ($r, false) => quant16_avx512::<$r, false>(ap, k, w0, w1, s0, s1, g, ip, op, stride),)*
                                _ => unreachable!(),
                            }
                        };
                    }
                    go!(1 2 3 4 5 6 7 8);
                }
                i += rows;
            }
        }
    }

    // ------------------------------------------------------------------ integer weights x int8 activations
    //
    // A 64-byte block of an integer panel is 8 outputs x 8 bytes (output o at byte 8o): its 32-bit lanes 2o, 2o + 1
    // hold k-steps 0..4, 4..8 of output o, so a row's 8 activation bytes broadcast to every 64-bit lane line up with
    // them. Weights become the unsigned operand: int4 nibble + 8 (0..=15), int8 code + 128; offset x (sum of the
    // row's codes in the group) comes off at the group end. Integer sums are exact in any order: the same int32 as
    // `tile_scalar`, then the same float steps (int4: x 16, times sa * sw, added group by group).

    /// R rows x one panel (8 outputs) on AVX-512 VNNI: per row one zmm of lane pairs.
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    unsafe fn int512<const R: usize, const INT4: bool, const _V: bool>(act: &super::ActX, r0: usize, w: *const u8, sw: *const f32, g: usize, o: *mut f32, stride: usize, init: *const f32, c: usize) {
        let (k, ng) = (act.k, act.ng);
        let ks = if INT4 { 16 } else { 8 };
        // SAFETY: rows r0..r0 + R of act (the caller checks), one panel of w and its ng x 8 scales.
        unsafe {
            let aq = act.q.as_ptr().add(r0 * k);
            let (m0f, m88, m80) = (_mm512_set1_epi8(0x0f), _mm512_set1_epi8(0x88u8 as i8), _mm512_set1_epi8(0x80u8 as i8));
            let mut f = [_mm256_setzero_ps(); R];
            for c in 0..ng {
                let mut acc = [_mm512_setzero_si512(); R];
                for b in c * g / ks..(c + 1) * g / ks {
                    let v = _mm512_loadu_si512(w.add(b * 64) as *const _);
                    let k0 = b * ks;
                    let a8 = |r: usize, kk: usize| _mm512_set1_epi64((aq.add(r * k + kk) as *const i64).read_unaligned());
                    if INT4 {
                        let lo = _mm512_and_si512(_mm512_xor_si512(v, m88), m0f);
                        let hi = _mm512_and_si512(_mm512_srli_epi16::<4>(_mm512_xor_si512(v, m88)), m0f);
                        for r in 0..R {
                            acc[r] = _mm512_dpbusd_epi32(acc[r], lo, a8(r, k0));
                            acc[r] = _mm512_dpbusd_epi32(acc[r], hi, a8(r, k0 + 8));
                        }
                    } else {
                        let u = _mm512_xor_si512(v, m80);
                        for r in 0..R {
                            acc[r] = _mm512_dpbusd_epi32(acc[r], u, a8(r, k0));
                        }
                    }
                }
                let sw8 = _mm256_loadu_ps(sw.add(c * 8));
                for r in 0..R {
                    // lane pairs added: output o in the low half of 64-bit lane o
                    let d = _mm512_cvtepi64_epi32(_mm512_add_epi32(acc[r], _mm512_srli_epi64::<32>(acc[r])));
                    let i = (r0 + r) * ng + c;
                    f[r] = step::<INT4>(f[r], d, *act.sum.as_ptr().add(i), *act.s.as_ptr().add(i), sw8);
                }
            }
            // + bias, the first c columns of rows r0.. (o at row r0)
            let mask = ((1u32 << c) - 1) as __mmask8;
            let b = _mm256_maskz_loadu_ps(mask, init);
            for r in 0..R {
                _mm256_mask_storeu_ps(o.add(r * stride), mask, _mm256_add_ps(f[r], b));
            }
        }
    }

    /// `ActX::new` on AVX-512 (g a multiple of 16): per group absmax (NaN skipped, as `max`), codes rounded half away
    /// from zero and truncated (`vcvttps2dq`: the same integers as `quant8`, |v| <= 127.5), their sum.
    #[target_feature(enable = "avx512f,avx512bw,avx512dq,avx512vl,avx2,fma")]
    pub unsafe fn act_avx512(a: &[f32], m: usize, k: usize, g: usize, q: &mut [i8], s: &mut [f32], sum: &mut [i32]) {
        let ng = k / g;
        assert!(g % 16 == 0 && a.len() >= m * k && q.len() >= m * k && s.len() >= m * ng && sum.len() >= m * ng);
        // SAFETY: every access is inside the m x k (q, a) and m x ng (s, sum) asserted above.
        unsafe {
            let (ap, qp) = (a.as_ptr(), q.as_mut_ptr());
            let (half, sign) = (_mm512_set1_ps(0.5), _mm512_set1_ps(-0.0));
            for i in 0..m * ng {
                let x = ap.add(i * g);
                let mut mx = _mm512_setzero_ps();
                for j in (0..g).step_by(16) {
                    // max(v, mx) is mx when v is NaN
                    mx = _mm512_max_ps(_mm512_andnot_ps(sign, _mm512_loadu_ps(x.add(j))), mx);
                }
                let max = _mm512_reduce_max_ps(mx);
                let inv = if max > 0.0 { 127.0 / max } else { 0.0 };
                let vi = _mm512_set1_ps(inv);
                let mut sm = _mm512_setzero_si512();
                for j in (0..g).step_by(16) {
                    let r = _mm512_mul_ps(_mm512_loadu_ps(x.add(j)), vi);
                    let y = _mm512_add_ps(r, _mm512_or_ps(half, _mm512_and_ps(r, sign)));
                    let t = _mm512_cvttps_epi32(y);
                    sm = _mm512_add_epi32(sm, t);
                    _mm_storeu_si128(qp.add(i * g + j) as *mut _, _mm512_cvtepi32_epi8(t));
                }
                *s.get_unchecked_mut(i) = max / 127.0;
                *sum.get_unchecked_mut(i) = _mm512_reduce_add_epi32(sm);
            }
        }
    }

    /// `act_avx512` on AVX (integer steps on xmm halves).
    #[target_feature(enable = "avx")]
    pub unsafe fn act_avx(a: &[f32], m: usize, k: usize, g: usize, q: &mut [i8], s: &mut [f32], sum: &mut [i32]) {
        let ng = k / g;
        assert!(g % 16 == 0 && a.len() >= m * k && q.len() >= m * k && s.len() >= m * ng && sum.len() >= m * ng);
        // SAFETY: as `act_avx512`.
        unsafe {
            let (ap, qp) = (a.as_ptr(), q.as_mut_ptr());
            let (half, sign) = (_mm256_set1_ps(0.5), _mm256_set1_ps(-0.0));
            for i in 0..m * ng {
                let x = ap.add(i * g);
                let mut mx = [_mm256_setzero_ps(); 2];
                for j in (0..g).step_by(16) {
                    for h in 0..2 {
                        mx[h] = _mm256_max_ps(_mm256_andnot_ps(sign, _mm256_loadu_ps(x.add(j + 8 * h))), mx[h]);
                    }
                }
                // every lane is a non-NaN value >= 0: the maximum in any order
                let m8 = _mm256_max_ps(mx[0], mx[1]);
                let m4 = _mm_max_ps(_mm256_castps256_ps128(m8), _mm256_extractf128_ps::<1>(m8));
                let m2 = _mm_max_ps(m4, _mm_movehl_ps(m4, m4));
                let max = _mm_cvtss_f32(_mm_max_ss(m2, _mm_shuffle_ps::<1>(m2, m2)));
                let inv = if max > 0.0 { 127.0 / max } else { 0.0 };
                let vi = _mm256_set1_ps(inv);
                let mut s4 = _mm_setzero_si128();
                for j in (0..g).step_by(16) {
                    // codes 0..4, 4..8, 8..12, 12..16
                    let mut t = [_mm_setzero_si128(); 4];
                    for h in 0..2 {
                        let r = _mm256_mul_ps(_mm256_loadu_ps(x.add(j + 8 * h)), vi);
                        let c = _mm256_cvttps_epi32(_mm256_add_ps(r, _mm256_or_ps(half, _mm256_and_ps(r, sign))));
                        (t[2 * h], t[2 * h + 1]) = (_mm256_castsi256_si128(c), _mm256_extractf128_si256::<1>(c));
                    }
                    s4 = _mm_add_epi32(s4, _mm_add_epi32(_mm_add_epi32(t[0], t[1]), _mm_add_epi32(t[2], t[3])));
                    // int32 -> int16 -> int8; |t| <= 127
                    let p8 = _mm_packs_epi16(_mm_packs_epi32(t[0], t[1]), _mm_packs_epi32(t[2], t[3]));
                    _mm_storeu_si128(qp.add(i * g + j) as *mut _, p8);
                }
                *s.get_unchecked_mut(i) = max / 127.0;
                let s2 = _mm_add_epi32(s4, _mm_unpackhi_epi64(s4, s4));
                *sum.get_unchecked_mut(i) = _mm_cvtsi128_si32(_mm_add_epi32(s2, _mm_shuffle_epi32::<1>(s2)));
            }
        }
    }

    /// `kernel_q8` (non-aarch64) for R rows x P consecutive panels (q: P x k x NR codes, sc, init: P x NR) on
    /// AVX-512, the PR sums independent; per output the same operations in the same order: the same bits.
    #[target_feature(enable = "avx512f,avx512bw,avx512dq,avx512vl,avx2,fma")]
    pub unsafe fn q8p_avx512<const R: usize, const P: usize>(a: *const f32, k: usize, q: *const i8, sc: *const f32, init: *const f32, o: *mut f32, stride: usize) {
        // SAFETY: the caller's bounds (see the call).
        unsafe {
            let mut acc = [[_mm512_setzero_ps(); P]; R];
            for p in 0..k {
                let b: [__m512; P] = core::array::from_fn(|j| _mm512_cvtepi32_ps(_mm512_cvtepi8_epi32(_mm_loadu_si128(q.add((j * k + p) * NR) as *const _))));
                for r in 0..R {
                    let x = _mm512_set1_ps(*a.add(r * k + p));
                    for j in 0..P {
                        acc[r][j] = _mm512_add_ps(acc[r][j], _mm512_mul_ps(x, b[j]));
                    }
                }
            }
            for r in 0..R {
                for j in 0..P {
                    let v = _mm512_add_ps(_mm512_loadu_ps(init.add(j * NR)), _mm512_mul_ps(acc[r][j], _mm512_loadu_ps(sc.add(j * NR))));
                    _mm512_storeu_ps(o.add(r * stride + j * NR), v);
                }
            }
        }
    }

    /// `q8p256` on AVX2.
    #[target_feature(enable = "avx2,fma")]
    pub unsafe fn q8p_avx2<const R: usize>(a: *const f32, k: usize, q: *const i8, sc: *const f32, init: *const f32, o: *mut f32, stride: usize) {
        // SAFETY: the caller's bounds; AVX2 enabled here.
        unsafe { q8p256::<R, true>(a, k, q, sc, init, o, stride) }
    }

    /// `q8p256` on AVX without AVX2.
    #[target_feature(enable = "avx")]
    pub unsafe fn q8p_avx<const R: usize>(a: *const f32, k: usize, q: *const i8, sc: *const f32, init: *const f32, o: *mut f32, stride: usize) {
        // SAFETY: the caller's bounds.
        unsafe { q8p256::<R, false>(a, k, q, sc, init, o, stride) }
    }

    /// `q8p_avx512` (P = 4) on ymm: every NR = 16 columns as two halves of 8, the codes widened by AVX2 or in two
    /// SSE4.1 halves.
    #[inline(always)]
    unsafe fn q8p256<const R: usize, const AVX2: bool>(a: *const f32, k: usize, q: *const i8, sc: *const f32, init: *const f32, o: *mut f32, stride: usize) {
        // SAFETY: the caller's bounds (see the call); AVX2 intrinsics only when the caller enables AVX2.
        unsafe {
            let widen = |p: *const i8| {
                let v = _mm_loadl_epi64(p as *const _);
                let i = if AVX2 { _mm256_cvtepi8_epi32(v) } else { _mm256_set_m128i(_mm_cvtepi8_epi32(_mm_srli_si128::<4>(v)), _mm_cvtepi8_epi32(v)) };
                _mm256_cvtepi32_ps(i)
            };
            let mut acc = [[_mm256_setzero_ps(); 8]; R];
            for p in 0..k {
                let b: [__m256; 8] = core::array::from_fn(|h| widen(q.add(((h / 2) * k + p) * NR + 8 * (h % 2))));
                for r in 0..R {
                    let x = _mm256_set1_ps(*a.add(r * k + p));
                    for h in 0..8 {
                        acc[r][h] = _mm256_add_ps(acc[r][h], _mm256_mul_ps(x, b[h]));
                    }
                }
            }
            for r in 0..R {
                for h in 0..8 {
                    let v = _mm256_add_ps(_mm256_loadu_ps(init.add(8 * h)), _mm256_mul_ps(acc[r][h], _mm256_loadu_ps(sc.add(8 * h))));
                    _mm256_storeu_ps(o.add(r * stride + 8 * h), v);
                }
            }
        }
    }

    /// `int512` for two panels (w, w + pb) at once: 16 outputs per zmm, the activation broadcasts and the group ends
    /// shared. The same integer sums and float steps per output: the same bits.
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    unsafe fn int512x2<const R: usize, const INT4: bool, const _V: bool>(act: &super::ActX, r0: usize, w: *const u8, pb: usize, sw: *const f32, swb: *const f32, g: usize, o: *mut f32, stride: usize, init: *const f32, c: usize) {
        let (k, ng) = (act.k, act.ng);
        let ks = if INT4 { 16 } else { 8 };
        // SAFETY: rows r0..r0 + R of act (the caller checks), two panels of w and their ng x 8 scales each.
        unsafe {
            let aq = act.q.as_ptr().add(r0 * k);
            let (m0f, m88, m80) = (_mm512_set1_epi8(0x0f), _mm512_set1_epi8(0x88u8 as i8), _mm512_set1_epi8(0x80u8 as i8));
            // the low and high 32-bit lane of every 64-bit lane, panel a then panel b
            let ev = _mm512_setr_epi32(0, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28, 30);
            let od = _mm512_setr_epi32(1, 3, 5, 7, 9, 11, 13, 15, 17, 19, 21, 23, 25, 27, 29, 31);
            let mut f = [_mm512_setzero_ps(); R];
            for c in 0..ng {
                let mut acc = [[_mm512_setzero_si512(); 2]; R];
                // one or two rows: the blocks alternate between two sets of sums, so the vpdpbusd are not one chain
                // (integer sums: exact in any order)
                let mut acc2 = [[_mm512_setzero_si512(); 2]; R];
                macro_rules! blk {
                    ($b:expr, $acc:ident) => {{
                        let (b, acc) = ($b, &mut $acc);
                        let k0 = b * ks;
                        let a8 = |r: usize, kk: usize| _mm512_set1_epi64((aq.add(r * k + kk) as *const i64).read_unaligned());
                        let v = [_mm512_loadu_si512(w.add(b * 64) as *const _), _mm512_loadu_si512(w.add(pb + b * 64) as *const _)];
                        if INT4 {
                            let v = v.map(|v| _mm512_xor_si512(v, m88));
                            let lo = v.map(|v| _mm512_and_si512(v, m0f));
                            let hi = v.map(|v| _mm512_and_si512(_mm512_srli_epi16::<4>(v), m0f));
                            for r in 0..R {
                                let (x, y) = (a8(r, k0), a8(r, k0 + 8));
                                for p in 0..2 {
                                    acc[r][p] = _mm512_dpbusd_epi32(acc[r][p], lo[p], x);
                                    acc[r][p] = _mm512_dpbusd_epi32(acc[r][p], hi[p], y);
                                }
                            }
                        } else {
                            let u = v.map(|v| _mm512_xor_si512(v, m80));
                            for r in 0..R {
                                let x = a8(r, k0);
                                for p in 0..2 {
                                    acc[r][p] = _mm512_dpbusd_epi32(acc[r][p], u[p], x);
                                }
                            }
                        }
                    }};
                }
                let (b0, b1) = (c * g / ks, (c + 1) * g / ks);
                if R <= 2 {
                    let mut b = b0;
                    while b + 2 <= b1 {
                        blk!(b, acc);
                        blk!(b + 1, acc2);
                        b += 2;
                    }
                    if b < b1 {
                        blk!(b, acc);
                    }
                    for r in 0..R {
                        for p in 0..2 {
                            acc[r][p] = _mm512_add_epi32(acc[r][p], acc2[r][p]);
                        }
                    }
                } else {
                    for b in b0..b1 {
                        blk!(b, acc);
                    }
                }
                let sw16 = _mm512_insertf32x8::<1>(_mm512_castps256_ps512(_mm256_loadu_ps(sw.add(c * 8))), _mm256_loadu_ps(swb.add(c * 8)));
                for r in 0..R {
                    let (x, y) = (acc[r][0], acc[r][1]);
                    let d = _mm512_add_epi32(_mm512_permutex2var_epi32(x, ev, y), _mm512_permutex2var_epi32(x, od, y));
                    let i = (r0 + r) * ng + c;
                    let (sum, sa) = (*act.sum.as_ptr().add(i), *act.s.as_ptr().add(i));
                    let d = _mm512_sub_epi32(d, _mm512_set1_epi32(if INT4 { 8 } else { 128 } * sum));
                    let d = if INT4 { _mm512_slli_epi32::<4>(d) } else { d };
                    f[r] = _mm512_add_ps(f[r], _mm512_mul_ps(_mm512_cvtepi32_ps(d), _mm512_mul_ps(_mm512_set1_ps(sa), sw16)));
                }
            }
            let mask = ((1u32 << c) - 1) as __mmask16;
            let b = _mm512_maskz_loadu_ps(mask, init);
            for r in 0..R {
                _mm512_mask_storeu_ps(o.add(r * stride), mask, _mm512_add_ps(f[r], b));
            }
        }
    }

    /// Group end: f + (d - offset x sum) (x 16 for int4) as f32 x (sa x sw).
    #[inline(always)]
    unsafe fn step<const INT4: bool>(f: __m256, d: __m256i, sum: i32, sa: f32, sw8: __m256) -> __m256 {
        // SAFETY: register-only AVX2.
        unsafe {
            let d = _mm256_sub_epi32(d, _mm256_set1_epi32(if INT4 { 8 } else { 128 } * sum));
            let d = if INT4 { _mm256_slli_epi32::<4>(d) } else { d };
            _mm256_add_ps(f, _mm256_mul_ps(_mm256_cvtepi32_ps(d), _mm256_mul_ps(_mm256_set1_ps(sa), sw8)))
        }
    }

    /// acc + the 4-byte dot products of unsigned w and signed a per 32-bit lane: AVX-VNNI `vpdpbusd`, or AVX2
    /// `vpmaddubsw` + `vpmaddwd` (exact while w x a pairs fit int16: w <= 15, |a| <= 127 for int4).
    #[inline(always)]
    unsafe fn dp<const VNNI: bool>(acc: __m256i, w: __m256i, a: __m256i) -> __m256i {
        // SAFETY: register-only; the caller enables avxvnni when VNNI.
        unsafe {
            if VNNI {
                _mm256_dpbusd_avx_epi32(acc, w, a)
            } else {
                _mm256_add_epi32(acc, _mm256_madd_epi16(_mm256_maddubs_epi16(w, a), _mm256_set1_epi16(1)))
            }
        }
    }

    /// int8 weights on plain AVX2: w + 128 x a overflows `vpmaddubsw`'s int16, so |w| x (a with w's sign) instead
    /// (pairs <= 2 x 128 x 127 < 2^15: exact); `wa` = |w|.
    #[inline(always)]
    unsafe fn dp8(acc: __m256i, wa: __m256i, w: __m256i, a: __m256i) -> __m256i {
        // SAFETY: register-only AVX2.
        unsafe { _mm256_add_epi32(acc, _mm256_madd_epi16(_mm256_maddubs_epi16(wa, _mm256_sign_epi8(a, w)), _mm256_set1_epi16(1))) }
    }

    /// R rows x one panel on AVX2 / AVX-VNNI: per row two ymm (outputs 0..4, 4..8) of lane pairs.
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    unsafe fn int256<const R: usize, const INT4: bool, const VNNI: bool>(act: &super::ActX, r0: usize, w: *const u8, sw: *const f32, g: usize, o: *mut f32, stride: usize, init: *const f32, c: usize) {
        let (k, ng) = (act.k, act.ng);
        let ks = if INT4 { 16 } else { 8 };
        // SAFETY: as `int512`.
        unsafe {
            let aq = act.q.as_ptr().add(r0 * k);
            let (m0f, m88, m80) = (_mm256_set1_epi8(0x0f), _mm256_set1_epi8(0x88u8 as i8), _mm256_set1_epi8(0x80u8 as i8));
            let mut f = [_mm256_setzero_ps(); R];
            let ones = _mm256_set1_epi16(1);
            let nb = g / ks;
            for c in 0..ng {
                let mut acc = [[_mm256_setzero_si256(); 2]; R];
                if INT4 && !VNNI && nb <= 4 {
                    // the whole group in int16 sums: no int32 accumulator alive across blocks (16 ymm registers)
                    let mut s16 = [[_mm256_setzero_si256(); 2]; R];
                    for b in c * nb..(c + 1) * nb {
                        let k0 = b * ks;
                        for h in 0..2 {
                            let v = _mm256_loadu_si256(w.add(b * 64 + 32 * h) as *const _);
                            let lo = _mm256_and_si256(_mm256_xor_si256(v, m88), m0f);
                            let hi = _mm256_and_si256(_mm256_srli_epi16::<4>(_mm256_xor_si256(v, m88)), m0f);
                            for r in 0..R {
                                let x = _mm256_set1_epi64x((aq.add(r * k + k0) as *const i64).read_unaligned());
                                let y = _mm256_set1_epi64x((aq.add(r * k + k0 + 8) as *const i64).read_unaligned());
                                s16[r][h] = _mm256_add_epi16(s16[r][h], _mm256_add_epi16(_mm256_maddubs_epi16(lo, x), _mm256_maddubs_epi16(hi, y)));
                            }
                        }
                    }
                    for r in 0..R {
                        for h in 0..2 {
                            acc[r][h] = _mm256_madd_epi16(s16[r][h], ones);
                        }
                    }
                }
                let mut b = if INT4 && !VNNI && nb <= 4 { (c + 1) * nb } else { c * nb };
                while b < (c + 1) * nb {
                    // plain AVX2, int4: `vpmaddubsw` sums kept in int16 over up to 4 blocks (8 x 2 x 15 x 127 < 2^15)
                    let be = if INT4 && !VNNI { (b + 4).min((c + 1) * nb) } else { (c + 1) * nb };
                    let mut s16 = [[_mm256_setzero_si256(); 2]; R];
                    for b in b..be {
                        let k0 = b * ks;
                        let a8 = |r: usize, kk: usize| _mm256_set1_epi64x((aq.add(r * k + kk) as *const i64).read_unaligned());
                        for h in 0..2 {
                            let v = _mm256_loadu_si256(w.add(b * 64 + 32 * h) as *const _);
                            if INT4 {
                                let lo = _mm256_and_si256(_mm256_xor_si256(v, m88), m0f);
                                let hi = _mm256_and_si256(_mm256_srli_epi16::<4>(_mm256_xor_si256(v, m88)), m0f);
                                for r in 0..R {
                                    if VNNI {
                                        acc[r][h] = dp::<true>(acc[r][h], lo, a8(r, k0));
                                        acc[r][h] = dp::<true>(acc[r][h], hi, a8(r, k0 + 8));
                                    } else {
                                        let p = _mm256_add_epi16(_mm256_maddubs_epi16(lo, a8(r, k0)), _mm256_maddubs_epi16(hi, a8(r, k0 + 8)));
                                        s16[r][h] = _mm256_add_epi16(s16[r][h], p);
                                    }
                                }
                            } else if VNNI {
                                let u = _mm256_xor_si256(v, m80);
                                for r in 0..R {
                                    acc[r][h] = dp::<true>(acc[r][h], u, a8(r, k0));
                                }
                            } else {
                                let va = _mm256_abs_epi8(v);
                                for r in 0..R {
                                    acc[r][h] = dp8(acc[r][h], va, v, a8(r, k0));
                                }
                            }
                        }
                    }
                    if INT4 && !VNNI {
                        for r in 0..R {
                            for h in 0..2 {
                                acc[r][h] = _mm256_add_epi32(acc[r][h], _mm256_madd_epi16(s16[r][h], ones));
                            }
                        }
                    }
                    b = be;
                }
                let sw8 = _mm256_loadu_ps(sw.add(c * 8));
                for r in 0..R {
                    // lane pairs added: [o0 o1 o4 o5 | o2 o3 o6 o7], then the 64-bit lanes in order
                    let d = _mm256_permute4x64_epi64::<0b11_01_10_00>(_mm256_hadd_epi32(acc[r][0], acc[r][1]));
                    let i = (r0 + r) * ng + c;
                    // plain AVX2 int8 (`dp8`) works on the codes themselves: no offset
                    let sum = if !INT4 && !VNNI { 0 } else { *act.sum.as_ptr().add(i) };
                    f[r] = step::<INT4>(f[r], d, sum, *act.s.as_ptr().add(i), sw8);
                }
            }
            // + bias, the first c columns of rows r0.. (o at row r0)
            if c == 8 {
                let b = _mm256_loadu_ps(init);
                for r in 0..R {
                    _mm256_storeu_ps(o.add(r * stride), _mm256_add_ps(f[r], b));
                }
            } else {
                let mut t = [0f32; 8];
                for r in 0..R {
                    _mm256_storeu_ps(t.as_mut_ptr(), f[r]);
                    for j in 0..c {
                        *o.add(r * stride + j) = t[j] + *init.add(j);
                    }
                }
            }
        }
    }

    /// The int32 lane pairs of one output pair (the 16-byte quarter of each block at `wq`) over blocks b0..b1, for R
    /// rows of codes at `aq` (k apart): `int256`'s integer steps on xmm.
    #[inline(always)]
    unsafe fn pair128<const R: usize, const INT4: bool>(aq: *const i8, k: usize, wq: *const u8, b0: usize, b1: usize) -> [__m128i; R] {
        let ks = if INT4 { 16 } else { 8 };
        // SAFETY: the caller's aq holds R rows of k codes and wq the blocks b0..b1 (64 bytes apart).
        unsafe {
            let (m0f, m88, ones) = (_mm_set1_epi8(0x0f), _mm_set1_epi8(0x88u8 as i8), _mm_set1_epi16(1));
            // a row's 8 codes at kk in both 64-bit lanes
            let a8 = |r: usize, kk: usize| _mm_set1_epi64x((aq.add(r * k + kk) as *const i64).read_unaligned());
            let mut acc = [_mm_setzero_si128(); R];
            let mut b = b0;
            while b < b1 {
                if INT4 {
                    // `vpmaddubsw` sums kept in int16 over up to 4 blocks, as `int256`
                    let be = (b + 4).min(b1);
                    let mut s16 = [_mm_setzero_si128(); R];
                    for b in b..be {
                        let v = _mm_xor_si128(_mm_loadu_si128(wq.add(b * 64) as *const _), m88);
                        let (lo, hi) = (_mm_and_si128(v, m0f), _mm_and_si128(_mm_srli_epi16::<4>(v), m0f));
                        for r in 0..R {
                            let p = _mm_add_epi16(_mm_maddubs_epi16(lo, a8(r, b * ks)), _mm_maddubs_epi16(hi, a8(r, b * ks + 8)));
                            s16[r] = _mm_add_epi16(s16[r], p);
                        }
                    }
                    for r in 0..R {
                        acc[r] = _mm_add_epi32(acc[r], _mm_madd_epi16(s16[r], ones));
                    }
                    b = be;
                } else {
                    // `dp8`: |w| x (a with w's sign)
                    let v = _mm_loadu_si128(wq.add(b * 64) as *const _);
                    let va = _mm_abs_epi8(v);
                    for r in 0..R {
                        acc[r] = _mm_add_epi32(acc[r], _mm_madd_epi16(_mm_maddubs_epi16(va, _mm_sign_epi8(a8(r, b * ks), v)), ones));
                    }
                    b += 1;
                }
            }
            acc
        }
    }

    /// `int256` (plain AVX2) on xmm, for AVX without AVX2: a 16-byte quarter of a block is one output pair, so per row
    /// and half of the panel (outputs 0..4, 4..8) the integer sums of its two pairs, then one float step.
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    unsafe fn int128<const R: usize, const INT4: bool, const _V: bool>(act: &super::ActX, r0: usize, w: *const u8, sw: *const f32, g: usize, o: *mut f32, stride: usize, init: *const f32, c: usize) {
        let (k, ng) = (act.k, act.ng);
        let nb = g / if INT4 { 16 } else { 8 };
        // SAFETY: as `int512`.
        unsafe {
            let aq = act.q.as_ptr().add(r0 * k);
            let mut f = [[_mm_setzero_ps(); 2]; R];
            for c in 0..ng {
                for half in 0..2 {
                    let acc: [[__m128i; R]; 2] = core::array::from_fn(|pair| pair128::<R, INT4>(aq, k, w.add(16 * (2 * half + pair)), c * nb, (c + 1) * nb));
                    let sw4 = _mm_loadu_ps(sw.add(c * 8 + 4 * half));
                    for r in 0..R {
                        // lane pairs added: outputs 4 half .. 4 half + 4 in order
                        let d = _mm_hadd_epi32(acc[0][r], acc[1][r]);
                        let i = (r0 + r) * ng + c;
                        // `step`; int8 (`dp8`) works on the codes themselves: no offset
                        let d = if INT4 { _mm_slli_epi32::<4>(_mm_sub_epi32(d, _mm_set1_epi32(8 * *act.sum.as_ptr().add(i)))) } else { d };
                        let s = _mm_mul_ps(_mm_set1_ps(*act.s.as_ptr().add(i)), sw4);
                        f[r][half] = _mm_add_ps(f[r][half], _mm_mul_ps(_mm_cvtepi32_ps(d), s));
                    }
                }
            }
            // + bias, the first c columns of rows r0.. (o at row r0)
            let mut t = [0f32; 8];
            for r in 0..R {
                _mm_storeu_ps(t.as_mut_ptr(), f[r][0]);
                _mm_storeu_ps(t.as_mut_ptr().add(4), f[r][1]);
                for j in 0..c {
                    *o.add(r * stride + j) = t[j] + *init.add(j);
                }
            }
        }
    }

    /// `kern::<rows, int4, extra...>(args)` for rows 1..=8.
    macro_rules! int_rows {
        ($rows:expr, $int4:expr, $kern:ident, $v:tt, $args:tt) => {
            int_rows!(@ $rows, $int4, $kern, $v, $args, 1 2 3 4 5 6 7 8)
        };
        (@ $rows:expr, $int4:expr, $kern:ident, $v:tt, $args:tt, $($r:literal)*) => {
            match ($rows, $int4) {
                $(($r, true) => $kern::<$r, true, $v> $args,
                ($r, false) => $kern::<$r, false, $v> $args,)*
                _ => unreachable!(),
            }
        };
    }

    /// Panels jp0..jp1 of q times all rows of `act` into o (row r at r * stride, panel jp at (jp - jp0) * 8, the first
    /// `cols` columns), + init (bias per output).
    #[allow(clippy::too_many_arguments)]
    pub fn int(kern: super::IntX86, q: &super::Quant, act: &super::ActX, init: &[f32], jp0: usize, jp1: usize, cols: usize, o: &mut [f32], stride: usize) {
        let m = act.rows();
        assert!(m == 0 || o.len() >= (m - 1) * stride + cols);
        // SAFETY: o holds the m rows of cols values (asserted).
        unsafe { int_raw(kern, q, act, init, jp0, jp1, cols, o.as_mut_ptr(), stride) }
    }

    /// `int` into a raw o: tasks writing disjoint columns of the same rows.
    ///
    /// # Safety
    /// o must be valid for writes of the m rows of `cols` values (row r at r * stride), not read or written by anyone
    /// else meanwhile.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn int_raw(kern: super::IntX86, q: &super::Quant, act: &super::ActX, init: &[f32], jp0: usize, jp1: usize, cols: usize, o: *mut f32, stride: usize) {
        let m = act.rows();
        let (ng, pb) = (q.k / q.group, q.panel_bytes());
        assert!(act.k == q.k && act.ng == ng && jp1 <= q.n.div_ceil(8) && init.len() >= jp1 * 8 && cols <= (jp1 - jp0) * 8);
        macro_rules! drive {
            ($name:ident, $feat:literal, $kern:ident, $v:tt, $mr:literal) => {{
                #[target_feature(enable = $feat)]
                #[allow(clippy::too_many_arguments)]
                fn $name(q: &super::Quant, act: &super::ActX, init: &[f32], jp0: usize, jp1: usize, cols: usize, o: *mut f32, stride: usize, m: usize, ng: usize, pb: usize) {
                    for jp in jp0..jp1 {
                        let c0 = (jp - jp0) * 8;
                        if c0 >= cols {
                            break;
                        }
                        let c = (cols - c0).min(8);
                        let mut i = 0;
                        while i < m {
                            let rows = (m - i).min($mr);
                            // SAFETY: rows i..i + rows of act, panel jp, c columns of `rows` rows of o from (i, c0)
                            // (asserted by `int`), init's 8 values from jp * 8.
                            unsafe {
                                let (w, sw) = (q.w.as_ptr().add(jp * pb), q.s.as_ptr().add(jp * ng * 8));
                                let (op, ip) = (o.add(i * stride + c0), init.as_ptr().add(jp * 8));
                                int_rows!(rows, q.int4, $kern, $v, (act, i, w, sw, q.group, op, stride, ip, c));
                            }
                            i += rows;
                        }
                    }
                }
                // SAFETY: `kern` was picked for this CPU (`int_x86`).
                unsafe { $name(q, act, init, jp0, jp1, cols, o, stride, m, ng, pb) }
            }};
        }
        match kern {
            super::IntX86::Avx512Vnni => {
                #[target_feature(enable = "avx512f,avx512bw,avx512dq,avx512vl,avx512vnni,avx2,fma")]
                #[allow(clippy::too_many_arguments)]
                fn d512(q: &super::Quant, act: &super::ActX, init: &[f32], jp0: usize, jp1: usize, cols: usize, o: *mut f32, stride: usize, m: usize, ng: usize, pb: usize) {
                    const MR: usize = 6;
                    let mut jp = jp0;
                    while jp < jp1 {
                        let c0 = (jp - jp0) * 8;
                        if c0 >= cols {
                            break;
                        }
                        // two panels when both are in range
                        let two = jp + 1 < jp1 && c0 + 8 < cols;
                        let c = (cols - c0).min(if two { 16 } else { 8 });
                        let mut i = 0;
                        while i < m {
                            let rows = (m - i).min(if two { MR } else { 8 });
                            // SAFETY: rows i..i + rows of act, panels jp (and jp + 1), c columns of `rows` rows of o
                            // from (i, c0) (asserted by `int`), the c values of init from jp * 8.
                            unsafe {
                                let (w, sw) = (q.w.as_ptr().add(jp * pb), q.s.as_ptr().add(jp * ng * 8));
                                let (op, ip) = (o.add(i * stride + c0), init.as_ptr().add(jp * 8));
                                if two {
                                    int_rows!(rows, q.int4, int512x2, true, (act, i, w, pb, sw, sw.add(ng * 8), q.group, op, stride, ip, c));
                                } else {
                                    int_rows!(rows, q.int4, int512, true, (act, i, w, sw, q.group, op, stride, ip, c));
                                }
                            }
                            i += rows;
                        }
                        jp += if two { 2 } else { 1 };
                    }
                }
                // SAFETY: `kern` was picked for this CPU (`int_x86`).
                unsafe { d512(q, act, init, jp0, jp1, cols, o, stride, m, ng, pb) }
            }
            super::IntX86::AvxVnni => drive!(dvnni, "avxvnni,avx2,fma", int256, true, 4),
            super::IntX86::Avx2 => drive!(d256, "avx2,fma", int256, false, 4),
            super::IntX86::Avx => drive!(d128, "avx", int128, false, 4),
        }
    }

    /// `super::widen8` on AVX2: every 64-byte block (8 outputs x 8 bytes, in pairs) transposed in registers to 8
    /// vectors of one byte of each output, widened to f32 and scaled (the same product: the same bits).
    #[target_feature(enable = "avx2,fma")]
    pub unsafe fn widen8(int4: bool, w: &[u8], s: &[f32], k: usize, g: usize, out: &mut [f32], c0: usize) {
        let ks = if int4 { 16 } else { 8 };
        assert!(w.len() >= k / ks * 64 && s.len() >= k / g * 8 && out.len() >= k * NR && c0 + 8 <= NR);
        // SAFETY: block b reads w[64b..64b + 64] and the 8 scales of its group, writes rows k0..k0 + ks of out (asserted).
        unsafe {
            let mask = _mm_set1_epi8(0xf0u8 as i8);
            let op = out.as_mut_ptr().add(c0);
            for b in 0..k / ks {
                let k0 = b * ks;
                let sc = _mm256_loadu_ps(s.as_ptr().add(k0 / g * 8));
                let t = transpose(w.as_ptr().add(b * 64));
                for i in 0..8 {
                    let v = if i % 2 == 0 { t[i / 2] } else { _mm_unpackhi_epi64(t[i / 2], t[i / 2]) };
                    let f = |v: __m128i| _mm256_mul_ps(_mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(v)), sc);
                    if int4 {
                        _mm256_storeu_ps(op.add((k0 + i) * NR), f(_mm_and_si128(_mm_slli_epi16::<4>(v), mask)));
                        _mm256_storeu_ps(op.add((k0 + 8 + i) * NR), f(_mm_and_si128(v, mask)));
                    } else {
                        _mm256_storeu_ps(op.add((k0 + i) * NR), f(v));
                    }
                }
            }
        }
    }
}

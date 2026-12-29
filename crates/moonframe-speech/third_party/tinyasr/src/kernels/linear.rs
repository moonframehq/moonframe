impl Panels for Quant {
    fn n(&self) -> usize {
        self.n
    }
    fn k(&self) -> usize {
        self.k
    }
    fn panel<'s>(&'s self, jp: usize, scratch: &'s mut [f32]) -> &'s [f32] {
        const { assert!(NR == 16) };
        let (k, g) = (self.k, self.group);
        if self.lay != Lay::Pair {
            // another layout (met here only when the path is forced to f32, and in tests): weight by weight
            let j0 = jp * NR;
            let cols = NR.min(self.n - j0);
            if cols < NR {
                scratch.fill(0.0);
            }
            for l in 0..cols {
                for p in 0..k {
                    let (q, s) = self.at(j0 + l, p);
                    scratch[p * NR + l] = q as f32 * s;
                }
            }
            return scratch;
        }
        let (ng, pb) = (k / g, self.panel_bytes());
        // f32 panel jp (16 columns) = integer panels 2jp, 2jp + 1 (8 outputs each); a missing second one is zeros
        for h in 0..2 {
            let jq = 2 * jp + h;
            if jq >= self.n.div_ceil(8) {
                scratch[..k * NR].chunks_exact_mut(NR).for_each(|r| r[8..].fill(0.0));
                continue;
            }
            widen8(self.int4, &self.w[jq * pb..(jq + 1) * pb], &self.s[jq * ng * 8..(jq + 1) * ng * 8], k, g, &mut scratch[..k * NR], 8 * h);
        }
        scratch
    }
}

/// One integer panel (8 outputs) widened to f32 (q * scale, as the integer kernels see them) into columns c0..c0 + 8
/// of a k x NR panel.
#[inline(always)]
fn widen8(int4: bool, w: &[u8], s: &[f32], k: usize, g: usize, out: &mut [f32], c0: usize) {
    assert!(w.len() >= k * if int4 { 4 } else { 8 } && s.len() >= k / g * 8 && out.len() >= k * NR && c0 + 8 <= NR);
    #[cfg(target_arch = "x86_64")]
    if x86() >= X86::Avx2 {
        #[allow(unsafe_code)]
        // SAFETY: AVX2 detected (`x86`); the slices hold what was asserted above.
        unsafe { x86::widen8(int4, w, s, k, g, out, c0) };
        return;
    }
    widen8_plain(int4, w, s, k, g, out, c0);
}

#[inline(always)]
fn widen8_plain(int4: bool, w: &[u8], s: &[f32], k: usize, g: usize, out: &mut [f32], c0: usize) {
    // per block of 64 bytes: 8 (int8) or 16 (int4) k-steps of the 8 outputs
    let ks = if int4 { 16 } else { 8 };
    for (b, blk) in w[..k / ks * 64].chunks_exact(64).enumerate() {
        let k0 = b * ks;
        let sc: &[f32; 8] = s[k0 / g * 8..k0 / g * 8 + 8].try_into().unwrap();
        for i in 0..8 {
            let byte = |o: usize| blk[(o / 2) * 16 + (o % 2) * 8 + i];
            if int4 {
                let lo = &mut out[(k0 + i) * NR + c0..(k0 + i) * NR + c0 + 8];
                for o in 0..8 {
                    lo[o] = ((byte(o) << 4) as i8) as f32 * sc[o];
                }
                let hi = &mut out[(k0 + 8 + i) * NR + c0..(k0 + 8 + i) * NR + c0 + 8];
                for o in 0..8 {
                    hi[o] = ((byte(o) & 0xf0) as i8) as f32 * sc[o];
                }
            } else {
                let r = &mut out[(k0 + i) * NR + c0..(k0 + i) * NR + c0 + 8];
                for o in 0..8 {
                    r[o] = (byte(o) as i8) as f32 * sc[o];
                }
            }
        }
    }
}

/// int8 weights with one scale per output row, multiplied in f32: a quarter of the memory of `Packed`. Many rows: each
/// weight widened to q * scale (the dequantized f32 matrix, same results as `Packed`); few rows (decoding): the sums of
/// a * q scaled once per output (equal up to float rounding). For layers where activation
/// quantization would cost accuracy (the joiner's output, the front end's projection).
pub struct QuantF {
    pub n: usize,
    pub k: usize,
    q: Vec<i8>,  // ceil(n / NR) panels x k x NR (k-major, as `Packed`)
    s: Vec<f32>, // ceil(n / NR) * NR
    /// The weights for the integer kernels instead (then `q`, `s` are empty): see `QuantF::new`.
    wide: Option<Quant>,
}

impl QuantF {
    /// On aarch64 with an integer kernel (`path`), the product runs on it with the activations at 16-bit precision
    /// (`Quant::gemm_wide`: within ~1e-4 of the f32 product relative to the row's largest term, 3-7x faster) and the
    /// weights are stored for it alone.
    pub fn new(n: usize, k: usize, code: impl Fn(usize, usize) -> i8, scale: impl Fn(usize) -> f32) -> QuantF {
        let int = (cfg!(target_arch = "aarch64") || cfg!(all(target_arch = "arm", any(target_os = "android", target_os = "linux"))))
            && matches!(path(), Path::Neon | Path::Dot | Path::Mmla)
            && k % 16 == 0;
        QuantF::new_as(n, k, int, code, scale)
    }

    /// `wide`: for the integer kernels (see `new`); else multiplied in f32.
    fn new_as(n: usize, k: usize, wide: bool, code: impl Fn(usize, usize) -> i8, scale: impl Fn(usize) -> f32) -> QuantF {
        if wide {
            return QuantF { n, k, q: Vec::new(), s: Vec::new(), wide: Some(Quant::new(n, k, k, false, code, |j, _| scale(j))) };
        }
        let mut q = vec![0i8; n.div_ceil(NR) * k * NR];
        let mut s = vec![0f32; n.div_ceil(NR) * NR];
        for j in 0..n {
            let (panel, l) = (j / NR, j % NR);
            for p in 0..k {
                q[(panel * k + p) * NR + l] = code(j, p);
            }
            s[j] = scale(j);
        }
        QuantF { n, k, q, s, wide: None }
    }

    fn gemm(&self, a: &[f32], m: usize, bias: Option<&[f32]>) -> Vec<f32> {
        assert!(a.len() >= m * self.k);
        if let Some(w) = &self.wide {
            return w.gemm_wide(a, m, bias);
        }
        let mut out = vec![0.0; m * self.n];
        if m <= 8 {
            // few rows (decoding): widen in registers instead of a scratch panel per call; groups of panels are
            // independent (one task each when worth it), each into its own columns
            let (n, k) = (self.n, self.k);
            let np = n.div_ceil(NR);
            const PG: usize = 8; // panels per task
            let cols = crate::par::map(np.div_ceil(PG), m * n * k, |grp| {
                let (jp0, jp1) = (grp * PG, (grp * PG + PG).min(np));
                let w = (jp1 - jp0) * NR;
                let mut o = vec![0f32; m * w];
                #[cfg(target_arch = "x86_64")]
                {
                    #[target_feature(enable = "avx")]
                    fn avx(q: &QuantF, a: &[f32], m: usize, bias: Option<&[f32]>, jp0: usize, jp1: usize, o: &mut [f32]) {
                        q.panels_small(a, m, bias, jp0, jp1, o)
                    }
                    #[target_feature(enable = "avx2,fma")]
                    fn avx2(q: &QuantF, a: &[f32], m: usize, bias: Option<&[f32]>, jp0: usize, jp1: usize, o: &mut [f32]) {
                        q.panels_small(a, m, bias, jp0, jp1, o)
                    }
                    #[target_feature(enable = "avx512f,avx512bw,avx512dq,avx512vl,avx2,fma")]
                    fn avx512(q: &QuantF, a: &[f32], m: usize, bias: Option<&[f32]>, jp0: usize, jp1: usize, o: &mut [f32]) {
                        q.panels_small(a, m, bias, jp0, jp1, o)
                    }
                    #[allow(unsafe_code)]
                    // SAFETY: the level was detected on this CPU (`x86`).
                    match x86() {
                        X86::Avx512 => unsafe { avx512(self, a, m, bias, jp0, jp1, &mut o) },
                        X86::Avx2 => unsafe { avx2(self, a, m, bias, jp0, jp1, &mut o) },
                        X86::Avx => unsafe { avx(self, a, m, bias, jp0, jp1, &mut o) },
                        X86::Sse2 => self.panels_small(a, m, bias, jp0, jp1, &mut o),
                    }
                }
                #[cfg(not(target_arch = "x86_64"))]
                self.panels_small(a, m, bias, jp0, jp1, &mut o);
                o
            });
            for (grp, o) in cols.iter().enumerate() {
                let j0 = grp * PG * NR;
                let w = o.len() / m;
                let c = w.min(n - j0);
                for r in 0..m {
                    out[r * n + j0..r * n + j0 + c].copy_from_slice(&o[r * w..r * w + c]);
                }
            }
            return out;
        }
        blocked(&a[..m * self.k], self, bias, &mut out);
        out
    }
}

/// `kernel_q8` written for auto-vectorization (wasm SIMD128, SSE): b = q * scale per weight, then the same sums.
#[cfg(not(target_arch = "aarch64"))]
#[inline(always)]
fn kernel_q8<const R: usize>(a: &[f32], k: usize, panel: &[i8], sc: &[f32; NR], init: &[f32; NR], out: &mut [[f32; NR]; R]) {
    let rows: [&[f32]; R] = core::array::from_fn(|r| &a[r * k..(r + 1) * k]);
    let mut acc = [[0f32; NR]; R];
    for (p, q) in panel[..k * NR].chunks_exact(NR).enumerate() {
        let mut b = [0f32; NR];
        for l in 0..NR {
            b[l] = q[l] as f32;
        }
        for r in 0..R {
            let x = rows[r][p];
            for l in 0..NR {
                acc[r][l] += x * b[l];
            }
        }
    }
    // the column scales once, at the end
    for r in 0..R {
        for l in 0..NR {
            out[r][l] = init[l] + acc[r][l] * sc[l];
        }
    }
}

/// `kernel` with the panel widened in registers: b = (int8 -> f32) * scale, then the same fused multiply-adds.
#[cfg(target_arch = "aarch64")]
#[inline(always)]
#[allow(unsafe_code)]
fn kernel_q8<const R: usize>(a: &[f32], k: usize, panel: &[i8], sc: &[f32; NR], init: &[f32; NR], out: &mut [[f32; NR]; R]) {
    use core::arch::aarch64::*;
    assert!(a.len() >= R * k && panel.len() >= k * NR);
    // SAFETY: NEON is mandatory on aarch64; reads stay inside the slices checked above.
    unsafe {
        let ip = init.as_ptr();
        let start: [float32x4_t; 4] = [vld1q_f32(ip), vld1q_f32(ip.add(4)), vld1q_f32(ip.add(8)), vld1q_f32(ip.add(12))];
        let s: [float32x4_t; 4] = core::array::from_fn(|j| vld1q_f32(sc.as_ptr().add(4 * j)));
        let mut acc = [[vdupq_n_f32(0.0); 4]; R];
        let (ap, bp) = (a.as_ptr(), panel.as_ptr());
        for p in 0..k {
            let q = vld1q_s8(bp.add(p * NR));
            let (lo, hi) = (vmovl_s8(vget_low_s8(q)), vmovl_high_s8(q));
            let b = [
                vcvtq_f32_s32(vmovl_s16(vget_low_s16(lo))),
                vcvtq_f32_s32(vmovl_high_s16(lo)),
                vcvtq_f32_s32(vmovl_s16(vget_low_s16(hi))),
                vcvtq_f32_s32(vmovl_high_s16(hi)),
            ];
            for (r, acc) in acc.iter_mut().enumerate() {
                let x = vdupq_n_f32(*ap.add(r * k + p));
                for j in 0..4 {
                    acc[j] = vfmaq_f32(acc[j], b[j], x);
                }
            }
        }
        // the column scales once, at the end
        for (o, acc) in out.iter_mut().zip(&acc) {
            for (j, v) in acc.iter().enumerate() {
                vst1q_f32(o.as_mut_ptr().add(4 * j), vfmaq_f32(start[j], *v, s[j]));
            }
        }
    }
}

impl QuantF {
    /// Panels jp0..jp1 of m (<= 8) rows into o (m x (jp1 - jp0) * NR), weights widened in registers.
    #[inline(always)]
    fn panels_small(&self, a: &[f32], m: usize, bias: Option<&[f32]>, jp0: usize, jp1: usize, o: &mut [f32]) {
        let (n, k) = (self.n, self.k);
        let w = (jp1 - jp0) * NR;
        // few rows on x86-64: several panels at a time (four for one or two rows, two for three or four on AVX-512)
        #[cfg(target_arch = "x86_64")]
        let start = {
            let mut jp = jp0;
            let lvl = x86();
            let pp = if m <= 2 && lvl >= X86::Avx { 4 } else if m <= 4 && lvl >= X86::Avx512 { 2 } else { 0 };
            if pp > 0 {
                let zero = [0f32; 4 * NR];
                while jp + pp <= jp1 && (jp + pp) * NR <= n {
                    let init = bias.map_or(&zero[..], |b| &b[jp * NR..(jp + pp) * NR]);
                    let c0 = (jp - jp0) * NR;
                    assert!(a.len() >= m * k && c0 + pp * NR + (m - 1) * w <= o.len() && self.q.len() >= (jp + pp) * k * NR && self.s.len() >= (jp + pp) * NR);
                    #[allow(unsafe_code)]
                    // SAFETY: panels jp..jp + pp of q (k x NR each), their pp x NR scales and init values, m rows of k
                    // in a, pp x NR columns of m rows of o (row stride w) from c0 (asserted); the level was detected on
                    // this CPU.
                    unsafe {
                        let (q, sc, op) = (self.q.as_ptr().add(jp * k * NR), self.s.as_ptr().add(jp * NR), o.as_mut_ptr().add(c0));
                        match (lvl, m) {
                            (X86::Avx512, 4) => x86::q8p_avx512::<4, 2>(a.as_ptr(), k, q, sc, init.as_ptr(), op, w),
                            (X86::Avx512, 3) => x86::q8p_avx512::<3, 2>(a.as_ptr(), k, q, sc, init.as_ptr(), op, w),
                            (X86::Avx512, 2) => x86::q8p_avx512::<2, 4>(a.as_ptr(), k, q, sc, init.as_ptr(), op, w),
                            (X86::Avx512, _) => x86::q8p_avx512::<1, 4>(a.as_ptr(), k, q, sc, init.as_ptr(), op, w),
                            (X86::Avx2, 2) => x86::q8p_avx2::<2>(a.as_ptr(), k, q, sc, init.as_ptr(), op, w),
                            (X86::Avx2, _) => x86::q8p_avx2::<1>(a.as_ptr(), k, q, sc, init.as_ptr(), op, w),
                            (_, 2) => x86::q8p_avx::<2>(a.as_ptr(), k, q, sc, init.as_ptr(), op, w),
                            _ => x86::q8p_avx::<1>(a.as_ptr(), k, q, sc, init.as_ptr(), op, w),
                        }
                    }
                    jp += pp;
                }
            }
            jp
        };
        #[cfg(not(target_arch = "x86_64"))]
        let start = jp0;
        for jp in start..jp1 {
            let j0 = jp * NR;
            let cols = NR.min(n - j0);
            let mut init = [0f32; NR];
            if let Some(b) = bias {
                init[..cols].copy_from_slice(&b[j0..j0 + cols]);
            }
            let panel = &self.q[jp * k * NR..(jp + 1) * k * NR];
            let sc: &[f32; NR] = self.s[j0..j0 + NR].try_into().unwrap();
            let mut i = 0;
            while i < m {
                let rows = 4.min(m - i);
                let mut tile = [[0f32; NR]; 4];
                let a = &a[i * k..(i + rows) * k];
                match rows {
                    4 => kernel_q8::<4>(a, k, panel, sc, &init, &mut tile),
                    3 => kernel_q8::<3>(a, k, panel, sc, &init, (&mut tile[..3]).try_into().unwrap()),
                    2 => kernel_q8::<2>(a, k, panel, sc, &init, (&mut tile[..2]).try_into().unwrap()),
                    _ => kernel_q8::<1>(a, k, panel, sc, &init, (&mut tile[..1]).try_into().unwrap()),
                }
                for r in 0..rows {
                    let o0 = (i + r) * w + (jp - jp0) * NR;
                    o[o0..o0 + NR].copy_from_slice(&tile[r]);
                }
                i += rows;
            }
        }
    }
}

impl Panels for QuantF {
    fn n(&self) -> usize {
        self.n
    }
    fn k(&self) -> usize {
        self.k
    }
    fn panel<'s>(&'s self, jp: usize, scratch: &'s mut [f32]) -> &'s [f32] {
        let k = self.k;
        let q = &self.q[jp * k * NR..(jp + 1) * k * NR];
        let s = &self.s[jp * NR..(jp + 1) * NR];
        for (o, q) in scratch[..k * NR].chunks_exact_mut(NR).zip(q.chunks_exact(NR)) {
            for l in 0..NR {
                o[l] = q[l] as f32 * s[l];
            }
        }
        scratch
    }
}

/// Dynamic INT8 attention Q * K^T (rows x dh) * (tk x dh)^T -> (rows x tk) on integer paths (aarch64 dotprod/i8mm),
/// falling back to f32 `Packed` GEMM elsewhere.
pub fn gemm_attn_qk(q: &[f32], rows: usize, k: &[f32], tk: usize, dh: usize, k_stride: usize, col0: usize) -> Vec<f32> {
    let p = path();
    let use_int8 = matches!(p, Path::Dot | Path::Mmla)
        || (cfg!(all(target_arch = "wasm32", target_feature = "simd128", not(target_feature = "relaxed-simd"))) && p == Path::Wasm);
    if use_int8 && dh >= 16 && dh % 16 == 0 && rows >= 128 && tk >= 128 {
        let group = if dh % 64 == 0 { 64 } else if dh % 32 == 0 { 32 } else { 16 };
        let ng = dh / group;
        let lay = if p == Path::Dot { Lay::Dot4 } else { Lay::Pair };
        let wd = lay.width();
        let pb = dh * wd;
        let np = tk.div_ceil(wd);
        let mut w = vec![0u8; np * pb];
        let mut s = crate::pool::zeros(np * ng * wd);
        let mut qrow = [0i8; 64];
        for j in 0..tk {
            let (jp, o) = (j / wd, j % wd);
            let src = &k[j * k_stride + col0..j * k_stride + col0 + dh];
            let dst_p = &mut w[jp * pb..(jp + 1) * pb];
            for c in 0..ng {
                let x = &src[c * group..(c + 1) * group];
                let max = absmax(x);
                let inv = if max > 0.0 { 127.0 / max } else { 0.0 };
                s[(jp * ng + c) * wd + o] = max / 127.0;
                for st in 0..group / 8 {
                    quant8(&x[st * 8..st * 8 + 8], inv, &mut qrow[st * 8..st * 8 + 8]);
                }
                if lay == Lay::Dot4 {
                    for kk4 in 0..group / 4 {
                        let kk = c * group + kk4 * 4;
                        let off = (kk / 4) * 32 + (o / 4) * 16 + (o % 4) * 4;
                        for l in 0..4 {
                            dst_p[off + l] = qrow[kk4 * 4 + l] as u8;
                        }
                    }
                } else {
                    for kk8 in 0..group / 8 {
                        let kk = c * group + kk8 * 8;
                        let off = (o / 2) * 16 + (o % 2) * 8 + (kk / 8) * 64;
                        for l in 0..8 {
                            dst_p[off + l] = qrow[kk8 * 8 + l] as u8;
                        }
                    }
                }
            }
        }
        let qk = Quant { n: tk, k: dh, group, int4: false, lay, w, s };
        let out = qk.gemm(q, rows, None);
        crate::pool::give(qk.s);
        return out;
    }
    let kp = Packed::from_strided_rows(k, tk, dh, k_stride, col0);
    gemm(q, rows, &kp, None)
}

/// Dynamic INT8 attention W * V (rows x tk) * (tk x dh) -> (rows x dh) on integer paths (aarch64 dotprod/i8mm),
/// falling back to f32 `Packed` GEMM elsewhere.
pub fn gemm_attn_wv(att: &[f32], rows: usize, tk: usize, v: &[f32], dh: usize, v_stride: usize, col0: usize) -> Vec<f32> {
    let p = path();
    let use_int8 = matches!(p, Path::Dot | Path::Mmla)
        || (cfg!(all(target_arch = "wasm32", target_feature = "simd128", not(target_feature = "relaxed-simd"))) && p == Path::Wasm);
    if use_int8 && rows >= 128 && tk >= 128 {
        const G: usize = 64;
        let k_pad = tk.next_multiple_of(G);
        let ng = k_pad / G;
        let lay = if p == Path::Dot { Lay::Dot4 } else { Lay::Pair };
        let wd = lay.width();
        let pb = k_pad * wd;
        let np = dh.div_ceil(wd);
        let mut w = vec![0u8; np * pb];
        let mut s = crate::pool::zeros(np * ng * wd);
        // Process 8 output columns (1 full panel) per group of 64 time steps to read V with sequential 8-float loads.
        let mut tile = [[0f32; G]; 8];
        let mut qbuf = [0i8; G];
        for jp in 0..np {
            let j0 = jp * wd;
            let cols = wd.min(dh - j0);
            let dst_p = &mut w[jp * pb..(jp + 1) * pb];
            for c in 0..ng {
                let t0 = c * G;
                let t1 = (t0 + G).min(tk);
                let len = t1 - t0;
                for l in 0..len {
                    let row = &v[(t0 + l) * v_stride + col0 + j0..];
                    for o in 0..cols {
                        tile[o][l] = row[o];
                    }
                }
                if len < G {
                    for o in 0..cols {
                        tile[o][len..G].fill(0.0);
                    }
                }
                for o in 0..cols {
                    let max = absmax(&tile[o]);
                    let inv = if max > 0.0 { 127.0 / max } else { 0.0 };
                    s[(jp * ng + c) * wd + o] = max / 127.0;
                    for st in 0..G / 8 {
                        quant8(&tile[o][st * 8..st * 8 + 8], inv, &mut qbuf[st * 8..st * 8 + 8]);
                    }
                    if lay == Lay::Dot4 {
                        for kk4 in 0..G / 4 {
                            let kk = t0 + kk4 * 4;
                            let off = (kk / 4) * 32 + (o / 4) * 16 + (o % 4) * 4;
                            for l in 0..4 {
                                dst_p[off + l] = qbuf[kk4 * 4 + l] as u8;
                            }
                        }
                    } else {
                        for kk8 in 0..G / 8 {
                            let kk = t0 + kk8 * 8;
                            let off = (o / 2) * 16 + (o % 2) * 8 + (kk / 8) * 64;
                            for l in 0..8 {
                                dst_p[off + l] = qbuf[kk8 * 8 + l] as u8;
                            }
                        }
                    }
                }
            }
        }
        let vm = Quant { n: dh, k: k_pad, group: G, int4: false, lay, w, s };
        let out = if k_pad == tk {
            vm.gemm(att, rows, None)
        } else {
            let mut att_pad = crate::pool::zeros(rows * k_pad);
            for r in 0..rows {
                att_pad[r * k_pad..r * k_pad + tk].copy_from_slice(&att[r * tk..(r + 1) * tk]);
            }
            let o = vm.gemm(&att_pad, rows, None);
            crate::pool::give(att_pad);
            o
        };
        crate::pool::give(vm.s);
        return out;
    }
    let vp = Packed::from_strided_cols(v, tk, dh, v_stride, col0);
    gemm(att, rows, &vp, None)
}

pub enum Weight {
    F32(Packed),
    Int(Quant),
    I8(QuantF),
}

/// y = x W^T + b, with W in PyTorch Linear layout (n x k).
pub struct Linear {
    pub w: Weight,
    pub b: Option<Vec<f32>>,
}

impl Linear {
    pub fn n(&self) -> usize {
        match &self.w {
            Weight::F32(p) => p.n,
            Weight::Int(q) => q.n,
            Weight::I8(q) => q.n,
        }
    }

    /// x: m rows of k.
    pub fn apply(&self, x: &[f32], m: usize) -> Vec<f32> {
        match &self.w {
            Weight::F32(p) => gemm(x, m, p, self.b.as_deref()),
            Weight::Int(q) => q.gemm(x, m, self.b.as_deref()),
            Weight::I8(q) => q.gemm(x, m, self.b.as_deref()),
        }
    }
}

// ---------------------------------------------------------------------------------------------- x86-64

/// SIMD level of an x86-64 CPU, detected at run time: SSE2 (every x86-64; what the plain Rust auto-vectorizes to),
/// AVX without AVX2 (Sandy Bridge, Ivy Bridge, Bulldozer), AVX2 with FMA (Haswell, Zen 1 on), AVX-512 F/BW/DQ/VL
/// (Skylake-X, Ice Lake, Zen 4 on). Every level computes the same products and sums in the same order: the same bits.
/// std builds: TINYASR_X86=sse2|avx|avx2 caps it (for tests).
#[cfg(target_arch = "x86_64")]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum X86 {
    Sse2,
    Avx,
    Avx2,
    Avx512,
}

#[cfg(target_arch = "x86_64")]
pub fn x86() -> X86 {
    use core::sync::atomic::{AtomicU8, Ordering};
    // 0 not known yet, else X86 as u8 + 1
    static L: AtomicU8 = AtomicU8::new(0);
    let v = L.load(Ordering::Relaxed);
    if v != 0 {
        return [X86::Sse2, X86::Avx, X86::Avx2, X86::Avx512][v as usize - 1];
    }
    #[cfg(feature = "std")]
    let l = {
        use std::arch::is_x86_feature_detected as has;
        let avx2 = has!("avx2") && has!("fma");
        let avx512 = avx2 && has!("avx512f") && has!("avx512bw") && has!("avx512dq") && has!("avx512vl");
        let l = if avx512 { X86::Avx512 } else if avx2 { X86::Avx2 } else if has!("avx") { X86::Avx } else { X86::Sse2 };
        match std::env::var("TINYASR_X86").as_deref() {
            Ok("sse2") => X86::Sse2,
            Ok("avx") => l.min(X86::Avx),
            Ok("avx2") => l.min(X86::Avx2),
            _ => l,
        }
    };
    #[cfg(not(feature = "std"))]
    let l = if cfg!(all(target_feature = "avx512f", target_feature = "avx512bw", target_feature = "avx512dq", target_feature = "avx512vl")) {
        X86::Avx512
    } else if cfg!(all(target_feature = "avx2", target_feature = "fma")) {
        X86::Avx2
    } else if cfg!(target_feature = "avx") {
        X86::Avx
    } else {
        X86::Sse2
    };
    L.store(l as u8 + 1, Ordering::Relaxed);
    l
}

/// Activations for the x86-64 integer kernels: rows of int8 codes (quantized as `pack_act`), per row and group the
/// scale (max / 127) and the sum of the codes.
#[cfg(target_arch = "x86_64")]
struct ActX {
    q: Vec<i8>,
    s: Vec<f32>,
    sum: Vec<i32>,
    k: usize,
    ng: usize,
}

#[cfg(target_arch = "x86_64")]
impl ActX {
    fn new(a: &[f32], m: usize, k: usize, g: usize) -> ActX {
        let ng = k / g;
        let (mut q, mut s, mut sum) = (vec![0i8; m * k], vec![0f32; m * ng], vec![0i32; m * ng]);
        if g % 16 == 0 && x86() >= X86::Avx {
            assert!(a.len() >= m * k);
            #[allow(unsafe_code)]
            // SAFETY: a holds m rows of k, q m x k, s and sum m x ng (just made); the level was detected on this CPU.
            unsafe {
                if x86() >= X86::Avx512 { x86::act_avx512(a, m, k, g, &mut q, &mut s, &mut sum) } else { x86::act_avx(a, m, k, g, &mut q, &mut s, &mut sum) }
            }
            return ActX { q, s, sum, k, ng };
        }
        vector(#[inline(always)] || {
            for r in 0..m {
                for c in 0..ng {
                    let x = &a[r * k + c * g..r * k + (c + 1) * g];
                    let max = absmax(x);
                    let inv = if max > 0.0 { 127.0 / max } else { 0.0 };
                    let qr = &mut q[r * k + c * g..r * k + (c + 1) * g];
                    // `quant8`, vectorizable: half away from zero, truncated, to int through the float's bits (exact
                    // for |v| < 2^22; finite activations give |v| <= 127.5)
                    let mut sm = 0i32;
                    for (o, v) in qr.iter_mut().zip(x) {
                        let r = v * inv;
                        let y = r + 0.5f32.copysign(r);
                        // y truncated: rounded to nearest by adding and taking away 1.5 * 2^23, then one step back
                        // toward zero if that went past y
                        let n = (y + 12_582_912.0) - 12_582_912.0;
                        let t = if y >= 0.0 { if n > y { n - 1.0 } else { n } } else if n < y { n + 1.0 } else { n };
                        let i = (t + 12_582_912.0).to_bits() as i32 - 0x4b40_0000;
                        *o = i as i8;
                        sm += i;
                    }
                    s[r * ng + c] = max / 127.0;
                    sum[r * ng + c] = sm;
                }
            }
        });
        ActX { q, s, sum, k, ng }
    }

    fn rows(&self) -> usize {
        self.q.len() / self.k
    }
}

/// The x86-64 integer kernel of this CPU (`Path::X86`).
#[cfg(target_arch = "x86_64")]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IntX86 {
    /// AVX without AVX2 (Sandy Bridge, Ivy Bridge, Bulldozer): `vpmaddubsw` + `vpmaddwd` on xmm.
    Avx,
    /// AVX2: `vpmaddubsw` (unsigned weight x signed activation pairs into int16) + `vpmaddwd`.
    Avx2,
    /// AVX-VNNI (Alder Lake, Zen 5 on): `vpdpbusd` on ymm.
    AvxVnni,
    /// AVX-512 VNNI (Ice Lake, Zen 4 on): `vpdpbusd` on zmm.
    Avx512Vnni,
}

#[cfg(target_arch = "x86_64")]
pub fn int_x86() -> IntX86 {
    #[cfg(feature = "std")]
    {
        static K: std::sync::OnceLock<IntX86> = std::sync::OnceLock::new();
        *K.get_or_init(|| {
            use std::arch::is_x86_feature_detected as has;
            let lvl = x86();
            let forced = std::env::var("TINYASR_INT_X86");
            if lvl >= X86::Avx512 && has!("avx512vnni") && forced.as_deref().is_err() {
                IntX86::Avx512Vnni
            } else if lvl >= X86::Avx2 && has!("avxvnni") && forced.as_deref() != Ok("avx2") {
                IntX86::AvxVnni
            } else if lvl >= X86::Avx2 {
                IntX86::Avx2
            } else {
                IntX86::Avx
            }
        })
    }
    #[cfg(not(feature = "std"))]
    if cfg!(all(target_feature = "avx512f", target_feature = "avx512bw", target_feature = "avx512dq", target_feature = "avx512vl", target_feature = "avx512vnni")) {
        IntX86::Avx512Vnni
    } else if cfg!(all(target_feature = "avxvnni", target_feature = "avx2", target_feature = "fma")) {
        IntX86::AvxVnni
    } else if cfg!(all(target_feature = "avx2", target_feature = "fma")) {
        IntX86::Avx2
    } else {
        IntX86::Avx
    }
}

/// Right-hand matrix packed into panels of NR output columns, k-major inside a panel, so the
/// micro-kernel reads NR contiguous weights per k step (outer-product form, no reductions).
pub struct Packed {
    pub n: usize,
    pub k: usize,
    data: Vec<f32>, // ceil(n / NR) panels x k x NR, zero-padded
}

impl Packed {
    /// From b (n x k): row j holds the weights of output column j (PyTorch Linear layout).
    pub fn from_rows(b: &[f32], n: usize, k: usize) -> Packed {
        let mut data = vec![0.0; n.div_ceil(NR) * k * NR];
        for j in 0..n {
            let (panel, l) = (j / NR, j % NR);
            for (p, v) in b[j * k..(j + 1) * k].iter().enumerate() {
                data[(panel * k + p) * NR + l] = *v;
            }
        }
        Packed { n, k, data }
    }

    /// From a (n x k) row slice at column offset `col0` inside rows of stride `stride`.
    pub fn from_strided_rows(b: &[f32], n: usize, k: usize, stride: usize, col0: usize) -> Packed {
        let mut data = vec![0.0; n.div_ceil(NR) * k * NR];
        for j in 0..n {
            let (panel, l) = (j / NR, j % NR);
            let row = &b[j * stride + col0..j * stride + col0 + k];
            for (p, &v) in row.iter().enumerate() {
                data[(panel * k + p) * NR + l] = v;
            }
        }
        Packed { n, k, data }
    }

    /// From b (k x n), row-major (avoids transposing before packing).
    pub fn from_cols(b: &[f32], k: usize, n: usize) -> Packed {
        Self::from_strided_cols(b, k, n, n, 0)
    }

    /// From a (k x n) column slice at offset `col0` inside rows of stride `stride`.
    pub fn from_strided_cols(b: &[f32], k: usize, n: usize, stride: usize, col0: usize) -> Packed {
        let mut data = vec![0.0; n.div_ceil(NR) * k * NR];
        let np = n / NR;
        for p in 0..k {
            let row = &b[p * stride + col0..p * stride + col0 + n];
            for panel in 0..np {
                let dst = (panel * k + p) * NR;
                data[dst..dst + NR].copy_from_slice(&row[panel * NR..(panel + 1) * NR]);
            }
            let j0 = np * NR;
            if j0 < n {
                let dst = (np * k + p) * NR;
                data[dst..dst + (n - j0)].copy_from_slice(&row[j0..n]);
            }
        }
        Packed { n, k, data }
    }

    fn panel(&self, i: usize) -> &[f32] {
        &self.data[i * self.k * NR..(i + 1) * self.k * NR]
    }
}

/// out (m x n) = a (m x k) * B (+ bias per column).
pub fn gemm(a: &[f32], m: usize, b: &Packed, bias: Option<&[f32]>) -> Vec<f32> {
    let (n, k) = (b.n, b.k);
    assert!(a.len() >= m * k);
    let mut out = crate::pool::any(m * n); // every value is written
    gemm_rows(&a[..m * k], b, bias, &mut out);
    out
}

/// `gemm` into out (m x n, written whole).
pub fn gemm_into(a: &[f32], m: usize, b: &Packed, bias: Option<&[f32]>, out: &mut [f32]) {
    assert!(a.len() >= m * b.k && out.len() == m * b.n);
    gemm_rows(&a[..m * b.k], b, bias, out);
}

fn gemm_rows(a: &[f32], b: &Packed, bias: Option<&[f32]>, out: &mut [f32]) {
    blocked(a, b, bias, out);
}

/// Weights as panels of NR output columns, k-major inside a panel (see `Packed`).
trait Panels {
    fn n(&self) -> usize;
    fn k(&self) -> usize;
    /// Panel `jp`: stored, or widened into `scratch` (k x NR).
    fn panel<'s>(&'s self, jp: usize, scratch: &'s mut [f32]) -> &'s [f32];
    /// Whether `panel` needs the scratch (false: it may be empty).
    fn widens(&self) -> bool {
        true
    }
}

impl Panels for Packed {
    fn n(&self) -> usize {
        self.n
    }
    fn k(&self) -> usize {
        self.k
    }
    fn panel<'s>(&'s self, jp: usize, _: &'s mut [f32]) -> &'s [f32] {
        Packed::panel(self, jp)
    }
    fn widens(&self) -> bool {
        false
    }
}

/// The cache-blocked loop around the micro-kernel: blocks of MB rows of `a`, one weight panel at a time.
#[inline(never)]
fn blocked(a: &[f32], b: &(dyn Panels + Sync), bias: Option<&[f32]>, out: &mut [f32]) {
    let (n, k) = (b.n(), b.k());
    let m = a.len() / k;
    // blocks of rows are independent: one task each
    let mb = crate::par::block_rows(m, MB);
    crate::par::chunks_mut(out, mb * n, m * n * k, |blk, out| {
        let i0 = blk * mb;
        let i1 = (i0 + mb).min(m);
        let mut scratch = vec![0f32; if b.widens() { k * NR } else { 0 }];
        for jp in 0..n.div_ceil(NR) {
            let panel = b.panel(jp, &mut scratch);
            let j0 = jp * NR;
            let cols = NR.min(n - j0);
            let mut init = [0f32; NR];
            if let Some(bias) = bias {
                init[..cols].copy_from_slice(&bias[j0..j0 + cols]);
            }
            let o = &mut out[j0..];
            #[cfg(target_arch = "x86_64")]
            #[allow(unsafe_code)]
            // SAFETY: the level was detected on this CPU (`x86`)
            match x86() {
                X86::Avx512 => unsafe { x86::rows_avx512(&a[i0 * k..i1 * k], k, panel, &init, o, n, cols) },
                X86::Avx2 | X86::Avx => unsafe { x86::rows_avx(&a[i0 * k..i1 * k], k, panel, &init, o, n, cols) },
                X86::Sse2 => rows(&a[i0 * k..i1 * k], k, panel, &init, o, n, cols),
            }
            #[cfg(not(target_arch = "x86_64"))]
            rows(&a[i0 * k..i1 * k], k, panel, &init, o, n, cols);
        }
    });
}

/// Rows of `a` (k each) x one panel into the first `cols` columns of `out` (row r at r * stride), MR rows per
/// micro-kernel call. Non-generic and `#[inline(never)]` so `blocked<Packed/Quant/QuantF>` share one copy.
#[inline(never)]
fn rows(a: &[f32], k: usize, panel: &[f32], init: &[f32; NR], out: &mut [f32], stride: usize, cols: usize) {
    let m = a.len() / k;
    #[cfg(not(any(target_arch = "aarch64", all(target_arch = "wasm32", target_feature = "simd128"))))]
    let mut tile = [[0f32; NR]; MR];
    let mut i = 0;
    while i < m {
        let rows = MR.min(m - i);
        #[cfg(target_arch = "aarch64")]
        {
            if cols == NR {
                let a_slice = &a[i * k..(i + rows) * k];
                let o_slice = &mut out[i * stride..];
                match rows {
                    5 => kernel_store::<5>(a_slice, k, panel, init, o_slice, stride),
                    4 => kernel_store::<4>(a_slice, k, panel, init, o_slice, stride),
                    3 => kernel_store::<3>(a_slice, k, panel, init, o_slice, stride),
                    2 => kernel_store::<2>(a_slice, k, panel, init, o_slice, stride),
                    _ => kernel_store::<1>(a_slice, k, panel, init, o_slice, stride),
                }
                i += rows;
                continue;
            }
            for r in 0..rows {
                let mut one = [[0f32; NR]; 1];
                kernel::<1>(&a[(i + r) * k..(i + r + 1) * k], k, panel, init, &mut one);
                out[(i + r) * stride..(i + r) * stride + cols].copy_from_slice(&one[0][..cols]);
            }
            i += rows;
            continue;
        }
        #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
        {
            if cols == NR {
                let a_slice = &a[i * k..(i + rows) * k];
                let o_slice = &mut out[i * stride..];
                match rows {
                    3 => kernel_store::<3>(a_slice, k, panel, init, o_slice, stride),
                    2 => kernel_store::<2>(a_slice, k, panel, init, o_slice, stride),
                    _ => kernel_store::<1>(a_slice, k, panel, init, o_slice, stride),
                }
                i += rows;
                continue;
            }
            for r in 0..rows {
                let mut one = [[0f32; NR]; 1];
                kernel::<1>(&a[(i + r) * k..(i + r + 1) * k], k, panel, init, &mut one);
                out[(i + r) * stride..(i + r) * stride + cols].copy_from_slice(&one[0][..cols]);
            }
            i += rows;
            continue;
        }
        #[cfg(not(any(target_arch = "aarch64", all(target_arch = "wasm32", target_feature = "simd128"))))]
        {
            if rows == MR {
                kernel::<MR>(&a[i * k..(i + MR) * k], k, panel, init, &mut tile);
            } else {
                for r in 0..rows {
                    let mut one = [[0f32; NR]; 1];
                    kernel::<1>(&a[(i + r) * k..(i + r + 1) * k], k, panel, init, &mut one);
                    tile[r] = one[0];
                }
            }
            for r in 0..rows {
                out[(i + r) * stride..(i + r) * stride + cols].copy_from_slice(&tile[r][..cols]);
            }
            i += rows;
        }
    }
}

/// WASM SIMD128 f32 micro-kernel storing directly to `out` with row stride `stride` (no stack round-trip).
#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
#[inline(always)]
#[allow(unsafe_code)]
fn kernel_store<const R: usize>(a: &[f32], k: usize, panel: &[f32], init: &[f32; NR], out: &mut [f32], stride: usize) {
    use core::arch::wasm32::*;
    assert!(a.len() >= R * k && panel.len() >= k * NR && (R == 0 || (R - 1) * stride + NR <= out.len()));
    // SAFETY: simd128 is enabled; slice lengths and output stride bounds are asserted above.
    unsafe {
        let i0 = v128_load(init.as_ptr() as *const v128);
        let i1 = v128_load(init.as_ptr().add(4) as *const v128);
        let i2 = v128_load(init.as_ptr().add(8) as *const v128);
        let i3 = v128_load(init.as_ptr().add(12) as *const v128);
        let mut acc = [[i0, i1, i2, i3]; R];
        let bp0 = panel.as_ptr();
        let ap0 = a.as_ptr();
        for p in 0..k {
            let bp = bp0.add(p * NR);
            let b0 = v128_load(bp as *const v128);
            let b1 = v128_load(bp.add(4) as *const v128);
            let b2 = v128_load(bp.add(8) as *const v128);
            let b3 = v128_load(bp.add(12) as *const v128);
            for r in 0..R {
                let x = f32x4_splat(*ap0.add(r * k + p));
                acc[r][0] = wasm::fmadd(x, b0, acc[r][0]);
                acc[r][1] = wasm::fmadd(x, b1, acc[r][1]);
                acc[r][2] = wasm::fmadd(x, b2, acc[r][2]);
                acc[r][3] = wasm::fmadd(x, b3, acc[r][3]);
            }
        }
        let op0 = out.as_mut_ptr();
        for r in 0..R {
            let op = op0.add(r * stride);
            v128_store(op as *mut v128, acc[r][0]);
            v128_store(op.add(4) as *mut v128, acc[r][1]);
            v128_store(op.add(8) as *mut v128, acc[r][2]);
            v128_store(op.add(12) as *mut v128, acc[r][3]);
        }
    }
}

/// WASM SIMD128 f32 micro-kernel: R rows x 16 columns (uses relaxed FMA when available).
#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
#[inline(always)]
#[allow(unsafe_code)]
fn kernel<const R: usize>(a: &[f32], k: usize, panel: &[f32], init: &[f32; NR], out: &mut [[f32; NR]; R]) {
    use core::arch::wasm32::*;
    assert!(a.len() >= R * k && panel.len() >= k * NR);
    // SAFETY: simd128 is enabled; slice lengths are asserted above.
    unsafe {
        let i0 = v128_load(init.as_ptr() as *const v128);
        let i1 = v128_load(init.as_ptr().add(4) as *const v128);
        let i2 = v128_load(init.as_ptr().add(8) as *const v128);
        let i3 = v128_load(init.as_ptr().add(12) as *const v128);
        let mut acc = [[i0, i1, i2, i3]; R];
        let bp0 = panel.as_ptr();
        let ap0 = a.as_ptr();
        for p in 0..k {
            let bp = bp0.add(p * NR);
            let b0 = v128_load(bp as *const v128);
            let b1 = v128_load(bp.add(4) as *const v128);
            let b2 = v128_load(bp.add(8) as *const v128);
            let b3 = v128_load(bp.add(12) as *const v128);
            for r in 0..R {
                let x = f32x4_splat(*ap0.add(r * k + p));
                acc[r][0] = wasm::fmadd(x, b0, acc[r][0]);
                acc[r][1] = wasm::fmadd(x, b1, acc[r][1]);
                acc[r][2] = wasm::fmadd(x, b2, acc[r][2]);
                acc[r][3] = wasm::fmadd(x, b3, acc[r][3]);
            }
        }
        for r in 0..R {
            let op = out[r].as_mut_ptr();
            v128_store(op as *mut v128, acc[r][0]);
            v128_store(op.add(4) as *mut v128, acc[r][1]);
            v128_store(op.add(8) as *mut v128, acc[r][2]);
            v128_store(op.add(12) as *mut v128, acc[r][3]);
        }
    }
}

/// out = init + rows(a) x panel, for R rows of `a` (each k long) and one panel of NR columns.
#[cfg(not(any(target_arch = "aarch64", all(target_arch = "wasm32", target_feature = "simd128"), all(target_arch = "arm", any(target_os = "android", target_os = "linux")))))]
#[inline(always)]
fn kernel<const R: usize>(a: &[f32], k: usize, panel: &[f32], init: &[f32; NR], out: &mut [[f32; NR]; R]) {
    let rows: [&[f32]; R] = core::array::from_fn(|r| &a[r * k..(r + 1) * k]);
    let mut acc = [*init; R];
    for (p, b) in panel[..k * NR].chunks_exact(NR).enumerate() {
        for r in 0..R {
            let x = rows[r][p];
            for l in 0..NR {
                acc[r][l] += x * b[l];
            }
        }
    }
    *out = acc;
}

/// ARMv7 NEON version: R x 16 accumulators in q registers (R <= 2: 8 accumulators + 4 panel vectors + 2 broadcasts = 14 of 16 q registers).
#[cfg(all(target_arch = "arm", any(target_os = "android", target_os = "linux")))]
#[inline(always)]
#[allow(unsafe_code)]
fn kernel<const R: usize>(a: &[f32], k: usize, panel: &[f32], init: &[f32; NR], out: &mut [[f32; NR]; R]) {
    const { assert!(NR == 16 && (R == 1 || R == 2)) };
    assert!(a.len() >= R * k && panel.len() >= k * NR);
    if k == 0 {
        *out = [*init; R];
        return;
    }
    // SAFETY: ARMv7 NEON is enabled; pointers stay inside the asserted slices.
    unsafe {
        if R == 2 {
            core::arch::asm!(
                "vld1.32 {{d0, d1, d2, d3}}, [{ip}]!",
                "vld1.32 {{d4, d5, d6, d7}}, [{ip}]",
                "vmov q4, q0",
                "vmov q5, q1",
                "vmov q6, q2",
                "vmov q7, q3",
                "2:",
                "vld1.32 {{d16, d17, d18, d19}}, [{bp}]!",
                "vld1.32 {{d20, d21, d22, d23}}, [{bp}]!",
                "vld1.32 {{d24[], d25[]}}, [{ap0}]!",
                "vld1.32 {{d26[], d27[]}}, [{ap1}]!",
                "vmla.f32 q0, q8, q12",
                "vmla.f32 q1, q9, q12",
                "vmla.f32 q2, q10, q12",
                "vmla.f32 q3, q11, q12",
                "vmla.f32 q4, q8, q13",
                "vmla.f32 q5, q9, q13",
                "vmla.f32 q6, q10, q13",
                "vmla.f32 q7, q11, q13",
                "subs {rem}, {rem}, #1",
                "bne 2b",
                "vst1.32 {{d0, d1, d2, d3}}, [{op0}]!",
                "vst1.32 {{d4, d5, d6, d7}}, [{op0}]",
                "vst1.32 {{d8, d9, d10, d11}}, [{op1}]!",
                "vst1.32 {{d12, d13, d14, d15}}, [{op1}]",
                ip = inout(reg) init.as_ptr() => _,
                bp = inout(reg) panel.as_ptr() => _,
                ap0 = inout(reg) a.as_ptr() => _,
                ap1 = inout(reg) a.as_ptr().add(k) => _,
                op0 = inout(reg) out[0].as_mut_ptr() => _,
                op1 = inout(reg) out[1].as_mut_ptr() => _,
                rem = inout(reg) k => _,
                out("q0") _, out("q1") _, out("q2") _, out("q3") _,
                out("q4") _, out("q5") _, out("q6") _, out("q7") _,
                out("q8") _, out("q9") _, out("q10") _, out("q11") _,
                out("q12") _, out("q13") _,
                options(nostack),
            );
        } else {
            core::arch::asm!(
                "vld1.32 {{d0, d1, d2, d3}}, [{ip}]!",
                "vld1.32 {{d4, d5, d6, d7}}, [{ip}]",
                "2:",
                "vld1.32 {{d16, d17, d18, d19}}, [{bp}]!",
                "vld1.32 {{d20, d21, d22, d23}}, [{bp}]!",
                "vld1.32 {{d24[], d25[]}}, [{ap0}]!",
                "vmla.f32 q0, q8, q12",
                "vmla.f32 q1, q9, q12",
                "vmla.f32 q2, q10, q12",
                "vmla.f32 q3, q11, q12",
                "subs {rem}, {rem}, #1",
                "bne 2b",
                "vst1.32 {{d0, d1, d2, d3}}, [{op0}]!",
                "vst1.32 {{d4, d5, d6, d7}}, [{op0}]",
                ip = inout(reg) init.as_ptr() => _,
                bp = inout(reg) panel.as_ptr() => _,
                ap0 = inout(reg) a.as_ptr() => _,
                op0 = inout(reg) out[0].as_mut_ptr() => _,
                rem = inout(reg) k => _,
                out("q0") _, out("q1") _, out("q2") _, out("q3") _,
                out("q8") _, out("q9") _, out("q10") _, out("q11") _,
                out("q12") _,
                options(nostack),
            );
        }
    }
}

/// NEON version: R x 16 accumulators in q registers, fused multiply-add (fmla by element).
#[cfg(target_arch = "aarch64")]
#[inline(always)]
#[allow(unsafe_code)]
fn kernel_acc<const R: usize>(a: &[f32], k: usize, panel: &[f32], init: &[f32; NR]) -> [[core::arch::aarch64::float32x4_t; 4]; R] {
    use core::arch::aarch64::{float32x4_t, vdupq_n_f32, vfmaq_f32, vfmaq_laneq_f32, vld1q_f32};
    const { assert!(NR == 16) };
    assert!(a.len() >= R * k && panel.len() >= k * NR);
    // SAFETY: NEON is mandatory on aarch64; every load stays inside the slices checked above
    // (row r reads a[r*k + p], p < k; panel reads panel[p*16 .. p*16+16], p < k).
    unsafe {
        let ip = init.as_ptr();
        let start: [float32x4_t; 4] = [vld1q_f32(ip), vld1q_f32(ip.add(4)), vld1q_f32(ip.add(8)), vld1q_f32(ip.add(12))];
        let mut acc = [start; R];
        let (ap, bp) = (a.as_ptr(), panel.as_ptr());
        let a_ptrs: [*const f32; R] = core::array::from_fn(|r| ap.add(r * k));
        // 4 k at a time: one load of each row's 4 values, used by lane (the same multiply-adds in the same order)
        macro_rules! step {
            ($l:literal, $p:expr, $av:expr) => {
                let b = bp.add($p * NR);
                let (b0, b1, b2, b3) = (vld1q_f32(b), vld1q_f32(b.add(4)), vld1q_f32(b.add(8)), vld1q_f32(b.add(12)));
                for (acc, x) in acc.iter_mut().zip($av.iter()) {
                    acc[0] = vfmaq_laneq_f32::<$l>(acc[0], b0, *x);
                    acc[1] = vfmaq_laneq_f32::<$l>(acc[1], b1, *x);
                    acc[2] = vfmaq_laneq_f32::<$l>(acc[2], b2, *x);
                    acc[3] = vfmaq_laneq_f32::<$l>(acc[3], b3, *x);
                }
            };
        }
        let k4 = k / 4 * 4;
        let mut p = 0;
        while p < k4 {
            let av: [float32x4_t; R] = core::array::from_fn(|r| vld1q_f32(a_ptrs[r].add(p)));
            step!(0, p, av);
            step!(1, p + 1, av);
            step!(2, p + 2, av);
            step!(3, p + 3, av);
            p += 4;
        }
        for p in k4..k {
            let b = bp.add(p * NR);
            let (b0, b1, b2, b3) = (vld1q_f32(b), vld1q_f32(b.add(4)), vld1q_f32(b.add(8)), vld1q_f32(b.add(12)));
            for (r, acc) in acc.iter_mut().enumerate() {
                let x = vdupq_n_f32(*a_ptrs[r].add(p));
                acc[0] = vfmaq_f32(acc[0], b0, x);
                acc[1] = vfmaq_f32(acc[1], b1, x);
                acc[2] = vfmaq_f32(acc[2], b2, x);
                acc[3] = vfmaq_f32(acc[3], b3, x);
            }
        }
        acc
    }
}

#[cfg(target_arch = "aarch64")]
#[inline(always)]
#[allow(unsafe_code)]
fn kernel<const R: usize>(a: &[f32], k: usize, panel: &[f32], init: &[f32; NR], out: &mut [[f32; NR]; R]) {
    use core::arch::aarch64::vst1q_f32;
    let acc = kernel_acc::<R>(a, k, panel, init);
    // SAFETY: out has R rows of NR=16 floats.
    unsafe {
        for (o, acc) in out.iter_mut().zip(&acc) {
            for (j, v) in acc.iter().enumerate() {
                vst1q_f32(o.as_mut_ptr().add(4 * j), *v);
            }
        }
    }
}

#[cfg(target_arch = "aarch64")]
#[inline(always)]
#[allow(unsafe_code)]
fn kernel_store<const R: usize>(a: &[f32], k: usize, panel: &[f32], init: &[f32; NR], out: &mut [f32], stride: usize) {
    use core::arch::aarch64::vst1q_f32;
    assert!(out.len() >= (R - 1) * stride + NR);
    let acc = kernel_acc::<R>(a, k, panel, init);
    // SAFETY: out has at least (R - 1) * stride + NR floats (asserted).
    unsafe {
        let op = out.as_mut_ptr();
        for (r, acc) in acc.iter().enumerate() {
            let row = op.add(r * stride);
            vst1q_f32(row, acc[0]);
            vst1q_f32(row.add(4), acc[1]);
            vst1q_f32(row.add(8), acc[2]);
            vst1q_f32(row.add(12), acc[3]);
        }
    }
}

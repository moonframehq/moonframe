/// How `Quant` multiplies, picked once from the CPU.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(dead_code)] // each target builds only its own paths
pub enum Path {
    /// Weights widened to f32, float micro-kernel (exact; no activation quantization).
    F32,
    /// Portable integer arithmetic (to check accuracy off-device).
    Scalar,
    /// aarch64 without the dot-product extension: smull + sadalp.
    Neon,
    /// aarch64 `sdot` (ARMv8.2 dotprod).
    Dot,
    /// aarch64 `smmla` (ARMv8.6 i8mm).
    Mmla,
    /// wasm SIMD128: widening multiplies (`i16x8.extmul_*_i8x16_s`).
    Wasm,
    /// x86-64 AVX / AVX2 (`vpmaddubsw`), AVX-VNNI or AVX-512 VNNI (`vpdpbusd`): `IntX86`.
    X86,
}

/// Row pairs per kernel call at most (i8mm: 4, the others 2).
const RPMAX: usize = 4;

/// Lanes of a 2 x 2 result block (row offset, output offset), the `smmla` order: every pair-layout kernel hands it back.
const MMLA_LANES: [(usize, usize); 4] = [(0, 0), (0, 1), (1, 0), (1, 1)];

/// The integer kernel of this CPU. std builds: TINYASR_KERNEL=f32|scalar|neon|dot|i8mm forces one (for tests;
/// one the CPU lacks is ignored); INT8_DOT=0 is TINYASR_KERNEL=f32.
pub fn path() -> Path {
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    return Path::Wasm;
    #[cfg(all(target_arch = "aarch64", feature = "std"))]
    {
        static P: std::sync::OnceLock<Path> = std::sync::OnceLock::new();
        *P.get_or_init(|| {
            let mmla = std::arch::is_aarch64_feature_detected!("i8mm");
            let dot = std::arch::is_aarch64_feature_detected!("dotprod");
            if std::env::var("INT8_DOT").is_ok_and(|v| v == "0") {
                return Path::F32;
            }
            match std::env::var("TINYASR_KERNEL").as_deref() {
                Ok("f32") => return Path::F32,
                Ok("scalar") => return Path::Scalar,
                Ok("neon") => return Path::Neon,
                Ok("dot") if dot => return Path::Dot,
                Ok("i8mm") if mmla && dot => return Path::Mmla,
                _ => {}
            }
            // On Apple Silicon, sdot matches smmla's peak int8 MACs/cycle without row-pair interleaving or m=1 waste.
            if mmla && dot && !cfg!(target_vendor = "apple") {
                Path::Mmla
            } else if dot {
                Path::Dot
            } else {
                Path::Neon
            }
        })
    }
    #[cfg(all(target_arch = "aarch64", not(feature = "std")))]
    {
        // 0 not known yet, else Path as u8 + 1
        use core::sync::atomic::{AtomicU8, Ordering};
        static P: AtomicU8 = AtomicU8::new(0);
        let v = P.load(Ordering::Relaxed);
        if v != 0 {
            return [Path::F32, Path::Scalar, Path::Neon, Path::Dot, Path::Mmla, Path::Wasm, Path::X86][v as usize - 1];
        }
        let (mmla, dot) = cpu_features();
        let p = if mmla && dot && !cfg!(target_vendor = "apple") {
            Path::Mmla
        } else if dot {
            Path::Dot
        } else {
            Path::Neon
        };
        P.store(p as u8 + 1, Ordering::Relaxed);
        p
    }
    #[cfg(all(target_arch = "arm", any(target_os = "android", target_os = "linux"), feature = "std"))]
    {
        static P: std::sync::OnceLock<Path> = std::sync::OnceLock::new();
        *P.get_or_init(|| {
            if std::env::var("INT8_DOT").is_ok_and(|v| v == "0") {
                return Path::F32;
            }
            match std::env::var("TINYASR_KERNEL").as_deref() {
                Ok("f32") => Path::F32,
                Ok("scalar") => Path::Scalar,
                _ => Path::Neon,
            }
        })
    }
    #[cfg(all(target_arch = "arm", any(target_os = "android", target_os = "linux"), not(feature = "std")))]
    return Path::Neon;
    #[cfg(not(any(target_arch = "aarch64", all(target_arch = "arm", any(target_os = "android", target_os = "linux")), all(target_arch = "wasm32", target_feature = "simd128"))))]
    {
        // the integer arithmetic of the ARM kernels: x86-64 with AVX by default (its own kernels, the same results),
        // TINYASR_INT8=scalar (portable); TINYASR_INT8=0 or no AVX: f32
        #[cfg(feature = "std")]
        {
            static P: std::sync::OnceLock<Path> = std::sync::OnceLock::new();
            *P.get_or_init(|| match std::env::var("TINYASR_INT8").as_deref() {
                Ok("0") => Path::F32,
                Ok("scalar") => Path::Scalar,
                #[cfg(target_arch = "x86_64")]
                _ if x86() >= X86::Avx => Path::X86,
                Ok("1") => Path::Scalar,
                _ => Path::F32,
            })
        }
        #[cfg(not(feature = "std"))]
        {
            #[cfg(target_arch = "x86_64")]
            if x86() >= X86::Avx {
                return Path::X86;
            }
            Path::F32
        }
    }
}

/// Whether the CPU has i8mm (with dotprod).
#[cfg(target_arch = "aarch64")]
fn has_i8mm() -> bool {
    #[cfg(feature = "std")]
    return std::arch::is_aarch64_feature_detected!("i8mm") && std::arch::is_aarch64_feature_detected!("dotprod");
    #[cfg(not(feature = "std"))]
    {
        let (mmla, dot) = cpu_features();
        mmla && dot
    }
}

/// (i8mm, dotprod) without std: what the kernel reports (Linux, Android: auxiliary vector), sysctl (Apple), else what
/// the build targets.
#[cfg(all(target_arch = "aarch64", not(feature = "std")))]
#[allow(unsafe_code)]
fn cpu_features() -> (bool, bool) {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        unsafe extern "C" {
            fn getauxval(t: core::ffi::c_ulong) -> core::ffi::c_ulong;
        }
        const AT_HWCAP: core::ffi::c_ulong = 16;
        const AT_HWCAP2: core::ffi::c_ulong = 26;
        const HWCAP_ASIMDDP: core::ffi::c_ulong = 1 << 20;
        const HWCAP2_I8MM: core::ffi::c_ulong = 1 << 13;
        // SAFETY: getauxval only reads the auxiliary vector.
        let (h1, h2) = unsafe { (getauxval(AT_HWCAP), getauxval(AT_HWCAP2)) };
        (cfg!(target_feature = "i8mm") || h2 & HWCAP2_I8MM != 0, cfg!(target_feature = "dotprod") || h1 & HWCAP_ASIMDDP != 0)
    }
    #[cfg(target_vendor = "apple")]
    {
        unsafe extern "C" {
            fn sysctlbyname(name: *const core::ffi::c_char, old: *mut core::ffi::c_void, oldlen: *mut usize, new: *const core::ffi::c_void, newlen: usize) -> i32;
        }
        let has = |name: &core::ffi::CStr| {
            let mut v: u32 = 0;
            let mut n = core::mem::size_of::<u32>();
            // SAFETY: v holds n bytes; sysctlbyname writes at most n.
            let r = unsafe { sysctlbyname(name.as_ptr(), &mut v as *mut u32 as *mut core::ffi::c_void, &mut n, core::ptr::null(), 0) };
            r == 0 && v != 0
        };
        (cfg!(target_feature = "i8mm") || has(c"hw.optional.arm.FEAT_I8MM"), cfg!(target_feature = "dotprod") || has(c"hw.optional.arm.FEAT_DotProd"))
    }
    #[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
    {
        (cfg!(target_feature = "i8mm"), cfg!(target_feature = "dotprod"))
    }
}

/// Integer weights (n x k, PyTorch Linear layout), packed as described above.
pub struct Quant {
    pub n: usize,
    pub k: usize,
    group: usize,
    int4: bool,
    lay: Lay,
    w: Vec<u8>,   // ceil(n / 8) panels of k * 8 (int8) or k * 4 (int4) bytes
    s: Vec<f32>, // ceil(n / 8) panels x k / group groups x 8 scales
}

/// The weight layout, chosen at load for the path that multiplies it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Lay {
    /// Panels of 8 outputs in pairs (`smmla`, plain NEON, wasm, portable).
    Pair,
    /// Panels of 8 outputs, 4 outputs x 4 k per vector (`sdot` by element).
    Dot4,
}

impl Lay {
    /// Outputs per panel.
    fn width(self) -> usize {
        8
    }
}

/// Where weight (output o of a panel, k index kk) is in the panel: (byte, in the high nibble) - int4: nibbles.
#[inline(always)]
fn place(lay: Lay, int4: bool, o: usize, kk: usize) -> (usize, bool) {
    match (lay, int4) {
        (Lay::Pair, false) => ((o / 2) * 16 + (o % 2) * 8 + (kk / 8) * 64 + kk % 8, false),
        (Lay::Pair, true) => ((o / 2) * 16 + (o % 2) * 8 + (kk / 16) * 64 + kk % 8, (kk / 8) % 2 == 1),
        (Lay::Dot4, false) => ((kk / 4) * 32 + (o / 4) * 16 + (o % 4) * 4 + kk % 4, false),
        (Lay::Dot4, true) => ((kk / 8) * 32 + (o / 4) * 16 + (o % 4) * 4 + kk % 4, (kk / 4) % 2 == 1),
    }
}

/// Activations quantized to int8 per row and per group, rows interleaved in pairs (see above).
struct Act {
    q: Vec<i8>,   // ceil(m / 2) pairs x 2k
    s: Vec<f32>, // pairs x k / group x 4: the scale of each lane of a 2 x 2 block (the row's part of it)
}

impl Quant {
    /// From codes (int8 values, or int4 in -8..=7) and the scale of each (row, group); `group` divides k and is a
    /// multiple of 16.
    pub fn new(n: usize, k: usize, group: usize, int4: bool, code: impl Fn(usize, usize) -> i8, scale: impl Fn(usize, usize) -> f32) -> Quant {
        let lay = if path() == Path::Dot { Lay::Dot4 } else { Lay::Pair };
        Quant::with_layout(n, k, group, int4, lay, code, scale)
    }

    /// `lay`: the layout of the path that will multiply it.
    fn with_layout(n: usize, k: usize, group: usize, int4: bool, lay: Lay, code: impl Fn(usize, usize) -> i8, scale: impl Fn(usize, usize) -> f32) -> Quant {
        assert!(n > 0 && group > 0 && group % 16 == 0 && k % group == 0);
        let wd = lay.width();
        let pb = k * wd / if int4 { 2 } else { 1 };
        let ng = k / group;
        let np = n.div_ceil(wd);
        let mut w = vec![0u8; np * pb];
        let mut s = crate::pool::zeros(np * ng * wd);
        for j in 0..n {
            let (jp, o) = (j / wd, j % wd);
            for kk in 0..k {
                let v = code(j, kk);
                let (b, hi) = place(lay, int4, o, kk);
                if int4 {
                    debug_assert!((-8..=7).contains(&v));
                    let nib = v as u8 & 15;
                    w[jp * pb + b] |= if hi { nib << 4 } else { nib };
                } else {
                    w[jp * pb + b] = v as u8;
                }
            }
            for c in 0..ng {
                s[(jp * ng + c) * wd + o] = scale(j, c) / if int4 { 16.0 } else { 1.0 };
            }
        }
        Quant { n, k, group, int4, lay, w, s }
    }

    fn panel_bytes(&self) -> usize {
        self.k * self.lay.width() / if self.int4 { 2 } else { 1 }
    }

    /// Weight (j, kk) as the kernels see it (int4: times 16) and its scale.
    fn at(&self, j: usize, kk: usize) -> (i8, f32) {
        let wd = self.lay.width();
        let (jp, o) = (j / wd, j % wd);
        let (b, hi) = place(self.lay, self.int4, o, kk);
        let b = self.w[jp * self.panel_bytes() + b];
        let v = if self.int4 { (if hi { b & 0xf0 } else { b << 4 }) as i8 } else { b as i8 };
        (v, self.s[(jp * (self.k / self.group) + kk / self.group) * wd + o])
    }

    /// out (m x n) = a (m x k) * W^T (+ bias).
    fn gemm(&self, a: &[f32], m: usize, bias: Option<&[f32]>) -> Vec<f32> {
        self.gemm_as(a, m, bias, false)
    }

    /// `gemm` with the activations at 16-bit precision, for layers where int8 activations would cost accuracy: every
    /// row x becomes two int8 rows, x ~ (255 hi + lo) * max / 32512 (`quant16`), multiplied by the same integer kernels
    /// (twice the work of `gemm`), and the two products are added. Integer paths only.
    fn gemm_wide(&self, a: &[f32], m: usize, bias: Option<&[f32]>) -> Vec<f32> {
        let n = self.n;
        let two = self.gemm_as(a, 2 * m, None, true);
        let mut out = crate::pool::any(m * n); // every value is written
        for (r, o) in out.chunks_exact_mut(n).enumerate() {
            let (hi, lo) = (&two[2 * r * n..(2 * r + 1) * n], &two[(2 * r + 1) * n..(2 * r + 2) * n]);
            match bias {
                Some(b) => o.iter_mut().zip(hi).zip(lo).zip(b).for_each(|(((o, h), l), b)| *o = h + l + b),
                None => o.iter_mut().zip(hi).zip(lo).for_each(|((o, h), l)| *o = h + l),
            }
        }
        crate::pool::give(two);
        out
    }

    /// `gemm` of m rows; `wide`: they are the m / 2 rows of `a` as (hi, lo) pairs of int8 rows (`gemm_wide`).
    fn gemm_as(&self, a: &[f32], m: usize, bias: Option<&[f32]>, wide: bool) -> Vec<f32> {
        let per = if wide { 2 } else { 1 }; // rows of the product per row of `a`
        assert!(m % per == 0 && a.len() >= m / per * self.k);
        let a = &a[..m / per * self.k];
        let path = path();
        assert!(!wide || !matches!(path, Path::F32 | Path::X86), "16-bit activations: integer kernels only");
        if !matches!(path, Path::F32 | Path::X86) && self.lay == Lay::Dot4 {
            return self.gemm4(a, m, bias, wide);
        }
        let mut out = crate::pool::any(m * self.n); // every value is written (blocks of rows, or groups of columns)
        if path == Path::F32 {
            #[cfg(target_arch = "x86_64")]
            if m <= SMALL && x86() >= X86::Avx2 {
                self.gemm_small(a, m, bias, &mut out);
                return out;
            }
            blocked(a, self, bias, &mut out);
            return out;
        }
        #[cfg(target_arch = "x86_64")]
        if path == Path::X86 {
            self.gemm_x86(a, m, bias, &mut out);
            return out;
        }
        // the pair layout's own kernels (its layout follows the path; the others meet it only in tests)
        #[cfg(target_arch = "aarch64")]
        let path = match path {
            Path::Dot if has_i8mm() => Path::Mmla,
            Path::Dot => Path::Neon,
            p => p,
        };
        let (n, k, g) = (self.n, self.k, self.group);
        let pairs = m.div_ceil(2);
        let np = n.div_ceil(8);
        static ZERO_BIAS: [f32; 4096] = [0.0; 4096];
        let zero = if bias.is_some() || np * 8 <= ZERO_BIAS.len() { Vec::new() } else { crate::pool::zeros(np * 8) };
        let bias = bias.unwrap_or(if zero.is_empty() { &ZERO_BIAS[..np * 8] } else { &zero });
        let work = m * n * k;
        const MBP: usize = 16; // row pairs per cache block (32 rows: 16 KiB of activations at k = 512)
        let mbp = crate::par::block_rows(2 * pairs, 2 * MBP) / 2;
        let threads = crate::par::threads();
        if threads > 1 && pairs.div_ceil(mbp) < 2 * threads && np >= 2 * threads && work >= crate::par::MIN_WORK {
            // few rows (streaming chunks, decoding): groups of output panels instead, one task each, into their own
            // columns
            let act = if wide { pack_act16(a, m / 2, k, g) } else { pack_act(a, m, k, g) };
            let pg = np.div_ceil(4 * threads);
            let parts = crate::par::map(np.div_ceil(pg), work, |grp| {
                let (jp0, jp1) = (grp * pg, (grp * pg + pg).min(np));
                let w = (jp1 - jp0) * 8;
                let mut o = vec![0f32; m * w];
                self.block(path, &act, 0, pairs, m, jp0, jp1, bias, &mut o, 0, jp0 * 8, w);
                o
            });
            for (grp, o) in parts.iter().enumerate() {
                let j0 = grp * pg * 8;
                let w = o.len() / m;
                let c = w.min(n - j0);
                for r in 0..m {
                    out[r * n + j0..r * n + j0 + c].copy_from_slice(&o[r * w..r * w + c]);
                }
            }
            crate::pool::give_i8(act.q);
            crate::pool::give(act.s);
            if !zero.is_empty() {
                crate::pool::give(zero);
            }
            return out;
        }
        // blocks of row pairs are independent: one task each, which quantizes its own rows
        crate::par::chunks_mut(&mut out, 2 * mbp * n, work, |blk, out| {
            let (p0, r0) = (blk * mbp, 2 * blk * mbp); // first pair, first row of the block
            let rows = out.len() / n;
            let act = if wide { pack_act16(&a[r0 / 2 * k..(r0 + rows) / 2 * k], rows / 2, k, g) } else { pack_act(&a[r0 * k..(r0 + rows) * k], rows, k, g) };
            self.block(path, &act, p0, (p0 + mbp).min(pairs), m, 0, np, bias, out, r0, 0, n);
            crate::pool::give_i8(act.q);
            crate::pool::give(act.s);
        });
        if !zero.is_empty() {
            crate::pool::give(zero);
        }
        out
    }

    /// The f32 product for few rows, the weights widened in registers (x86-64 AVX2 / AVX-512): groups of output panels,
    /// one task each, into their own columns. The same bits as `blocked`.
    #[cfg(target_arch = "x86_64")]
    fn gemm_small(&self, a: &[f32], m: usize, bias: Option<&[f32]>, out: &mut [f32]) {
        let (n, k) = (self.n, self.k);
        let np = n.div_ceil(8);
        // bias per output, padded to whole pairs of panels
        let mut init = vec![0f32; np.div_ceil(2) * 16];
        if let Some(b) = bias {
            init[..n].copy_from_slice(&b[..n]);
        }
        const PG: usize = 8; // panels per task (even)
        let lvl = x86();
        let cols = crate::par::map(np.div_ceil(PG), m * n * k, |grp| {
            let (jp0, jp1) = (grp * PG, (grp * PG + PG).min(np));
            let w = (jp1 - jp0).div_ceil(2) * 16;
            let mut o = vec![0f32; m * w];
            #[allow(unsafe_code)]
            // SAFETY: the level was detected on this CPU (`x86`).
            unsafe {
                if lvl == X86::Avx512 {
                    x86::quant_avx512(self, a, m, &init, jp0, jp1, &mut o, w)
                } else {
                    x86::quant_avx2(self, a, m, &init, jp0, jp1, &mut o, w)
                }
            }
            o
        });
        for (grp, o) in cols.iter().enumerate() {
            let j0 = grp * PG * 8;
            let w = o.len() / m;
            let c = w.min(n - j0);
            for r in 0..m {
                out[r * n + j0..r * n + j0 + c].copy_from_slice(&o[r * w..r * w + c]);
            }
        }
    }

    /// The integer product on x86-64 (`IntX86`): blocks of rows (each quantizes its own), or for few rows groups of
    /// output panels, one task each. The results of `tile_scalar` (exact integer sums, then the same float steps).
    #[cfg(target_arch = "x86_64")]
    fn gemm_x86(&self, a: &[f32], m: usize, bias: Option<&[f32]>, out: &mut [f32]) {
        let (n, k, g) = (self.n, self.k, self.group);
        let np = n.div_ceil(8);
        let mut init = vec![0f32; np * 8];
        if let Some(b) = bias {
            init[..n].copy_from_slice(&b[..n]);
        }
        let work = m * n * k;
        let kern = int_x86();
        const MBX: usize = 32; // rows per cache block
        let mb = crate::par::block_rows(m, MBX);
        let threads = crate::par::threads();
        if threads > 1 && m.div_ceil(mb) < 2 * threads && np >= 2 * threads && work >= crate::par::MIN_WORK {
            let act = ActX::new(a, m, k, g);
            let pg = np.div_ceil(4 * threads);
            assert!(out.len() >= m * n);
            // every task writes its own columns of out
            struct Out(*mut f32);
            // SAFETY: the tasks write disjoint columns, and out outlives them (`map` returns when all are done).
            #[allow(unsafe_code)]
            unsafe impl Sync for Out {}
            let o = Out(out.as_mut_ptr());
            crate::par::map(np.div_ceil(pg), work, |grp| {
                let (jp0, jp1) = (grp * pg, (grp * pg + pg).min(np));
                let o = &o;
                // SAFETY: columns jp0 * 8.. (up to n) of the m rows of out (asserted), this task's alone.
                #[allow(unsafe_code)]
                unsafe { x86::int_raw(kern, self, &act, &init, jp0, jp1, ((jp1 - jp0) * 8).min(n - jp0 * 8), o.0.add(jp0 * 8), n) }
            });
            return;
        }
        crate::par::chunks_mut(out, mb * n, work, |blk, out| {
            let (r0, rows) = (blk * mb, out.len() / n);
            let act = ActX::new(&a[r0 * k..(r0 + rows) * k], rows, k, g);
            x86::int(kern, self, &act, &init, 0, np, n, out, n);
        });
    }

    /// Row pairs p0..p1 x output panels jp0..jp1 into `out` (row r, column j at (r - r0) * stride + j - c0). `act`
    /// holds the rows from pair p0 on; `m`: all rows of the product.
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    fn block(&self, path: Path, act: &Act, p0: usize, p1: usize, m: usize, jp0: usize, jp1: usize, bias: &[f32], out: &mut [f32], r0: usize, c0: usize, stride: usize) {
        let (n, k, g) = (self.n, self.k, self.group);
        let ng = k / g;
        let pb = self.panel_bytes();
        let mut jp = jp0;
        #[cfg(target_arch = "aarch64")]
        #[allow(unsafe_code)]
        if path == Path::Mmla && (p1 - p0 == 1 || p1 - p0 == 2) && (2 * p1) <= m && g % 16 == 0 && k % g == 0 {
            let pairs = p1 - p0;
            let o0 = (2 * p0 - r0) * stride - c0;
            assert!(act.q.len() >= pairs * 2 * k && act.s.len() >= pairs * ng * 4);
            while jp + 2 <= jp1 && (jp + 2) * 8 <= n {
                let j0 = jp * 8;
                let w0 = &self.w[jp * pb..(jp + 1) * pb];
                let w1 = &self.w[(jp + 1) * pb..(jp + 2) * pb];
                let sw0 = &self.s[jp * ng * 8..(jp + 1) * ng * 8];
                let sw1 = &self.s[(jp + 1) * ng * 8..(jp + 2) * ng * 8];
                assert!(o0 + j0 + (2 * pairs - 1) * stride + 16 <= out.len());
                assert!(w0.len() >= k * if self.int4 { 4 } else { 8 } && w1.len() >= k * if self.int4 { 4 } else { 8 });
                assert!(sw0.len() >= ng * 8 && sw1.len() >= ng * 8);
                // SAFETY: all slices and bounds are asserted above; i8mm is enabled on Path::Mmla.
                unsafe {
                    let op = out[o0 + j0..].as_mut_ptr();
                    let bp = bias[j0..].as_ptr();
                    for pp in 0..pairs {
                        let qa = act.q.as_ptr().add(pp * 2 * k);
                        let sa = act.s.as_ptr().add(pp * ng * 4);
                        let opp = op.add(2 * pp * stride);
                        if self.int4 {
                            neon::panel_mm2::<true>(qa, sa, w0.as_ptr(), w1.as_ptr(), sw0.as_ptr(), sw1.as_ptr(), ng, g, bp, opp, stride);
                        } else {
                            neon::panel_mm2::<false>(qa, sa, w0.as_ptr(), w1.as_ptr(), sw0.as_ptr(), sw1.as_ptr(), ng, g, bp, opp, stride);
                        }
                    }
                }
                jp += 2;
            }
        }
        while jp < jp1 {
            let w = &self.w[jp * pb..(jp + 1) * pb];
            let sw = &self.s[jp * ng * 8..(jp + 1) * ng * 8];
            let j0 = jp * 8;
            #[cfg(target_arch = "aarch64")]
            #[allow(unsafe_code)]
            if path == Path::Mmla {
                // a whole panel of whole row pairs: sums + bias straight into `out`; an odd last row or the last,
                // narrower panel through `part`
                let pairs = p1 - p0;
                let (rows, cols) = ((2 * p1).min(m) - 2 * p0, 8.min(n - j0));
                let direct = rows == 2 * pairs && cols == 8;
                let mut b8 = [0f32; 8];
                b8[..cols].copy_from_slice(&bias[j0..j0 + cols]);
                let mut part_stk = [0f32; 256];
                let mut part_vec = if direct || pairs * 16 <= part_stk.len() { Vec::new() } else { vec![0f32; pairs * 16] };
                let part: &mut [f32] = if direct {
                    &mut []
                } else if part_vec.is_empty() {
                    &mut part_stk[..pairs * 16]
                } else {
                    &mut part_vec
                };
                let o0 = (2 * p0 - r0) * stride + j0 - c0;
                let (op, st) = if direct { (out[o0..].as_mut_ptr(), stride) } else { (part.as_mut_ptr(), 8) };
                assert!(!direct || pairs == 0 || o0 + (rows - 1) * stride + 8 <= out.len());
                assert!(act.q.len() >= pairs * 2 * k && act.s.len() >= pairs * ng * 4 && w.len() >= k * if self.int4 { 4 } else { 8 } && sw.len() >= ng * 8);
                assert!(g % 16 == 0 && k % g == 0);
                // SAFETY: the path was picked for this CPU's features (`path`); `pairs` row pairs of 2k codes and of
                // ng x 4 scales in act, the panel's weights and scales, 8 bias values and 2 * pairs rows of 8 outputs
                // `st` apart from op (asserted).
                unsafe {
                    if self.int4 {
                        neon::panel_mm::<true>(act.q.as_ptr(), act.s.as_ptr(), pairs, w.as_ptr(), sw.as_ptr(), k, ng, g, b8.as_ptr(), op, st)
                    } else {
                        neon::panel_mm::<false>(act.q.as_ptr(), act.s.as_ptr(), pairs, w.as_ptr(), sw.as_ptr(), k, ng, g, b8.as_ptr(), op, st)
                    }
                }
                for (r, p) in part.chunks_exact(8).take(rows).enumerate() {
                    out[o0 + r * stride..o0 + r * stride + cols].copy_from_slice(&p[..cols]);
                }
                jp += 1;
                continue;
            }
            let mut p = p0;
            while p < p1 {
                let rp = if path == Path::Mmla && p1 - p >= 4 { 4 } else if p1 - p >= 2 { 2 } else { 1 };
                let (a, sa) = (&act.q[(p - p0) * 2 * k..(p - p0 + rp) * 2 * k], &act.s[(p - p0) * ng * 4..(p - p0 + rp) * ng * 4]);
                let mut t = [[[0f32; 4]; 4]; RPMAX];
                tile(path, rp, self.int4, a, sa, w, sw, k, g, &mut t);
                for (r, t) in t.iter().enumerate().take(rp) {
                    let rr = 2 * (p + r);
                    if rr + 2 <= m && j0 + 8 <= n {
                        // whole block: row rr is lanes 0, 1 of every pair, row rr + 1 lanes 2, 3
                        let b = &bias[j0..j0 + 8];
                        #[cfg(target_arch = "aarch64")]
                        #[allow(unsafe_code)]
                        {
                            use core::arch::aarch64::*;
                            let o0 = (rr - r0) * stride + j0 - c0;
                            assert!(o0 + stride + 8 <= out.len());
                            // SAFETY: NEON is mandatory on aarch64; t[pp] holds 4 floats, b 8, and rows rr, rr + 1 of
                            // out 8 each from o0 (asserted). The same sums as below.
                            unsafe {
                                let tv: [float32x4_t; 4] = core::array::from_fn(|pp| vld1q_f32(t[pp].as_ptr()));
                                let (b0, b1) = (vld1q_f32(b.as_ptr()), vld1q_f32(b.as_ptr().add(4)));
                                let op = out.as_mut_ptr().add(o0);
                                vst1q_f32(op, vaddq_f32(vcombine_f32(vget_low_f32(tv[0]), vget_low_f32(tv[1])), b0));
                                vst1q_f32(op.add(4), vaddq_f32(vcombine_f32(vget_low_f32(tv[2]), vget_low_f32(tv[3])), b1));
                                vst1q_f32(op.add(stride), vaddq_f32(vcombine_f32(vget_high_f32(tv[0]), vget_high_f32(tv[1])), b0));
                                vst1q_f32(op.add(stride + 4), vaddq_f32(vcombine_f32(vget_high_f32(tv[2]), vget_high_f32(tv[3])), b1));
                            }
                        }
                        #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
                        #[allow(unsafe_code)]
                        {
                            use core::arch::wasm32::*;
                            let o0 = (rr - r0) * stride + j0 - c0;
                            assert!(o0 + stride + 8 <= out.len());
                            // SAFETY: simd128 is enabled; t holds 4x4 floats, b holds 8, out bounds asserted.
                            unsafe {
                                let t0 = v128_load(t[0].as_ptr() as *const v128);
                                let t1 = v128_load(t[1].as_ptr() as *const v128);
                                let t2 = v128_load(t[2].as_ptr() as *const v128);
                                let t3 = v128_load(t[3].as_ptr() as *const v128);
                                let b0 = v128_load(b.as_ptr() as *const v128);
                                let b1 = v128_load(b.as_ptr().add(4) as *const v128);
                                let op = out.as_mut_ptr().add(o0);
                                v128_store(op as *mut v128, f32x4_add(i64x2_shuffle::<0, 2>(t0, t1), b0));
                                v128_store(op.add(4) as *mut v128, f32x4_add(i64x2_shuffle::<0, 2>(t2, t3), b1));
                                v128_store(op.add(stride) as *mut v128, f32x4_add(i64x2_shuffle::<1, 3>(t0, t1), b0));
                                v128_store(op.add(stride + 4) as *mut v128, f32x4_add(i64x2_shuffle::<1, 3>(t2, t3), b1));
                            }
                        }
                        #[cfg(not(any(target_arch = "aarch64", all(target_arch = "wasm32", target_feature = "simd128"))))]
                        for h in 0..2 {
                            let o0 = (rr + h - r0) * stride + j0 - c0;
                            let o = &mut out[o0..o0 + 8];
                            for pp in 0..4 {
                                o[2 * pp] = t[pp][2 * h] + b[2 * pp];
                                o[2 * pp + 1] = t[pp][2 * h + 1] + b[2 * pp + 1];
                            }
                        }
                        continue;
                    }
                    for (pp, t) in t.iter().enumerate() {
                        for (lane, &(ri, oi)) in MMLA_LANES.iter().enumerate() {
                            let (row, o) = (rr + ri, j0 + 2 * pp + oi);
                            if row < m && o < n {
                                out[(row - r0) * stride + o - c0] = t[lane] + bias[o];
                            }
                        }
                    }
                }
                p += rp;
            }
            jp += 1;
        }
    }
}

impl Quant {
    /// `gemm` for the `sdot` layout: blocks of rows (or, few rows, groups of output panels), one task each.
    #[inline(never)]
    fn gemm4(&self, a: &[f32], m: usize, bias: Option<&[f32]>, wide: bool) -> Vec<f32> {
        let (n, k, g) = (self.n, self.k, self.group);
        let np = n.div_ceil(8);
        static ZERO_BIAS: [f32; 4096] = [0.0; 4096];
        let zero = if bias.is_some() || np * 8 <= ZERO_BIAS.len() { Vec::new() } else { crate::pool::zeros(np * 8) };
        let bias = bias.unwrap_or(if zero.is_empty() { &ZERO_BIAS[..np * 8] } else { &zero });
        let mut out = crate::pool::any(m * n); // every value is written
        let work = m * n * k;
        let mb = crate::par::block_rows(m, 32);
        let threads = crate::par::threads();
        if threads > 1 && m.div_ceil(mb) < 2 * threads && np >= 2 * threads && work >= crate::par::MIN_WORK {
            let (q, sa) = if wide { pack_rows16(a, m / 2, k, g) } else { pack_rows(a, m, k, g) };
            let pg = np.div_ceil(4 * threads);
            let parts = crate::par::map(np.div_ceil(pg), work, |grp| {
                let (jp0, jp1) = (grp * pg, (grp * pg + pg).min(np));
                let w = (jp1 - jp0) * 8;
                let mut o = vec![0f32; m * w];
                self.block4(&q, &sa, m, jp0, jp1, bias, &mut o, jp0 * 8, w);
                o
            });
            for (grp, o) in parts.iter().enumerate() {
                let j0 = grp * pg * 8;
                let w = o.len() / m;
                let c = w.min(n - j0);
                for r in 0..m {
                    out[r * n + j0..r * n + j0 + c].copy_from_slice(&o[r * w..r * w + c]);
                }
            }
            crate::pool::give_i8(q);
            crate::pool::give(sa);
            if !zero.is_empty() {
                crate::pool::give(zero);
            }
            return out;
        }
        crate::par::chunks_mut(&mut out, mb * n, work, |blk, out| {
            let (r0, rows) = (blk * mb, out.len() / n);
            let (q, sa) = if wide { pack_rows16(&a[r0 / 2 * k..(r0 + rows) / 2 * k], rows / 2, k, g) } else { pack_rows(&a[r0 * k..(r0 + rows) * k], rows, k, g) };
            self.block4(&q, &sa, rows, 0, np, bias, out, 0, n);
            crate::pool::give_i8(q);
            crate::pool::give(sa);
        });
        if !zero.is_empty() {
            crate::pool::give(zero);
        }
        out
    }

    /// `rows` activation rows (`q`, `sa`) x output panels jp0..jp1 into `out` (row r, column j at r * stride + j - c0).
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    fn block4(&self, q: &[i8], sa: &[f32], rows: usize, jp0: usize, jp1: usize, bias: &[f32], out: &mut [f32], c0: usize, stride: usize) {
        let (n, k, g) = (self.n, self.k, self.group);
        let ng = k / g;
        let pb = self.panel_bytes();
        assert!(q.len() >= rows * k && sa.len() >= rows * ng && g % 16 == 0);
        let mut jp = jp0;
        #[cfg(target_arch = "aarch64")]
        #[allow(unsafe_code)]
        if (rows == 1 || rows == 2) && k % g == 0 {
            while jp + 2 <= jp1 && (jp + 2) * 8 <= n {
                let w0 = &self.w[jp * pb..(jp + 1) * pb];
                let w1 = &self.w[(jp + 1) * pb..(jp + 2) * pb];
                let sw0 = &self.s[jp * ng * 8..(jp + 1) * ng * 8];
                let sw1 = &self.s[(jp + 1) * ng * 8..(jp + 2) * ng * 8];
                let j0 = jp * 8;
                assert!((rows - 1) * stride + j0 - c0 + 16 <= out.len());
                assert!(w0.len() >= k * if self.int4 { 4 } else { 8 } && w1.len() >= k * if self.int4 { 4 } else { 8 });
                assert!(sw0.len() >= ng * 8 && sw1.len() >= ng * 8);
                // SAFETY: all slices and bounds are asserted above; dotprod is enabled on this path.
                unsafe {
                    let op = out[j0 - c0..].as_mut_ptr();
                    let bp = bias[j0..].as_ptr();
                    match (self.int4, rows) {
                        (true, 1) => neon::dot4_2p::<1, true>(q.as_ptr(), sa.as_ptr(), w0.as_ptr(), w1.as_ptr(), sw0.as_ptr(), sw1.as_ptr(), k, ng, g, bp, op, stride),
                        (true, _) => neon::dot4_2p::<2, true>(q.as_ptr(), sa.as_ptr(), w0.as_ptr(), w1.as_ptr(), sw0.as_ptr(), sw1.as_ptr(), k, ng, g, bp, op, stride),
                        (false, 1) => neon::dot4_2p::<1, false>(q.as_ptr(), sa.as_ptr(), w0.as_ptr(), w1.as_ptr(), sw0.as_ptr(), sw1.as_ptr(), k, ng, g, bp, op, stride),
                        (false, _) => neon::dot4_2p::<2, false>(q.as_ptr(), sa.as_ptr(), w0.as_ptr(), w1.as_ptr(), sw0.as_ptr(), sw1.as_ptr(), k, ng, g, bp, op, stride),
                    }
                }
                jp += 2;
            }
        }
        while jp < jp1 {
            let w = &self.w[jp * pb..(jp + 1) * pb];
            let sw = &self.s[jp * ng * 8..(jp + 1) * ng * 8];
            let j0 = jp * 8;
            let cols = 8.min(n - j0);
            #[cfg(target_arch = "aarch64")]
            #[allow(unsafe_code)]
            {
                // a whole panel: every row's 8 sums + bias straight into `out`; the last, narrower one through `part`
                let mut b8 = [0f32; 8];
                b8[..cols].copy_from_slice(&bias[j0..j0 + cols]);
                let mut part_stk = [0f32; 256];
                let mut part_vec = if cols == 8 || rows * 8 <= part_stk.len() { Vec::new() } else { vec![0f32; rows * 8] };
                let part: &mut [f32] = if cols == 8 {
                    &mut []
                } else if part_vec.is_empty() {
                    &mut part_stk[..rows * 8]
                } else {
                    &mut part_vec
                };
                let (op, st) = if cols < 8 { (part.as_mut_ptr(), 8) } else { (out[j0 - c0..].as_mut_ptr(), stride) };
                assert!(cols < 8 || rows == 0 || (rows - 1) * stride + j0 - c0 + 8 <= out.len());
                assert!(w.len() >= k * if self.int4 { 4 } else { 8 } && sw.len() >= ng * 8 && k % g == 0);
                // SAFETY: the `sdot` layout is built only on the dotprod path (`Quant::new`); `rows` rows of k codes in
                // q and of ng scales in sa (asserted above the loop), the panel's weights and scales, 8 bias values and
                // rows of 8 outputs `st` apart from op (asserted here).
                unsafe {
                    if self.int4 {
                        neon::panel4::<true>(q.as_ptr(), sa.as_ptr(), rows, w.as_ptr(), sw.as_ptr(), k, ng, g, b8.as_ptr(), op, st)
                    } else {
                        neon::panel4::<false>(q.as_ptr(), sa.as_ptr(), rows, w.as_ptr(), sw.as_ptr(), k, ng, g, b8.as_ptr(), op, st)
                    }
                }
                for (r, p) in part.chunks_exact(8).enumerate() {
                    out[r * stride + j0 - c0..r * stride + j0 - c0 + cols].copy_from_slice(&p[..cols]);
                }
            }
            #[cfg(not(target_arch = "aarch64"))]
            {
                let mut r = 0;
                while r < rows {
                    let rr = 4.min(rows - r);
                    let mut t = [[0f32; 8]; 4];
                    tile4(rr, self.int4, &q[r * k..(r + rr) * k], &sa[r * ng..(r + rr) * ng], w, sw, k, g, &mut t);
                    for (i, t) in t.iter().enumerate().take(rr) {
                        let o = (r + i) * stride + j0 - c0;
                        for l in 0..cols {
                            out[o + l] = t[l] + bias[j0 + l];
                        }
                    }
                    r += rr;
                }
            }
            jp += 1;
        }
    }
}

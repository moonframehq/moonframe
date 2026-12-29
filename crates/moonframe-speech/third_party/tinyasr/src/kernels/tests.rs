#[cfg(test)]
mod tests {
    use super::*;

    fn rnd(seed: &mut u64) -> f32 {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((*seed >> 33) as f32 / (1u64 << 31) as f32) * 2.0 - 1.0
    }

    /// Every integer kernel this CPU has agrees with the f32 product of the dequantized weights (within int8
    /// activation rounding) and with the portable one (to float rounding).
    #[test]
    fn quant_kernels() {
        let mut seed = 1;
        for &(m, n, k, g, int4) in &[(1, 8, 64, 64, true), (5, 19, 128, 64, true), (33, 40, 512, 64, true), (3, 13, 512, 512, false), (36, 24, 96, 32, false), (2, 7, 32, 16, true)] {
            let codes: Vec<i8> = (0..n * k).map(|_| (rnd(&mut seed) * if int4 { 8.0 } else { 127.0 }).floor().clamp(if int4 { -8.0 } else { -127.0 }, if int4 { 7.0 } else { 127.0 }) as i8).collect();
            let scales: Vec<f32> = (0..n * k / g).map(|_| 0.01 + rnd(&mut seed).abs() * 0.05).collect();
            let q = Quant::with_layout(n, k, g, int4, Lay::Pair, |j, p| codes[j * k + p], |j, c| scales[j * (k / g) + c]);
            let a: Vec<f32> = (0..m * k).map(|_| rnd(&mut seed)).collect();
            let bias: Vec<f32> = (0..n).map(|_| rnd(&mut seed)).collect();
            let dense: Vec<f32> = (0..n * k).map(|i| codes[i] as f32 * scales[(i / k) * (k / g) + (i % k) / g]).collect();
            let want_f32 = gemm(&a, m, &Packed::from_rows(&dense, n, k), Some(&bias));
            // the exact product with the activations quantized as the kernels do
            let mut want = vec![0f32; m * n];
            for r in 0..m {
                for j in 0..n {
                    let mut f = bias[j] as f64;
                    for c in 0..k / g {
                        let x = &a[r * k + c * g..r * k + (c + 1) * g];
                        let max = x.iter().fold(0f32, |m, v| m.max(v.abs()));
                        let inv = if max > 0.0 { 127.0 / max } else { 0.0 };
                        let d: i64 = (0..g).map(|p| (x[p] * inv).round() as i64 * codes[j * k + c * g + p] as i64).sum();
                        f += d as f64 * (max / 127.0) as f64 * scales[j * (k / g) + c] as f64;
                    }
                    want[r * n + j] = f as f32;
                    // and that is close to the f32 product
                    assert!((want[r * n + j] - want_f32[r * n + j]).abs() < 0.05 * (k as f32).sqrt() * if int4 { 0.1 } else { 1.0 });
                }
            }
            let mut paths = vec![Path::Scalar];
            #[cfg(target_arch = "aarch64")]
            {
                paths.push(Path::Neon);
                if std::arch::is_aarch64_feature_detected!("i8mm") {
                    paths.push(Path::Mmla);
                }
            }
            #[cfg(all(target_arch = "arm", any(target_os = "android", target_os = "linux")))]
            paths.push(Path::Neon);
            let mut first: Option<Vec<f32>> = None;
            for &path in &paths {
                let act = pack_act(&a, m, k, g);
                let lanes = &MMLA_LANES;
                let mut got = vec![0f32; m * n];
                let pb = k * if int4 { 4 } else { 8 };
                let ng = k / g;
                for p in 0..m.div_ceil(2) {
                    for jp in 0..n.div_ceil(8) {
                        let mut t = [[[0f32; 4]; 4]; RPMAX];
                        tile(path, 1, int4, &act.q[p * 2 * k..], &act.s[p * ng * 4..], &q.w[jp * pb..], &q.s[jp * ng * 8..], k, g, &mut t);
                        for pp in 0..4 {
                            for (l, &(ri, oi)) in lanes.iter().enumerate() {
                                let (r, o) = (2 * p + ri, jp * 8 + 2 * pp + oi);
                                if r < m && o < n {
                                    got[r * n + o] = t[0][pp][l] + bias[o];
                                }
                            }
                        }
                    }
                }
                // the 2-row-pair kernels, through the driver
                let full = if path == super::path() { Some(q.gemm(&a, m, Some(&bias))) } else { None };
                for i in 0..m * n {
                    let tol = 1e-3 * (1.0 + want[i].abs());
                    assert!((got[i] - want[i]).abs() < tol, "{path:?} m{m} n{n} k{k} g{g} int4 {int4} [{i}]: {} vs {}", got[i], want[i]);
                    if let Some(f) = &full {
                        assert!((f[i] - got[i]).abs() < 1e-4 * (1.0 + got[i].abs()), "{path:?} driver [{i}]");
                    }
                    if let Some(f) = &first {
                        assert!((f[i] - got[i]).abs() < 1e-4 * (1.0 + got[i].abs()), "{path:?} vs scalar [{i}]: {} vs {}", got[i], f[i]);
                    }
                }
                first.get_or_insert(got);
            }
            // the `sdot` layout, through its driver (dotprod CPUs), and its f32 view
            let q4 = Quant::with_layout(n, k, g, int4, Lay::Dot4, |j, p| codes[j * k + p], |j, c| scales[j * (k / g) + c]);
            #[cfg(target_arch = "aarch64")]
            if std::arch::is_aarch64_feature_detected!("dotprod") {
                let got = q4.gemm4(&a, m, Some(&bias), false);
                let f = first.as_ref().unwrap();
                for i in 0..m * n {
                    assert!((got[i] - want[i]).abs() < 1e-3 * (1.0 + want[i].abs()), "sdot m{m} n{n} k{k} [{i}]: {} vs {}", got[i], want[i]);
                    assert!((got[i] - f[i]).abs() < 1e-4 * (1.0 + f[i].abs()), "sdot vs scalar [{i}]");
                }
            }
            let mut scratch4 = vec![0f32; k * NR];
            for jp in 0..n.div_ceil(NR) {
                let pnl = Panels::panel(&q4, jp, &mut scratch4).to_vec();
                for l in 0..NR.min(n - jp * NR) {
                    for p in 0..k {
                        assert_eq!(pnl[p * NR + l], dense[(jp * NR + l) * k + p]);
                    }
                }
            }
            // the f32 view of the packed weights is the dense matrix exactly
            let mut scratch = vec![0f32; k * NR];
            for jp in 0..n.div_ceil(NR) {
                let pnl = Panels::panel(&q, jp, &mut scratch).to_vec();
                for l in 0..NR.min(n - jp * NR) {
                    for p in 0..k {
                        assert_eq!(pnl[p * NR + l], dense[(jp * NR + l) * k + p]);
                    }
                }
            }
        }
    }

    /// The x86-64 integer kernels give the bits of the portable integer product (`tile_scalar`).
    #[cfg(all(target_arch = "x86_64", feature = "std"))]
    #[test]
    fn x86_int_same_bits() {
        if x86() < X86::Avx {
            return;
        }
        let mut kerns = vec![IntX86::Avx];
        if x86() >= X86::Avx2 {
            kerns.push(IntX86::Avx2);
            if std::arch::is_x86_feature_detected!("avxvnni") {
                kerns.push(IntX86::AvxVnni);
            }
        }
        if x86() >= X86::Avx512 && std::arch::is_x86_feature_detected!("avx512vnni") {
            kerns.push(IntX86::Avx512Vnni);
        }
        let mut seed = 13;
        for &(m, n, k, g, int4) in &[(1, 8, 64, 64, true), (5, 19, 128, 64, true), (33, 40, 512, 64, true), (3, 13, 512, 512, false), (36, 24, 96, 32, false), (2, 7, 32, 16, true), (17, 70, 1152, 1152, true), (9, 16, 64, 32, false), (1, 32, 512, 512, false), (2, 24, 1024, 64, true), (1, 40, 96, 32, false), (2, 16, 48, 48, true), (3, 9, 160, 80, true), (7, 21, 192, 96, true), (2, 11, 64, 32, false)] {
            let codes: Vec<i8> = (0..n * k).map(|_| (rnd(&mut seed) * if int4 { 8.0 } else { 128.0 }).floor().clamp(if int4 { -8.0 } else { -128.0 }, if int4 { 7.0 } else { 127.0 }) as i8).collect();
            let scales: Vec<f32> = (0..n * k / g).map(|_| 0.01 + rnd(&mut seed).abs() * 0.05).collect();
            let q = Quant::new(n, k, g, int4, |j, p| codes[j * k + p], |j, c| scales[j * (k / g) + c]);
            let a: Vec<f32> = (0..m * k).map(|i| if i % 97 == 3 { 0.0 } else { rnd(&mut seed) * 3.0 }).collect();
            let bias: Vec<f32> = (0..n).map(|_| rnd(&mut seed)).collect();
            // the portable product, kernel call by kernel call
            let act = pack_act(&a, m, k, g);
            let (pb, ng) = (q.panel_bytes(), k / g);
            let mut want = vec![0f32; m * n];
            for p in 0..m.div_ceil(2) {
                for jp in 0..n.div_ceil(8) {
                    let mut t = [[[0f32; 4]; 4]; RPMAX];
                    tile_scalar(1, int4, &act.q[p * 2 * k..], &act.s[p * ng * 4..], &q.w[jp * pb..], &q.s[jp * ng * 8..], k, g, &mut t);
                    for pp in 0..4 {
                        for (l, &(ri, oi)) in MMLA_LANES.iter().enumerate() {
                            let (r, o) = (2 * p + ri, jp * 8 + 2 * pp + oi);
                            if r < m && o < n {
                                want[r * n + o] = t[0][pp][l] + bias[o];
                            }
                        }
                    }
                }
            }
            let ax = ActX::new(&a, m, k, g);
            let np = n.div_ceil(8);
            let mut init = vec![0f32; np * 8];
            init[..n].copy_from_slice(&bias);
            for &kern in &kerns {
                let mut got = vec![0f32; m * n];
                x86::int(kern, &q, &ax, &init, 0, np, n, &mut got, n);
                for i in 0..m * n {
                    assert_eq!(got[i].to_bits(), want[i].to_bits(), "{kern:?} m{m} n{n} k{k} g{g} int4 {int4} [{i}]: {} vs {}", got[i], want[i]);
                }
            }
        }
    }

    /// x86-64 activation codes are `quant8`'s, ties (half away from zero) and signed zeros included.
    #[cfg(target_arch = "x86_64")]
    #[test]
    #[allow(unsafe_code)]
    fn x86_act_codes() {
        let mut seed = 21;
        // max 127: inv 1, so v * inv is v exactly
        let mut a: Vec<f32> = vec![127.0, -0.0, 0.5, -0.5, 1.5, -1.5, 2.5, -2.5, 126.5, -126.5, 0.49999997, -0.49999997, 3.0, -127.0, 0.0, 64.5];
        a.extend((0..48).map(|_| rnd(&mut seed) * 127.0));
        let ax = ActX::new(&a, 1, 64, 16);
        for c in 0..4 {
            let x = &a[c * 16..(c + 1) * 16];
            let max = absmax(x);
            let inv = if max > 0.0 { 127.0 / max } else { 0.0 };
            let mut want = [0i8; 16];
            quant8(&x[..8], inv, &mut want[..8]);
            quant8(&x[8..], inv, &mut want[8..]);
            assert_eq!(&ax.q[c * 16..(c + 1) * 16], &want, "group {c}");
            assert_eq!(ax.sum[c], want.iter().map(|&v| v as i32).sum::<i32>());
        }
        // both x86 routines against `quant8` per group: codes, sums, scales
        for &(m, k, g) in &[(1, 64, 16), (3, 384, 64), (5, 512, 512), (2, 96, 32), (4, 1152, 1152)] {
            let a: Vec<f32> = (0..m * k).map(|i| if i % 37 == 5 { 0.0 } else if i % 41 == 7 { -0.0 } else { rnd(&mut seed) * if i % 3 == 0 { 0.01 } else { 4.0 } }).collect();
            let ng = k / g;
            for lvl in [X86::Avx, X86::Avx512] {
                if x86() < lvl {
                    continue;
                }
                let (mut q, mut s, mut sum) = (vec![0i8; m * k], vec![0f32; m * ng], vec![0i32; m * ng]);
                unsafe {
                    if lvl == X86::Avx512 { x86::act_avx512(&a, m, k, g, &mut q, &mut s, &mut sum) } else { x86::act_avx(&a, m, k, g, &mut q, &mut s, &mut sum) }
                }
                for i in 0..m * ng {
                    let x = &a[i * g..(i + 1) * g];
                    let max = absmax(x);
                    let inv = if max > 0.0 { 127.0 / max } else { 0.0 };
                    let mut want = vec![0i8; g];
                    for (o, x) in want.chunks_exact_mut(8).zip(x.chunks_exact(8)) {
                        quant8(x, inv, o);
                    }
                    assert_eq!(&q[i * g..(i + 1) * g], &want[..], "{lvl:?} m{m} k{k} g{g} group {i}");
                    assert_eq!(sum[i], want.iter().map(|&v| v as i32).sum::<i32>());
                    assert_eq!(s[i].to_bits(), (max / 127.0).to_bits());
                }
            }
        }
    }

    /// `exp` gives the bits of its plain form (floor, then a float -> int cast) over the whole range.
    #[test]
    #[allow(clippy::approx_constant)] // the polynomial's coefficients, as in `exp`
    fn exp_same_bits() {
        let plain = |x: f32| {
            let t = (x * core::f32::consts::LOG2_E).clamp(-126.0, 126.0);
            let i = t.floor();
            let f = t - i;
            let p = 1.0 + f * (0.693_147_2 + f * (0.240_226_5 + f * (0.055_504_11 + f * (0.009_618_129 + f * 0.001_333_355))));
            f32::from_bits(((i as i32 + 127) as u32) << 23) * p
        };
        let mut seed = 9;
        let special = [0.0, -0.0, 1.0, -1.0, 87.0, -87.0, 88.7, -88.0, 1e30, -1e30, f32::MAX, f32::MIN, f32::MIN_POSITIVE, -f32::MIN_POSITIVE, 1e-40, f32::INFINITY, f32::NEG_INFINITY];
        let xs = special.into_iter().chain((0..2_000_000).map(|i| if i % 2 == 0 { rnd(&mut seed) * 100.0 } else { f32::from_bits((i as u32).wrapping_mul(2_654_435_761)) }));
        for x in xs {
            if x.is_nan() {
                continue;
            }
            assert_eq!(exp(x).to_bits(), plain(x).to_bits(), "{x}");
        }
    }

    #[cfg(target_arch = "aarch64")]
    #[test]
    fn swoosh_neon_matches_scalar() {
        let mut seed = 3;
        let x: Vec<f32> = (0..4096).map(|i| if i < 64 { (i as f32 - 32.0) * 3.0 } else { rnd(&mut seed) * 20.0 }).collect();
        for (shift, c) in [(4.0, 0.035), (1.0, 0.313_261_7)] {
            let mut y = x.clone();
            swoosh4(&mut y, shift, c);
            for (a, &v) in y.iter().zip(&x) {
                let sp = (v - shift).max(0.0) + ln(1.0 + exp(-(v - shift).abs()));
                let want = sp - 0.08 * v - c;
                assert!((a - want).abs() <= 4e-7 * (1.0 + want.abs()), "{v}: {a} vs {want}");
            }
        }
    }

    /// Any number of threads gives the same bits (row blocks, column groups, the few-rows paths).
    #[cfg(feature = "std")]
    #[test]
    fn threads_same_bits() {
        use crate::par::{Exec, Pool, enter};
        let ex = std::sync::Arc::new(Exec::Pool(Pool::new(3)));
        let mut seed = 11;
        for &(m, n, k, g, int4) in &[(1, 2080, 512, 512, false), (4, 2048, 512, 512, false), (16, 1536, 512, 64, true), (300, 768, 256, 64, true), (77, 384, 128, 128, false)] {
            let codes: Vec<i8> = (0..n * k).map(|_| (rnd(&mut seed) * 7.9).floor() as i8).collect();
            let sc: Vec<f32> = (0..n * k / g).map(|_| 0.01 + rnd(&mut seed).abs() * 0.05).collect();
            let q = Quant::with_layout(n, k, g, int4, Lay::Pair, |j, p| codes[j * k + p], |j, c| sc[j * (k / g) + c]);
            let qf = QuantF::new_as(n, k, false, |j, p| codes[j * k + p], |j| sc[j * (k / g)]);
            if cfg!(target_arch = "aarch64") && path() != Path::F32 {
                let qw = QuantF::new_as(n, k, true, |j, p| codes[j * k + p], |j| sc[j * (k / g)]);
                assert!(qw.gemm(&a_w(m, k), m, None) == enter(Some(&ex), || qw.gemm(&a_w(m, k), m, None)), "wide m{m} n{n} k{k}");
            }
            let a: Vec<f32> = (0..m * k).map(|_| rnd(&mut seed)).collect();
            let bias: Vec<f32> = (0..n).map(|_| rnd(&mut seed)).collect();
            let one = (q.gemm(&a, m, Some(&bias)), qf.gemm(&a, m, Some(&bias)), gemm(&a, m, &Packed::from_rows(&qf_dense(&qf), n, k), None));
            let three = enter(Some(&ex), || (q.gemm(&a, m, Some(&bias)), qf.gemm(&a, m, Some(&bias)), gemm(&a, m, &Packed::from_rows(&qf_dense(&qf), n, k), None)));
            assert!(one == three, "m{m} n{n} k{k}");
            #[cfg(target_arch = "aarch64")]
            if std::arch::is_aarch64_feature_detected!("dotprod") {
                let q4 = Quant::with_layout(n, k, g, int4, Lay::Dot4, |j, p| codes[j * k + p], |j, c| sc[j * (k / g) + c]);
                let (one, three) = (q4.gemm4(&a, m, Some(&bias), false), enter(Some(&ex), || q4.gemm4(&a, m, Some(&bias), false)));
                assert!(one == three, "sdot m{m} n{n} k{k}");
                // and the same bits as the pair layout's integer kernels
                assert!(one == q.gemm(&a, m, Some(&bias)), "sdot vs pair layout m{m} n{n} k{k}");
            }
        }
    }

    #[cfg(feature = "std")]
    fn a_w(m: usize, k: usize) -> Vec<f32> {
        let mut seed = 5;
        (0..m * k).map(|_| rnd(&mut seed)).collect()
    }

    /// 16-bit activations on the integer kernels against the f32 product of the same int8 weights.
    #[cfg(any(target_arch = "aarch64", all(target_arch = "arm", any(target_os = "android", target_os = "linux"))))]
    #[test]
    fn quantf_wide_matches_f32() {
        if path() == Path::F32 {
            return;
        }
        let mut seed = 3;
        for &(m, n, k) in &[(1, 37, 64), (4, 2080, 512), (3, 5, 16), (9, 33, 96), (70, 192, 2432)] {
            let codes: Vec<i8> = (0..n * k).map(|_| (rnd(&mut seed) * 127.0) as i8).collect();
            let sc: Vec<f32> = (0..n).map(|_| 0.01 + rnd(&mut seed).abs()).collect();
            let dense: Vec<f32> = (0..n * k).map(|i| codes[i] as f32 * sc[i / k]).collect();
            let a: Vec<f32> = (0..m * k).map(|_| rnd(&mut seed) * 3.0).collect();
            let bias: Vec<f32> = (0..n).map(|_| rnd(&mut seed)).collect();
            let q = QuantF::new_as(n, k, true, |j, p| codes[j * k + p], |j| sc[j]);
            let (got, want) = (q.gemm(&a, m, Some(&bias)), gemm(&a, m, &Packed::from_rows(&dense, n, k), Some(&bias)));
            for (i, (g, w)) in got.iter().zip(&want).enumerate() {
                // per activation: half a code of 3 / 32512; times |w| <= 127 sc, sqrt(k) of them (random signs), x8 margin
                let tol = 8.0 * 0.5 * 3.0 / 32512.0 * 127.0 * sc[i % n] * (k as f32).sqrt() + 1e-4 * w.abs();
                assert!((g - w).abs() < tol, "m{m} n{n} k{k}: {g} vs {w} (tol {tol})");
            }
        }
    }

    #[cfg(feature = "std")]
    fn qf_dense(q: &QuantF) -> Vec<f32> {
        let mut s = vec![0f32; q.k * NR];
        let mut d = vec![0f32; q.n * q.k];
        for jp in 0..q.n.div_ceil(NR) {
            let p = Panels::panel(q, jp, &mut s);
            for l in 0..NR.min(q.n - jp * NR) {
                for kk in 0..q.k {
                    d[(jp * NR + l) * q.k + kk] = p[kk * NR + l];
                }
            }
        }
        d
    }

    /// Every x86-64 level gives the bits of the plain Rust (float micro-kernels, integer panels widened).
    #[cfg(all(target_arch = "x86_64", feature = "std"))]
    #[test]
    #[allow(unsafe_code)]
    fn x86_levels_same_bits() {
        let mut seed = 5;
        let lvl = x86();
        for &(m, k) in &[(1, 16), (5, 64), (13, 512), (64, 96), (7, 1536), (30, 48)] {
            let a: Vec<f32> = (0..m * k).map(|_| rnd(&mut seed)).collect();
            let panel: Vec<f32> = (0..k * NR).map(|_| rnd(&mut seed)).collect();
            let init: [f32; NR] = core::array::from_fn(|_| rnd(&mut seed));
            for cols in [16, 5] {
                let stride = 21;
                let mut want = vec![0f32; m * stride];
                rows(&a, k, &panel, &init, &mut want, stride, cols);
                let mut got = vec![0f32; m * stride];
                if lvl >= X86::Avx {
                    unsafe { x86::rows_avx(&a, k, &panel, &init, &mut got, stride, cols) };
                    assert!(got == want, "avx m{m} k{k}");
                }
                if lvl >= X86::Avx512 {
                    got.fill(0.0);
                    unsafe { x86::rows_avx512(&a, k, &panel, &init, &mut got, stride, cols) };
                    assert!(got == want, "avx512 m{m} k{k}");
                }
            }
        }
        // `QuantF`, one or two rows, four panels at a time: the bits of `kernel_q8`
        for &(m, k) in &[(1, 64), (2, 100), (2, 512)] {
            let n = 4 * NR;
            let codes: Vec<i8> = (0..n * k).map(|_| (rnd(&mut seed) * 127.0) as i8).collect();
            let sc: Vec<f32> = (0..n).map(|_| 0.01 + rnd(&mut seed).abs()).collect();
            let q = QuantF::new(n, k, |j, p| codes[j * k + p], |j| sc[j]);
            let a: Vec<f32> = (0..m * k).map(|_| rnd(&mut seed)).collect();
            let bias: Vec<f32> = (0..n).map(|_| rnd(&mut seed)).collect();
            let mut want = vec![0f32; m * n];
            for jp in 0..4 {
                let (s, init) = (q.s[jp * NR..(jp + 1) * NR].try_into().unwrap(), bias[jp * NR..(jp + 1) * NR].try_into().unwrap());
                for r in 0..m {
                    let mut t = [[0f32; NR]; 1];
                    kernel_q8::<1>(&a[r * k..(r + 1) * k], k, &q.q[jp * k * NR..(jp + 1) * k * NR], s, init, &mut t);
                    want[r * n + jp * NR..r * n + (jp + 1) * NR].copy_from_slice(&t[0]);
                }
            }
            for l in [X86::Avx, X86::Avx2] {
                if lvl < l {
                    continue;
                }
                let mut got = vec![0f32; m * n];
                let (ap, qp, sp, bp, op) = (a.as_ptr(), q.q.as_ptr(), q.s.as_ptr(), bias.as_ptr(), got.as_mut_ptr());
                unsafe {
                    match (l, m) {
                        (X86::Avx, 1) => x86::q8p_avx::<1>(ap, k, qp, sp, bp, op, n),
                        (X86::Avx, _) => x86::q8p_avx::<2>(ap, k, qp, sp, bp, op, n),
                        (_, 1) => x86::q8p_avx2::<1>(ap, k, qp, sp, bp, op, n),
                        _ => x86::q8p_avx2::<2>(ap, k, qp, sp, bp, op, n),
                    }
                }
                assert!(got.iter().zip(&want).all(|(a, b)| a.to_bits() == b.to_bits()), "q8p {l:?} m{m} k{k}");
            }
        }
        // integer weights widened in registers: the bits of the f32 panels
        for &(m, n, k, g, int4) in &[(1, 8, 64, 64, true), (5, 19, 128, 64, true), (16, 40, 512, 64, true), (3, 13, 512, 512, false), (8, 24, 96, 32, false), (2, 7, 32, 16, true), (11, 1536, 256, 128, true)] {
            let codes: Vec<i8> = (0..n * k).map(|_| (rnd(&mut seed) * if int4 { 8.0 } else { 127.0 }).floor().clamp(if int4 { -8.0 } else { -127.0 }, if int4 { 7.0 } else { 127.0 }) as i8).collect();
            let scales: Vec<f32> = (0..n * k / g).map(|_| 0.01 + rnd(&mut seed).abs() * 0.05).collect();
            let q = Quant::new(n, k, g, int4, |j, p| codes[j * k + p], |j, c| scales[j * (k / g) + c]);
            let a: Vec<f32> = (0..m * k).map(|_| rnd(&mut seed)).collect();
            let bias: Vec<f32> = (0..n).map(|_| rnd(&mut seed)).collect();
            let mut want = vec![0f32; m * n];
            blocked(&a, &q, Some(&bias), &mut want);
            let np = n.div_ceil(8);
            let mut init = vec![0f32; np.div_ceil(2) * 16];
            init[..n].copy_from_slice(&bias);
            let w = np.div_ceil(2) * 16;
            for l in [X86::Avx2, X86::Avx512] {
                if lvl < l {
                    continue;
                }
                let mut o = vec![0f32; m * w];
                unsafe {
                    if l == X86::Avx2 { x86::quant_avx2(&q, &a, m, &init, 0, np, &mut o, w) } else { x86::quant_avx512(&q, &a, m, &init, 0, np, &mut o, w) }
                }
                for r in 0..m {
                    assert!(o[r * w..r * w + n] == want[r * n..(r + 1) * n], "{l:?} m{m} n{n} k{k} g{g} int4 {int4}");
                }
            }
            if lvl >= X86::Avx2 && m <= SMALL && path() == Path::F32 {
                assert!(q.gemm(&a, m, Some(&bias)) == want, "gemm_small m{m} n{n}");
            }
        }
        for &(k, g, int4) in &[(64, 64, true), (512, 32, true), (96, 32, false), (512, 512, false), (16, 16, true)] {
            let w: Vec<u8> = (0..k * 8).map(|_| (rnd(&mut seed) * 1000.0) as i32 as u8).collect();
            let s: Vec<f32> = (0..k / g * 8).map(|_| rnd(&mut seed)).collect();
            for c0 in [0, 8] {
                let mut want = vec![0f32; k * NR];
                widen8_plain(int4, &w, &s, k, g, &mut want, c0);
                if lvl >= X86::Avx2 {
                    let mut got = vec![0f32; k * NR];
                    unsafe { x86::widen8(int4, &w, &s, k, g, &mut got, c0) };
                    assert!(got.iter().zip(&want).all(|(a, b)| a.to_bits() == b.to_bits()), "widen8 k{k} g{g} int4 {int4}");
                }
            }
        }
    }

    #[test]
    fn quantf_matches_f32() {
        let mut seed = 7;
        for &(m, n, k) in &[(1, 37, 64), (4, 16, 512), (3, 5, 8), (9, 33, 100), (70, 20, 48)] {
            let codes: Vec<i8> = (0..n * k).map(|_| (rnd(&mut seed) * 127.0) as i8).collect();
            let sc: Vec<f32> = (0..n).map(|_| 0.01 + rnd(&mut seed).abs()).collect();
            let q = QuantF::new_as(n, k, false, |j, p| codes[j * k + p], |j| sc[j]);
            let dense: Vec<f32> = (0..n * k).map(|i| codes[i] as f32 * sc[i / k]).collect();
            let a: Vec<f32> = (0..m * k).map(|_| rnd(&mut seed)).collect();
            let bias: Vec<f32> = (0..n).map(|_| rnd(&mut seed)).collect();
            let (got, want) = (q.gemm(&a, m, Some(&bias)), gemm(&a, m, &Packed::from_rows(&dense, n, k), Some(&bias)));
            for (g, w) in got.iter().zip(&want) {
                if m > 8 {
                    assert_eq!(g, w);
                } else {
                    assert!((g - w).abs() < 1e-5 * (1.0 + w.abs()) * k as f32, "{g} vs {w}");
                }
            }
        }
    }

    #[test]
    fn neon_activations_and_softmax_match_scalar() {
        let mut inp: Vec<f32> = (-200..=200).map(|i| i as f32 * 0.075).collect();
        inp.resize(inp.len() / 4 * 4, 0.0);

        let mut g = inp.clone();
        gelu_inplace(&mut g);
        for (&x, &y) in inp.iter().zip(&g) {
            let z = x * core::f32::consts::FRAC_1_SQRT_2;
            let t = 1.0 / (1.0 + 0.327_591_1 * z.abs());
            let poly = t * (0.254_829_6 + t * (-0.284_496_74 + t * (1.421_413_7 + t * (-1.453_152 + t * 1.061_405_4))));
            let erf = 1.0 - poly * exp(-z * z);
            let want = 0.5 * x * (1.0 + if z < 0.0 { -erf } else { erf });
            assert!((y - want).abs() < 2e-6, "gelu({x}): got {y}, want {want}");
        }

        let mut sm: Vec<f32> = (0..137).map(|i| (i as f32 * 0.13).sin() * 3.0).collect();
        let max = sm.iter().cloned().fold(f32::MIN, f32::max);
        let exps: Vec<f32> = sm.iter().map(|&v| exp(v - max)).collect();
        let sum: f32 = exps.iter().sum();
        softmax_inplace(&mut sm);
        for (i, (&got, &e)) in sm.iter().zip(&exps).enumerate() {
            let want = e / sum;
            assert!((got - want).abs() < 2e-6, "softmax[{i}]: got {got}, want {want}");
        }

        #[cfg(target_arch = "aarch64")]
        {
            let mut sw = inp.clone();
            swash4(&mut sw);
            for (&x, &y) in inp.iter().zip(&sw) {
                let yy = 4.0 * x - 1.0;
                let sp = yy.max(0.0) + ln(1.0 + exp(-yy.abs()));
                let want = 0.25 * sp - 0.08 * x - 0.078_315_42;
                assert!((y - want).abs() < 2e-6, "swash4({x}): got {y}, want {want}");
            }

            let mut si = inp.clone();
            silu4(&mut si);
            for (&x, &y) in inp.iter().zip(&si) {
                let want = x * sigmoid(x);
                assert!((y - want).abs() < 2e-6, "silu4({x}): got {y}, want {want}");
            }
        }
    }
}

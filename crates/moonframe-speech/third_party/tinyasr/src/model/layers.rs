/// log(1 + e^x), stable.
#[inline(always)]
fn softplus(x: f32) -> f32 {
    x.max(0.0) + ln(1.0 + exp(-x.abs()))
}

fn swoosh_l(x: &mut [f32]) {
    swoosh(x, 4.0, 0.035);
}

fn swoosh_r(x: &mut [f32]) {
    swoosh(x, 1.0, 0.313_261_7);
}

/// softplus(v - shift) - 0.08 v - c, in place.
fn swoosh(x: &mut [f32], shift: f32, c: f32) {
    #[cfg(any(target_arch = "aarch64", all(target_arch = "wasm32", target_feature = "simd128")))]
    let x = {
        let n = x.len() / 4 * 4;
        crate::kernels::swoosh4(&mut x[..n], shift, c);
        &mut x[n..]
    };
    crate::kernels::map(x, |v| softplus(v - shift) - 0.08 * v - c);
}

/// BiasNorm: x * exp(log_scale) / rms(x - bias), per row.
struct BiasNorm {
    bias: Vec<f32>,
    scale: f32,
}

impl BiasNorm {
    fn load(w: &mut Tensors, k: &str, dim: usize) -> R<BiasNorm> {
        Ok(BiasNorm { bias: w.vec(&crate::compat::cat2(k, ".bias"), dim)?, scale: exp(w.scalar(&crate::compat::cat2(k, ".log_scale"))?) })
    }
    fn apply(&self, x: &mut [f32]) {
        let d = self.bias.len();
        let inv_d = 1.0 / d as f32;
        for r in x.chunks_exact_mut(d) {
            let ms = crate::kernels::sum_diff_sq(r, &self.bias) * inv_d;
            let s = self.scale / ms.sqrt();
            r.iter_mut().for_each(|v| *v *= s);
        }
    }
}

/// orig + (x - orig) * scale, per channel, into x.
fn bypass(orig: &[f32], x: &mut [f32], scale: &[f32]) {
    let d = scale.len();
    for (xr, or) in x.chunks_exact_mut(d).zip(orig.chunks_exact(d)) {
        for ((v, o), s) in xr.iter_mut().zip(or).zip(scale) {
            *v = o + (*v - o) * s;
        }
    }
}

/// x (t rows) += f(x rows, first row, rows) for blocks of rows, one task each: a module's output added to the residual
/// where it is computed (no separate pass). f may read the block's rows of x (row-wise modules) or ignore them.
fn add_rows(x: &mut [f32], t: usize, work: usize, f: impl Fn(&[f32], usize, usize) -> Vec<f32> + Sync) {
    let d = x.len() / t;
    let rb = crate::par::block_rows(t, RB);
    crate::par::chunks_mut(x, rb * d, work, |b, xo| {
        let y = f(xo, b * rb, xo.len() / d);
        add(xo, &y);
        give(y);
    });
}

fn add(x: &mut [f32], y: &[f32]) {
    x.iter_mut().zip(y).for_each(|(a, b)| *a += b);
}

/// Compact relative positional encoding (CompactRelPositionalEncoding) of relative position v.
fn rel_pe(v: f32, dim: usize, out: &mut [f32]) {
    let cl = (dim as f32).sqrt();
    let xc = cl * v.signum() * ((v.abs() + cl).ln() - cl.ln());
    let ls = dim as f32 / (2.0 * core::f32::consts::PI);
    let a = (xc / ls).atan();
    for f in 0..dim / 2 {
        let (s, c) = (a * (f + 1) as f32).sin_cos();
        out[2 * f] = c;
        out[2 * f + 1] = s;
    }
    out[dim - 1] = 1.0;
}

struct FeedForward {
    inp: Linear,
    out: Linear,
}

impl FeedForward {
    /// x += FF(x).
    fn add_to(&self, x: &mut [f32], t: usize) {
        let k = x.len() / t;
        add_rows(x, t, 2 * t * k * self.inp.n(), |xb, _, r| {
            let mut h = self.inp.apply(xb, r);
            swoosh_l(&mut h);
            let o = self.out.apply(&h, r);
            give(h);
            o
        });
    }
}

/// Rows `keep` from the end of cat(cache, new) become the new cache; returns the concatenation.
fn cat_cache(cache: Option<&mut Vec<f32>>, new: Vec<f32>) -> Vec<f32> {
    match cache {
        None => new,
        Some(c) => {
            let keep = c.len();
            let mut all = core::mem::take(c);
            all.extend_from_slice(&new);
            *c = all[all.len() - keep..].to_vec();
            all
        }
    }
}

struct AttnWeights {
    in_proj: Linear,
    pos: Linear,
    heads: usize,
    qd: usize,
    pd: usize,
}

impl AttnWeights {
    /// Attention weights heads x t x (left + t). `keys`: cached keys (left x heads*qd), updated.
    /// `masked`: key slots to ignore (len left + t).
    /// `pe`: encodings of the relative positions -(left + t - 1) ..= t - 1 (`rel_pes`, the same for every layer).
    fn apply(&self, x: &[f32], t: usize, keys: Option<&mut Vec<f32>>, left: usize, masked: &[bool], pe: &[f32]) -> Vec<f32> {
        let (h, qd, pd) = (self.heads, self.qd, self.pd);
        let y = self.in_proj.apply(x, t);
        let w = y.len() / t;
        let qdim = h * qd;
        let mut k = zeros(t * qdim);
        for i in 0..t {
            k[i * qdim..(i + 1) * qdim].copy_from_slice(&y[i * w + qdim..i * w + 2 * qdim]);
        }
        let k = cat_cache(keys, k);
        let tk = left + t;
        // projected encodings of relative positions -(left + t - 1) ..= t - 1
        let np = left + 2 * t - 1;
        let p = self.pos.apply(pe, np);
        let mut out = zeros(h * t * tk);
        // heads: one task each
        crate::par::chunks_mut(&mut out, t * tk, h * t * tk * (qd + pd), |hh, out| {
            let (mut qh, mut pt) = (zeros(t * qd), zeros(pd * np));
            // content scores: Q_h (t x qd) K_h^T, as one product
            for i in 0..t {
                qh[i * qd..(i + 1) * qd].copy_from_slice(&y[i * w + hh * qd..i * w + (hh + 1) * qd]);
            }
            let sc = gemm_attn_qk(&qh, t, &k, tk, qd, qdim, hh * qd);
            out.copy_from_slice(&sc);
            give(sc);
            // position scores: query i, key j sees relative position row n = t - 1 - i + j; with P_h transposed
            // (pd x np) each query adds pd contiguous runs
            for n in 0..np {
                for c in 0..pd {
                    pt[c * np + n] = p[n * h * pd + hh * pd + c];
                }
            }
            for i in 0..t {
                let row = &mut out[i * tk..(i + 1) * tk];
                let n0 = t - 1 - i;
                for c in 0..pd {
                    let pq = y[i * w + 2 * qdim + hh * pd + c];
                    row.iter_mut().zip(&pt[c * np + n0..c * np + n0 + tk]).for_each(|(r, v)| *r += pq * v);
                }
                for (r, &m) in row.iter_mut().zip(masked) {
                    if m {
                        *r = -1000.0;
                    }
                }
                crate::kernels::softmax_inplace(row);
            }
            [qh, pt].into_iter().for_each(give);
        });
        [y, k, p].into_iter().for_each(give);
        out
    }
}

/// y += w * x, elementwise.
#[inline(always)]
fn axpy(y: &mut [f32], w: &[f32], x: &[f32]) {
    for ((y, w), x) in y.iter_mut().zip(w).zip(x) {
        *y += w * x;
    }
}

/// Rows processed at a time by the row-wise parts of a layer (feed-forward, front end): their intermediate buffers
/// stay small (cache-resident, and under the size allocators recycle instead of mapping fresh pages each call).
const RB: usize = 64;

/// out[c] = init[c] + sum over taps of w_tap[c] * x_tap[c] (in tap order), for every channel; channels in blocks of
/// 64 (then 16) held in registers across all taps (the same sums, in the same order, as one axpy per tap; several
/// blocks of 16 so the adds are not one dependent chain).
#[inline(always)]
fn taps<'a>(out: &mut [f32], init: &[f32], taps: impl Iterator<Item = (&'a [f32], &'a [f32])> + Clone) {
    #[inline(always)]
    fn block<'a, const B: usize>(out: &mut [f32], init: &[f32], c0: usize, taps: impl Iterator<Item = (&'a [f32], &'a [f32])>) {
        let mut acc: [f32; B] = init[c0..c0 + B].try_into().unwrap();
        for (w, x) in taps {
            let (w, x): (&[f32; B], &[f32; B]) = (w[c0..c0 + B].try_into().unwrap(), x[c0..c0 + B].try_into().unwrap());
            for l in 0..B {
                acc[l] += w[l] * x[l];
            }
        }
        out[c0..c0 + B].copy_from_slice(&acc);
    }
    crate::kernels::vector(#[inline(always)] || {
        let d = out.len();
        let mut c0 = 0;
        while c0 + 64 <= d {
            block::<64>(out, init, c0, taps.clone());
            c0 += 64;
        }
        while c0 + 16 <= d {
            block::<16>(out, init, c0, taps.clone());
            c0 += 16;
        }
        if c0 < d {
            out[c0..].copy_from_slice(&init[c0..]);
            for (w, x) in taps {
                axpy(&mut out[c0..], &w[c0..], &x[c0..]);
            }
        }
    });
}

/// (rows x cols) -> (cols x rows).
fn transpose(x: &[f32], rows: usize, cols: usize) -> Vec<f32> {
    let mut t = vec![0.0; x.len()];
    for r in 0..rows {
        for c in 0..cols {
            t[c * rows + r] = x[r * cols + c];
        }
    }
    t
}

/// out (t x heads*d): per head, weights (t x tk) times values (tk x heads*d, head slice).
fn weighted(wts: &[f32], heads: usize, t: usize, tk: usize, v: &[f32], d: usize) -> Vec<f32> {
    let vd = v.len() / tk;
    let mut out = zeros(t * heads * d);
    // heads: one task each
    let per_head = crate::par::map(heads, heads * t * tk * d, |hh| {
        gemm_attn_wv(&wts[hh * t * tk..(hh + 1) * t * tk], t, tk, v, d, vd, hh * d)
    });
    for (hh, o) in per_head.iter().enumerate() {
        for i in 0..t {
            out[i * heads * d + hh * d..i * heads * d + (hh + 1) * d].copy_from_slice(&o[i * d..(i + 1) * d]);
        }
    }
    per_head.into_iter().for_each(give);
    out
}

struct SelfAttn {
    inp: Linear,
    out: Linear,
    heads: usize,
}

impl SelfAttn {
    /// x += SelfAttn(x).
    fn add_to(&self, x: &mut [f32], t: usize, wts: &[f32], tk: usize, cache: Option<&mut Vec<f32>>) {
        let v = cat_cache(cache, self.inp.apply(x, t));
        let d = self.inp.n() / self.heads;
        let o = weighted(wts, self.heads, t, tk, &v, d);
        let k = o.len() / t;
        add_rows(x, t, t * k * self.out.n(), |_, r0, r| self.out.apply(&o[r0 * k..(r0 + r) * k], r));
        give(v);
        give(o);
    }
}

struct NonlinAttn {
    inp: Linear,
    out: Linear,
    hid: usize,
}

impl NonlinAttn {
    /// x += NonlinAttn(x). Uses head 0 of the attention weights.
    fn add_to(&self, x: &mut [f32], t: usize, wts: &[f32], tk: usize, cache: Option<&mut Vec<f32>>) {
        let hid = self.hid;
        let z = self.inp.apply(x, t);
        let mut xs = zeros(t * hid);
        crate::par::chunks_mut(&mut xs, 64 * hid, t * hid * 16, |b, o| {
            crate::kernels::vector(#[inline(always)] || {
                for (i, row) in o.chunks_exact_mut(hid).enumerate() {
                    let r = &z[(b * 64 + i) * 3 * hid..(b * 64 + i + 1) * 3 * hid];
                    for c in 0..hid {
                        row[c] = r[hid + c] * tanh(r[c]);
                    }
                }
            });
        });
        let xs = cat_cache(cache, xs);
        let o = weighted(&wts[..t * tk], 1, t, tk, &xs, hid);
        add_rows(x, t, t * hid * self.out.n(), |_, r0, r| {
            let mut ob = copy(&o[r0 * hid..(r0 + r) * hid]);
            for (i, row) in ob.chunks_exact_mut(hid).enumerate() {
                let zr = &z[(r0 + i) * 3 * hid + 2 * hid..(r0 + i + 1) * 3 * hid];
                row.iter_mut().zip(zr).for_each(|(v, z)| *v *= z);
            }
            let y = self.out.apply(&ob, r);
            give(ob);
            y
        });
        [z, xs, o].into_iter().for_each(give);
    }
}

struct Conv {
    inp: Linear,
    // weights tap-major (tap x dim), so the inner loops run over contiguous channels
    causal_w: Vec<f32>, // half x dim
    causal_b: Vec<f32>,
    chunk_w: Vec<f32>, // kernel x dim
    chunk_b: Vec<f32>,
    scale: Vec<f32>, // 2 x kernel x dim
    out: Linear,
    dim: usize,
    kernel: usize,
}

impl Conv {
    /// x += Conv(x). `cache`: the last kernel/2 rows of gated input before this chunk (streaming), updated.
    fn add_to(&self, x: &mut [f32], t: usize, cache: Option<&mut Vec<f32>>) {
        let (d, k) = (self.dim, self.kernel);
        let lp = k / 2;
        // input projection and gate, row blocks: one task each
        let mut g = zeros(t * d);
        let rb = crate::par::block_rows(t, RB);
        crate::par::chunks_mut(&mut g, rb * d, 2 * t * d * d, |b, o| {
            let r = o.len() / d;
            let z = self.inp.apply(&x[b * rb * d..(b * rb + r) * d], r);
            crate::kernels::vector(#[inline(always)] || {
                for (row, z) in o.chunks_exact_mut(d).zip(z.chunks_exact(2 * d)) {
                    for c in 0..d {
                        row[c] = z[c] * sigmoid(z[d + c]);
                    }
                }
            });
            give(z);
        });
        // causal part over (left pad or cache) + this input
        let mut pad = match &cache {
            Some(c) => copy(c),
            None => zeros(lp * d),
        };
        pad.extend_from_slice(&g);
        if let Some(c) = cache {
            *c = pad[pad.len() - lp * d..].to_vec();
        }
        let half = lp + 1;
        // depthwise, output projection and the residual, row blocks: one task each
        add_rows(x, t, t * d * (half + k + d), |_, r0, rows| {
            let mut yo = zeros(rows * d);
            let mut b = vec![0.0; d];
            for i in r0..r0 + rows {
                let a = &mut yo[(i - r0) * d..(i - r0 + 1) * d];
                taps(a, &self.causal_b, (0..half).map(|u| (&self.causal_w[u * d..(u + 1) * d], &pad[(i + u) * d..(i + u + 1) * d])));
                // chunkwise part: centred kernel inside this chunk, zero outside, edge-scaled
                let (u0, u1) = (lp.saturating_sub(i), k.min(t + lp - i));
                taps(&mut b, &self.chunk_b, (u0..u1).map(|u| (&self.chunk_w[u * d..(u + 1) * d], &g[(i + u - lp) * d..(i + u - lp + 1) * d])));
                let (l, r) = if t < k { (Some(i), Some(k - t + i)) } else { ((i < k).then_some(i), (i >= t - k).then(|| i - (t - k))) };
                let row = |j: Option<usize>, half: usize| j.map(|j| &self.scale[(half * k + j) * d..(half * k + j + 1) * d]);
                let (le, re) = (row(l, 0), row(r, 1));
                match (le, re) {
                    (None, None) => {
                        for c in 0..d {
                            a[c] += b[c];
                        }
                    }
                    (Some(le), None) => {
                        for c in 0..d {
                            a[c] += b[c] * (1.0 + le[c]);
                        }
                    }
                    (None, Some(re)) => {
                        for c in 0..d {
                            a[c] += b[c] * (1.0 + re[c]);
                        }
                    }
                    (Some(le), Some(re)) => {
                        for c in 0..d {
                            a[c] += b[c] * (1.0 + le[c] + re[c]);
                        }
                    }
                }
            }
            swoosh_r(&mut yo);
            let y = self.out.apply(&yo, rows);
            give(yo);
            y
        });
        give(g);
        give(pad);
    }
}

/// Streaming state of one layer.
#[derive(Clone)]
pub struct LayerState {
    key: Vec<f32>,
    nonlin: Vec<f32>,
    val1: Vec<f32>,
    val2: Vec<f32>,
    conv1: Vec<f32>,
    conv2: Vec<f32>,
}

struct Layer {
    attn: AttnWeights,
    ff1: FeedForward,
    ff2: FeedForward,
    ff3: FeedForward,
    nonlin: NonlinAttn,
    sa1: SelfAttn,
    sa2: SelfAttn,
    conv1: Conv,
    conv2: Conv,
    norm: BiasNorm,
    bypass: Vec<f32>,
    bypass_mid: Vec<f32>,
}

impl Layer {
    fn forward(&self, x: &mut Vec<f32>, t: usize, st: Option<&mut LayerState>, left: usize, masked: &[bool], pe: &[f32]) {
        let orig = copy(x);
        let tk = left + t;
        let (mut key, mut nl, mut v1, mut v2, mut c1, mut c2) = (None, None, None, None, None, None);
        if let Some(s) = st {
            key = Some(&mut s.key);
            nl = Some(&mut s.nonlin);
            v1 = Some(&mut s.val1);
            v2 = Some(&mut s.val2);
            c1 = Some(&mut s.conv1);
            c2 = Some(&mut s.conv2);
        }
        let w = self.attn.apply(x, t, key, left, masked, pe);
        self.ff1.add_to(x, t);
        self.nonlin.add_to(x, t, &w, tk, nl);
        self.sa1.add_to(x, t, &w, tk, v1);
        self.conv1.add_to(x, t, c1);
        self.ff2.add_to(x, t);
        let d = x.len() / t;
        let rb = crate::par::block_rows(t, RB);
        crate::par::chunks_mut(x, rb * d, 8 * t * d, |b, xo| bypass(&orig[b * rb * d..b * rb * d + xo.len()], xo, &self.bypass_mid));
        self.sa2.add_to(x, t, &w, tk, v2);
        self.conv2.add_to(x, t, c2);
        self.ff3.add_to(x, t);
        crate::par::chunks_mut(x, rb * d, 8 * t * d, |b, xo| {
            self.norm.apply(xo);
            bypass(&orig[b * rb * d..b * rb * d + xo.len()], xo, &self.bypass);
        });
        give(orig);
        give(w);
    }
}

struct Stack {
    layers: Vec<Layer>,
    dim: usize,
    ds: usize,
    down: Vec<f32>, // softmax of the downsample bias
    combine: Vec<f32>,
}

fn softmax(b: &[f32]) -> Vec<f32> {
    let m = b.iter().cloned().fold(f32::MIN, f32::max);
    let e: Vec<f32> = b.iter().map(|v| exp(v - m)).collect();
    let s: f32 = e.iter().sum();
    e.iter().map(|v| v / s).collect()
}

/// SimpleDownsample: weighted sum of `w.len()` consecutive rows (the last row repeated as padding).
fn downsample(x: &[f32], t: usize, d: usize, w: &[f32]) -> (Vec<f32>, usize) {
    let ds = w.len();
    let dt = t.div_ceil(ds);
    let mut out = zeros(dt * d);
    for i in 0..dt {
        for (k, wk) in w.iter().enumerate() {
            let s = (i * ds + k).min(t - 1);
            out[i * d..(i + 1) * d].iter_mut().zip(&x[s * d..(s + 1) * d]).for_each(|(o, v)| *o += wk * v);
        }
    }
    (out, dt)
}

impl Stack {
    /// x: t x dim. `masked`: left-context slots at 50 Hz (len left_full) that hold no audio yet.
    fn forward(&self, x: &mut Vec<f32>, t: usize, st: Option<&mut [LayerState]>, left_full: usize, masked_full: &[bool], pos_dim: usize) {
        let d = self.dim;
        let left = left_full / self.ds;
        let mut masked: Vec<bool> = (0..left).map(|j| masked_full.get(j * self.ds).copied().unwrap_or(false)).collect();
        if self.ds == 1 {
            masked.resize(left + t, false);
            run(&self.layers, x, t, st, left, &masked, pos_dim);
            return;
        }
        let orig = copy(x);
        let (mut y, dt) = downsample(x, t, d, &self.down);
        masked.resize(left + dt, false);
        run(&self.layers, &mut y, dt, st, left, &masked, pos_dim);
        let mut up = zeros(t * d);
        for i in 0..t {
            up[i * d..(i + 1) * d].copy_from_slice(&y[(i / self.ds) * d..(i / self.ds + 1) * d]);
        }
        bypass(&orig, &mut up, &self.combine);
        give(core::mem::replace(x, up));
        give(orig);
        give(y);
    }
}

fn run(layers: &[Layer], x: &mut Vec<f32>, t: usize, st: Option<&mut [LayerState]>, left: usize, masked: &[bool], pos_dim: usize) {
    // the relative-position encodings depend on (left, t) alone: once for all the layers of the stack
    let np = left + 2 * t - 1;
    let mut pe = vec![0.0; np * pos_dim];
    crate::par::chunks_mut(&mut pe, 64 * pos_dim, np * pos_dim * 16, |b, o| {
        for (i, row) in o.chunks_exact_mut(pos_dim).enumerate() {
            rel_pe((b * 64 + i) as f32 - (left + t - 1) as f32, pos_dim, row);
        }
    });
    match st {
        Some(s) => layers.iter().zip(s.iter_mut()).for_each(|(l, s)| l.forward(x, t, Some(s), left, masked, &pe)),
        None => layers.iter().for_each(|l| l.forward(x, t, None, left, masked, &pe)),
    }
}

// ---------------------------------------------------------------------------------------------- front end

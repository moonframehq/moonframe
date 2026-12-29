/// Conv2dSubsampling + ConvNeXt, channels-last images (t x f x c).
struct Embed {
    c0: Linear, // 1 -> 8, 3x3 (im2col)
    c1: Linear, // 8 -> 32, 3x3 stride 2
    c2: Linear, // 32 -> 128, 3x3 stride (1, 2)
    dw_w: Vec<f32>, // 7 x 7 x 128 (tap-major)
    dw_b: Vec<f32>,
    pw1: Linear,
    pw2: Linear,
    out: Linear, // input order (f, c) (permuted at load from PyTorch's (c, f))
    norm: BiasNorm,
}

const FW: usize = 19; // frequency width after the convolutions
const C3: usize = 128;

/// 3x3 convolution of a channels-last image (t x f x cin), no time padding, `pf` frequency padding; the output has
/// `pad` rows of zeros before and after (what the next step wants around it, without a copy).
/// The front end's 3 convolutions have 1, 8 and 32 input channels: a constant, so the copies of each tap unroll.
#[allow(clippy::too_many_arguments)]
fn conv3(x: &[f32], t: usize, f: usize, cin: usize, lin: &Linear, st: usize, sf: usize, pf: usize, pad: usize) -> (Vec<f32>, usize, usize) {
    match cin {
        1 => conv3c::<1>(x, t, f, lin, st, sf, pf, pad),
        8 => conv3c::<8>(x, t, f, lin, st, sf, pf, pad),
        32 => conv3c::<32>(x, t, f, lin, st, sf, pf, pad),
        _ => unreachable!("front-end convolution with {cin} input channels"),
    }
}

#[allow(clippy::too_many_arguments)]
fn conv3c<const CIN: usize>(x: &[f32], t: usize, f: usize, lin: &Linear, st: usize, sf: usize, pf: usize, pad: usize) -> (Vec<f32>, usize, usize) {
    let cin = CIN;
    let to = (t - 3) / st + 1;
    let fo = (f + 2 * pf - 3) / sf + 1;
    // output time rows per block: about 256 Ki values of im2col at a time
    let tb = ((1 << 18) / (fo * 9 * cin)).max(1);
    let n = lin.n();
    let mut y = zeros((to + 2 * pad) * fo * n);
    // blocks of tb output time rows: one task each
    crate::par::chunks_mut(&mut y[pad * fo * n..(pad + to) * fo * n], tb * fo * n, to * fo * 9 * cin * n, |blk, yo| {
        let (i0, nb) = (blk * tb, yo.len() / (fo * n));
        let mut col = zeros(nb * fo * 9 * cin);
        for i in i0..i0 + nb {
            for j in 0..fo {
                let row = &mut col[((i - i0) * fo + j) * 9 * cin..((i - i0) * fo + j + 1) * 9 * cin];
                // tap-major columns (a * 3 + b) * cin + ci (`Tensors::conv_linear`): each tap is cin contiguous inputs
                for a in 0..3 {
                    for b in 0..3 {
                        let (tt, ff) = (i * st + a, (j * sf + b) as isize - pf as isize);
                        let d: &mut [f32; CIN] = (&mut row[(a * 3 + b) * cin..(a * 3 + b + 1) * cin]).try_into().unwrap();
                        *d = if ff >= 0 && (ff as usize) < f {
                            let s0 = (tt * f + ff as usize) * cin;
                            x[s0..s0 + cin].try_into().unwrap()
                        } else {
                            [0.0; CIN]
                        };
                    }
                }
            }
        }
        let mut yb = lin.apply(&col, nb * fo);
        swoosh_r(&mut yb);
        yo.copy_from_slice(&yb);
        give(col);
        give(yb);
    });
    (y, to, fo)
}

impl Embed {
    /// Convolutions up to (not including) ConvNeXt: features (t x 80) -> (t' x 19 x 128), t' = (t - 7) / 2 + 1.
    /// `pad` rows of zeros before and after the output.
    fn convs(&self, feats: &[f32], t: usize, pad: usize) -> (Vec<f32>, usize) {
        // each output goes once the next convolution has read it
        let (x0, t, f) = conv3(feats, t, 80, 1, &self.c0, 1, 1, 1, 0);
        let (x1, t, f) = conv3(&x0, t, f, 8, &self.c1, 2, 2, 0, 0);
        give(x0);
        let (x, t, _) = conv3(&x1, t, f, 32, &self.c2, 1, 2, 0, pad);
        give(x1);
        (x, t)
    }

    /// ConvNeXt over `rows` (t_in x 19 x 128) giving rows `[3, t_in - 3)` of the time-padded result: the caller
    /// supplies 3 rows of context (zeros or cache) on each side.
    fn convnext(&self, rows: &[f32], t_in: usize) -> Vec<f32> {
        let t = t_in - 6;
        let row = FW * C3;
        let tb = (RB / FW).max(1); // time rows per block (x 19 frequency rows each): one task each
        let mut z = zeros(t * row);
        let work = t * FW * (2 * C3 * self.pw1.n() + 49 * C3);
        crate::par::chunks_mut(&mut z, tb * row, work, |blk, zo| {
            let (i0, nb) = (blk * tb, zo.len() / row);
            let mut y = zeros(nb * row);
            for i in i0..i0 + nb {
                for f in 0..FW {
                    let a = &mut y[(i - i0) * row + f * C3..(i - i0) * row + (f + 1) * C3];
                    let (f0, f1) = (3usize.saturating_sub(f), 7.min(FW + 3 - f));
                    let tap = |dt: usize, df: usize| {
                        let ff = f + df - 3;
                        (&self.dw_w[(dt * 7 + df) * C3..(dt * 7 + df + 1) * C3], &rows[(i + dt) * row + ff * C3..(i + dt) * row + (ff + 1) * C3])
                    };
                    taps(a, &self.dw_b, (0..7).flat_map(|dt| (f0..f1).map(move |df| (dt, df))).map(|(dt, df)| tap(dt, df)));
                }
            }
            let mut h = self.pw1.apply(&y, nb * FW);
            swoosh_l(&mut h);
            let mut zb = self.pw2.apply(&h, nb * FW);
            add(&mut zb, &rows[(3 + i0) * row..(3 + i0 + nb) * row]);
            zo.copy_from_slice(&zb);
            [y, h, zb].into_iter().for_each(give);
        });
        z
    }

    fn finish(&self, x: &[f32], t: usize) -> Vec<f32> {
        let mut y = self.out.apply(x, t);
        self.norm.apply(&mut y);
        y
    }
}

// ---------------------------------------------------------------------------------------------- model

/// A recognized token: vocabulary id, output frame (40 ms) and log-probability.
#[derive(Clone, Copy, Debug)]
pub struct Token {
    pub id: u32,
    pub frame: u32,
    pub logp: f32,
}


struct Joiner {
    enc: Linear,
    dec: Linear,
    out: Vec<(Linear, Vec<u32>)>, // per language: output rows of the allowed ids (shared + English + own), the ids
}

/// End-of-turn head (eou_head.py): P(the speaker has finished) from the second pass's last `HEAD_K` encoder frames
/// (attention pooled + the last one) and the decoder output after the last text tokens. Optional in the file.
pub const HEAD_K: usize = 50;
struct Head {
    e: Linear,
    pos: Vec<f32>, // HEAD_K x hidden
    att: Linear,
    d: Linear,
    out0: Linear,
    out2: Linear,
}

/// erf (Abramowitz & Stegun 7.1.26, |error| < 1.5e-7), for the exact GELU the head was trained with.
fn erf(x: f32) -> f32 {
    let t = 1.0 / (1.0 + 0.327_591_1 * x.abs());
    let y = 1.0 - (((((1.061_405_4 * t - 1.453_152_1) * t) + 1.421_413_7) * t - 0.284_496_74) * t + 0.254_829_6) * t * exp(-x * x);
    if x < 0.0 { -y } else { y }
}

fn gelu(x: &mut [f32]) {
    x.iter_mut().for_each(|v| *v = 0.5 * *v * (1.0 + erf(*v * core::f32::consts::FRAC_1_SQRT_2)));
}

impl Head {
    /// `enc_dim`: encoder output width, `dec_dim`: decoder output width (before the joiner).
    fn load(w: &mut Tensors, enc_dim: usize, dec_dim: usize) -> R<Option<Head>> {
        if !w.has("eou_head.e.0.weight") {
            return Ok(None);
        }
        let e = w.linear("eou_head.e.0", true, None, enc_dim)?;
        let hd = e.n();
        let d = w.linear("eou_head.d.0", true, None, dec_dim)?;
        let out0 = w.linear("eou_head.out.0", true, None, 2 * hd + d.n())?;
        Ok(Some(Head {
            pos: w.vec("eou_head.pos", HEAD_K * hd)?,
            att: w.linear("eou_head.att", true, Some(1), hd)?,
            out2: w.linear("eou_head.out.2", true, None, out0.n())?,
            e,
            d,
            out0,
        }))
    }

    /// enc: HEAD_K x 512 right-aligned (the first HEAD_K - valid rows unused), dec: decoder output before the joiner.
    fn prob(&self, enc: &[f32], valid: usize, dec: &[f32]) -> f32 {
        let k = HEAD_K;
        let valid = valid.clamp(1, k);
        let d = enc.len() / k;
        let mut h = self.e.apply(&enc[(k - valid) * d..], valid);
        gelu(&mut h);
        let hd = h.len() / valid;
        for (i, row) in h.chunks_exact_mut(hd).enumerate() {
            let p = &self.pos[(k - valid + i) * hd..(k - valid + i + 1) * hd];
            row.iter_mut().zip(p).for_each(|(a, b)| *a += b);
        }
        let sc = self.att.apply(&h, valid);
        let m = sc.iter().cloned().fold(f32::MIN, f32::max);
        let wts: Vec<f32> = sc.iter().map(|v| exp(v - m)).collect();
        let z: f32 = wts.iter().sum();
        let mut x = vec![0.0; 2 * hd];
        for (i, row) in h.chunks_exact(hd).enumerate() {
            row.iter().enumerate().for_each(|(j, v)| x[j] += wts[i] / z * v);
        }
        x[hd..].copy_from_slice(&h[(valid - 1) * hd..]);
        let mut dd = self.d.apply(dec, 1);
        gelu(&mut dd);
        x.extend_from_slice(&dd);
        let mut y = self.out0.apply(&x, 1);
        gelu(&mut y);
        sigmoid(self.out2.apply(&y, 1)[0])
    }
}

/// v5.9t hybrid decoder: an LSTM over the whole token history, added to the stateless output through a scalar gate
/// (decoder.py: embedding_out + gate * lstm_proj(lstm(embedding(y)))). One step per emitted token.
struct Lstm {
    ih: Linear, // 4H x D, bias = b_ih + b_hh
    hh: Linear, // 4H x H
    proj: Linear, // D x H
    gate: f32,
    hidden: usize,
}

impl Lstm {
    /// One step of torch.nn.LSTM (gate order i, f, g, o) on input x; updates h, c.
    fn step(&self, x: &[f32], h: &mut [f32], c: &mut [f32]) {
        let n = self.hidden;
        let mut g = self.ih.apply(x, 1);
        let r = self.hh.apply(h, 1);
        g.iter_mut().zip(&r).for_each(|(a, b)| *a += b);
        crate::kernels::vector(#[inline(always)] || {
            for j in 0..n {
                let (i, f, gg, o) = (sigmoid(g[j]), sigmoid(g[n + j]), tanh(g[2 * n + j]), sigmoid(g[3 * n + j]));
                c[j] = f * c[j] + i * gg;
                h[j] = o * tanh(c[j]);
            }
        });
    }
}

/// The decoder's token embeddings (vocabulary x d): f32, or int8 rows with one scale each (as in the file).
enum Emb {
    F32(Vec<f32>, usize),
    I8 { q: Vec<i8>, s: Vec<f32>, d: usize },
}

impl Emb {
    /// The embedding of token `id` (f32).
    fn row(&self, id: u32) -> Vec<f32> {
        let d = match self {
            Emb::F32(_, d) | Emb::I8 { d, .. } => *d,
        };
        let mut out = vec![0.0; d];
        self.row_into(id, &mut out);
        out
    }

    /// Writes the embedding of token `id` into `out[..d]`.
    fn row_into(&self, id: u32, out: &mut [f32]) {
        let id = id as usize;
        match self {
            Emb::F32(v, d) => out[..*d].copy_from_slice(&v[id * d..(id + 1) * d]),
            Emb::I8 { q, s, d } => {
                let sc = s[id];
                for (o, &c) in out[..*d].iter_mut().zip(&q[id * d..(id + 1) * d]) {
                    *o = c as f32 * sc;
                }
            }
        }
    }
}

/// LSTM input products (W_ih x + b) by token, for one beam-search pass (a few hundred KiB at most).
#[derive(Default)]
struct IhCache {
    ids: Vec<u32>,
    rows: Vec<Vec<f32>>,
}

impl IhCache {
    const MAX: usize = 64;

    fn has(&self, id: u32) -> bool {
        self.ids.contains(&id)
    }

    fn get(&self, id: u32) -> &[f32] {
        &self.rows[self.ids.iter().position(|&i| i == id).expect("cached")]
    }

    /// Keeps the newest MAX (the oldest goes: a beam search moves on through the text).
    fn put(&mut self, id: u32, row: &[f32]) {
        if self.ids.len() == Self::MAX {
            self.ids.remove(0);
            self.rows.remove(0);
        }
        self.ids.push(id);
        self.rows.push(row.to_vec());
    }
}

/// Most zero-duration tokens on one frame in TDT greedy before it is forced on (the server scorer's max_sym).
const TDT_MAX_SYM: usize = 5;

/// One beam-search hypothesis: decoder state, total log-probability, tokens, context graph state.
#[derive(Clone)]
pub struct Hyp {
    dec: Decoding,
    logp: f32,
    toks: Vec<Token>,
    pending: bool, // TDT beam: the last token is not yet in `dec` (advanced only if the hypothesis survives pruning)
    ctx: u16,      // Aho-Corasick context biasing state (0 when unused)
}

struct DecConv2 {
    k2: usize,
    dw_w: Vec<f32>, // dec_dim x k2
    dw_b: Vec<f32>, // dec_dim
    lin_in: Linear, // dec_dim -> dec_dim (chunked into v, g)
    lin_out: Linear, // dec_dim/2 -> dec_dim
    gate: f32,
}

pub struct Model {
    head: Option<Head>,
    embed: Option<Embed>,
    stacks: Vec<Stack>,
    out_down: Vec<f32>,
    zap: Option<crate::zapformer::ZapEncoder>,
    lang_vec: Vec<Vec<f32>>,
    /// tinyasr 4: per-language vector added to the decoder output (empty in older files), so the language code
    /// reaches the joiner at every step and not only the encoder input
    lang_dec: Vec<Vec<f32>>,
    dec_emb: Emb,
    dec_conv: Vec<f32>, // dim x 4 x k1 (groups of 4 channels)
    dec_conv2: Option<DecConv2>,
    dec_dim: usize,
    context: usize,
    joiner: Joiner,
    lstm: Option<Lstm>,
    dur: Option<Linear>, // TDT duration head (durations 0..n-1) on the joiner hidden; None = RNN-T
    pos_dim: usize,
    pub left: usize,
    pub chunk: usize,
    pub pieces: Vec<String>,
    /// The languages, in the model's order (its lang_embed rows and output blocks).
    pub langs: Vec<LangInfo>,
    /// VAD speech hysteresis thresholds: speech starts above `vad_on` and ends at or below `vad_off` (TZF7: "vad_on" /
    /// "vad_off" text settings; default 0.5 / 0.35).
    pub vad_on: f32,
    pub vad_off: f32,
}

/// A language of the model: its code and how its text is written, all from the model file (TZF3: "lang.K" = code,
/// "lang.K.full_stop", "lang.K.quotes", "lang.K.own", "lang.K.syllables"; TZF6: "lang.K.units", "lang.K.ends",
/// "lang.K.trim"; older files: [`legacy_langs`]).
pub struct LangInfo {
    pub code: String,
    /// `code` NUL-terminated (the C API hands it out).
    pub code0: String,
    /// The full stop a sentence gets when the model wrote none.
    pub full_stop: char,
    /// What the model's « » are shown as (None: as written).
    pub quotes: Option<(char, char)>,
    /// Letters of the shared token block only this language may write (another language's tokens with them are left out).
    pub own: String,
    /// The timed units of a word ("lang.K.units": "word", "char", "khmer"; the TZF3 "lang.K.syllables" = 1 is Khmer).
    pub units: Units,
    /// Marks that end a sentence besides . ? ! … ។ ؟ ("lang.K.ends", Chinese 。？！).
    pub ends: String,
    /// Trailing marks dropped before an added full stop besides , ; : — – - ، ؛ ("lang.K.trim", Chinese ，、；：).
    pub trim: String,
}

/// How a word is cut into timed units for the output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Units {
    /// Whole words (spaces between words).
    Word,
    /// One unit per character of a script written without spaces (Chinese).
    Char,
    /// Khmer syllables (no spaces inside a phrase).
    Khmer,
}

impl LangInfo {
    pub(crate) fn new(code: &str) -> LangInfo {
        LangInfo { code: code.into(), code0: crate::compat::cat2(code, "\0"), full_stop: '.', quotes: None, own: String::new(), units: Units::Word,
                   ends: String::new(), trim: String::new() }
    }
}

/// The languages of a TZF1/TZF2 file (library version 2): "lang.K" = index into the codes of that version (files from
/// en-ru-uz on), older files by their count; the writing rules of those models.
fn legacy_langs(w: &Tensors, n: usize) -> R<Vec<LangInfo>> {
    const V2: [&str; 9] = ["en", "ru", "uk", "es", "it", "pt", "uz", "fa", "km"];
    let codes: Vec<&str> = if w.cfg.contains_key("lang.0") {
        (0..n).map(|k| w.c(&crate::compat::cat_idx("lang.", k, ""), 0, V2.len() - 1).map(|i| V2[i])).collect::<R<_>>()?
    } else {
        match n {
            3 => vec!["en", "ru", "uk"],
            4 => vec!["en", "es", "it", "pt"],
            _ => return Err("model file: unknown language set"),
        }
    };
    Ok(codes
        .into_iter()
        .map(|c| {
            let mut l = LangInfo::new(c);
            match c {
                "uk" => l.own = "ґҐ".into(),
                "km" => (l.full_stop, l.quotes, l.units) = ('។', Some(('“', '”')), Units::Khmer),
                _ => {}
            }
            l
        })
        .collect())
}

/// The languages of a TZF3 file: every rule from its text settings.
#[cold]
fn file_langs(w: &Tensors, n: usize) -> R<Vec<LangInfo>> {
    let one = |k: usize, key: &str| w.text.get(&crate::compat::cat2(&crate::compat::cat_idx("lang.", k, "."), key)).and_then(|s| s.chars().next());
    (0..n)
        .map(|k| {
            let code = w.text.get(&crate::compat::cat_idx("lang.", k, "")).filter(|c| !c.is_empty()).ok_or(SETTING)?;
            let mut l = LangInfo::new(code);
            l.full_stop = one(k, "full_stop").unwrap_or('.');
            l.quotes = w.text.get(&crate::compat::cat_idx("lang.", k, ".quotes")).and_then(|q| {
                let mut c = q.chars();
                Some((c.next()?, c.next()?))
            });
            l.own = w.text.get(&crate::compat::cat_idx("lang.", k, ".own")).cloned().unwrap_or_default();
            // Khmer files (en-km) set only the TZF3 syllable flag; a TZF6 file names its units
            if w.cfg.get(&crate::compat::cat_idx("lang.", k, ".syllables")).is_some_and(|&v| v != 0) {
                l.units = Units::Khmer;
            }
            match w.text.get(&crate::compat::cat_idx("lang.", k, ".units")).map(String::as_str) {
                Some("char") => l.units = Units::Char,
                Some("khmer") => l.units = Units::Khmer,
                Some("word") => l.units = Units::Word,
                Some(_) => return Err("model file: unknown lang.K.units"),
                None => {}
            }
            l.ends = w.text.get(&crate::compat::cat_idx("lang.", k, ".ends")).cloned().unwrap_or_default();
            l.trim = w.text.get(&crate::compat::cat_idx("lang.", k, ".trim")).cloned().unwrap_or_default();
            Ok(l)
        })
        .collect()
}

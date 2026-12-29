impl Model {
}

/// Most tokens emitted on one encoder frame in greedy search (from the MAX_SYMBOLS env var in std builds).
#[cfg(feature = "std")]
static MAX_SYMBOLS_ENV: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
#[cfg(feature = "std")]
fn max_symbols() -> usize {
    *MAX_SYMBOLS_ENV.get_or_init(|| std::env::var("MAX_SYMBOLS").ok().and_then(|v| v.parse().ok()).unwrap_or(3))
}
#[cfg(not(feature = "std"))]
fn max_symbols() -> usize {
    3
}

impl Model {
    /// The recognizer from its .tzf file. Every shape the model runs with is checked here against the settings and
    /// the other tensors, so a corrupted file or one for another version of the library is an error, never a crash
    /// later.
    #[cold]
    pub fn from_bytes(b: &[u8]) -> Result<Model, &'static str> {
        Self::from_tensors(Tensors::parse(b)?)
    }

    /// Load a `.tzf` model directly from disk, reading one tensor at a time (~1 MiB scratch buffer)
    /// instead of holding the full raw file in RAM alongside the packed model.
    #[cfg(feature = "std")]
    #[cold]
    pub fn from_file(path: &std::path::Path) -> Result<Model, &'static str> {
        let file = std::fs::File::open(path).map_err(|_| "model file: cannot open")?;
        Self::from_tensors(Tensors::parse_file(file)?)
    }

    #[cold]
    fn from_tensors(mut w: Tensors<'_>) -> Result<Model, &'static str> {
        let left = w.c("left_context", 0, 1024)?;
        let chunk = w.c("chunk", 1, 512)?;
        let context = w.c("context", 1, 16)?;
        let is_zap = w.text.get("arch").map(String::as_str) == Some("zapformer") || w.cfg.get("arch") == Some(&1);
        let (embed, stacks, out_down, zap, d0, enc_dim, pos_dim) = if is_zap {
            let z = crate::zapformer::ZapEncoder::load(&mut w)?;
            let (d0, enc_dim) = (z.d0, z.enc_dim);
            (None, Vec::new(), Vec::new(), Some(z), d0, enc_dim, 0usize)
        } else {
            let ns = w.c("n_stacks", 1, 16)?;
            let pos_dim = w.c("pos_dim", 2, 1024)?;
            let mut stacks: Vec<Stack> = Vec::new();
            for s in 0..ns {
            let g = |w: &Tensors, k: &str, lo, hi| w.c(&crate::compat::cat_idx(&crate::compat::cat2(k, "."), s, ""), lo, hi);
            let dim = g(&w, "encoder_dim", 4, 4096)?;
            let nl = g(&w, "num_encoder_layers", 1, 64)?;
            let ds = g(&w, "downsampling_factor", 1, 64)?;
            let heads = g(&w, "num_heads", 1, 64)?;
            let qd = g(&w, "query_head_dim", 1, 1024)?;
            let pd = g(&w, "pos_head_dim", 1, 1024)?;
            let kernel = g(&w, "cnn_module_kernel", 1, 255)?;
            let half = kernel / 2 + 1;
            let hid = 3 * dim / 4;
            let base = crate::compat::cat_idx("encoder.encoders.", s, if ds == 1 { "" } else { ".encoder" });
            let mut layers: Vec<Layer> = Vec::new();
            for l in 0..nl {
                let p = crate::compat::cat_idx(&crate::compat::cat2(&base, ".layers."), l, "");
                let ff = |w: &mut Tensors, n: &str| -> R<FeedForward> {
                    let pn = crate::compat::cat3(&p, ".", n);
                    let inp = w.linear(&crate::compat::cat2(&pn, ".in_proj"), true, None, dim)?;
                    let out = w.linear(&crate::compat::cat2(&pn, ".out_proj"), true, Some(dim), inp.n())?;
                    Ok(FeedForward { inp, out })
                };
                let conv = |w: &mut Tensors, n: &str| -> R<Conv> {
                    let pn = crate::compat::cat3(&p, ".", n);
                    let q = |x: &str| crate::compat::cat3(&pn, ".", x);
                    let sc = w.vec(&q("depthwise_conv.chunkwise_conv_scale"), 2 * dim * kernel)?;
                    let (l, r) = sc.split_at(dim * kernel);
                    let mut scale = transpose(l, dim, kernel);
                    scale.extend(transpose(r, dim, kernel));
                    Ok(Conv {
                        inp: w.linear(&q("in_proj"), true, Some(2 * dim), dim)?,
                        causal_w: transpose(&w.vec(&q("depthwise_conv.causal_conv.weight"), dim * half)?, dim, half),
                        causal_b: w.vec(&q("depthwise_conv.causal_conv.bias"), dim)?,
                        chunk_w: transpose(&w.vec(&q("depthwise_conv.chunkwise_conv.weight"), dim * kernel)?, dim, kernel),
                        chunk_b: w.vec(&q("depthwise_conv.chunkwise_conv.bias"), dim)?,
                        scale,
                        out: w.linear(&q("out_proj"), true, Some(dim), dim)?,
                        dim,
                        kernel,
                    })
                };
                let sa = |w: &mut Tensors, n: &str| -> R<SelfAttn> {
                    let pn = crate::compat::cat3(&p, ".", n);
                    let inp = w.linear(&crate::compat::cat2(&pn, ".in_proj"), true, None, dim)?;
                    if inp.n() % heads != 0 {
                        return Err(SHAPE);
                    }
                    let out = w.linear(&crate::compat::cat2(&pn, ".out_proj"), true, Some(dim), inp.n())?;
                    Ok(SelfAttn { inp, out, heads })
                };
                let layer = Layer {
                    attn: AttnWeights {
                        in_proj: w.linear(&crate::compat::cat2(&p, ".self_attn_weights.in_proj"), true, Some(2 * heads * qd + heads * pd), dim)?,
                        pos: w.linear(&crate::compat::cat2(&p, ".self_attn_weights.linear_pos"), false, Some(heads * pd), pos_dim)?,
                        heads,
                        qd,
                        pd,
                    },
                    ff1: ff(&mut w, "feed_forward1")?,
                    ff2: ff(&mut w, "feed_forward2")?,
                    ff3: ff(&mut w, "feed_forward3")?,
                    nonlin: NonlinAttn {
                        inp: w.linear(&crate::compat::cat2(&p, ".nonlin_attention.in_proj"), true, Some(3 * hid), dim)?,
                        out: w.linear(&crate::compat::cat2(&p, ".nonlin_attention.out_proj"), true, Some(dim), hid)?,
                        hid,
                    },
                    sa1: sa(&mut w, "self_attn1")?,
                    sa2: sa(&mut w, "self_attn2")?,
                    conv1: conv(&mut w, "conv_module1")?,
                    conv2: conv(&mut w, "conv_module2")?,
                    norm: BiasNorm::load(&mut w, &crate::compat::cat2(&p, ".norm"), dim)?,
                    bypass: w.vec(&crate::compat::cat2(&p, ".bypass.bypass_scale"), dim)?,
                    bypass_mid: w.vec(&crate::compat::cat2(&p, ".bypass_mid.bypass_scale"), dim)?,
                };
                // the streaming state of every layer is laid out as layer 0's
                if let Some(l0) = layers.first() {
                    if layer.sa1.inp.n() != l0.sa1.inp.n() || layer.sa2.inp.n() != l0.sa2.inp.n() {
                        return Err(SHAPE);
                    }
                }
                layers.push(layer);
            }
            let (down, combine) = if ds == 1 {
                (vec![], vec![])
            } else {
                (softmax(&w.vec(&crate::compat::cat_idx("encoder.encoders.", s, ".downsample.bias"), ds)?), w.vec(&crate::compat::cat_idx("encoder.encoders.", s, ".out_combiner.bypass_scale"), dim)?)
            };
            stacks.push(Stack { layers, dim, ds, down, combine });
        }
        let d0 = stacks[0].dim;
        let enc_dim = stacks.iter().map(|s| s.dim).max().unwrap_or(d0); // the full-dim output (`encode`)
        let out_down = softmax(&w.vec_in("encoder.downsample_output.bias", 1, 64)?);
        // front end: im2col weights stay PyTorch (cout, cin*9); `out` takes (f, c) instead of (c, f)
        let (od, odata) = w.take("encoder_embed.out.weight")?;
        let ok = FW * C3;
        if od.first() != Some(&d0) || od[1..].iter().product::<usize>() != ok {
            return Err(SHAPE);
        }
        // column f * C3 + c reads PyTorch's c * FW + f
        let perm = |p: usize| (p % C3) * FW + p / C3;
        let out_w = match odata {
            Data::Int(q) if q.per_row(ok) => Weight::I8(QuantF::new(d0, ok, |j, p| q.code(j, perm(p)), |j| q.scale(j, 0))),
            data => {
                let ow = data.f32(&od);
                let ow2: Vec<f32> = (0..d0 * ok).map(|i| ow[(i / ok) * ok + perm(i % ok)]).collect();
                Weight::F32(Packed::from_rows(&ow2, d0, ok))
            }
        };
        let pw1 = w.linear("encoder_embed.convnext.pointwise_conv1", true, None, C3)?;
            let embed = Embed {
                c0: w.conv_linear("encoder_embed.conv.0", 8, 1)?,
                c1: w.conv_linear("encoder_embed.conv.4", 32, 8)?,
                c2: w.conv_linear("encoder_embed.conv.7", C3, 32)?,
                dw_w: transpose(&w.vec("encoder_embed.convnext.depthwise_conv.weight", C3 * 49)?, C3, 49),
                dw_b: w.vec("encoder_embed.convnext.depthwise_conv.bias", C3)?,
                pw2: w.linear("encoder_embed.convnext.pointwise_conv2", true, Some(C3), pw1.n())?,
                pw1,
                out: Linear { w: out_w, b: Some(w.vec("encoder_embed.out.bias", d0)?) },
                norm: BiasNorm::load(&mut w, "encoder_embed.out_norm", d0)?,
            };
            (Some(embed), stacks, out_down, None, d0, enc_dim, pos_dim)
        };
        // the languages: the file's own codes and rules (TZF3), or those of the version 2 codes
        let n = w.c("n_langs", 1, 256)?;
        let langs = if w.text.is_empty() { legacy_langs(&w, n)? } else { file_langs(&w, n)? };
        let le = w.get("lang_embed.weight")?.1;
        if le.len() < n * d0 {
            return Err(SHAPE);
        }
        let lang_vec = (0..n).map(|k| le[k * d0..(k + 1) * d0].to_vec()).collect();
        // decoder: embedding (vocabulary x dec_dim, dec_dim in groups of 4) and its convolution over `context` tokens
        let (dd, demb) = w.take("decoder.embedding.weight")?;
        let dec_dim: usize = dd.get(1..).map_or(0, |r| r.iter().product());
        if dd.len() < 2 || dec_dim == 0 || dec_dim % 4 != 0 || dd[0] == 0 {
            return Err(SHAPE);
        }
        let dec_emb = match demb {
            Data::Int(q) if q.per_row(dec_dim) => Emb::I8 {
                q: (0..dd[0] * dec_dim).map(|i| q.code(i / dec_dim, i % dec_dim)).collect(),
                s: (0..dd[0]).map(|r| q.scale(r, 0)).collect(),
                d: dec_dim,
            },
            data => Emb::F32(data.f32(&dd), dec_dim),
        };
        let dec_conv2_k = if w.cfg.contains_key("dec_conv2_k") { w.c("dec_conv2_k", 0, 16)? } else { 0 };
        let k1 = if dec_conv2_k > 1 {
            let k = context.checked_sub(dec_conv2_k - 1).ok_or(SETTING)?;
            if k == 0 || dec_dim % 2 != 0 {
                return Err(SHAPE);
            }
            k
        } else {
            context
        };
        let dec_conv_raw = w.vec("decoder.conv.weight", dec_dim * 4 * k1)?;
        // Pack dec_conv into ((g * k1 + k) * 4 + i) * 4 + (o % 4) when dec_dim % 4 == 0 for fast NEON 4x4 grouped conv.
        let dec_conv = if dec_dim % 4 == 0 {
            let ng = dec_dim / 4;
            let mut packed = vec![0.0f32; ng * k1 * 16];
            for g in 0..ng {
                for l in 0..4 {
                    let o = g * 4 + l;
                    for i in 0..4 {
                        for k in 0..k1 {
                            packed[(g * k1 + k) * 16 + i * 4 + l] = dec_conv_raw[(o * 4 + i) * k1 + k];
                        }
                    }
                }
            }
            packed
        } else {
            dec_conv_raw
        };
        let dec_conv2 = if dec_conv2_k > 1 {
            let dw_w = w.vec("decoder.conv2_dw.weight", dec_dim * dec_conv2_k)?;
            let dw_b = w.vec("decoder.conv2_dw.bias", dec_dim)?;
            let lin_in = w.linear("decoder.conv2_in", true, Some(dec_dim), dec_dim)?;
            let lin_out = w.linear("decoder.conv2_out", false, Some(dec_dim), dec_dim / 2)?;
            let gate = w.scalar("decoder.conv2_gate.g")?;
            if !gate.is_finite() {
                return Err(SHAPE);
            }
            Some(DecConv2 { k2: dec_conv2_k, dw_w, dw_b, lin_in, lin_out, gate })
        } else {
            None
        };
        let lang_dec: Vec<Vec<f32>> = if w.has("lang_dec.weight") {
            let ld = w.get("lang_dec.weight")?.1;
            if ld.len() < n * dec_dim {
                return Err(SHAPE);
            }
            (0..n).map(|k| ld[k * dec_dim..(k + 1) * dec_dim].to_vec()).collect()
        } else {
            Vec::new()
        };
        // joiner: every id a language can emit (< shared + n * lang_size) has an output row and a decoder embedding
        let shared = w.c("shared", 0, 1 << 16)?;
        let size = w.c("lang_size", 0, 1 << 16)?;
        let enc = w.linear("joiner.encoder_proj", true, None, enc_dim)?;
        let jdim = enc.n();
        let (jd, jdata) = w.take("joiner.output_linear.weight")?;
        let vocab = jd.first().copied().unwrap_or(0);
        if vocab == 0 || jd[1..].iter().product::<usize>() != jdim || shared + size == 0 || shared + n * size > vocab || vocab > dd[0] {
            return Err(SHAPE);
        }
        // int8 rows stay int8 (multiplied in f32: `QuantF`)
        let jw = match jdata {
            Data::Int(q) if q.per_row(jdim) => Ok(q),
            data => Err(data.f32(&jd)),
        };
        let jb = w.vec("joiner.output_linear.bias", vocab)?;
        let (shared, size) = (shared as u32, size as u32);
        // "first_block_all" (TZF5, 2026-11-23, fr-de): 0 = block 0 is the first language's own, not English for every
        // language (the fr-de model has no English block: its de must not write fr pieces); absent or 1: as before
        let first_all = w.cfg.get("first_block_all").is_none_or(|&v| v != 0);
        let out = (0..n as u32)
            .map(|k| {
                // shared block + English + the language's own block; a piece with a letter another language owns (ґ:
                // Ukrainian; TZF6 Chinese: zh owns the Simplified-only characters, zh_tw the Traditional-only ones, so
                // each code writes one script) only for the languages that own it
                let mine: BTreeSet<char> = langs[k as usize].own.chars().collect();
                let theirs: BTreeSet<char> = langs.iter().flat_map(|l| l.own.chars()).filter(|c| !mine.contains(c)).collect();
                let first = if first_all || k == 0 { shared + size } else { shared };
                let mut ids: Vec<u32> = (0..first).collect();
                if k != 0 {
                    ids.extend(shared + k * size..shared + (k + 1) * size);
                }
                if !theirs.is_empty() {
                    ids.retain(|&i| !w.pieces.get(i as usize).is_some_and(|p| p.chars().any(|c| theirs.contains(&c))));
                }
                let lw = match &jw {
                    Ok(q) => Weight::I8(QuantF::new(ids.len(), jdim, |j, p| q.code(ids[j] as usize, p), |j| q.scale(ids[j] as usize, 0))),
                    Err(jw) => {
                        let mut rows = Vec::with_capacity(ids.len() * jdim);
                        for &i in &ids {
                            rows.extend_from_slice(&jw[i as usize * jdim..(i as usize + 1) * jdim]);
                        }
                        Weight::F32(Packed::from_rows(&rows, ids.len(), jdim))
                    }
                };
                let b = ids.iter().map(|&i| jb[i as usize]).collect();
                (Linear { w: lw, b: Some(b) }, ids)
            })
            .collect::<Vec<_>>();
        if out.iter().any(|(_, ids)| ids.first() != Some(&0)) {
            return Err(SHAPE); // the blank (0) is every language's first output
        }
        let joiner = Joiner { enc, dec: w.linear("joiner.decoder_proj", true, Some(jdim), dec_dim)?, out };
        let dur = if w.has("joiner.duration_linear.weight") { Some(w.linear("joiner.duration_linear", true, None, jdim)?) } else { None };
        if dur.as_ref().is_some_and(|d| d.n() < 2) {
            return Err(SHAPE);
        }
        let lstm = if w.has("decoder.lstm.weight_ih_l0") {
            let b2 = w.vec_in("decoder.lstm.bias_hh_l0", 4, 1 << 16)?;
            let hidden = b2.len() / 4;
            if b2.len() % 4 != 0 {
                return Err(SHAPE);
            }
            let b1 = w.vec("decoder.lstm.bias_ih_l0", 4 * hidden)?;
            let mut ih = w.linear_named("decoder.lstm.weight_ih_l0", None, Some(4 * hidden), dec_dim)?;
            ih.b = Some(b1.iter().zip(&b2).map(|(a, b)| a + b).collect());
            let hh = w.linear_named("decoder.lstm.weight_hh_l0", None, Some(4 * hidden), hidden)?;
            let proj = w.linear_named("decoder.lstm_proj.weight", None, Some(dec_dim), hidden)?;
            Some(Lstm { ih, hh, proj, gate: w.scalar("decoder.lstm_gate_m.g")?, hidden })
        } else {
            None
        };
        let head = Head::load(&mut w, enc_dim, dec_dim)?;
        let (vad_on, vad_off) = vad_thresholds(&w.text)?;
        Ok(Model {
            head,
            embed,
            stacks,
            out_down,
            zap,
            lang_vec,
            lang_dec,
            dec_emb,
            dec_conv,
            dec_conv2,
            dec_dim,
            context,
            joiner,
            lstm,
            dur,
            pos_dim,
            left,
            chunk,
            pieces: core::mem::take(&mut w.pieces),
            langs,
            vad_on,
            vad_off,
        })
    }

    /// Stacks + output combination: x (t x dim0) at 50 Hz -> (ceil(t / 2) x 512) at 25 Hz.
    fn encode(&self, x: Vec<f32>, t: usize, mut states: Option<&mut [Vec<LayerState>]>, masked: &[bool]) -> (Vec<f32>, usize) {
        let mut outs: Vec<Vec<f32>> = Vec::new();
        let mut cur = x;
        let mut cd = self.stacks[0].dim;
        let left = if states.is_some() { self.left } else { 0 };
        for (s, st) in self.stacks.iter().enumerate() {
            if st.dim != cd {
                // convert_num_channels: truncate or zero-pad to this stack's width
                let mut y = zeros(t * st.dim);
                let m = st.dim.min(cd);
                for i in 0..t {
                    y[i * st.dim..i * st.dim + m].copy_from_slice(&cur[i * cd..i * cd + m]);
                }
                give(core::mem::replace(&mut cur, y));
                cd = st.dim;
            }
            let ls = states.as_deref_mut().map(|all| &mut all[s][..]);
            st.forward(&mut cur, t, ls, left, masked, self.pos_dim);
            outs.push(copy(&cur));
        }
        // full-dim output: the last stack, then the extra channels of earlier, wider stacks
        let last = self.stacks.len() - 1;
        let mut pieces = vec![(last, 0, self.stacks[last].dim)];
        let mut od = self.stacks[last].dim;
        for i in (0..last).rev() {
            let d = self.stacks[i].dim;
            if d > od {
                pieces.push((i, od, d));
                od = d;
            }
        }
        let mut full = zeros(t * od);
        for i in 0..t {
            let mut o = 0;
            for &(s, a, b) in &pieces {
                let sd = self.stacks[s].dim;
                full[i * od + o..i * od + o + b - a].copy_from_slice(&outs[s][i * sd + a..i * sd + b]);
                o += b - a;
            }
        }
        let r = downsample(&full, t, od, &self.out_down);
        give(full);
        give(cur);
        outs.into_iter().for_each(give);
        r
    }

    /// Full-context encoder output (frames at 25 Hz x 512) for fbank features (t x 80).
    pub fn encode_full(&self, feats: &[f32], t: usize, lang: usize) -> (Vec<f32>, usize) {
        if let Some(z) = &self.zap {
            return z.encode(feats, t, &self.lang_vec[lang], 0, 0);
        }
        let Some(emb) = &self.embed else {
            return (Vec::new(), 0);
        };
        // the front end's buffers (each t x 19 x 128) go as soon as they are used, before the encoder runs
        let (mut e, tc) = {
            // with ConvNeXt's 3 rows of zero context on each side
            let (rows, tc) = emb.convs(feats, t, 3);
            let x = emb.convnext(&rows, tc + 6);
            drop(rows);
            (emb.finish(&x, tc), tc)
        };
        let lv = &self.lang_vec[lang];
        e.chunks_exact_mut(lv.len()).for_each(|r| add(r, lv));
        self.encode(e, tc, None, &[])
    }

    fn decoder_out(&self, ctx: &[u32], h: &[f32], lang: usize) -> Vec<f32> {
        let mut y = self.decoder_y(ctx);
        if let Some(l) = &self.lstm {
            let p = l.proj.apply(h, 1);
            y.iter_mut().zip(&p).for_each(|(a, b)| *a += l.gate * b);
        }
        if let Some(v) = self.lang_dec.get(lang) {
            add(&mut y, v);
        }
        self.joiner.dec.apply(&y, 1)
    }

    /// `advance` for several hypotheses at once: the LSTM, its projection and the joiner's decoder projection run as
    /// one batch.
    fn advance_batch(&self, decs: &mut [&mut Decoding], ids: &[u32], ihc: &mut IhCache) {
        let n = decs.len();
        if n == 0 {
            return;
        }
        let d = self.dec_dim;
        let mut ys: Vec<f32> = if let Some(c2) = &self.dec_conv2 {
            // Batch c2.lin_in and c2.lin_out across all `n` hypotheses instead of running m=1 per hypothesis.
            let mut dws = vec![0.0f32; n * d];
            let mut last_h1s = vec![0.0f32; n * d];
            for (b, (dec, &id)) in decs.iter_mut().zip(ids).enumerate() {
                dec.ctx.push(id);
                self.decoder_conv2_pre(&dec.ctx, c2, &mut dws[b * d..(b + 1) * d], &mut last_h1s[b * d..(b + 1) * d]);
            }
            let vg = c2.lin_in.apply(&dws, n);
            let half = d / 2;
            let mut mids = vec![0.0f32; n * half];
            for b in 0..n {
                let vgr = &vg[b * d..(b + 1) * d];
                let mr = &mut mids[b * half..(b + 1) * half];
                for j in 0..half {
                    let g = vgr[half + j];
                    mr[j] = vgr[j] * (g * sigmoid(g));
                }
            }
            let res = c2.lin_out.apply(&mids, n);
            let gate = c2.gate;
            for o in 0..n * d {
                last_h1s[o] += gate * res[o];
            }
            last_h1s
        } else {
            let mut ys = Vec::with_capacity(n * d);
            for (dec, &id) in decs.iter_mut().zip(ids) {
                dec.ctx.push(id);
                ys.extend(self.decoder_y(&dec.ctx));
            }
            ys
        };
        if let Some(l) = &self.lstm {
            let hn = l.hidden;
            let mut hp = Vec::with_capacity(n * hn);
            for dec in decs.iter() {
                hp.extend_from_slice(&dec.h);
            }
            // the input part depends on the token alone: computed once per token in this pass (row-wise, so the
            // same values as in a batch)
            let mut new: Vec<u32> = Vec::new();
            for &id in ids {
                if !ihc.has(id) && !new.contains(&id) {
                    new.push(id);
                }
            }
            let gi = if new.is_empty() {
                Vec::new()
            } else {
                let mut x = Vec::with_capacity(new.len() * d);
                new.iter().for_each(|&id| x.extend_from_slice(&self.dec_emb.row(id)));
                l.ih.apply(&x, new.len())
            };
            let mut g = Vec::with_capacity(n * 4 * hn);
            for &id in ids {
                match new.iter().position(|&j| j == id) {
                    Some(j) => g.extend_from_slice(&gi[j * 4 * hn..(j + 1) * 4 * hn]),
                    None => g.extend_from_slice(ihc.get(id)),
                }
            }
            for (j, &id) in new.iter().enumerate() {
                ihc.put(id, &gi[j * 4 * hn..(j + 1) * 4 * hn]);
            }
            let r = l.hh.apply(&hp, n);
            g.iter_mut().zip(&r).for_each(|(a, b)| *a += b);
            for (b, dec) in decs.iter_mut().enumerate() {
                let g = &g[b * 4 * hn..(b + 1) * 4 * hn];
                let (c, h) = (&mut dec.c, &mut dec.h);
                crate::kernels::vector(#[inline(always)] || {
                    for j in 0..hn {
                        let (i, f, gg, o) = (sigmoid(g[j]), sigmoid(g[hn + j]), tanh(g[2 * hn + j]), sigmoid(g[3 * hn + j]));
                        c[j] = f * c[j] + i * gg;
                        h[j] = o * tanh(c[j]);
                    }
                });
            }
            let mut hs = Vec::with_capacity(n * hn);
            decs.iter().for_each(|dec| hs.extend_from_slice(&dec.h));
            let p = l.proj.apply(&hs, n);
            ys.iter_mut().zip(&p).for_each(|(a, b)| *a += l.gate * b);
        }
        if !self.lang_dec.is_empty() {
            for (b, dec) in decs.iter().enumerate() {
                if let Some(v) = self.lang_dec.get(dec.lang) {
                    add(&mut ys[b * d..(b + 1) * d], v);
                }
            }
        }
        let o = self.joiner.dec.apply(&ys, n);
        let jd = o.len() / n;
        for (b, dec) in decs.iter_mut().enumerate() {
            dec.out = o[b * jd..(b + 1) * jd].to_vec();
        }
    }
}

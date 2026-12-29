// Moonframe: the same `impl`, in two files.
impl Model {
    /// Joiner hidden of every hypothesis at encoder frame i (rows), from the projected encoder output `ep`.
    fn joint_rows(&self, ep: &[f32], i: usize, decs: &[&Decoding]) -> Vec<f32> {
        let jd = self.joiner.enc.n();
        let mut h = Vec::with_capacity(decs.len() * jd);
        for dec in decs {
            let at = h.len();
            h.resize(at + jd, 0.0);
            let (hr, e) = (&mut h[at..], &ep[i * jd..(i + 1) * jd]);
            crate::kernels::vector(#[inline(always)] || hr.iter_mut().zip(e).zip(&dec.out).for_each(|((v, e), o)| *v = tanh(e + o)));
        }
        h
    }

    /// Emit `id`: extend the history, advance the LSTM, recompute the decoder output.
    fn advance(&self, dec: &mut Decoding, id: u32) {
        dec.ctx.push(id);
        if let Some(l) = &self.lstm {
            l.step(&self.dec_emb.row(id), &mut dec.h, &mut dec.c);
        }
        dec.out = self.decoder_out(&dec.ctx, &dec.h, dec.lang);
    }

    /// Make `dec` decode for `lang` (its decoder output carries the language vector; a stream may switch language).
    fn ensure_lang(&self, dec: &mut Decoding, lang: usize) {
        if dec.lang != lang {
            dec.lang = lang;
            dec.out = self.decoder_out(&dec.ctx, &dec.h, lang);
        }
    }


    /// Computes the first grouped conv + depthwise conv2 stage of `decoder_y` for one context,
    /// writing `dw[..d]` and `last_h1[..d]`.
    fn decoder_conv2_pre(&self, ctx: &[u32], c2: &DecConv2, dw: &mut [f32], last_h1: &mut [f32]) {
        let d = self.dec_dim;
        let c = self.context;
        let k2 = c2.k2;
        let k1 = c + 1 - k2;
        let mut rows = vec![0.0f32; c * d];
        for (idx, &tok) in ctx[ctx.len() - c..].iter().enumerate() {
            self.dec_emb.row_into(tok, &mut rows[idx * d..(idx + 1) * d]);
        }
        let mut h1 = vec![0.0f32; k2 * d];
        if d % 4 == 0 {
            for t in 0..k2 {
                crate::kernels::dec_conv_g4(&self.dec_conv, &rows[t * d..(t + k1) * d], d, k1, &mut h1[t * d..(t + 1) * d]);
            }
        } else {
            for t in 0..k2 {
                let h1_t = &mut h1[t * d..(t + 1) * d];
                for o in 0..d {
                    let g = o / 4;
                    let mut a = 0.0;
                    for i in 0..4 {
                        for k in 0..k1 {
                            a += self.dec_conv[(o * 4 + i) * k1 + k] * rows[(t + k) * d + g * 4 + i];
                        }
                    }
                    h1_t[o] = a.max(0.0);
                }
            }
        }
        for o in 0..d {
            let mut a = c2.dw_b[o];
            for t in 0..k2 {
                a += c2.dw_w[o * k2 + t] * h1[t * d + o];
            }
            dw[o] = a;
        }
        last_h1.copy_from_slice(&h1[(k2 - 1) * d..k2 * d]);
    }

    /// Decoder output before the joiner's projection (dec_dim), for the last `context` tokens of `ctx`.
    fn decoder_y(&self, ctx: &[u32]) -> Vec<f32> {
        let d = self.dec_dim;
        let c = self.context;
        if let Some(c2) = &self.dec_conv2 {
            let mut dw = vec![0.0f32; d];
            let mut y = vec![0.0f32; d];
            self.decoder_conv2_pre(ctx, c2, &mut dw, &mut y);
            let vg = c2.lin_in.apply(&dw, 1);
            let half = d / 2;
            let mut mid = vec![0.0f32; half];
            for j in 0..half {
                let g = vg[half + j];
                mid[j] = vg[j] * (g * sigmoid(g));
            }
            let res = c2.lin_out.apply(&mid, 1);
            for o in 0..d {
                y[o] += c2.gate * res[o];
            }
            return y;
        }
        let mut rows = vec![0.0f32; c * d];
        for (idx, &tok) in ctx[ctx.len() - c..].iter().enumerate() {
            self.dec_emb.row_into(tok, &mut rows[idx * d..(idx + 1) * d]);
        }
        let mut y = vec![0.0; d];
        if d % 4 == 0 {
            crate::kernels::dec_conv_g4(&self.dec_conv, &rows, d, c, &mut y);
        } else {
            for o in 0..d {
                let g = o / 4;
                let mut a = 0.0;
                for i in 0..4 {
                    for k in 0..c {
                        a += self.dec_conv[(o * 4 + i) * c + k] * rows[k * d + g * 4 + i];
                    }
                }
                y[o] = a.max(0.0);
            }
        }
        y
    }

    /// Greedy RNN-T over encoder frames, continuing from `dec`.
    fn greedy(&self, enc: &[f32], t: usize, lang: usize, dec: &mut Decoding, frame0: u32) -> Vec<Token> {
        self.ensure_lang(dec, lang);
        if let Some(dur) = &self.dur {
            return self.greedy_tdt(dur, enc, t, lang, dec, frame0);
        }
        let ep = self.joiner.enc.apply(enc, t);
        let jd = self.joiner.enc.n();
        let (out, ids) = &self.joiner.out[lang];
        let mut toks = Vec::new();
        let mut h = vec![0.0; jd];
        for i in 0..t {
            // up to max_symbols() tokens per 40 ms frame (fast speech needs more than one)
            for _ in 0..max_symbols() {
                let e = &ep[i * jd..(i + 1) * jd];
                crate::kernels::vector(#[inline(always)] || h.iter_mut().zip(e).zip(&dec.out).for_each(|((v, e), o)| *v = tanh(e + o)));
                let logit = out.apply(&h, 1);
                let (best, &m) = logit.iter().enumerate().fold((0, &f32::MIN), |a, b| if b.1 > a.1 { b } else { a });
                let id = ids[best];
                if id == 0 {
                    break;
                }
                let lse = crate::kernels::log_sum_exp(&logit, m);
                toks.push(Token { id, frame: frame0 + i as u32, logp: m - lse });
                self.advance(dec, id);
            }
        }
        toks
    }

    /// Build a per-language context biasing graph from raw prioritized text sources `(text, weight)`.
    pub fn build_context(&self, lang: usize, sources: &[(&str, f32)], score: f32) -> Option<crate::context::ContextGraph> {
        let (_, ids) = self.joiner.out.get(lang)?;
        crate::context::ContextGraph::from_sources(&self.pieces, ids, sources, score)
    }

    /// Build a per-language context biasing graph from explicit hotword phrases.
    pub fn build_context_phrases(&self, lang: usize, phrases: &[&str], score: f32) -> Option<crate::context::ContextGraph> {
        let (_, ids) = self.joiner.out.get(lang)?;
        crate::context::ContextGraph::from_phrases(&self.pieces, ids, phrases, score)
    }

    /// modified_beam_search (icefall beam_search.py): per frame, every hypothesis is extended by its log-softmax over the
    /// language's tokens; the `beam` best (hypothesis, token) pairs survive, blank keeping the text; at most one token
    /// per frame; hypotheses with the same tokens are merged (log-add). Continues from `hyps`.
    fn beam_rnnt(
        &self,
        enc: &[f32],
        t: usize,
        lang: usize,
        hyps: &mut Vec<Hyp>,
        frame0: u32,
        beam: usize,
        ctx: Option<&crate::context::ContextGraph>,
    ) {
        for h in hyps.iter_mut() {
            self.ensure_lang(&mut h.dec, lang);
        }
        let ep = self.joiner.enc.apply(enc, t);
        let mut ihc = IhCache::default();
        let (out, ids) = &self.joiner.out[lang];
        let mut cand: Vec<(f32, usize, usize, f32)> = Vec::with_capacity(beam + 1); // (score, hyp, output index, token logp)
        let mut pend: Vec<u32> = Vec::with_capacity(beam);
        for i in 0..t {
            cand.clear();
            let nh = hyps.len();
            let hrows = self.joint_rows(&ep, i, &hyps.iter().map(|h| &h.dec).collect::<Vec<_>>());
            let lg = out.apply(&hrows, nh);
            let vn = lg.len() / nh;
            for (hi, hy) in hyps.iter().enumerate() {
                let logit = &lg[hi * vn..(hi + 1) * vn];
                let m = logit.iter().cloned().fold(f32::MIN, f32::max);
                let lse = crate::kernels::log_sum_exp(logit, m);
                for (k, &v) in logit.iter().enumerate() {
                    let mut score = hy.logp + v - lse;
                    if let Some(cg) = ctx {
                        let id = ids[k];
                        if id != 0 {
                            score += cg.delta(hy.ctx, id);
                        }
                    }
                    if cand.len() < beam || score.total_cmp(&cand.last().unwrap().0).is_gt() {
                        let pos = cand.iter().position(|c| score.total_cmp(&c.0).is_gt()).unwrap_or(cand.len());
                        cand.insert(pos, (score, hi, k, v - lse));
                        if cand.len() > beam {
                            cand.pop();
                        }
                    }
                }
            }
            let n = cand.len();
            let mut next: Vec<Hyp> = Vec::with_capacity(n);
            for &(score, hi, k, lp) in &cand {
                let id = ids[k];
                let mut hy = hyps[hi].clone();
                hy.logp = score;
                if id != 0 {
                    if let Some(cg) = ctx {
                        hy.ctx = cg.step(hy.ctx, id).0;
                    }
                    hy.toks.push(Token { id, frame: frame0 + i as u32, logp: lp });
                    hy.pending = true;
                }
                if let Some(o) = next.iter_mut().find(|o| o.toks.len() == hy.toks.len() && o.toks.iter().zip(&hy.toks).all(|(a, b)| a.id == b.id)) {
                    let (a, b) = (o.logp.max(hy.logp), o.logp.min(hy.logp));
                    o.logp = a + (1.0 + exp(b - a)).ln();
                } else {
                    next.push(hy);
                }
            }
            pend.clear();
            pend.extend(next.iter().filter(|h| h.pending).map(|h| h.toks.last().unwrap().id));
            let mut decs: Vec<&mut Decoding> = next.iter_mut().filter(|h| h.pending).map(|h| { h.pending = false; &mut h.dec }).collect();
            self.advance_batch(&mut decs, &pend, &mut ihc);
            *hyps = next;
        }
    }

    fn beam_tdt(
        &self,
        dur: &Linear,
        enc: &[f32],
        t: usize,
        lang: usize,
        beam: usize,
        ctx: Option<&crate::context::ContextGraph>,
    ) -> Vec<Token> {
        let ep = self.joiner.enc.apply(enc, t);
        let mut ihc = IhCache::default();
        let (out, ids) = &self.joiner.out[lang];
        let lsm_into = |v: &[f32], dst: &mut Vec<f32>| {
            let m = v.iter().cloned().fold(f32::MIN, f32::max);
            let lse = crate::kernels::log_sum_exp(v, m);
            dst.clear();
            dst.extend(v.iter().map(|x| x - lse));
        };
        let same = |a: &Hyp, b: &Hyp| a.toks.len() == b.toks.len() && a.toks.iter().zip(&b.toks).all(|(x, y)| x.id == y.id);
        // merge `hy` into `list` (log-add on equal text)
        let push = |list: &mut Vec<Hyp>, hy: Hyp| {
            if let Some(o) = list.iter_mut().find(|o| same(o, &hy)) {
                let (a, b) = (o.logp.max(hy.logp), o.logp.min(hy.logp));
                o.logp = a + (1.0 + exp(b - a)).ln();
            } else {
                list.push(hy);
            }
        };
        let mut buckets: Vec<Vec<Hyp>> = (0..t).map(|_| Vec::new()).collect();
        let mut done: Vec<Hyp> = Vec::new();
        if t == 0 {
            return Vec::new();
        }
        let mut lt: Vec<f32> = Vec::new();
        let mut ld: Vec<f32> = Vec::new();
        let mut pend: Vec<u32> = Vec::with_capacity(beam);
        let mut top: Vec<(f32, usize)> = Vec::with_capacity(beam + 1);
        let mut cand: Vec<(f32, usize, usize)> = Vec::with_capacity(beam + 1);
        buckets[0] = self.start_beam(lang);
        for i in 0..t {
            let mut cur = core::mem::take(&mut buckets[i]);
            for _round in 0..=TDT_MAX_SYM {
                if cur.is_empty() {
                    break;
                }
                let keep = beam.min(cur.len());
                for j in 0..keep {
                    let mut best = j;
                    for m in j + 1..cur.len() {
                        if cur[m].logp.total_cmp(&cur[best].logp).is_gt() {
                            best = m;
                        }
                    }
                    cur.swap(j, best);
                }
                cur.truncate(keep);
                {  // decoder step for the survivors only, as one batch
                    pend.clear();
                    pend.extend(cur.iter().filter(|h| h.pending).map(|h| h.toks.last().unwrap().id));
                    let mut decs: Vec<&mut Decoding> = cur.iter_mut().filter(|h| h.pending).map(|h| { h.pending = false; &mut h.dec }).collect();
                    self.advance_batch(&mut decs, &pend, &mut ihc);
                }
                let mut stay: Vec<Hyp> = Vec::new(); // zero-duration tokens: same frame, next round
                let nh = cur.len();
                let hrows = self.joint_rows(&ep, i, &cur.iter().map(|h| &h.dec).collect::<Vec<_>>());
                let lgall = out.apply(&hrows, nh);
                let ldall = dur.apply(&hrows, nh);
                let (vn, dn) = (lgall.len() / nh, ldall.len() / nh);
                for (hi, hy) in cur.iter().enumerate() {
                    lsm_into(&lgall[hi * vn..(hi + 1) * vn], &mut lt);
                    lsm_into(&ldall[hi * dn..(hi + 1) * dn], &mut ld);
                    // this hypothesis' best `beam` (token, duration) pairs
                    let kk = beam.min(lt.len());
                    top.clear();
                    for (idx, &val) in lt.iter().enumerate() {
                        let biased = if let Some(cg) = ctx {
                            let id = ids[idx];
                            if id != 0 { val + cg.delta(hy.ctx, id) } else { val }
                        } else {
                            val
                        };
                        if top.len() < kk || biased > top.last().unwrap().0 {
                            let pos = top.iter().position(|&(v, _)| biased > v).unwrap_or(top.len());
                            top.insert(pos, (biased, idx));
                            if top.len() > kk {
                                top.pop();
                            }
                        }
                    }
                    cand.clear();
                    for &(biased, k) in &top {
                        for (d, &l) in ld.iter().enumerate() {
                            if ids[k] == 0 && d == 0 {
                                continue;
                            }
                            let score = hy.logp + biased + l;
                            if cand.len() < beam || score.total_cmp(&cand.last().unwrap().0).is_gt() {
                                let pos = cand.iter().position(|c| score.total_cmp(&c.0).is_gt()).unwrap_or(cand.len());
                                cand.insert(pos, (score, k, d));
                                if cand.len() > beam {
                                    cand.pop();
                                }
                            }
                        }
                    }
                    for &(score, k, d) in &cand {
                        let id = ids[k];
                        let mut nh = hy.clone();
                        nh.logp = score;
                        if id != 0 {
                            if let Some(cg) = ctx {
                                nh.ctx = cg.step(nh.ctx, id).0;
                            }
                            nh.toks.push(Token { id, frame: i as u32, logp: lt[k] });
                            nh.pending = true;
                        }
                        if d == 0 {
                            push(&mut stay, nh);
                        } else if i + d >= t {
                            push(&mut done, nh);
                        } else {
                            push(&mut buckets[i + d], nh);
                        }
                    }
                }
                cur = stay;
            }
            for mut hy in cur {  // still on this frame after TDT_MAX_SYM zero-duration rounds: forced on by one frame
                if hy.pending {
                    let id = hy.toks.last().map(|x| x.id).unwrap_or(0);
                    self.advance(&mut hy.dec, id);
                    hy.pending = false;
                }
                if i + 1 >= t { push(&mut done, hy) } else { push(&mut buckets[i + 1], hy) }
            }
        }
        if let Some(cg) = ctx {
            for h in &mut done {
                h.logp += cg.finalize(h.ctx);
            }
        }
        Model::best(&done)
    }

    fn start_beam(&self, lang: usize) -> Vec<Hyp> {
        vec![Hyp { dec: Decoding::new(self, lang), logp: 0.0, toks: Vec::new(), pending: false, ctx: 0 }]
    }

    fn best(hyps: &[Hyp]) -> Vec<Token> {
        hyps.iter().max_by(|a, b| a.logp.total_cmp(&b.logp)).map(|h| h.toks.clone()).unwrap_or_default()
    }

    /// TDT greedy (tdt_decode.py): after a token or blank the frame pointer moves on by the predicted duration (a blank
    /// by at least 1; after TDT_MAX_SYM zero-duration tokens in a row by 1). A jump past this chunk's last frame is
    /// carried into the next chunk (`dec.skip`).
    fn greedy_tdt(&self, dur: &Linear, enc: &[f32], t: usize, lang: usize, dec: &mut Decoding, frame0: u32) -> Vec<Token> {
        let ep = self.joiner.enc.apply(enc, t);
        let jd = self.joiner.enc.n();
        let (out, ids) = &self.joiner.out[lang];
        let mut toks = Vec::new();
        let mut h = vec![0.0; jd];
        let argmax = |v: &[f32], from: usize| (from..v.len()).fold(from, |a, j| if v[j] > v[a] { j } else { a });
        let mut i = dec.skip;
        while i < t {
            let e = &ep[i * jd..(i + 1) * jd];
            crate::kernels::vector(#[inline(always)] || h.iter_mut().zip(e).zip(&dec.out).for_each(|((v, e), o)| *v = tanh(e + o)));
            let logit = out.apply(&h, 1);
            let dl = dur.apply(&h, 1);
            let best = argmax(&logit, 0);
            let id = ids[best];
            let mut d;
            if id == 0 {
                d = argmax(&dl, 1); // a blank always moves on
                dec.run = 0;
            } else {
                d = argmax(&dl, 0);
                let m = logit[best];
                let lse = crate::kernels::log_sum_exp(&logit, m);
                toks.push(Token { id, frame: frame0 + i as u32, logp: m - lse });
                self.advance(dec, id);
                dec.run = if d == 0 { dec.run + 1 } else { 0 };
                if dec.run >= TDT_MAX_SYM {
                    d = 1;
                    dec.run = 0;
                }
            }
            i += d;
        }
        dec.skip = i - t;
        toks
    }


    /// Second pass: full-context transcription of a finished segment (16 kHz); beam > 1: beam search of that width
    /// (RNN-T: modified_beam_search; TDT: over tokens and durations), else greedy. `serial_dec`: the search runs on
    /// this thread alone (the encoder still on all): its steps are small, and the other threads sleep through it
    /// instead of spinning between them (live re-decodes on a phone: ~10% fewer cycles, words ~7 ms later). The same
    /// results either way.
    pub fn full(&self, audio: &[f32], lang: usize, beam: usize, serial_dec: bool, ctx: Option<&crate::context::ContextGraph>) -> Vec<Token> {
        match self.encode_audio(audio, lang) {
            Some((enc, te)) => self.search(&enc, te, lang, beam, serial_dec, ctx),
            None => Vec::new(),
        }
    }

    /// The full-context encoder output of `audio` (frames at 25 Hz x 512, their count); None if it is too short.
    pub fn encode_audio(&self, audio: &[f32], lang: usize) -> Option<(Vec<f32>, usize)> {
        let t = Fbank::num_frames(audio.len());
        if t < 16 {
            return None;
        }
        let feats = Fbank::new().frames(audio, 0, t);
        Some(self.encode_full(&feats, t, lang))
    }

    /// The decoding of an encoder output (`te` frames): beam search, or greedy for `beam` 1.
    pub fn search(&self, enc: &[f32], te: usize, lang: usize, beam: usize, serial_dec: bool, ctx: Option<&crate::context::ContextGraph>) -> Vec<Token> {
        let search = || {
            if beam > 1 {
                if let Some(dur) = &self.dur {
                    return self.beam_tdt(dur, enc, te, lang, beam, ctx);
                }
                let mut hyps = self.start_beam(lang);
                self.beam_rnnt(enc, te, lang, &mut hyps, 0, beam, ctx);
                if let Some(cg) = ctx {
                    for h in &mut hyps {
                        h.logp += cg.finalize(h.ctx);
                    }
                }
                return Model::best(&hyps);
            }
            let mut dec = Decoding::new(self, lang);
            self.greedy(enc, te, lang, &mut dec, 0)
        };
        if serial_dec { crate::par::serial(search) } else { search() }
    }

    /// Second pass + P(the speaker has finished) from the end-of-turn head (None if the file has no head): the last
    /// HEAD_K encoder frames and the decoder output after the last text tokens (<eou>, id 12, skipped).
    pub fn full_head(&self, audio: &[f32], lang: usize) -> (Vec<Token>, Option<f32>) {
        match self.encode_audio(audio, lang) {
            Some((enc, te)) => self.head_on(&enc, te, lang),
            None => (Vec::new(), None),
        }
    }

    /// `full_head` on an encoder output (`te` frames): greedy tokens, P(the speaker has finished). The output can then
    /// be decoded with `search` too (`file.rs`).
    pub fn head_on(&self, enc: &[f32], te: usize, lang: usize) -> (Vec<Token>, Option<f32>) {
        if te == 0 {
            return (Vec::new(), None);
        }
        let d = self.zap.as_ref().map_or_else(|| self.stacks.iter().map(|s| s.dim).max().unwrap_or(0), |z| z.enc_dim);
        if d == 0 || enc.len() < te * d {
            return (Vec::new(), None);
        }
        let enc = &enc[..te * d];
        let mut dec = Decoding::new(self, lang);
        let toks = self.greedy(enc, te, lang, &mut dec, 0);
        let p = self.head.as_ref().map(|h| {
            let n = te.min(HEAD_K);
            let mut last = vec![0.0; HEAD_K * d];
            last[(HEAD_K - n) * d..].copy_from_slice(&enc[(te - n) * d..te * d]);
            let ids: Vec<u32> = toks.iter().map(|t| t.id).filter(|&i| i != 12).collect();
            let mut ctx = vec![0u32; self.context];
            ctx.extend(&ids);
            let mut y = self.decoder_y(&ctx);
            if let Some(l) = &self.lstm {  // hybrid decoder: + the LSTM output after [blank] + the text (eou_head.py)
                let (mut hs, mut cs) = (vec![0.0; l.hidden], vec![0.0; l.hidden]);
                for &i in [0].iter().chain(&ids) {
                    l.step(&self.dec_emb.row(i), &mut hs, &mut cs);
                }
                let p = l.proj.apply(&hs, 1);
                y.iter_mut().zip(&p).for_each(|(a, b)| *a += l.gate * b);
            }
            h.prob(&last, n, &y)
        });
        (toks, p)
    }

    pub fn has_head(&self) -> bool {
        self.head.is_some()
    }

    pub fn stream(&self, lang: usize) -> Stream<'_> {
        Stream::new(self, lang)
    }

}

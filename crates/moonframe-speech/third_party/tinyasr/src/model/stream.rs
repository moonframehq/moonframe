/// Decoder context (last `context` tokens) and its projected output.
#[derive(Clone)]
pub struct Decoding {
    ctx: Vec<u32>,
    out: Vec<f32>,
    h: Vec<f32>, // LSTM state (empty without the LSTM)
    c: Vec<f32>,
    lang: usize, // tinyasr 4: the language its decoder output is for (lang_dec)
    skip: usize, // TDT: frames of the next chunk already jumped over
    run: usize,  // TDT: zero-duration tokens in a row on the current frame
}

impl Decoding {
    fn new(m: &Model, lang: usize) -> Decoding {
        let ctx = vec![0; m.context];
        let n = m.lstm.as_ref().map_or(0, |l| l.hidden);
        let (mut h, mut c) = (vec![0.0; n], vec![0.0; n]);
        if let Some(l) = &m.lstm {  // training runs the LSTM over [blank] + labels: the start state has seen blank
            l.step(&m.dec_emb.row(0), &mut h, &mut c);
        }
        let out = m.decoder_out(&ctx, &h, lang);
        Decoding { ctx, out, h, c, lang, skip: 0, run: 0 }
    }
}

// ---------------------------------------------------------------------------------------------- streaming

/// Feature frames per chunk window and per step: 2 * chunk + 13 (7 for the convolutions, 6 for ConvNeXt), and
/// 2 * chunk.
pub struct Stream<'m> {
    m: &'m Model,
    lang: usize,
    fb: Fbank,
    audio: Vec<f32>, // samples from `audio0` on (what the next feature frames read)
    audio0: usize,
    feats: Vec<f32>, // feature frames from `feat0` on (what the next chunks read)
    feat0: usize,
    nfeat: usize, // feature frames computed so far
    chunks: usize,
    embed_cache: Vec<f32>, // 3 x 19 x 128
    states: Vec<Vec<LayerState>>,
    processed: usize, // 50 Hz frames through the encoder
    dec: Decoding,
    finished: bool,
    /// Encoder output of every chunk so far (frames x 512), kept when `keep_enc` is set (tests).
    pub keep_enc: bool,
    pub enc: Vec<f32>,
    zap_feats: Vec<f32>, // sliding fbank window for Zapformer live streaming
}

impl<'m> Stream<'m> {
    fn new(m: &'m Model, lang: usize) -> Stream<'m> {
        let states = m
            .stacks
            .iter()
            .map(|st| {
                let left = m.left / st.ds;
                let d = st.dim;
                let l0 = &st.layers[0];
                let s = LayerState {
                    key: vec![0.0; left * l0.attn.heads * l0.attn.qd],
                    nonlin: vec![0.0; left * l0.nonlin.hid],
                    val1: vec![0.0; left * l0.sa1.inp.n()],
                    val2: vec![0.0; left * l0.sa2.inp.n()],
                    conv1: vec![0.0; (l0.conv1.kernel / 2) * d],
                    conv2: vec![0.0; (l0.conv2.kernel / 2) * d],
                };
                vec![s; st.layers.len()]
            })
            .collect();
        Stream {
            m,
            lang,
            fb: Fbank::new(),
            audio: Vec::new(),
            audio0: 0,
            feats: Vec::new(),
            feat0: 0,
            nfeat: 0,
            chunks: 0,
            embed_cache: vec![0.0; 3 * FW * C3],
            states,
            processed: 0,
            dec: Decoding::new(m, lang),
            finished: false,
            keep_enc: false,
            enc: Vec::new(),
            zap_feats: Vec::new(),
        }
    }

    pub fn window(&self) -> usize {
        2 * self.m.chunk + 13
    }

    /// Feed 16 kHz audio; returns the tokens decoded from the chunks it completed.
    pub fn accept(&mut self, x: &[f32]) -> Vec<Token> {
        self.audio.extend_from_slice(x);
        let n = self.audio0 + self.audio.len();
        let ready = if self.finished { Fbank::num_frames(n) } else { Fbank::num_ready(n) };
        if ready > self.nfeat {
            let f = self.fb.frames_at(&self.audio, self.audio0, self.nfeat, ready);
            self.feats.extend_from_slice(&f);
            self.nfeat = ready;
        }
        let mut out = Vec::new();
        let (win, step) = (self.window(), 2 * self.m.chunk);
        while self.chunks * step + win <= self.nfeat {
            let s = self.chunks * step - self.feat0;
            let t = self.chunk(&self.feats[s * BINS..(s + win) * BINS].to_vec());
            out.extend(t);
            self.chunks += 1;
        }
        // keep only what the next frames and chunks read: memory stays flat however long the stream runs
        let f0 = self.chunks * step;
        if f0 > self.feat0 {
            self.feats.drain(..(f0 - self.feat0) * BINS);
            self.feat0 = f0;
        }
        let a0 = (self.nfeat * 160).saturating_sub(120).max(self.audio0);
        if self.nfeat > 0 && a0 > self.audio0 {
            self.audio.drain(..a0 - self.audio0);
            self.audio0 = a0;
        }
        out
    }

    /// End of input: pad with silence so the last audio goes through (like sherpa-onnx's tail padding).
    pub fn finish(&mut self) -> Vec<Token> {
        let pad = vec![0.0; (self.window() * 160).max(16000)];
        let mut out = self.accept(&pad);
        self.finished = true;
        out.extend(self.accept(&[]));
        out
    }

    fn chunk(&mut self, feats: &[f32]) -> Vec<Token> {
        let m = self.m;
        let win = self.window();
        if let Some(z) = &m.zap {
            // Sliding causal chunked window for Zapformer live streaming (memory-bounded to ~left_context + chunk)
            let step = 2 * m.chunk;
            let max_f = 2 * (m.left + m.chunk) + 16;
            if self.zap_feats.is_empty() {
                self.zap_feats.extend_from_slice(&feats[..win * BINS]);
            } else {
                let tail_start = (win - step) * BINS;
                self.zap_feats.extend_from_slice(&feats[tail_start..win * BINS]);
                let cur_f = self.zap_feats.len() / BINS;
                if cur_f > max_f {
                    self.zap_feats.drain(..(cur_f - max_f) * BINS);
                }
            }
            let nf = self.zap_feats.len() / BINS;
            let (enc, te) = z.encode(&self.zap_feats, nf, &m.lang_vec[self.lang], m.chunk, m.left);
            let out_step = (m.chunk / 2).max(1);
            let take = out_step.min(te);
            if take == 0 {
                return Vec::new();
            }
            let off = (te - take) * z.enc_dim;
            let slice = &enc[off..te * z.enc_dim];
            if self.keep_enc {
                self.enc.extend_from_slice(slice);
            }
            let frame0 = (self.chunks * out_step) as u32;
            return m.greedy(slice, take, self.lang, &mut self.dec, frame0);
        }
        let Some(emb) = &m.embed else {
            return Vec::new();
        };
        let (x, tc) = emb.convs(feats, win, 0);
        let row = FW * C3;
        let mut rows = core::mem::take(&mut self.embed_cache);
        rows.extend_from_slice(&x);
        let t = tc - 3; // = chunk
        // cache (3 rows) + 35 new rows: the 7x7 time context comes from the window itself (13 frames overlap)
        let y = emb.convnext(&rows, tc + 3);
        self.embed_cache = rows[t * row..(t + 3) * row].to_vec();
        let mut e = emb.finish(&y, t);
        let lv = &m.lang_vec[self.lang];
        e.chunks_exact_mut(lv.len()).for_each(|r| add(r, lv));
        let left = m.left;
        let masked: Vec<bool> = (0..left).map(|j| j + self.processed < left).collect();
        self.processed += t;
        let (enc, te) = m.encode(e, t, Some(&mut self.states), &masked);
        if self.keep_enc {
            self.enc.extend_from_slice(&enc);
        }
        let frame0 = (self.chunks * t / 2) as u32;
        m.greedy(&enc, te, self.lang, &mut self.dec, frame0)
    }
}

/// Optional per-model VAD hysteresis thresholds (TZF7): `"vad_on"` / `"vad_off"` in [0, 1], with `vad_off <= vad_on`.
fn vad_thresholds(text: &BTreeMap<String, String>) -> R<(f32, f32)> {
    let parse_prob = |k: &str| -> R<Option<f32>> {
        match text.get(k) {
            Some(s) => {
                let v: f32 = s.parse().map_err(|_| SETTING)?;
                if v.is_finite() && (0.0..=1.0).contains(&v) { Ok(Some(v)) } else { Err(SETTING) }
            }
            None => Ok(None),
        }
    };
    let vad_on = parse_prob("vad_on")?.unwrap_or(0.5);
    let vad_off = parse_prob("vad_off")?.unwrap_or(if text.contains_key("vad_on") { vad_on * 0.7 } else { 0.35 });
    if vad_off > vad_on {
        return Err(SETTING);
    }
    Ok((vad_on, vad_off))
}

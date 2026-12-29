struct Layer {
    qkv_w: Packed,    // [480, 160]
    qkv_b: Vec<f32>,  // [480]
    out_w: Packed,    // [160, 160]
    out_b: Vec<f32>,  // [160]
    ff1_w: Packed,    // [320, 160]
    ff1_b: Vec<f32>,  // [320]
    ff2_w: Packed,    // [160, 320]
    ff2_b: Vec<f32>,  // [160]
    n1_w: Vec<f32>,   // [160]
    n1_b: Vec<f32>,   // [160]
    n2_w: Vec<f32>,   // [160]
    n2_b: Vec<f32>,   // [160]
}

/// Loaded tinypar model (read-only; shared across sessions / files on `Models`).
/// Embeddings stay packed in q4g64 (~288 KB, L2-resident); all 18 Linear layers use
/// `kernels::Packed` + `kernels::gemm_into` (AVX-512 / AVX2 / NEON / WASM SIMD128).
pub(crate) struct TinyPar {
    lang_list: Vec<String>,
    pub(crate) tau_pp: f32,
    pub(crate) tau_nl: f32,
    emb_q4: Vec<u8>,    // [8192 * 32] packed int4 nibbles (+8 offset)
    emb_sc: Vec<f32>,   // [8192] per-row scale (1 group of 64 per row!)
    lang_emb: Vec<f32>, // [num_langs, 16]
    in_w: Packed,       // [160, 223]
    in_b: Vec<f32>,     // [160]
    in_nw: Vec<f32>,    // [160]
    in_nb: Vec<f32>,    // [160]
    pos_emb: Vec<f32>,  // [64, 160]
    layers: Vec<Layer>, // 4
    h_nw: Vec<f32>,     // [320]
    h_nb: Vec<f32>,     // [320]
    h1_w: Packed,       // [160, 320]
    h1_b: Vec<f32>,     // [160]
    h3_w: Packed,       // [3, 160]
    h3_b: Vec<f32>,     // [3]
}

#[inline]
fn f16_to_f32(bits: u16) -> f32 {
    let sign = ((bits >> 15) as u32) << 31;
    let exp = ((bits >> 10) & 0x1f) as u32;
    let mant = (bits & 0x3ff) as u32;
    if exp == 0 {
        if mant == 0 {
            return f32::from_bits(sign);
        }
        let mut m = mant;
        let mut e: i32 = -14;
        while (m & 0x400) == 0 {
            m <<= 1;
            e -= 1;
        }
        m &= 0x3ff;
        return f32::from_bits(sign | (((e + 127) as u32) << 23) | (m << 13));
    }
    if exp == 31 {
        return f32::from_bits(sign | 0x7f80_0000 | (mant << 13));
    }
    f32::from_bits(sign | ((exp + 112) << 23) | (mant << 13))
}

#[inline]
fn gelu(x: f32) -> f32 {
    0.5 * x * (1.0 + kernels::tanh(0.7978845608 * (x + 0.044715 * x * x * x)))
}

fn layer_norm(x: &[f32], w: &[f32], b: &[f32], out: &mut [f32]) {
    let d = x.len();
    let inv_d = 1.0 / d as f32;
    let mean: f32 = x.iter().sum::<f32>() * inv_d;
    let var: f32 = x.iter().map(|&v| { let t = v - mean; t * t }).sum::<f32>() * inv_d;
    let inv_std = 1.0 / (var + 1e-5).sqrt();
    for i in 0..d {
        out[i] = (x[i] - mean) * inv_std * w[i] + b[i];
    }
}

// --- Minimal zero-dep JSON header parser for TPAR4 ---

fn find_json_str_array(s: &str, key: &str) -> Option<Vec<String>> {
    let needle = crate::compat::cat3("\"", key, "\":");
    let pos = s.find(&needle)? + needle.len();
    let rest = &s[pos..];
    let start = rest.find('[')? + 1;
    let end = rest[start..].find(']')?;
    let mut out = Vec::new();
    let mut cur = &rest[start..start + end];
    while let Some(q1) = cur.find('"') {
        let after = &cur[q1 + 1..];
        let q2 = after.find('"')?;
        out.push(String::from(&after[..q2]));
        cur = &after[q2 + 1..];
    }
    Some(out)
}

fn find_json_f32(s: &str, key: &str) -> Option<f32> {
    let needle = crate::compat::cat3("\"", key, "\":");
    let pos = s.find(&needle)? + needle.len();
    let rest = s[pos..].trim_start();
    let end = rest.find(|c: char| !matches!(c, '0'..='9' | '.' | '-' | '+' | 'e' | 'E')).unwrap_or(rest.len());
    rest[..end].parse::<f32>().ok()
}

struct TensorSpec {
    name: String,
    is_q4: bool,
    numel: usize,
    n_packed: usize,
    n_scales: usize,
    n_bytes: usize,
}

fn find_json_usize(s: &str, key: &str) -> Option<usize> {
    let needle = crate::compat::cat3("\"", key, "\":");
    let pos = s.find(&needle)? + needle.len();
    let rest = s[pos..].trim_start();
    let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    rest[..end].parse::<usize>().ok()
}

fn find_json_str(s: &str, key: &str) -> Option<String> {
    let needle = crate::compat::cat3("\"", key, "\":");
    let pos = s.find(&needle)? + needle.len();
    let rest = s[pos..].trim_start();
    if !rest.starts_with('"') {
        return None;
    }
    let after = &rest[1..];
    let q2 = after.find('"')?;
    Some(String::from(&after[..q2]))
}

#[cold]
fn parse_tensors_header(hdr: &str) -> Option<Vec<TensorSpec>> {
    let pos = hdr.find("\"tensors\":")? + "\"tensors\":".len();
    let mut cur = &hdr[pos..];
    let mut out = Vec::new();
    while let Some(b1) = cur.find('{') {
        let after = &cur[b1 + 1..];
        let b2 = after.find('}')?;
        let obj = &after[..b2];
        let name = find_json_str(obj, "name")?;
        let dtype = find_json_str(obj, "dtype")?;
        let sp = obj.find("\"shape\":")? + "\"shape\":".len();
        let s1 = obj[sp..].find('[')? + 1;
        let s2 = obj[sp + s1..].find(']')?;
        let mut numel = 1usize;
        for part in obj[sp + s1..sp + s1 + s2].split(',') {
            let d = part.trim().parse::<usize>().ok()?;
            numel = numel.checked_mul(d)?;
        }
        let is_q4 = dtype == "q4g64";
        let n_packed = if is_q4 { find_json_usize(obj, "n_packed")? } else { 0 };
        let n_scales = if is_q4 { find_json_usize(obj, "n_scales")? } else { 0 };
        let n_bytes = if !is_q4 { find_json_usize(obj, "n_bytes")? } else { 0 };
        out.push(TensorSpec { name, is_q4, numel, n_packed, n_scales, n_bytes });
        cur = &after[b2 + 1..];
    }
    Some(out)
}

impl TinyPar {
    #[cold]
    pub(crate) fn from_bytes(data: &[u8]) -> Result<TinyPar, &'static str> {
        if data.len() < 12 || &data[0..8] != b"TPAR4\0\0\0" {
            return Err("not a TPAR4 paragraph model");
        }
        let hlen = u32::from_le_bytes([data[8], data[9], data[10], data[11]]) as usize;
        if hlen > data.len() - 12 || hlen > 1024 * 1024 {
            return Err("truncated or oversized TPAR4 header");
        }
        let hdr = core::str::from_utf8(&data[12..12 + hlen]).map_err(|_| "invalid TPAR4 header utf8")?;
        let lang_list = find_json_str_array(hdr, "lang_list").ok_or("missing lang_list")?;
        if lang_list.is_empty() || lang_list.len() > 512 {
            return Err("invalid TPAR4 lang_list");
        }
        let tau_pp = find_json_f32(hdr, "tau_pp").unwrap_or(0.34);
        let tau_nl = find_json_f32(hdr, "tau_nl").unwrap_or(0.45);
        if !tau_pp.is_finite() || !tau_nl.is_finite() {
            return Err("non-finite TPAR4 thresholds");
        }
        let tau_pp = tau_pp.clamp(0.05, 0.95);
        let tau_nl = tau_nl.clamp(0.05, 0.95);
        let specs = parse_tensors_header(hdr).ok_or("invalid TPAR4 tensors header")?;
        if specs.is_empty() || specs.len() > 256 {
            return Err("invalid TPAR4 tensor count");
        }

        let mut off = 12 + hlen;
        let mut emb_q4: Option<Vec<u8>> = None;
        let mut emb_sc: Option<Vec<f32>> = None;
        let mut map: Vec<(String, Vec<f32>)> = Vec::with_capacity(specs.len());
        for sp in &specs {
            if sp.numel == 0 || sp.numel > 2_000_000 {
                return Err("invalid TPAR4 tensor numel");
            }
            if sp.name == "emb.weight" && sp.is_q4 && sp.numel == NUM_BUCKETS * EMB_DIM {
                let end = off.checked_add(sp.n_packed).and_then(|x| x.checked_add(sp.n_scales)).ok_or("TPAR4 offset overflow")?;
                if end > data.len() || sp.n_packed != NUM_BUCKETS * 32 || sp.n_scales != NUM_BUCKETS * 2 {
                    return Err("truncated TPAR4 emb tensor");
                }
                emb_q4 = Some(data[off..off + sp.n_packed].to_vec());
                let sc_bytes = &data[off + sp.n_packed..end];
                let mut sc = Vec::with_capacity(NUM_BUCKETS);
                for g in 0..NUM_BUCKETS {
                    let v = f16_to_f32(u16::from_le_bytes([sc_bytes[2 * g], sc_bytes[2 * g + 1]]));
                    if !v.is_finite() {
                        return Err("non-finite TPAR4 emb scale");
                    }
                    sc.push(v);
                }
                emb_sc = Some(sc);
                off = end;
                continue;
            }
            let mut vals = Vec::with_capacity(sp.numel);
            if sp.is_q4 {
                let end = off.checked_add(sp.n_packed).and_then(|x| x.checked_add(sp.n_scales)).ok_or("TPAR4 offset overflow")?;
                let need_groups = sp.numel.div_ceil(64);
                let need_packed = sp.numel.div_ceil(2);
                if end > data.len() || sp.n_packed < need_packed || sp.n_scales % 2 != 0 || sp.n_scales / 2 < need_groups {
                    return Err("truncated TPAR4 q4 tensor");
                }
                let packed = &data[off..off + sp.n_packed];
                let sc_bytes = &data[off + sp.n_packed..end];
                off = end;
                let n_groups = sp.n_scales / 2;
                let mut scales = Vec::with_capacity(n_groups);
                for g in 0..n_groups {
                    let v = f16_to_f32(u16::from_le_bytes([sc_bytes[2 * g], sc_bytes[2 * g + 1]]));
                    if !v.is_finite() {
                        return Err("non-finite TPAR4 scale");
                    }
                    scales.push(v);
                }
                let mut idx = 0usize;
                for &byte in packed {
                    if idx >= sp.numel {
                        break;
                    }
                    let q0 = (byte & 0x0f) as i32 - 8;
                    vals.push(q0 as f32 * scales[idx / 64]);
                    idx += 1;
                    if idx >= sp.numel {
                        break;
                    }
                    let q1 = (byte >> 4) as i32 - 8;
                    vals.push(q1 as f32 * scales[idx / 64]);
                    idx += 1;
                }
            } else {
                let expect_bytes = sp.numel.checked_mul(2).ok_or("TPAR4 size overflow")?;
                let end = off.checked_add(sp.n_bytes).ok_or("TPAR4 offset overflow")?;
                if end > data.len() || sp.n_bytes != expect_bytes {
                    return Err("truncated TPAR4 f16 tensor");
                }
                let raw = &data[off..end];
                off = end;
                for i in 0..sp.numel {
                    let v = f16_to_f32(u16::from_le_bytes([raw[2 * i], raw[2 * i + 1]]));
                    if !v.is_finite() {
                        return Err("non-finite TPAR4 f16 weight");
                    }
                    vals.push(v);
                }
            }
            map.push((sp.name.clone(), vals));
        }

        let mut take = |name: &str, expect: usize| -> Result<Vec<f32>, &'static str> {
            let pos = map.iter().position(|(k, _)| k == name).ok_or("missing TPAR4 tensor")?;
            let (_, v) = map.swap_remove(pos);
            if v.len() != expect {
                return Err("unexpected TPAR4 tensor size");
            }
            Ok(v)
        };

        let emb_q4 = emb_q4.ok_or("missing TPAR4 emb.weight")?;
        let emb_sc = emb_sc.ok_or("missing TPAR4 emb.weight scales")?;
        let lang_emb = take("lang_emb.weight", lang_list.len() * LANG_EMB_DIM)?;
        let in_w = Packed::from_rows(&take("in_proj.0.weight", D_MODEL * IN_DIM)?, D_MODEL, IN_DIM);
        let in_b = take("in_proj.0.bias", D_MODEL)?;
        let in_nw = take("in_proj.1.weight", D_MODEL)?;
        let in_nb = take("in_proj.1.bias", D_MODEL)?;
        let pos_emb = take("pos_emb.weight", MAX_POS * D_MODEL)?;

        let mut layers = Vec::with_capacity(N_LAYERS);
        for l in 0..N_LAYERS {
            let p = crate::compat::cat_idx("encoder.layers.", l, "");
            layers.push(Layer {
                qkv_w: Packed::from_rows(&take(&crate::compat::cat2(&p, ".self_attn.in_proj_weight"), 3 * D_MODEL * D_MODEL)?, 3 * D_MODEL, D_MODEL),
                qkv_b: take(&crate::compat::cat2(&p, ".self_attn.in_proj_bias"), 3 * D_MODEL)?,
                out_w: Packed::from_rows(&take(&crate::compat::cat2(&p, ".self_attn.out_proj.weight"), D_MODEL * D_MODEL)?, D_MODEL, D_MODEL),
                out_b: take(&crate::compat::cat2(&p, ".self_attn.out_proj.bias"), D_MODEL)?,
                ff1_w: Packed::from_rows(&take(&crate::compat::cat2(&p, ".linear1.weight"), FFN_DIM * D_MODEL)?, FFN_DIM, D_MODEL),
                ff1_b: take(&crate::compat::cat2(&p, ".linear1.bias"), FFN_DIM)?,
                ff2_w: Packed::from_rows(&take(&crate::compat::cat2(&p, ".linear2.weight"), D_MODEL * FFN_DIM)?, D_MODEL, FFN_DIM),
                ff2_b: take(&crate::compat::cat2(&p, ".linear2.bias"), D_MODEL)?,
                n1_w: take(&crate::compat::cat2(&p, ".norm1.weight"), D_MODEL)?,
                n1_b: take(&crate::compat::cat2(&p, ".norm1.bias"), D_MODEL)?,
                n2_w: take(&crate::compat::cat2(&p, ".norm2.weight"), D_MODEL)?,
                n2_b: take(&crate::compat::cat2(&p, ".norm2.bias"), D_MODEL)?,
            });
        }

        let h_nw = take("head.0.weight", 2 * D_MODEL)?;
        let h_nb = take("head.0.bias", 2 * D_MODEL)?;
        let h1_w = Packed::from_rows(&take("head.1.weight", D_MODEL * 2 * D_MODEL)?, D_MODEL, 2 * D_MODEL);
        let h1_b = take("head.1.bias", D_MODEL)?;
        let h3_w = Packed::from_rows(&take("head.3.weight", 3 * D_MODEL)?, 3, D_MODEL);
        let h3_b = take("head.3.bias", 3)?;

        Ok(TinyPar {
            lang_list, tau_pp, tau_nl, emb_q4, emb_sc, lang_emb, in_w, in_b, in_nw, in_nb, pos_emb,
            layers, h_nw, h_nb, h1_w, h1_b, h3_w, h3_b,
        })
    }

    /// Map a tinyasr language tag ("en", "zh-Hans", "uz-Latn", "ar-EG") to our lang_id (0 = unk).
    pub(crate) fn lang_id(&self, code: &str) -> usize {
        let base = code.split(['-', '_']).next().unwrap_or("");
        self.lang_list.iter().position(|c| c.eq_ignore_ascii_case(base)).unwrap_or(0)
    }

    /// Predict `[p0, p1, p2]` for each sentence `0..sents.len()` (break BEFORE sentence `i`).
    /// `pauses[i]` is `Some(sec)` if real audio silence before sentence `i` is known, else `None`.
    pub(crate) fn predict_probs(&self, sents: &[&str], pauses: &[Option<f32>], lang_code: &str) -> Vec<[f32; 3]> {
        let n = sents.len();
        if n == 0 {
            return Vec::new();
        }
        let lid = self.lang_id(lang_code);
        let l_emb = &self.lang_emb[lid * LANG_EMB_DIM..(lid + 1) * LANG_EMB_DIM];

        let c_sets: Vec<BTreeSet<String>> = sents.iter().map(|s| lexical_set(s)).collect();
        let w_sets: Vec<BTreeSet<String>> = sents.iter().map(|s| word_set(s)).collect();

        // Build batched input features [n, IN_DIM], then single SIMD GEMM -> [n, D_MODEL]
        let mut feats = vec![0.0f32; n * IN_DIM];

        for i in 0..n {
            let s = sents[i];
            let chars: Vec<char> = s.chars().collect();
            let head_s: String = chars.iter().take(24).collect();
            let body_s: String = chars.iter().take(220).collect();
            let tail_s: String = if chars.len() > 20 { chars[chars.len() - 20..].iter().collect() } else { String::from(s) };

            let feat = &mut feats[i * IN_DIM..(i + 1) * IN_DIM];
            self.embed_bag(&head_s, &mut feat[0..EMB_DIM]);
            self.embed_bag(&body_s, &mut feat[EMB_DIM..2 * EMB_DIM]);
            self.embed_bag(&tail_s, &mut feat[2 * EMB_DIM..3 * EMB_DIM]);

            let clen = chars.len() as f32;
            let wlen = s.split_whitespace().count() as f32;
            let last_ch = chars.last().copied().unwrap_or(' ');
            let first_ch = chars.first().copied().unwrap_or(' ');
            let sim_prev1 = if i > 0 { jaccard(&c_sets[i - 1], &c_sets[i]) } else { 0.0 };
            let sim_prev2 = if i >= 2 {
                let mut u = c_sets[i - 1].clone();
                u.extend(c_sets[i - 2].iter().cloned());
                jaccard(&u, &c_sets[i])
            } else if i == 1 {
                sim_prev1
            } else {
                0.0
            };
            let sim_prev3 = if i > 0 {
                let mut u = BTreeSet::new();
                for k in i.saturating_sub(3)..i {
                    u.extend(c_sets[k].iter().cloned());
                }
                jaccard(&u, &c_sets[i])
            } else {
                0.0
            };
            let sim_next1 = if i + 1 < n { jaccard(&c_sets[i], &c_sets[i + 1]) } else { 0.0 };
            let wsim_prev = if i > 0 { jaccard(&w_sets[i - 1], &w_sets[i]) } else { 0.0 };

            let (pause_val, has_pause) = match pauses.get(i).copied().flatten() {
                Some(sec) if i > 0 => ((sec.clamp(0.0, 4.0)) / 4.0, 1.0),
                _ => (0.0, 0.0),
            };

            let sc = &mut feat[3 * EMB_DIM..3 * EMB_DIM + N_SCALARS];
            sc[0] = (1.0 + clen).ln() / 5.0;
            sc[1] = (1.0 + wlen).ln() / 4.0;
            sc[2] = if matches!(last_ch, '?' | '؟' | '？') { 1.0 } else { 0.0 };
            sc[3] = if matches!(last_ch, '!' | '！') { 1.0 } else { 0.0 };
            sc[4] = if last_ch == ':' { 1.0 } else { 0.0 };
            sc[5] = if s.ends_with("...") || s.ends_with('…') { 1.0 } else { 0.0 };
            sc[6] = if chars.iter().any(|c| c.is_ascii_digit()) { 1.0 } else { 0.0 };
            sc[7] = if matches!(first_ch, '"' | '\'' | '«' | '“' | '—' | '-') { 1.0 } else { 0.0 };
            sc[8] = sim_prev1;
            sc[9] = sim_prev2;
            sc[10] = sim_prev3;
            sc[11] = sim_next1;
            sc[12] = wsim_prev;
            sc[13] = pause_val;
            sc[14] = has_pause;

            feat[3 * EMB_DIM + N_SCALARS..IN_DIM].copy_from_slice(l_emb);
        }

        let mut lin_in = vec![0.0f32; n * D_MODEL];
        kernels::gemm_into(&feats, n, &self.in_w, Some(&self.in_b), &mut lin_in);
        let mut h = vec![0.0f32; n * D_MODEL];
        for i in 0..n {
            let dst = &mut h[i * D_MODEL..(i + 1) * D_MODEL];
            layer_norm(&lin_in[i * D_MODEL..(i + 1) * D_MODEL], &self.in_nw, &self.in_nb, dst);
            let pos = i.min(MAX_POS - 1);
            let pe = &self.pos_emb[pos * D_MODEL..(pos + 1) * D_MODEL];
            for d in 0..D_MODEL {
                dst[d] = gelu(dst[d]) + pe[d];
            }
        }

        // 4 pre-norm Transformer encoder layers (all matmuls batched via kernels::gemm_into!)
        let mut norm_buf = vec![0.0f32; n * D_MODEL];
        let mut qkv = vec![0.0f32; n * 3 * D_MODEL];
        let mut attn_out = vec![0.0f32; n * D_MODEL];
        let mut proj_buf = vec![0.0f32; n * D_MODEL];
        let mut ff_mid = vec![0.0f32; n * FFN_DIM];
        let mut scores = vec![0.0f32; n];
        let inv_sqrt_hd = 1.0 / (HEAD_DIM as f32).sqrt();

        for layer in &self.layers {
            // 1. Pre-norm + batched QKV SIMD GEMM
            for i in 0..n {
                layer_norm(&h[i * D_MODEL..(i + 1) * D_MODEL], &layer.n1_w, &layer.n1_b, &mut norm_buf[i * D_MODEL..(i + 1) * D_MODEL]);
            }
            kernels::gemm_into(&norm_buf, n, &layer.qkv_w, Some(&layer.qkv_b), &mut qkv);

            // 2. Multi-head self-attention
            attn_out.fill(0.0);
            for head in 0..N_HEADS {
                let ho = head * HEAD_DIM;
                for i in 0..n {
                    let qi = &qkv[i * 3 * D_MODEL + ho..i * 3 * D_MODEL + ho + HEAD_DIM];
                    let mut mx = f32::NEG_INFINITY;
                    for j in 0..n {
                        let kj = &qkv[j * 3 * D_MODEL + D_MODEL + ho..j * 3 * D_MODEL + D_MODEL + ho + HEAD_DIM];
                        let mut dot = 0.0f32;
                        for d in 0..HEAD_DIM {
                            dot += qi[d] * kj[d];
                        }
                        let sc = dot * inv_sqrt_hd;
                        scores[j] = sc;
                        if sc > mx {
                            mx = sc;
                        }
                    }
                    let mut sum = 0.0f32;
                    for j in 0..n {
                        let w = kernels::exp(scores[j] - mx);
                        scores[j] = w;
                        sum += w;
                    }
                    let inv_sum = 1.0 / sum;
                    let dst = &mut attn_out[i * D_MODEL + ho..i * D_MODEL + ho + HEAD_DIM];
                    for j in 0..n {
                        let w = scores[j] * inv_sum;
                        let vj = &qkv[j * 3 * D_MODEL + 2 * D_MODEL + ho..j * 3 * D_MODEL + 2 * D_MODEL + ho + HEAD_DIM];
                        for d in 0..HEAD_DIM {
                            dst[d] += w * vj[d];
                        }
                    }
                }
            }
            // Batched output projection + residual
            kernels::gemm_into(&attn_out, n, &layer.out_w, Some(&layer.out_b), &mut proj_buf);
            for k in 0..h.len() {
                h[k] += proj_buf[k];
            }

            // 3. Pre-norm + batched FFN SIMD GEMM + residual
            for i in 0..n {
                layer_norm(&h[i * D_MODEL..(i + 1) * D_MODEL], &layer.n2_w, &layer.n2_b, &mut norm_buf[i * D_MODEL..(i + 1) * D_MODEL]);
            }
            kernels::gemm_into(&norm_buf, n, &layer.ff1_w, Some(&layer.ff1_b), &mut ff_mid);
            for v in &mut ff_mid {
                *v = gelu(*v);
            }
            kernels::gemm_into(&ff_mid, n, &layer.ff2_w, Some(&layer.ff2_b), &mut proj_buf);
            for k in 0..h.len() {
                h[k] += proj_buf[k];
            }
        }

        // Batched pairwise head: concat(h[prev], h[i]) -> LN -> Linear(320->160) -> GELU -> Linear(160->3) -> softmax
        let mut pairs_n = vec![0.0f32; n * 2 * D_MODEL];
        let mut pair_tmp = [0.0f32; 2 * D_MODEL];
        for i in 0..n {
            let prev = i.saturating_sub(1);
            pair_tmp[0..D_MODEL].copy_from_slice(&h[prev * D_MODEL..(prev + 1) * D_MODEL]);
            pair_tmp[D_MODEL..2 * D_MODEL].copy_from_slice(&h[i * D_MODEL..(i + 1) * D_MODEL]);
            layer_norm(&pair_tmp, &self.h_nw, &self.h_nb, &mut pairs_n[i * 2 * D_MODEL..(i + 1) * 2 * D_MODEL]);
        }
        let mut h1 = vec![0.0f32; n * D_MODEL];
        kernels::gemm_into(&pairs_n, n, &self.h1_w, Some(&self.h1_b), &mut h1);
        for v in &mut h1 {
            *v = gelu(*v);
        }
        let mut logits = vec![0.0f32; n * 3];
        kernels::gemm_into(&h1, n, &self.h3_w, Some(&self.h3_b), &mut logits);

        let mut probs = Vec::with_capacity(n);
        for i in 0..n {
            let l = &logits[i * 3..(i + 1) * 3];
            let mx = l[0].max(l[1]).max(l[2]);
            let e0 = kernels::exp(l[0] - mx);
            let e1 = kernels::exp(l[1] - mx);
            let e2 = kernels::exp(l[2] - mx);
            let inv = 1.0 / (e0 + e1 + e2);
            probs.push([e0 * inv, e1 * inv, e2 * inv]);
        }
        probs
    }

    #[inline]
    fn accum_emb_row(&self, bucket: usize, out: &mut [f32]) {
        let sc = self.emb_sc[bucket];
        let row = &self.emb_q4[bucket * 32..(bucket + 1) * 32];
        for j in 0..32 {
            let byte = row[j];
            out[2 * j] += ((byte & 0x0f) as i32 - 8) as f32 * sc;
            out[2 * j + 1] += ((byte >> 4) as i32 - 8) as f32 * sc;
        }
    }

    fn embed_bag(&self, s: &str, out: &mut [f32]) {
        out.fill(0.0);
        let lower = s.trim().to_lowercase();
        let mut padded = String::with_capacity(lower.len() + 2);
        padded.push(' ');
        padded.push_str(&lower);
        padded.push(' ');
        let chars: Vec<char> = padded.chars().collect();
        let n = if chars.iter().any(|&c| is_cjk(c)) { 2 } else { 3 };
        let mut count = 0usize;
        if chars.len() < n {
            let b = fnv1a_32(padded.as_bytes()) as usize % NUM_BUCKETS;
            self.accum_emb_row(b, out);
            return;
        }
        let mut buf = String::with_capacity(16);
        for i in 0..=chars.len() - n {
            buf.clear();
            for k in 0..n {
                buf.push(chars[i + k]);
            }
            let b = fnv1a_32(buf.as_bytes()) as usize % NUM_BUCKETS;
            self.accum_emb_row(b, out);
            count += 1;
        }
        if count > 0 {
            let inv = 1.0 / count as f32;
            for v in out.iter_mut() {
                *v *= inv;
            }
        }
    }
}

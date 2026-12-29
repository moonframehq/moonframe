#[inline]
fn fnv1a_32(bytes: &[u8]) -> u32 {
    let mut h: u32 = 2166136261;
    for &b in bytes {
        h ^= b as u32;
        h = h.wrapping_mul(16777619);
    }
    h
}

#[inline]
fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF)
}

fn lexical_set(s: &str) -> BTreeSet<String> {
    let lower = s.trim().to_lowercase();
    let chars: Vec<char> = lower.chars().take(220).collect();
    let n = if chars.iter().any(|&c| is_cjk(c)) { 2 } else { 4 };
    let mut set = BTreeSet::new();
    if chars.len() < n {
        if !lower.is_empty() {
            set.insert(lower);
        }
        return set;
    }
    for i in 0..=chars.len() - n {
        let mut gram = String::with_capacity(n * 3);
        for k in 0..n {
            gram.push(chars[i + k]);
        }
        set.insert(gram);
    }
    set
}

fn word_set(s: &str) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    let mut cur = String::new();
    for c in s.to_lowercase().chars() {
        if c.is_alphanumeric() || c == '_' {
            cur.push(c);
        } else if !cur.is_empty() {
            if cur.chars().count() >= 3 {
                set.insert(core::mem::take(&mut cur));
            } else {
                cur.clear();
            }
        }
    }
    if cur.chars().count() >= 3 {
        set.insert(cur);
    }
    set
}

fn jaccard(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f32 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let inter = a.intersection(b).count();
    inter as f32 / (a.len() + b.len() - inter) as f32
}

/// Split a slice of `Word` into individual sentence slices (ending at sentence-terminal punctuation).
/// Never splits before a word starting with a lowercase letter (e.g., after abbreviations like "т.е." or "e.g.").
fn split_into_sentences(ws: Vec<Word>) -> Vec<Vec<Word>> {
    let words: Vec<Word> = ws.into_iter().filter(|w| w.text != "\n" && w.text != "\n\n").collect();
    let mut out = Vec::new();
    let mut cur = Vec::new();
    for i in 0..words.len() {
        let ends = is_sent_end(&words[i].text);
        let next_lower = words.get(i + 1).is_some_and(|nw| starts_lowercase(&nw.text));
        cur.push(words[i].clone());
        if ends && !next_lower {
            out.push(core::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

#[inline]
fn starts_lowercase(s: &str) -> bool {
    s.chars().find(|c| c.is_alphabetic()).is_some_and(|c| c.is_lowercase())
}

#[inline]
fn is_sent_end(s: &str) -> bool {
    let t = s.trim_end_matches(|c: char| matches!(c, '"' | '\'' | '»' | '”' | ')' | ']'));
    if t.ends_with("...") || t.ends_with('…') {
        return false;
    }
    let Some(c) = t.chars().last() else {
        return false;
    };
    matches!(c, '.' | '!' | '?' | '。' | '？' | '！' | '؟' | '।' | '॥' | '។' | '៕' | '။' | '።' | '։' | '۔' | '།')
}

/// Join a slice of `Word` into plain sentence text for tinypar feature extraction.
fn join_words(ws: &[Word]) -> String {
    let mut out = String::new();
    for (i, w) in ws.iter().enumerate() {
        if w.text == "\n" || w.text == "\n\n" {
            continue;
        }
        if i > 0 && !w.join && !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&w.text);
    }
    out
}

/// Streaming / sliding-window paragrapher shared by both `Session` (live) and `Transcription` (full file).
pub(crate) struct ParaState {
    hist_sents: Vec<String>,
    para_sents: usize,
    para_chars: usize,
    total_chars: usize,
    prev_ended: bool,
}

impl ParaState {
    pub(crate) fn new() -> ParaState {
        ParaState {
            hist_sents: Vec::new(),
            para_sents: 0,
            para_chars: 0,
            total_chars: 0,
            prev_ended: true,
        }
    }

    /// Format a piece of words `ws` using `para`, with multiple upcoming lookahead sentences (`lookahead_sents`)
    /// for full bidirectional context.
    pub(crate) fn format_piece(
        &mut self,
        para: &TinyPar,
        ws: Vec<Word>,
        lookahead_sents: &[String],
        lang_code: &str,
    ) -> Vec<Word> {
        let sent_pieces = split_into_sentences(ws);
        if sent_pieces.is_empty() {
            return Vec::new();
        }
        let sent_texts: Vec<String> = sent_pieces.iter().map(|p| join_words(p)).collect();
        let tau_pp = para.tau_pp.max(BALANCED_TAU_PP);
        let mut out = Vec::new();

        for (si, sp) in sent_pieces.into_iter().enumerate() {
            let sent_text = sent_texts[si].clone();
            if sent_text.is_empty() {
                out.extend(sp);
                continue;
            }
            let ends_here = sp.last().is_some_and(|w| is_sent_end(&w.text));
            let start = sp[0].start;
            let sent_chars = sent_text.chars().count();
            self.total_chars += sent_chars;

            if self.hist_sents.is_empty() {
                self.hist_sents.push(sent_text);
                self.para_sents = 1;
                self.para_chars = sent_chars;
                self.prev_ended = ends_here;
                out.extend(sp);
                continue;
            }

            // Never break mid-sentence: if the previous piece did not end with sentence-terminal
            // punctuation (e.g. cut at 20s cap/hesitation) or this fragment starts lowercase,
            // merge it onto the previous sentence in history and emit with no break.
            if !self.prev_ended || starts_lowercase(&sent_text) {
                if let Some(last) = self.hist_sents.last_mut() {
                    if !sp[0].join && !last.is_empty() {
                        last.push(' ');
                    }
                    last.push_str(&sent_text);
                }
                self.para_chars += sent_chars;
                self.prev_ended = ends_here;
                out.extend(sp);
                continue;
            }

            while self.hist_sents.len() >= 44 {
                self.hist_sents.remove(0);
            }
            let cur_idx = self.hist_sents.len();
            self.hist_sents.push(sent_text);
            self.prev_ended = ends_here;

            if self.total_chars < MIN_PARA_CHARS {
                self.para_sents += 1;
                self.para_chars += sent_chars;
                out.extend(sp);
                continue;
            }

            let mut s_refs: Vec<&str> = self.hist_sents.iter().map(String::as_str).collect();
            for nxt in &sent_texts[si + 1..] {
                if !nxt.is_empty() && s_refs.len() < MAX_POS {
                    s_refs.push(nxt.as_str());
                }
            }
            for la in lookahead_sents {
                if !la.is_empty() && s_refs.len() < MAX_POS {
                    s_refs.push(la.as_str());
                }
            }
            let p_refs: Vec<Option<f32>> = vec![None; s_refs.len()];

            let probs = para.predict_probs(&s_refs, &p_refs, lang_code);
            let [_, p1, p2] = probs[cur_idx];

            let mut brk = if p1 >= para.tau_nl && p1 >= p2 {
                1u8
            } else if p2 >= tau_pp {
                2u8
            } else {
                0u8
            };

            if brk == 2 && (self.para_sents < MIN_BLOCK_SENTS || self.para_chars < MIN_BLOCK_CHARS) {
                brk = 0;
            }
            if brk == 0 && self.para_sents >= 8 && p2 >= 0.22 {
                brk = 2;
            }

            if brk == 0 {
                self.para_sents += 1;
                self.para_chars += sent_chars;
                out.extend(sp);
            } else {
                self.para_sents = 1;
                self.para_chars = sent_chars;
                out.push(Word {
                    text: String::from(if brk == 2 { "\n\n" } else { "\n" }),
                    start,
                    end: start,
                    join: true,
                });
                for (wi, mut w) in sp.into_iter().enumerate() {
                    if wi == 0 {
                        w.join = true;
                    }
                    out.push(w);
                }
            }
        }
        out
    }

    /// Whether [`Self::format_piece`] would ask the model about a sentence of `ws` now (the same steps, without the
    /// model): if not, it reads no lookahead, and the piece comes out the same before the pieces after it are decoded
    /// (a recording's first ~300 characters, sentences going on from the piece before).
    pub(crate) fn reads_lookahead(&self, ws: &[Word]) -> bool {
        let (mut first, mut prev_ended, mut total) = (self.hist_sents.is_empty(), self.prev_ended, self.total_chars);
        for sp in split_into_sentences(ws.to_vec()) {
            let text = join_words(&sp);
            if text.is_empty() {
                continue;
            }
            let ends_here = sp.last().is_some_and(|w| is_sent_end(&w.text));
            total += text.chars().count();
            let merged = !first && (!prev_ended || starts_lowercase(&text));
            first = false;
            prev_ended = ends_here;
            if merged || total < MIN_PARA_CHARS {
                continue;
            }
            return true;
        }
        false
    }

    pub(crate) fn split_texts(ws: &[Word]) -> Vec<String> {
        split_into_sentences(ws.to_vec()).into_iter().map(|p| join_words(&p)).filter(|s| !s.is_empty()).collect()
    }
}

impl TinyPar {
    /// Format a full session's committed pieces in one pass with full bidirectional sentence context.
    /// Flattens pieces first so mid-sentence piece cuts can never become paragraph breaks,
    /// then splits at sentence boundaries and runs in text-only mode (no synthetic-pause bias).
    pub(crate) fn format_all(&self, pieces: Vec<Vec<Word>>, lang_code: &str) -> Vec<Word> {
        let all_words: Vec<Word> = pieces.into_iter().flatten().collect();
        let non_empty = split_into_sentences(all_words);
        let n = non_empty.len();
        if n == 0 {
            return Vec::new();
        }
        if n == 1 {
            return non_empty.into_iter().next().unwrap();
        }
        let sents: Vec<String> = non_empty.iter().map(|ws| join_words(ws)).collect();
        let total_chars: usize = sents.iter().map(|s| s.chars().count()).sum();
        if total_chars < MIN_PARA_CHARS {
            return non_empty.into_iter().flatten().collect();
        }
        let pauses: Vec<Option<f32>> = vec![None; n];

        // Run in windows of up to 60 sentences (MAX_POS = 64)
        let mut all_probs: Vec<[f32; 3]> = vec![[1.0, 0.0, 0.0]; n];
        let mut start = 0usize;
        while start < n {
            let end = (start + 60).min(n);
            let s_refs: Vec<&str> = sents[start..end].iter().map(String::as_str).collect();
            let pr = self.predict_probs(&s_refs, &pauses[start..end], lang_code);
            let write_from = if start == 0 { 1 } else { 4.min(pr.len()) };
            for k in write_from..pr.len() {
                all_probs[start + k] = pr[k];
            }
            if end >= n {
                break;
            }
            start += 56;
        }

        // Apply precision-balanced thresholds + min-paragraph guard + soft max-paragraph guard
        let tau_pp = self.tau_pp.max(BALANCED_TAU_PP);
        let mut preds = vec![0u8; n];
        for i in 1..n {
            let [_, p1, p2] = all_probs[i];
            if p1 >= self.tau_nl && p1 >= p2 {
                preds[i] = 1;
            } else if p2 >= tau_pp {
                preds[i] = 2;
            }
        }
        // Min-paragraph guard: never create tiny 1-sentence or < 180-char stub paragraphs
        let mut last_brk = 0usize;
        for i in 1..n {
            if preds[i] == 2 {
                let para_chars: usize = sents[last_brk..i].iter().map(|s| s.chars().count()).sum();
                if i - last_brk < MIN_BLOCK_SENTS || para_chars < MIN_BLOCK_CHARS {
                    preds[i] = 0;
                } else {
                    last_brk = i;
                }
            } else if preds[i] == 1 {
                last_brk = i;
            }
        }
        // Soft max-paragraph guard: split dense 8+ sentence walls at peak p2 >= 0.22
        last_brk = 0;
        let mut i = 1usize;
        while i < n {
            if preds[i] != 0 {
                last_brk = i;
                i += 1;
                continue;
            }
            if i - last_brk >= 8 {
                let lo = last_brk + 3;
                let hi = i.min(n - 1);
                let mut best_j = lo;
                for j in lo..=hi {
                    if all_probs[j][2] > all_probs[best_j][2] {
                        best_j = j;
                    }
                }
                if all_probs[best_j][2] >= 0.22 {
                    preds[best_j] = 2;
                    last_brk = best_j;
                    i = best_j + 1;
                    continue;
                }
            }
            i += 1;
        }

        let mut out = Vec::new();
        for (idx, ws) in non_empty.into_iter().enumerate() {
            if idx > 0 && preds[idx] != 0 {
                let st = ws[0].start;
                out.push(Word {
                    text: String::from(if preds[idx] == 2 { "\n\n" } else { "\n" }),
                    start: st,
                    end: st,
                    join: true,
                });
                for (wi, mut w) in ws.into_iter().enumerate() {
                    if wi == 0 {
                        w.join = true;
                    }
                    out.push(w);
                }
            } else {
                out.extend(ws);
            }
        }
        out
    }
}

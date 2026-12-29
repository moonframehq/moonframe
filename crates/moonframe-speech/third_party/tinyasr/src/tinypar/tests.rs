#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tpar4_load_and_predict() {
        let p = "/home/uriel/projects/voice/tinypar_v5_q4g64.tpar";
        let Ok(bytes) = std::fs::read(p) else { return };
        let m = TinyPar::from_bytes(&bytes).expect("load TPAR4");
        assert_eq!(m.lang_id("en"), m.lang_id("en-US"));
        assert_eq!(m.lang_id("zh-Hans"), m.lang_id("zh"));
        let sents = [
            "Hey guys, welcome back to the channel.",
            "Today we are talking about Fortnite and how player-made maps took over half of all playtime.",
            "Epic has paid creators over a billion dollars since 2023.",
            "Then you have Roblox.",
            "It averaged 138 million daily users in the third quarter of 2026.",
        ];
        let pauses = [None, None, None, None, None];
        let probs = m.predict_probs(&sents, &pauses, "en");
        assert_eq!(probs.len(), sents.len());
        for (i, pr) in probs.iter().enumerate() {
            let sum = pr[0] + pr[1] + pr[2];
            assert!((sum - 1.0).abs() < 1e-4, "softmax sum={sum}");
            std::eprintln!("RUST [{i}] p0={:.4} p1={:.4} p2={:.4}", pr[0], pr[1], pr[2]);
        }
    }

    #[test]
    fn tpar4_rejects_corrupt_files() {
        assert!(TinyPar::from_bytes(&[]).is_err());
        assert!(TinyPar::from_bytes(b"TPAR4\0\0\0").is_err());
        // Huge header length
        let mut bad_hdr = b"TPAR4\0\0\0\xff\xff\xff\xff".to_vec();
        assert!(TinyPar::from_bytes(&bad_hdr).is_err());
        // Empty lang_list
        let js = br#"{"lang_list":[],"tensors":[]}"#;
        bad_hdr = b"TPAR4\0\0\0".to_vec();
        bad_hdr.extend_from_slice(&(js.len() as u32).to_le_bytes());
        bad_hdr.extend_from_slice(js);
        assert!(TinyPar::from_bytes(&bad_hdr).is_err());
        // Crafted q4 tensor with n_scales=0 (must return Err, never panic!)
        let js2 = br#"{"lang_list":["unk"],"tensors":[{"name":"x","dtype":"q4g64","shape":[64,64],"n_packed":2048,"n_scales":0}]}"#;
        let mut bad_sc = b"TPAR4\0\0\0".to_vec();
        bad_sc.extend_from_slice(&(js2.len() as u32).to_le_bytes());
        bad_sc.extend_from_slice(js2);
        bad_sc.resize(bad_sc.len() + 2048, 0);
        assert!(TinyPar::from_bytes(&bad_sc).is_err());
        // Truncated real file
        if let Ok(bytes) = std::fs::read("/home/uriel/projects/voice/tinypar_v5_q4g64.tpar") {
            assert!(TinyPar::from_bytes(&bytes[..bytes.len() - 10]).is_err());
            assert!(TinyPar::from_bytes(&bytes[..100]).is_err());
        }
    }

    #[test]
    fn never_breaks_mid_sentence_across_pieces() {
        let p = "/home/uriel/projects/voice/tinypar_v5_q4g64.tpar";
        let Ok(bytes) = std::fs::read(p) else { return };
        let m = TinyPar::from_bytes(&bytes).expect("load TPAR4");
        let mk = |s: &str| -> Vec<Word> {
            s.split_whitespace()
                .map(|w| Word { text: String::from(w), start: 0.0, end: 0.1, join: false })
                .collect()
        };
        // Simulate a long speech where piece 4 is cut mid-sentence after "вы" (no terminal punctuation)
        // and piece 5 continues with "пользуетесь, да, там ежедневно этим."
        let pieces = vec![
            mk("Сегодня мы поговорим о том, как устроены современные языковые модели и почему они работают именно так."),
            mk("Это важная тема для всех, кто занимается разработкой голосовых интерфейсов и распознаванием речи."),
            mk("Во-первых, нужно понимать, как текст разбивается на абзацы при длительной записи монолога."),
            mk("Вторая проблема возникает, когда спикер делает паузу посередине фразы, потому что если вы"),
            mk("пользуетесь, да, там ежедневно этим инструментом, то разрыв внутри предложения сразу бросается в глаза."),
            mk("А теперь перейдём к совершенно другой теме про аппаратное ускорение и квантизацию весов."),
        ];
        // 1. Streaming ParaState::format_piece (full-file mode)
        let mut st = ParaState::new();
        let mut out_stream = Vec::new();
        for (i, pc) in pieces.iter().enumerate() {
            let la: Vec<Word> = pieces[i + 1..].iter().flatten().cloned().collect();
            let la_sents = ParaState::split_texts(&la);
            out_stream.extend(st.format_piece(&m, pc.clone(), &la_sents, "ru"));
        }
        let joined_stream = out_stream.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
        assert!(
            joined_stream.contains("если вы пользуетесь,"),
            "streaming mode broke mid-sentence: {joined_stream}"
        );
        // 2. Batch TinyPar::format_all (live finish mode)
        let out_batch = m.format_all(pieces, "ru");
        let joined_batch = out_batch.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
        assert!(
            joined_batch.contains("если вы пользуетесь,"),
            "batch mode broke mid-sentence: {joined_batch}"
        );
        // 3. Ellipsis and lowercase-after-dot must not split sentences
        assert!(!is_sent_end("ну..."));
        assert!(!is_sent_end("ну…"));
        let s = split_into_sentences(mk("Мы используем т.е. обычную модель. Затем переходим дальше."));
        assert_eq!(s.len(), 2);
    }
}

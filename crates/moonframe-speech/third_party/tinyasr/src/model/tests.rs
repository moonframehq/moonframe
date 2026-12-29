#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|&(k, v)| (k.into(), v.into())).collect()
    }

    #[test]
    fn vad_thresholds_parse() {
        assert_eq!(vad_thresholds(&map(&[])), Ok((0.5, 0.35)));
        assert_eq!(vad_thresholds(&map(&[("vad_on", "0.10"), ("vad_off", "0.06")])), Ok((0.10, 0.06)));
        assert_eq!(vad_thresholds(&map(&[("vad_on", "0.20")])), Ok((0.20, 0.14)));
        assert_eq!(vad_thresholds(&map(&[("vad_on", "0.0"), ("vad_off", "0.0")])), Ok((0.0, 0.0)));
        assert!(vad_thresholds(&map(&[("vad_on", "0.10"), ("vad_off", "0.20")])).is_err());
        assert!(vad_thresholds(&map(&[("vad_on", "-0.1")])).is_err());
        assert!(vad_thresholds(&map(&[("vad_on", "1.5")])).is_err());
        assert!(vad_thresholds(&map(&[("vad_on", "nan")])).is_err());
        assert!(vad_thresholds(&map(&[("vad_off", "bad")])).is_err());
    }

    #[test]
    fn zapformer_rejects_corrupt_files() {
        assert!(Model::from_bytes(&[]).is_err());
        assert!(Model::from_bytes(b"TZF7").is_err());
        assert!(Model::from_bytes(b"NOT_A_TZF_FILE_AT_ALL").is_err());
        // Crafted TZF7 with arch=1 (Zapformer) and bad/missing settings (must return Err, never panic!)
        let mut bad = b"TZF7".to_vec();
        let push_str = |b: &mut Vec<u8>, s: &str| {
            b.extend_from_slice(&(s.len() as u16).to_le_bytes());
            b.extend_from_slice(s.as_bytes());
        };
        // cfg: arch=1, left_context=128, chunk=16, context=6, dec_conv2_k=-1, output_downsampling_factor=0, n_stacks=1
        bad.extend_from_slice(&7u32.to_le_bytes());
        for (k, v) in [
            ("arch", 1i32),
            ("left_context", 128),
            ("chunk", 16),
            ("context", 6),
            ("dec_conv2_k", -1),
            ("output_downsampling_factor", 0),
            ("n_stacks", 1),
        ] {
            push_str(&mut bad, k);
            bad.extend_from_slice(&v.to_le_bytes());
        }
        bad.extend_from_slice(&0u32.to_le_bytes()); // text
        bad.extend_from_slice(&0u32.to_le_bytes()); // tensors
        bad.extend_from_slice(&0u32.to_le_bytes()); // pieces
        assert!(Model::from_bytes(&bad).is_err());
    }
}

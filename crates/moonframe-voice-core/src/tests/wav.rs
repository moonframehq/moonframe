use crate::{
    Wav,
    wav::{HEADER, header, is_wav},
};

#[test]
fn a_wav_round_trips() {
    let wav = Wav::new(16_000, vec![0, 1, -1, i16::MAX, i16::MIN]);
    let bytes = wav.to_bytes();
    assert_eq!(bytes.len(), HEADER + 10);
    assert!(is_wav(&bytes));
    assert_eq!(&bytes[36..40], b"data");
    assert_eq!(
        u32::from_le_bytes([bytes[40], bytes[41], bytes[42], bytes[43]]),
        10
    );
    assert_eq!(Wav::parse(&bytes).unwrap(), wav);
}

#[test]
fn floats_are_clamped_into_sixteen_bits() {
    let wav = Wav::from_f32(8_000, &[0.0, 1.0, -1.0, 2.0, -2.0]);
    assert_eq!(wav.samples, [0, i16::MAX, -i16::MAX, i16::MAX, -i16::MAX]);
    assert!((Wav::new(8_000, vec![0; 4_000]).seconds() - 0.5).abs() < 1e-9);
    assert_eq!(Wav::new(0, vec![0; 4]).seconds(), 4.0);
}

#[test]
fn silence_is_not_audio() {
    assert!(!Wav::new(16_000, vec![0, 5, -32]).has_audio());
    assert!(Wav::new(16_000, vec![0, 400]).has_audio());
}

#[test]
fn parsing_skips_other_chunks_and_reads_a_streamed_header() {
    let mut bytes = b"RIFF\0\0\0\0WAVE".to_vec();
    bytes.extend_from_slice(b"LIST\x03\0\0\0abc\0");
    let fmt = &Wav::new(22_050, vec![]).to_bytes()[12..36];
    bytes.extend_from_slice(fmt);
    bytes.extend_from_slice(b"data\xff\xff\xff\xff");
    bytes.extend_from_slice(&[1, 0, 2, 0, 9]);
    let wav = Wav::parse(&bytes).unwrap();
    assert_eq!(wav.rate, 22_050);
    assert_eq!(wav.samples, [1, 2]);
    let mut streamed = header(24_000, 1);
    streamed.extend_from_slice(&[3, 0]);
    assert_eq!(Wav::parse(&streamed).unwrap().samples, [3]);
}

#[test]
fn what_is_not_mono_sixteen_bit_pcm_is_refused() {
    assert!(matches!(
        Wav::parse(b"nope"),
        Err(moonkit_voice::Error::MissingHeader)
    ));
    let stereo = header(16_000, 2);
    assert!(matches!(
        Wav::parse(&stereo),
        Err(moonkit_voice::Error::UnsupportedFormat { .. })
    ));
    let no_data = &Wav::new(16_000, vec![]).to_bytes()[..36];
    assert!(matches!(
        Wav::parse(no_data),
        Err(moonkit_voice::Error::MissingData)
    ));
    let mut data_first = b"RIFF\0\0\0\0WAVEdata\x02\0\0\0\x01\0".to_vec();
    data_first.extend_from_slice(&[0; 4]);
    assert!(matches!(
        Wav::parse(&data_first),
        Err(moonkit_voice::Error::DataBeforeFormat)
    ));
}

#[test]
fn a_stream_header_names_its_rate_and_channels() {
    let bytes = header(48_000, 2);
    assert_eq!(bytes.len(), HEADER);
    assert_eq!(u16::from_le_bytes([bytes[22], bytes[23]]), 2);
    assert_eq!(
        u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]),
        48_000
    );
    assert_eq!(
        u32::from_le_bytes([bytes[28], bytes[29], bytes[30], bytes[31]]),
        192_000
    );
}

#[test]
fn a_long_one_is_cut_where_it_is_quiet() {
    let rate = 1_000;
    let mut samples = vec![900; 25_000];
    // Two pauses, the later one in the last third of the first piece.
    samples[3_000..3_400].fill(1);
    samples[8_000..8_400].fill(1);
    let whole = Wav::new(rate, samples);
    let pieces = whole.clone().pieces(10);
    assert!((8_000..8_400).contains(&pieces[0].samples.len()));
    assert!(pieces.iter().all(|piece| piece.seconds() <= 10.0));
    let joined: Vec<i16> = pieces.into_iter().flat_map(|piece| piece.samples).collect();
    assert_eq!(joined, whole.samples);

    let short = Wav::new(rate, vec![900; 10_000]);
    assert_eq!(short.clone().pieces(10), [short]);
    // What is left over is long enough to hear.
    let over = Wav::new(rate, vec![900; 10_001]).pieces(10);
    assert!(over.len() == 2 && over[1].seconds() >= 1.0);
    assert_eq!(Wav::default().pieces(10).len(), 1);
}

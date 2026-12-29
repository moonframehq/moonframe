//! The hands-free listener's detector and resampler, and a manual take, on
//! samples rather than a device.

use crate::{
    capture::{
        FRAME, MAX_FRAMES, PREROLL_FRAMES, RATE as CAPTURE_RATE, Recorder, Resampler, TAIL_FRAMES,
        Vad, VadStep, WARMUP_FRAMES, loudness, rms,
    },
    tests::{Arc, Audio, Fake, Instant, speech_sound},
};

const SECOND: usize = CAPTURE_RATE as usize;

fn tone(amplitude: f32, hertz: f32, rate: usize, samples: usize) -> Vec<f32> {
    (0..samples)
        .map(|index| amplitude * (std::f32::consts::TAU * hertz * index as f32 / rate as f32).sin())
        .collect()
}

/// Runs 16 kHz samples through the detector as the listener does.
fn steps(vad: &mut Vad, samples: &[f32]) -> Vec<VadStep> {
    samples
        .as_chunks::<FRAME>()
        .0
        .iter()
        .filter_map(|frame| vad.frame(frame, rms(frame)))
        .collect()
}

#[test]
fn resampling_keeps_length_and_level() {
    for from in [48_000, 44_100, 16_000, 8_000] {
        let mut out = Vec::new();
        Resampler::new(from, CAPTURE_RATE)
            .unwrap()
            .push(&vec![0.5; from as usize], &mut out);
        let expected = f64::from(CAPTURE_RATE);
        assert!(
            (out.len() as f64 - expected).abs() <= 1.0,
            "{from}: {}",
            out.len()
        );
        assert!(out[10..].iter().all(|sample| (sample - 0.5).abs() < 1e-4));
    }
}

#[test]
fn resampling_in_blocks_matches_one_pass() {
    let input = tone(0.5, 440.0, 48_000, 4_800);
    let mut whole = Vec::new();
    Resampler::new(48_000, CAPTURE_RATE)
        .unwrap()
        .push(&input, &mut whole);
    let mut blocks = Vec::new();
    let mut resampler = Resampler::new(48_000, CAPTURE_RATE).unwrap();
    for block in input.chunks(437) {
        resampler.push(block, &mut blocks);
    }
    assert_eq!(whole, blocks);
}

#[test]
fn resampling_keeps_speech_and_softens_what_cannot_be_kept() {
    let mut speech = Vec::new();
    Resampler::new(48_000, CAPTURE_RATE)
        .unwrap()
        .push(&tone(0.5, 440.0, 48_000, 48_000), &mut speech);
    let peak = speech
        .iter()
        .fold(0f32, |most, sample| most.max(sample.abs()));
    assert!(peak > 0.45, "{peak}");
    // 15 kHz cannot exist at 16 kHz; averaging keeps most of it out.
    let mut high = Vec::new();
    Resampler::new(48_000, CAPTURE_RATE)
        .unwrap()
        .push(&tone(0.5, 15_000.0, 48_000, 48_000), &mut high);
    assert!(rms(&high[100..]) < 0.2, "{}", rms(&high[100..]));
}

#[test]
fn levels_are_on_a_sixty_decibel_scale() {
    assert_eq!(loudness(0.0), 0.0);
    assert_eq!(loudness(1.0), 1.0);
    assert!(loudness(0.001).abs() < 1e-4);
    assert!((loudness(0.0316) - 0.5).abs() < 0.01);
    assert_eq!(rms(&[]), 0.0);
    assert!((rms(&[0.5, -0.5]) - 0.5).abs() < 1e-6);
}

#[test]
fn a_pause_after_speech_ends_the_utterance_with_its_preroll() {
    let mut vad = Vad::default();
    let mut audio = tone(0.001, 100.0, SECOND, SECOND);
    audio.extend(tone(0.2, 300.0, SECOND, SECOND));
    audio.extend(tone(0.001, 100.0, SECOND, SECOND * 2));
    let steps = steps(&mut vad, &audio);
    assert_eq!(steps.len(), 2);
    assert_eq!(steps[0], VadStep::Speaking);
    let VadStep::Ended(samples) = &steps[1] else {
        panic!("no utterance: {steps:?}");
    };
    // 300 ms before, the second of speech, and 300 ms after it.
    assert_eq!(samples.len(), (PREROLL_FRAMES + 50 + TAIL_FRAMES) * FRAME);
    assert!(rms(&samples[..PREROLL_FRAMES * FRAME]) < 0.01);
    assert!(!vad.speaking());
    assert!(vad.floor().is_some_and(|floor| floor < 0.01));
}

#[test]
fn a_shorter_pause_does_not_end_it() {
    let mut vad = Vad::default();
    let mut audio = tone(0.001, 100.0, SECOND, SECOND);
    audio.extend(tone(0.2, 300.0, SECOND, SECOND));
    audio.extend(tone(0.001, 100.0, SECOND, SECOND));
    audio.extend(tone(0.2, 300.0, SECOND, SECOND / 2));
    assert_eq!(steps(&mut vad, &audio), [VadStep::Speaking]);
    assert!(vad.speaking());
    let samples = vad.end_now().unwrap_or_default();
    assert!(samples.len() > SECOND * 2);
    assert_eq!(vad.end_now(), None);
}

#[test]
fn a_click_is_not_speech() {
    let mut vad = Vad::default();
    let mut audio = tone(0.001, 100.0, SECOND, SECOND);
    audio.extend(tone(0.5, 300.0, SECOND, SECOND / 10));
    audio.extend(tone(0.001, 100.0, SECOND, SECOND * 2));
    assert!(steps(&mut vad, &audio).is_empty());
    assert_eq!(vad.end_now(), None);
}

#[test]
fn sending_now_takes_even_a_short_word() {
    let mut vad = Vad::default();
    let mut audio = tone(0.001, 100.0, SECOND, SECOND);
    audio.extend(tone(0.2, 300.0, SECOND, SECOND / 10));
    assert!(steps(&mut vad, &audio).is_empty());
    assert!(vad.end_now().is_some_and(|samples| !samples.is_empty()));
}

#[test]
fn an_utterance_stops_at_two_minutes() {
    let mut vad = Vad::default();
    // Words of 400 ms with 200 ms between them, after a quiet second.
    let mut audio = tone(0.001, 100.0, SECOND, SECOND);
    for _ in 0..250 {
        audio.extend(tone(0.2, 300.0, SECOND, SECOND * 2 / 5));
        audio.extend(tone(0.001, 100.0, SECOND, SECOND / 5));
    }
    let steps = steps(&mut vad, &audio);
    assert_eq!(steps.first(), Some(&VadStep::Speaking));
    let Some(VadStep::Ended(samples)) = steps.get(1) else {
        panic!("no utterance: {}", steps.len());
    };
    assert!(samples.len() <= MAX_FRAMES * FRAME);
    assert!(samples.len() >= (MAX_FRAMES - 30) * FRAME);
}

#[test]
fn a_steady_hum_stops_counting_as_speech() {
    let mut vad = Vad::default();
    let mut audio = tone(0.001, 100.0, SECOND, SECOND);
    audio.extend(tone(0.02, 120.0, SECOND, SECOND * 30));
    let steps = steps(&mut vad, &audio);
    assert!(steps.len() <= 2, "{}", steps.len());
    assert!(matches!(steps.last(), None | Some(VadStep::Ended(_))));
}

#[test]
fn a_manual_take_records_until_it_is_finished() {
    let microphone = Fake {
        audio: speech_sound(),
        refuse: None,
        problem: Arc::default(),
    };
    let recorder = Recorder::start_with(&microphone, 0).unwrap();
    assert_eq!(recorder.level(), 0.5);
    assert_eq!(recorder.problem(), None);
    let audio = recorder.finish();
    assert!(audio.heard());
    assert!((audio.seconds() - 1.0).abs() < 1e-6);
    let wav = audio.to_wav();
    assert_eq!(wav.rate, 16_000);
    assert_eq!(wav.samples.len(), 16_000);
    assert_eq!(wav.to_bytes(), audio.wav());
    let refusing = Fake {
        audio: Audio::default(),
        refuse: Some("No microphone found".into()),
        problem: Arc::default(),
    };
    let error = Recorder::start_with(&refusing, 5).err().unwrap();
    assert_eq!(error.to_string(), "No microphone found");
}

/// Words of 300 ms with 100 ms between them, as speech has gaps.
fn words(count: usize) -> Vec<f32> {
    let mut audio = Vec::new();
    for _ in 0..count {
        audio.extend(tone(0.2, 300.0, SECOND, SECOND * 3 / 10));
        audio.extend(tone(0.001, 100.0, SECOND, SECOND / 10));
    }
    audio
}

#[test]
fn speech_under_way_when_listening_starts_is_heard() {
    let mut vad = Vad::default();
    // No quiet lead-in: the first frame is already speech.
    let mut audio = words(4);
    audio.extend(tone(0.001, 100.0, SECOND, SECOND * 2));
    let steps = steps(&mut vad, &audio);
    assert_eq!(steps.first(), Some(&VadStep::Speaking), "{steps:?}");
    let Some(VadStep::Ended(samples)) = steps.get(1) else {
        panic!("no utterance: {steps:?}");
    };
    // From the very start: the warm-up frames are heard once settled.
    assert!(samples.len() >= SECOND * 3 / 2, "{}", samples.len());
}

#[test]
fn a_steady_room_at_the_start_is_never_speech_and_speech_over_it_is() {
    for amplitude in [0.005, 0.02, 0.05, 0.1] {
        let mut vad = Vad::default();
        let room = tone(amplitude, 120.0, SECOND, SECOND * 3);
        assert!(steps(&mut vad, &room).is_empty(), "{amplitude}");
        assert_eq!(vad.end_now(), None);
        let mut audio = tone(amplitude * 10.0, 300.0, SECOND, SECOND);
        audio.extend(tone(amplitude, 120.0, SECOND, SECOND * 2));
        let steps = steps(&mut vad, &audio);
        assert_eq!(
            steps.first(),
            Some(&VadStep::Speaking),
            "{amplitude}: {steps:?}"
        );
        assert!(
            matches!(steps.get(1), Some(VadStep::Ended(_))),
            "{amplitude}"
        );
    }
}

#[test]
fn sending_now_during_the_warm_up_keeps_what_was_said() {
    let mut vad = Vad::default();
    let audio = words(1);
    assert!(steps(&mut vad, &audio[..FRAME * (WARMUP_FRAMES - 5)]).is_empty());
    assert!(vad.end_now().is_some_and(|samples| !samples.is_empty()));
}

#[test]
fn invalid_frame_lengths_do_not_advance_the_detector() {
    let mut detector = Vad::default();
    let quiet = vec![0.01; FRAME * (WARMUP_FRAMES - 1)];
    assert!(steps(&mut detector, &quiet).is_empty());
    for samples in [&quiet[..0], &quiet[..FRAME - 1], &quiet[..FRAME + 1]] {
        assert_eq!(detector.frame(samples, 0.0), None);
        assert_eq!(detector.floor(), None);
    }
    let frame = &quiet[..FRAME];
    assert_eq!(detector.frame(frame, rms(frame)), None);
    assert!(detector.floor().is_some_and(|floor| floor > 0.0));
}

#[test]
fn the_first_frames_are_replayed_once_after_half_a_second() {
    let mut detector = Vad::with_pause(12);
    let mut frames = vec![0.2; FRAME * 16];
    frames.resize(FRAME * 24, 0.0);
    assert!(steps(&mut detector, &frames).is_empty());
    assert_eq!(detector.floor(), None);
    assert_eq!(steps(&mut detector, &[0.0; FRAME]), [VadStep::Speaking]);
    frames.resize(FRAME * 28, 0.0);
    assert_eq!(steps(&mut detector, &[0.0; FRAME * 3]), [VadStep::Ended(
        frames
    )]);
    assert_eq!(detector.end_now(), None);
}

#[test]
#[ignore = "run optimized with --ignored --nocapture"]
fn measure_capture() {
    let input = tone(0.2, 440.0, 48_000, 960);
    let mut resampler = Resampler::new(48_000, CAPTURE_RATE).unwrap();
    let mut detector = Vad::default();
    let mut out = Vec::with_capacity(FRAME);
    let start = Instant::now();
    for _ in 0..10000 {
        out.clear();
        resampler.push(std::hint::black_box(&input), &mut out);
        for frame in out.as_chunks::<FRAME>().0 {
            std::hint::black_box(detector.frame(frame, rms(frame)));
        }
    }
    eprintln!("resample and detect: {:?}/20 ms", start.elapsed() / 10000);
}

#[test]
fn invalid_stream_rates_are_rejected_before_processing_samples() {
    for rate in [0, 7_999, 192_001, u32::MAX] {
        assert!(Resampler::new(rate, CAPTURE_RATE).is_err());
        assert!(Resampler::new(CAPTURE_RATE, rate).is_err());
    }
}

// keep-sorted start
mod address;
mod chunks;
mod discover;
mod http;
mod named;
mod stt;
mod text;
mod tts;
mod wav;
// keep-sorted end

/// The body of a request as text, for looking into a form or JSON.
pub(super) fn body(request: &crate::HttpRequest) -> String {
    String::from_utf8_lossy(&request.body).into_owned()
}

/// Half a second of a 440 Hz tone at 16 kHz, as a WAV file.
pub(super) fn tone() -> Vec<u8> {
    let samples: Vec<f32> = (0..8000)
        .map(|index| 0.5 * (std::f32::consts::TAU * 440.0 * index as f32 / 16_000.0).sin())
        .collect();
    crate::Wav::from_f32(16_000, &samples).to_bytes()
}

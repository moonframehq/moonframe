//! Sound as engines want it: 16 kHz mono 16-bit WAV, whatever rate the
//! microphone runs at.

/// The rate every speech engine takes.
pub(crate) use moonkit_voice::vad::RATE;
/// The loudest a take may peak at and still count as silence. A microphone
/// the system refused access to delivers exact zeros.
const SILENCE: f32 = 0.002;

/// What a take recorded: mono samples from -1 to 1.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Audio {
    pub samples: Vec<f32>,
    pub rate: u32,
}

impl Audio {
    /// How long it is.
    pub fn seconds(&self) -> f32 {
        if self.rate == 0 {
            return 0.0;
        }
        self.samples.len() as f32 / self.rate as f32
    }

    /// Whether anything but silence reached the microphone.
    pub fn heard(&self) -> bool {
        self.samples.iter().any(|sample| sample.abs() > SILENCE)
    }

    /// The take at [`RATE`] as a WAV file's bytes.
    pub fn wav(&self) -> Vec<u8> {
        self.to_wav().to_bytes()
    }

    /// The take at 16 kHz, as every engine and `cloud::transcribe` take it.
    pub fn to_wav(&self) -> moonframe_voice_core::Wav {
        moonframe_voice_core::Wav::from_f32(RATE, &resample(&self.samples, self.rate, RATE))
    }
}

/// Whole takes have a fixed output length and include the final interpolated
/// sample. The streaming converter needs the next block for that sample.
/// Average covered samples when downsampling to limit aliasing, and
/// interpolate between adjacent samples when upsampling.
pub(crate) fn resample(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || from == 0 || to == 0 || samples.is_empty() {
        return samples.to_vec();
    }
    let step = f64::from(from) / f64::from(to);
    let length = (samples.len() as f64 / step).floor() as usize;
    let last = samples.len() - 1;
    (0..length)
        .map(|index| {
            let start = index as f64 * step;
            if step > 1.0 {
                let first = (start as usize).min(last);
                let end = (((start + step) as usize).max(first + 1)).min(samples.len());
                let span = &samples[first..end];
                span.iter().sum::<f32>() / span.len() as f32
            } else {
                let first = (start as usize).min(last);
                let next = (first + 1).min(last);
                let part = (start - first as f64) as f32;
                samples[first] + (samples[next] - samples[first]) * part
            }
        })
        .collect()
}

/// How loud a block of samples is, from 0 to 1 along a decibel scale, for a
/// meter: speech sits in the middle instead of at the bottom.
pub(crate) fn level(samples: &[f32]) -> f32 {
    moonkit_voice::vad::loudness(moonkit_voice::vad::rms(samples))
}

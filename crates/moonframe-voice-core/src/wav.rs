//! 16-bit mono PCM, and the RIFF/WAVE file around it.

use crate::Error;

/// The size of the header [`Wav::to_bytes`] writes.
pub const HEADER: usize = 44;

/// 16-bit mono PCM audio at a rate.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wav {
    pub rate: u32,
    pub samples: Vec<i16>,
}

impl Wav {
    pub fn new(rate: u32, samples: Vec<i16>) -> Self {
        Self { rate, samples }
    }

    /// Samples from -1 to 1, clamped.
    pub fn from_f32(rate: u32, samples: &[f32]) -> Self {
        Self::new(
            rate,
            samples
                .iter()
                .map(|sample| (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16)
                .collect(),
        )
    }

    /// Little-endian samples, without a header.
    pub fn pcm(&self) -> Vec<u8> {
        self.samples
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect()
    }

    /// A RIFF/WAVE file: PCM, mono, 16 bits.
    pub fn to_bytes(&self) -> Vec<u8> {
        let pcm = self.pcm();
        let mut data = header_sized(self.rate, 1, u32::try_from(pcm.len()).unwrap_or(u32::MAX));
        data.reserve(pcm.len());
        data.extend_from_slice(&pcm);
        data
    }

    /// Reads a 16-bit mono PCM WAV file, skipping chunks other than `fmt `
    /// and `data`. A `data` size larger than the file (as a stream's header
    /// writes) reads to its end.
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
            return Err(Error::Wav("no RIFF/WAVE header"));
        }
        let mut at = 12;
        let mut rate = None;
        while at + 8 <= bytes.len() {
            let id = &bytes[at..at + 4];
            let size = u32_at(bytes, at + 4) as usize;
            let body = at + 8;
            if id == b"fmt " {
                if size < 16 || body + 16 > bytes.len() {
                    return Err(Error::Wav("short fmt chunk"));
                }
                let format = u16_at(bytes, body);
                let channels = u16_at(bytes, body + 2);
                let bits = u16_at(bytes, body + 14);
                if format != 1 || channels != 1 || bits != 16 {
                    return Err(Error::Wav("not 16-bit mono PCM"));
                }
                rate = Some(u32_at(bytes, body + 4));
            } else if id == b"data" {
                let rate = rate.ok_or(Error::Wav("data before fmt"))?;
                let end = body.saturating_add(size).min(bytes.len());
                let samples = bytes[body..end]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| i16::from_le_bytes(*pair))
                    .collect();
                return Ok(Self::new(rate, samples));
            }
            // Chunks are padded to an even size.
            at = body.saturating_add(size).saturating_add(size & 1);
        }
        Err(Error::Wav("no data chunk"))
    }

    /// This in pieces of at most `seconds`, each cut where it is quietest in
    /// its last third, so no word is halved.
    pub fn pieces(self, seconds: u32) -> Vec<Self> {
        let rate = self.rate.max(1) as usize;
        let most = rate * seconds.max(3) as usize;
        // A quiet moment, and how closely one is looked for.
        let (moment, step) = ((rate / 4).max(1), (rate / 20).max(1));
        let mut left = self.samples.as_slice();
        let mut pieces = Vec::new();
        while left.len() > most {
            // No last piece too short to hear anything in.
            let end = most.min(left.len() - rate);
            let loud = |at: &usize| -> u64 {
                let heard = left[*at..].iter().take(moment);
                heard.map(|sample| u64::from(sample.unsigned_abs())).sum()
            };
            let quiet = (most * 2 / 3..end - moment).step_by(step).min_by_key(loud);
            let (piece, rest) = left.split_at(quiet.map_or(end, |at| at + moment / 2));
            pieces.push(Self::new(self.rate, piece.to_vec()));
            left = rest;
        }
        pieces.push(Self::new(self.rate, left.to_vec()));
        pieces
    }

    pub fn seconds(&self) -> f64 {
        self.samples.len() as f64 / f64::from(self.rate.max(1))
    }

    /// Whether it holds anything above silence. A microphone the system
    /// refused delivers exact zeros.
    pub fn has_audio(&self) -> bool {
        self.samples.iter().any(|sample| sample.unsigned_abs() > 32)
    }
}

/// The 44-byte header of 16-bit PCM at `rate` with `channels`, sized for a
/// stream: its lengths are as large as they go, for audio still arriving.
pub fn header(rate: u32, channels: u16) -> Vec<u8> {
    header_sized(rate, channels, u32::MAX - 36)
}

fn header_sized(rate: u32, channels: u16, data: u32) -> Vec<u8> {
    let frame = channels.saturating_mul(2);
    let mut out = Vec::with_capacity(HEADER);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&data.saturating_add(36).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&rate.saturating_mul(u32::from(frame)).to_le_bytes());
    out.extend_from_slice(&frame.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    out
}

/// Whether `bytes` start as a WAV file does.
pub fn is_wav(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WAVE"
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

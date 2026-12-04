//! Lossless RIFF/WAVE encoding and decoding for 16-bit PCM, 24-bit PCM and
//! 32-bit IEEE float audio (mono or stereo).

/// Sample bit depth used when saving a WAV file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BitDepth {
    Pcm16,
    #[default]
    Pcm24,
    Float32,
}

impl BitDepth {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pcm16 => "16-bit",
            Self::Pcm24 => "24-bit",
            Self::Float32 => "32-bit float",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "16" | "16-bit" | "pcm16" => Some(Self::Pcm16),
            "24" | "24-bit" | "pcm24" => Some(Self::Pcm24),
            "32" | "32-bit" | "32-bit float" | "float32" | "f32" => Some(Self::Float32),
            _ => None,
        }
    }

    fn format_tag(self) -> u16 {
        match self {
            Self::Pcm16 | Self::Pcm24 => FORMAT_PCM,
            Self::Float32 => FORMAT_IEEE_FLOAT,
        }
    }

    fn bits_per_sample(self) -> u16 {
        match self {
            Self::Pcm16 => 16,
            Self::Pcm24 => 24,
            Self::Float32 => 32,
        }
    }

    fn bytes_per_sample(self) -> usize {
        usize::from(self.bits_per_sample() / 8)
    }
}

const FORMAT_PCM: u16 = 1;
const FORMAT_IEEE_FLOAT: u16 = 3;
const FORMAT_EXTENSIBLE: u16 = 0xFFFE;

/// Decoded WAV content in planar float32 channels (`-1.0..=1.0`).
#[derive(Clone, Debug, PartialEq)]
pub struct DecodedWav {
    pub channels: Vec<Vec<f32>>,
    pub sample_rate: u32,
    pub depth: BitDepth,
}

/// Encodes planar `channels` (1 or 2) at `sample_rate` into RIFF/WAVE bytes.
pub fn encode(channels: &[Vec<f32>], sample_rate: u32, depth: BitDepth) -> Result<Vec<u8>, String> {
    if channels.is_empty() || channels.len() > 2 {
        return Err("WAV export supports 1 or 2 channels".into());
    }
    if sample_rate == 0 {
        return Err("Sample rate must be non-zero".into());
    }
    let frames = channels[0].len();
    if channels.iter().any(|channel| channel.len() != frames) {
        return Err("Audio channels have mismatched lengths".into());
    }
    let channel_count = u16::try_from(channels.len()).map_err(|_| "Too many channels")?;
    let bps = depth.bytes_per_sample();
    let block_align = u16::try_from(channels.len() * bps).map_err(|_| "Invalid frame size")?;
    let byte_rate = sample_rate
        .checked_mul(u32::from(block_align))
        .ok_or("Audio byte rate overflow")?;
    let data_bytes = frames
        .checked_mul(usize::from(block_align))
        .and_then(|bytes| u32::try_from(bytes).ok())
        .ok_or("Recording exceeds the 4 GB WAV limit")?;
    // RIFF chunks must end on an even byte boundary; the pad byte is counted
    // in `riff_size` but never in the `data` chunk's own length field.
    let pad = u32::from(!data_bytes.is_multiple_of(2));
    let riff_size = 36u32
        .checked_add(data_bytes)
        .and_then(|size| size.checked_add(pad))
        .ok_or("Recording exceeds the 4 GB WAV limit")?;

    let mut out = Vec::with_capacity(44 + data_bytes as usize + pad as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&depth.format_tag().to_le_bytes());
    out.extend_from_slice(&channel_count.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&depth.bits_per_sample().to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());

    match depth {
        BitDepth::Pcm16 => {
            const SCALE_I16: f64 = 32_768.0;
            const MIN_I16: f64 = -32_768.0;
            const MAX_I16: f64 = 32_767.0;
            for frame in 0..frames {
                for channel in channels {
                    let sample = f64::from(channel[frame].clamp(-1.0, 1.0));
                    let quantized = (sample * SCALE_I16).round().clamp(MIN_I16, MAX_I16) as i16;
                    out.extend_from_slice(&quantized.to_le_bytes());
                }
            }
        },
        BitDepth::Pcm24 => {
            const SCALE_I24: f64 = 8_388_608.0;
            const MIN_I24: f64 = -8_388_608.0;
            const MAX_I24: f64 = 8_388_607.0;
            for frame in 0..frames {
                for channel in channels {
                    let sample = f64::from(channel[frame].clamp(-1.0, 1.0));
                    let quantized = (sample * SCALE_I24).round().clamp(MIN_I24, MAX_I24) as i32;
                    let bytes = quantized.to_le_bytes();
                    out.extend_from_slice(&bytes[..3]);
                }
            }
        },
        BitDepth::Float32 => {
            for frame in 0..frames {
                for channel in channels {
                    let sample = channel[frame];
                    let finite = if sample.is_finite() {
                        sample
                    } else {
                        0.0
                    };
                    out.extend_from_slice(&finite.to_le_bytes());
                }
            }
        },
    }
    if pad == 1 {
        out.push(0);
    }
    Ok(out)
}

/// Decodes RIFF/WAVE bytes into planar `f32` channels.
pub fn decode(bytes: &[u8]) -> Result<DecodedWav, String> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("Not a WAV file (missing RIFF/WAVE header)".into());
    }

    let mut format: Option<(u16, u16, u32, u16)> = None;
    let mut data: Option<&[u8]> = None;
    let mut offset = 12usize;

    while offset + 8 <= bytes.len() {
        let id = &bytes[offset..offset + 4];
        let size = u32::from_le_bytes([
            bytes[offset + 4],
            bytes[offset + 5],
            bytes[offset + 6],
            bytes[offset + 7],
        ]) as usize;
        offset += 8;
        let end = offset.saturating_add(size).min(bytes.len());
        let chunk = &bytes[offset..end];

        match id {
            b"fmt " => {
                if chunk.len() < 16 {
                    return Err("WAV fmt chunk is too short".into());
                }
                let mut tag = read_u16(chunk, 0);
                let channels = read_u16(chunk, 2);
                let sample_rate = read_u32(chunk, 4);
                let bits = read_u16(chunk, 14);
                if tag == FORMAT_EXTENSIBLE && chunk.len() >= 40 {
                    tag = read_u16(chunk, 24);
                }
                format = Some((tag, channels, sample_rate, bits));
            },
            b"data" => {
                data = Some(chunk);
            },
            _ => {},
        }

        // RIFF chunks are padded to an even byte boundary.
        offset = offset.saturating_add(size);
        if !size.is_multiple_of(2) {
            offset = offset.saturating_add(1);
        }
    }

    let (tag, channel_count, sample_rate, bits) = format.ok_or("WAV file has no fmt chunk")?;
    let payload = data.ok_or("WAV file has no data chunk")?;
    if channel_count == 0 || channel_count > 2 {
        return Err(format!(
            "Unsupported WAV channel count: {channel_count} (expected mono or stereo)"
        ));
    }
    if sample_rate == 0 {
        return Err("WAV file has a zero sample rate".into());
    }

    let channels_usize = usize::from(channel_count);
    let (depth, bytes_per_sample) = match (tag, bits) {
        (FORMAT_PCM, 16) => (BitDepth::Pcm16, 2usize),
        (FORMAT_PCM, 24) => (BitDepth::Pcm24, 3usize),
        (FORMAT_PCM, 32) => (BitDepth::Float32, 4usize),
        (FORMAT_IEEE_FLOAT, 32) => (BitDepth::Float32, 4usize),
        _ => {
            return Err(format!(
                "Unsupported WAV format (tag {tag}, {bits}-bit); expected 16/24-bit PCM or 32-bit float"
            ));
        },
    };

    let frame_bytes = channels_usize * bytes_per_sample;
    let frames = payload.len() / frame_bytes;
    if frames.saturating_mul(channels_usize) > crate::buffer::MAX_BUFFER_SAMPLES {
        return Err("WAV file exceeds maximum supported length".into());
    }
    let mut channels = vec![Vec::with_capacity(frames); channels_usize];

    for frame in 0..frames {
        let base = frame * frame_bytes;
        for (ch_idx, channel) in channels.iter_mut().enumerate() {
            let at = base + ch_idx * bytes_per_sample;
            let sample = match (tag, bits) {
                (FORMAT_PCM, 16) => {
                    let raw = i16::from_le_bytes([payload[at], payload[at + 1]]);
                    f32::from(raw) / 32_768.0
                },
                (FORMAT_PCM, 24) => {
                    let sign = if payload[at + 2] & 0x80 != 0 {
                        0xFF
                    } else {
                        0x00
                    };
                    let raw =
                        i32::from_le_bytes([payload[at], payload[at + 1], payload[at + 2], sign]);
                    (f64::from(raw) / 8_388_608.0) as f32
                },
                (FORMAT_PCM, 32) => {
                    let raw = i32::from_le_bytes([
                        payload[at],
                        payload[at + 1],
                        payload[at + 2],
                        payload[at + 3],
                    ]);
                    (f64::from(raw) / 2_147_483_648.0) as f32
                },
                (FORMAT_IEEE_FLOAT, 32) => {
                    let raw = f32::from_le_bytes([
                        payload[at],
                        payload[at + 1],
                        payload[at + 2],
                        payload[at + 3],
                    ]);
                    if raw.is_finite() {
                        raw
                    } else {
                        0.0
                    }
                },
                _ => 0.0,
            };
            channel.push(sample);
        }
    }

    Ok(DecodedWav {
        channels,
        sample_rate,
        depth,
    })
}

fn read_u16(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn read_u32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

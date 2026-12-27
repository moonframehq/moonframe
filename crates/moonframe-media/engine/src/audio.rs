//! A file's sound, by time: decoded, resampled to the rate and channels it
//! is mixed at (interleaved `f32`), and handed out a stretch at a time.
//! Reading on from where the last stretch ended is cheap; anywhere else
//! seeks, then drops what comes before the time asked.

use {
    crate::video::origin,
    ffmpeg_next::{
        self as ffmpeg, ChannelLayout,
        format::{Sample, sample},
        media::Type,
        software::resampling,
        util::frame::Audio as Frame,
    },
    std::collections::VecDeque,
};

/// Within this many frames of where reading stands, a stretch carries on
/// from it (what rounding to whole frames leaves); anywhere else seeks.
const CONTINUOUS: f64 = 1.5;
/// How far a frame's timestamp may stray from where the last one ended
/// (encoders and resampling round) before it is a gap or an overlap.
const DRIFT: f64 = 0.004;
/// The longest silence a gap in a file's timestamps is taken to mean: past
/// that the timestamps are broken (or made to exhaust memory), and the
/// sound carries on after this much.
const LONGEST_GAP: f64 = 60.;
/// Frames of room past what a resampled frame should make, and a quarter
/// of each flush's room: more than its filter holds back.
const SLACK: usize = 256;
/// The most seconds of sound one decoded frame may make: past it, the rest
/// waits in the resampler for the next.
const MOST_SECONDS: u64 = 4;
/// The most flushes at a file's end: what is left goes in one or two.
const FLUSHES: usize = 8;

pub struct AudioSource {
    input: ffmpeg::format::context::Input,
    stream: usize,
    base: f64,
    origin: f64,
    decoder: ffmpeg::decoder::Audio,
    resampler: Option<resampling::Context>,
    rate: u32,
    channels: u16,
    /// Frames of silence to hand out before `buffer`: a gap the file's
    /// timestamps leave after a seek, counted rather than stored.
    silence: usize,
    /// Samples decoded and not handed out yet; the first plays at `at`
    /// (after `silence`).
    buffer: VecDeque<f32>,
    at: Option<f64>,
    /// After a seek: the next decoded frame is lined up with `at`.
    aligning: bool,
    /// The file time the next decoded sample should have, to keep a gap or
    /// an overlap in the middle of the file in its place.
    expected: Option<f64>,
    /// The file's end was read: the decoder has all it will get.
    fed: bool,
    /// The decoder gave its last frame and the resampler its last sound.
    drained: bool,
}

impl AudioSource {
    /// `path`'s sound, to be read at `rate` with `channels`.
    pub fn open(path: &str, rate: u32, channels: u16) -> Result<Self, String> {
        let input = crate::input::open(path)?;
        let stream = input
            .streams()
            .best(Type::Audio)
            .ok_or_else(|| format!("{}: no sound", crate::input::path(path)))?;
        let (index, base) = (stream.index(), f64::from(stream.time_base()));
        let decoder = ffmpeg::codec::context::Context::from_parameters(stream.parameters())
            .and_then(|context| context.decoder().audio())
            .map_err(|error| format!("audio decoder: {error}"))?;
        let origin = origin(&input);
        Ok(Self {
            input,
            stream: index,
            base,
            origin,
            decoder,
            resampler: None,
            rate,
            channels,
            silence: 0,
            buffer: VecDeque::new(),
            at: None,
            aligning: false,
            expected: None,
            fed: false,
            drained: false,
        })
    }

    /// `frames` frames of sound from `at` seconds into the file, appended
    /// to `out`; silence past its end.
    pub fn read(&mut self, at: f64, frames: usize, out: &mut Vec<f32>) -> Result<(), String> {
        let tolerance = CONTINUOUS / f64::from(self.rate);
        if self.at.is_none_or(|stands| (at - stands).abs() > tolerance) {
            self.seek(at);
        }
        // After a seek, the first frame decoded says whether the sound
        // starts later: that gap is heard before anything in the buffer.
        while self.aligning && !self.drained {
            self.decode()?;
        }
        let channels = usize::from(self.channels);
        let quiet = self.silence.min(frames);
        self.silence -= quiet;
        out.resize(out.len() + quiet * channels, 0.);
        let wanted = (frames - quiet) * channels;
        while self.buffer.len() < wanted && !self.drained {
            self.decode()?;
        }
        let take = wanted.min(self.buffer.len());
        out.extend(self.buffer.drain(..take));
        out.resize(out.len() + wanted - take, 0.);
        self.at = Some(at + frames as f64 / f64::from(self.rate));
        Ok(())
    }

    /// Whether everything in the file was handed out.
    pub fn ended(&self) -> bool {
        self.drained && self.buffer.is_empty() && self.silence == 0
    }

    fn seek(&mut self, at: f64) {
        crate::video::seek(&mut self.input, self.stream, self.base, at + self.origin);
        self.decoder.flush();
        self.resampler = None;
        self.buffer.clear();
        self.silence = 0;
        self.at = Some(at);
        self.aligning = true;
        self.expected = None;
        self.fed = false;
        self.drained = false;
    }

    /// Decodes one more frame into the buffer.
    fn decode(&mut self) -> Result<(), String> {
        let mut frame = Frame::empty();
        while self.decoder.receive_frame(&mut frame).is_err() {
            if self.drained {
                return Ok(());
            }
            if self.fed {
                // The decoder gave all it held past the file's end: what
                // the resampler still holds is the last of the sound.
                self.drained = true;
                return self.flush();
            }
            self.feed()?;
        }
        if frame.channel_layout().is_empty() {
            frame.set_channel_layout(ChannelLayout::default(i32::from(frame.channels())));
        }
        let time = frame
            .timestamp()
            .or(frame.pts())
            .map(|stamp| stamp as f64 * self.base - self.origin);
        let samples = self.resample(&frame)?;
        let channels = usize::from(self.channels);
        let rate = f64::from(self.rate);
        let length = (samples.len() / channels.max(1)) as f64 / rate;
        let longest = (LONGEST_GAP * rate) as i64;
        // Where the sound after this frame should start, in the file.
        let after = time
            .map(|t| t + length)
            .or(self.expected.map(|e| e + length));
        if self.aligning {
            self.aligning = false;
            if let (Some(time), Some(want)) = (time, self.at) {
                // Frames to drop (decoded from before the time asked) or
                // silence to add (the sound starts after it).
                let off = ((want - time) * rate).round() as i64;
                if off > 0 {
                    let skip = (off as usize * channels).min(samples.len());
                    self.buffer.extend(&samples[skip..]);
                    // Still before it: line up the next frame too.
                    self.aligning = skip == samples.len();
                    self.expected = after;
                    return Ok(());
                }
                self.silence = (-off).min(longest) as usize;
            }
        } else if let (Some(time), Some(expected)) = (time, self.expected) {
            // In the middle of the file: a gap in its timestamps is heard
            // as silence, an overlap is not played twice.
            let off = ((time - expected) * rate).round() as i64;
            let tolerance = (DRIFT * rate).round() as i64;
            if off > tolerance {
                let gap = off.min(longest) as usize * channels;
                self.buffer.extend(std::iter::repeat_n(0., gap));
            } else if off < -tolerance {
                let skip = ((-off) as usize * channels).min(samples.len());
                self.buffer.extend(&samples[skip..]);
                self.expected = after;
                return Ok(());
            }
        }
        self.expected = after;
        self.buffer.extend(samples);
        Ok(())
    }

    fn resample(&mut self, frame: &Frame) -> Result<Vec<f32>, String> {
        let resampler = match &mut self.resampler {
            Some(resampler) => resampler,
            None => self.resampler.insert(
                resampling::Context::get(
                    frame.format(),
                    frame.channel_layout(),
                    frame.rate(),
                    Sample::F32(sample::Type::Packed),
                    ChannelLayout::default(i32::from(self.channels)),
                    self.rate,
                )
                .map_err(|error| format!("resampler: {error}"))?,
            ),
        };
        // Room for all the frame makes at the new rate, and some over: a
        // frame sized for the input alone (as `run` makes one) would leave
        // the rest of each frame in the resampler, later and later. At the
        // rate the resampler was made for, not the frame's own, and never
        // more than a few seconds, whatever a file claims.
        let from = u64::from(resampler.input().rate.max(1));
        let most = u64::from(self.rate) * MOST_SECONDS;
        let room = (frame.samples() as u64)
            .saturating_mul(u64::from(self.rate))
            .div_ceil(from)
            .min(most) as usize
            + SLACK;
        let mut out = Frame::new(
            Sample::F32(sample::Type::Packed),
            room,
            ChannelLayout::default(i32::from(self.channels)),
        );
        resampler
            .run(frame, &mut out)
            .map_err(|error| format!("resampler: {error}"))?;
        Ok(self.samples(&out))
    }

    /// What the resampler still holds at the file's end, into the buffer:
    /// its filter's few samples, taken until it gives no more.
    fn flush(&mut self) -> Result<(), String> {
        for _ in 0..FLUSHES {
            let Some(resampler) = &mut self.resampler else {
                return Ok(());
            };
            let mut out = Frame::new(
                Sample::F32(sample::Type::Packed),
                SLACK * 4,
                ChannelLayout::default(i32::from(self.channels)),
            );
            resampler
                .flush(&mut out)
                .map_err(|error| format!("resampler: {error}"))?;
            if out.samples() == 0 {
                break;
            }
            let samples = self.samples(&out);
            self.buffer.extend(samples);
        }
        Ok(())
    }

    /// The packed samples of a resampled frame.
    fn samples(&self, out: &Frame) -> Vec<f32> {
        let count = out.samples() * usize::from(self.channels);
        // No more than the frame holds, should a buffer have come up short.
        let data = out.data(0);
        data[..(count * 4).min(data.len())]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|word| f32::from_le_bytes(*word))
            .collect()
    }

    fn feed(&mut self) -> Result<(), String> {
        let mut packet = ffmpeg::Packet::empty();
        loop {
            match packet.read(&mut self.input) {
                Ok(()) if packet.stream() == self.stream => {
                    if let Err(error) = self.decoder.send_packet(&packet) {
                        eprintln!("audio decode: {error}");
                    }
                    return Ok(());
                },
                Ok(()) => {},
                Err(ffmpeg::Error::Eof) => {
                    let _ = self.decoder.send_eof();
                    self.fed = true;
                    return Ok(());
                },
                Err(error) => return Err(format!("reading: {error}")),
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::AudioSource;

    /// A second of tone at 44.1 kHz in AAC, which the decoder and the
    /// resampler (to 48 kHz) each hold some of back; `None` without the
    /// `ffmpeg` command.
    fn tone(dir: &std::path::Path) -> Option<String> {
        let path = dir.join("tone.m4a");
        let made = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
            ])
            .arg("sine=frequency=440:duration=1:sample_rate=44100")
            .args(["-c:a", "aac"])
            .arg(&path)
            .status()
            .ok()?;
        made.success().then(|| path.to_string_lossy().into_owned())
    }

    #[test]
    fn the_last_of_the_sound_is_heard() {
        ffmpeg_next::init().unwrap();
        let dir = std::env::temp_dir().join(format!("moonframe-audio-tail-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let Some(path) = tone(&dir) else {
            eprintln!("no ffmpeg command: skipped");
            return;
        };
        let mut source = AudioSource::open(&path, 48_000, 1).unwrap();
        let mut out = Vec::new();
        let mut at = 0.0;
        while !source.ended() && out.len() < 96_000 {
            source.read(at, 1024, &mut out).unwrap();
            at += 1024.0 / 48_000.0;
        }
        let last = out.iter().rposition(|s| s.abs() > 1e-3).unwrap();
        // Heard to within a millisecond of its end.
        let _ = std::fs::remove_dir_all(&dir);
        assert!(last + 48 >= 48_000, "the sound stops at sample {last}");
    }
}

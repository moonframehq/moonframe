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
    drained: bool,
}

impl AudioSource {
    /// `path`'s sound, to be read at `rate` with `channels`.
    pub fn open(path: &str, rate: u32, channels: u16) -> Result<Self, String> {
        let input = crate::input::open(path)?;
        let stream = input
            .streams()
            .best(Type::Audio)
            .ok_or_else(|| format!("{path}: no sound"))?;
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
        self.drained = false;
    }

    /// Decodes one more frame into the buffer.
    fn decode(&mut self) -> Result<(), String> {
        let mut frame = Frame::empty();
        while self.decoder.receive_frame(&mut frame).is_err() {
            if self.drained {
                return Ok(());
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
        let mut out = Frame::empty();
        resampler
            .run(frame, &mut out)
            .map_err(|error| format!("resampler: {error}"))?;
        let count = out.samples() * usize::from(self.channels);
        Ok(out.data(0)[..count * 4]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|word| f32::from_le_bytes(*word))
            .collect())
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
                    self.drained = true;
                    return Ok(());
                },
                Err(error) => return Err(format!("reading: {error}")),
            }
        }
    }
}

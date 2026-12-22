//! Playback of a single authorized snapshot. Run on an audio worker.
//! This type accepts no path, exposes no recorder and owns only its stream.
use crate::{AudioBackend, PlaybackStream, decode_wav, files::MAX_WAV_OPEN_BYTES};

#[cfg(test)]
mod tests;

/// Safe to map to public failure codes without disclosing device details.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewError {
    Invalid,
    TooLarge,
    Device,
}

/// An isolated, non-looping preview. Drop to cancel, including on disconnect.
pub struct PreviewPlayer {
    stream: Option<Box<dyn PlaybackStream>>,
    source: Vec<u8>,
    position: usize,
    frames: usize,
    sample_rate: u32,
}

impl PreviewPlayer {
    pub fn start(backend: &dyn AudioBackend, bytes: &[u8]) -> Result<Self, PreviewError> {
        if bytes.len() as u64 > MAX_WAV_OPEN_BYTES {
            return Err(PreviewError::TooLarge);
        }
        Self::start_owned(backend, bytes.to_vec())
    }

    /// Retain only the encoded source for later seeks. The backend owns the PCM.
    pub fn start_owned(backend: &dyn AudioBackend, source: Vec<u8>) -> Result<Self, PreviewError> {
        if source.len() as u64 > MAX_WAV_OPEN_BYTES {
            return Err(PreviewError::TooLarge);
        }
        let wav = decode_wav(&source).map_err(|_| PreviewError::Invalid)?;
        let frames = wav.channels.first().map_or(0, Vec::len);
        let sample_rate = wav.sample_rate;
        if frames == 0 || sample_rate == 0 {
            return Err(PreviewError::Invalid);
        }
        let stream = backend
            .start_play(wav.channels, sample_rate, 0, frames, false)
            .map_err(|_| PreviewError::Device)?;
        Ok(Self {
            stream: Some(stream),
            source,
            frames,
            sample_rate,
            position: 0,
        })
    }

    pub fn finished(&self) -> Result<bool, PreviewError> {
        let Some(stream) = &self.stream else {
            return Ok(self.position == self.frames);
        };
        if stream.problem().is_some() {
            return Err(PreviewError::Device);
        }
        Ok(stream.finished())
    }

    pub fn playhead_frame(&self) -> usize {
        self.stream.as_ref().map_or(self.position, |stream| {
            stream.playhead_frame().min(self.frames)
        })
    }

    pub fn total_frames(&self) -> usize {
        self.frames
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn is_playing(&self) -> bool {
        self.stream.is_some()
    }

    pub fn pause(&mut self) {
        self.position = self.playhead_frame().min(self.frames);
        if let Some(stream) = self.stream.take() {
            stream.stop();
        }
    }

    pub fn resume(&mut self, backend: &dyn AudioBackend) -> Result<(), PreviewError> {
        if self.stream.is_none() && self.position < self.frames {
            let wav = decode_wav(&self.source).map_err(|_| PreviewError::Invalid)?;
            self.stream = Some(
                backend
                    .start_play(
                        wav.channels,
                        wav.sample_rate,
                        self.position,
                        self.frames,
                        false,
                    )
                    .map_err(|_| PreviewError::Device)?,
            );
        }
        Ok(())
    }

    pub fn seek(&mut self, backend: &dyn AudioBackend, frame: usize) -> Result<(), PreviewError> {
        let playing = self.stream.is_some();
        self.pause();
        self.position = frame.min(self.frames);
        if playing {
            self.resume(backend)?;
        }
        Ok(())
    }

    pub fn stop(self) {}
}

impl Drop for PreviewPlayer {
    fn drop(&mut self) {
        if let Some(stream) = self.stream.take() {
            stream.stop();
        }
    }
}

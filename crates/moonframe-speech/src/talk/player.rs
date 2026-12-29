//! The speaker: one output stream fed with samples as they are made. A cpal
//! stream can't leave the thread that built it, so that thread keeps it
//! until the player is dropped.

use {
    crate::{
        Shared, audio,
        capture::{Resampler, passing},
    },
    cpal::{
        FromSample, SampleFormat, SizedSample, StreamConfig,
        traits::{DeviceTrait, HostTrait, StreamTrait},
    },
    std::{
        collections::VecDeque,
        sync::{Arc, mpsc},
        thread,
        time::Duration,
    },
};

/// How long the system may take to open the speaker.
const OPENING: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Queue {
    samples: VecDeque<f32>,
    level: f32,
    problem: Option<String>,
}

/// Where a voice is heard: the speaker, or a test's.
pub(super) trait Output: Send {
    /// Queues mono samples at `rate`.
    fn push(&mut self, samples: &[f32], rate: u32) -> Result<(), String>;
    /// Seconds still to play.
    fn left(&self) -> f32;
    /// How loud it is now, from 0 to 1.
    fn level(&self) -> f32;
    /// Why it stopped, once the device failed.
    fn problem(&self) -> Option<String>;
    /// Drops what is still to play.
    fn clear(&mut self);
}

pub(super) struct Player {
    queue: Shared<Queue>,
    rate: u32,
    resampler: Option<(u32, Resampler)>,
    /// Dropped to end the thread holding the stream.
    _stop: mpsc::Sender<()>,
}

impl Player {
    #[cfg(test)]
    pub(super) fn without_device(rate: u32) -> Self {
        let (stop, _) = mpsc::channel();
        Self {
            queue: Shared::default(),
            rate,
            resampler: None,
            _stop: stop,
        }
    }

    pub(super) fn open() -> Result<Box<dyn Output>, String> {
        let queue = Shared::<Queue>::default();
        let held = Arc::clone(&queue);
        let (opened, opening) = mpsc::channel();
        let (stop, stopped) = mpsc::channel::<()>();
        thread::Builder::new()
            .name("voice-speaker".into())
            .spawn(move || match stream(&held) {
                Ok((stream, rate)) => {
                    let _ = opened.send(Ok(rate));
                    // Ends when the player drops its sender.
                    let _ = stopped.recv();
                    drop(stream);
                },
                Err(problem) => {
                    let _ = opened.send(Err(problem));
                },
            })
            .map_err(|error| format!("Could not start the speaker: {error}"))?;
        let rate = opening
            .recv_timeout(OPENING)
            .map_err(|_| "The speaker did not open in time".to_owned())??;
        Ok(Box::new(Self {
            queue,
            rate,
            resampler: None,
            _stop: stop,
        }))
    }
}

impl Output for Player {
    fn push(&mut self, samples: &[f32], rate: u32) -> Result<(), String> {
        if self
            .resampler
            .as_ref()
            .is_none_or(|(from, _)| *from != rate)
        {
            let resampler = Resampler::new(rate, self.rate).map_err(|error| error.to_string())?;
            self.resampler = Some((rate, resampler));
        }
        let mut out = Vec::with_capacity(samples.len());
        if let Some((_, resampler)) = &mut self.resampler {
            resampler.push(samples, &mut out);
        }
        crate::lock(&self.queue).samples.extend(out);
        Ok(())
    }

    fn left(&self) -> f32 {
        crate::lock(&self.queue).samples.len() as f32 / self.rate as f32
    }

    fn level(&self) -> f32 {
        crate::lock(&self.queue).level
    }

    fn problem(&self) -> Option<String> {
        crate::lock(&self.queue).problem.clone()
    }

    fn clear(&mut self) {
        crate::lock(&self.queue).samples.clear();
    }
}

fn stream(queue: &Shared<Queue>) -> Result<(cpal::Stream, u32), String> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("No speaker found")?;
    let supported = device
        .default_output_config()
        .map_err(|error| format!("Could not read the speaker's format: {error}"))?;
    let config = supported.config();
    let stream = match supported.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, &config, queue),
        SampleFormat::F64 => build::<f64>(&device, &config, queue),
        SampleFormat::I8 => build::<i8>(&device, &config, queue),
        SampleFormat::I16 => build::<i16>(&device, &config, queue),
        SampleFormat::I32 => build::<i32>(&device, &config, queue),
        SampleFormat::U8 => build::<u8>(&device, &config, queue),
        SampleFormat::U16 => build::<u16>(&device, &config, queue),
        SampleFormat::U32 => build::<u32>(&device, &config, queue),
        other => return Err(format!("The speaker's format {other} isn't supported")),
    }?;
    stream
        .play()
        .map_err(|error| format!("Could not start the speaker: {error}"))?;
    Ok((stream, config.sample_rate))
}

fn build<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    queue: &Shared<Queue>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(config.channels).max(1);
    let (playing, failing) = (Arc::clone(queue), Arc::clone(queue));
    device
        .build_output_stream::<T, _, _>(
            *config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                // Never wait on the audio thread: a queue being filled right
                // now plays from the next block on.
                let mut block = Vec::new();
                if let Ok(mut queue) = playing.try_lock() {
                    let ready = (data.len() / channels).min(queue.samples.len());
                    block.extend(queue.samples.drain(..ready));
                    queue.level = audio::level(&block);
                }
                let mut samples = block.into_iter();
                for frame in data.chunks_mut(channels) {
                    let sample = samples.next().unwrap_or(0.0).clamp(-1.0, 1.0);
                    frame.fill(T::from_sample(sample));
                }
            },
            move |error: cpal::Error| {
                // Its end drops what is still to play, so only for a real one.
                if passing(error.kind()) {
                    return;
                }
                crate::lock(&failing).problem = Some(format!("The speaker stopped: {error}"));
            },
            None,
        )
        .map_err(|error| format!("Could not open the speaker: {error}"))
}

#[cfg(test)]
mod tests {
    use crate::talk::player::{Output, Player};

    #[test]
    fn unsupported_playback_rates_leave_the_queue_and_device_intact() {
        let mut player = Player::without_device(48_000);
        assert_eq!(player.push(&[0.5; 160], 16_000), Ok(()));
        let before = player.left();
        assert!(before > 0.0);
        assert_eq!(
            player.push(&[0.5; 160], 0),
            Err("unsupported sample rate 0 Hz".into())
        );
        assert_eq!(player.left(), before);
        assert!(player.problem().is_none());
        assert_eq!(player.push(&[0.5; 160], 16_000), Ok(()));
        assert!(player.left() > before);

        let mut player = Player::without_device(384_000);
        assert_eq!(
            player.push(&[0.5; 160], 16_000),
            Err("unsupported sample rate 384000 Hz".into())
        );
        assert_eq!(player.left(), 0.0);
    }
}

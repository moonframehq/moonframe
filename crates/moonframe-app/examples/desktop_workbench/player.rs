//! The child only receives the admitted WAV snapshot and transport commands.
use {
    super::controls::Controls,
    moonframe_audio::{
        AudioBackend, CaptureStream, DeviceInfo, PlaybackStream, PreviewError, PreviewPlayer,
        SystemBackend,
    },
    moonframe_core::{Data, SHELL},
    moonframe_desktop::{
        AdmittedInput, CommandHandler, Error, Reporter,
        transport::{
            self, ControlledPlayback, Outcome, Peer, PeerControl, Playback, TransportStatus,
        },
    },
    moonframe_providers::Handle,
    std::{
        env,
        io::Read,
        process::{Command, ExitCode},
        sync::{Arc, Mutex, PoisonError},
        thread,
        time::Instant,
    },
};

fn preview_error(e: PreviewError) -> String {
    match e {
        PreviewError::Invalid => "invalid",
        PreviewError::TooLarge => "too_large",
        PreviewError::Device => "device_failed",
    }
    .into()
}

struct Output<B>(PreviewPlayer, B);
impl<B: AudioBackend> Playback for Output<B> {
    fn finished(&mut self) -> Result<bool, String> {
        self.0.finished().map_err(preview_error)
    }
}
impl<B: AudioBackend> ControlledPlayback for Output<B> {
    fn status(&self) -> TransportStatus {
        TransportStatus {
            playing: self.0.is_playing(),
            position: self.0.playhead_frame() as u64,
            total: self.0.total_frames() as u64,
            sample_rate: self.0.sample_rate(),
        }
    }

    fn pause(&mut self) -> Result<TransportStatus, String> {
        self.0.pause();
        Ok(self.status())
    }

    fn resume(&mut self) -> Result<TransportStatus, String> {
        self.0.resume(&self.1).map_err(preview_error)?;
        Ok(self.status())
    }

    fn seek(&mut self, frame: u64) -> Result<TransportStatus, String> {
        self.0
            .seek(&self.1, usize::try_from(frame).map_err(|_| "invalid")?)
            .map_err(preview_error)?;
        Ok(self.status())
    }
}

// The real decoder and transport still run. Only the device clock is replaced.
struct Silent;
struct Clock {
    at: Instant,
    rate: u32,
    start: usize,
    end: usize,
}
impl PlaybackStream for Clock {
    fn playhead_frame(&self) -> usize {
        (self.start + (self.at.elapsed().as_secs_f64() * f64::from(self.rate)) as usize)
            .min(self.end)
    }

    fn levels(&self) -> Vec<f32> {
        vec![]
    }

    fn set_looping(&self, _: bool) {}

    fn finished(&self) -> bool {
        self.playhead_frame() == self.end
    }

    fn problem(&self) -> Option<String> {
        None
    }

    fn stop(self: Box<Self>) {}
}
impl AudioBackend for Silent {
    fn list_inputs(&self) -> Vec<DeviceInfo> {
        vec![]
    }

    fn start_record(&self, _: Option<&str>) -> Result<Box<dyn CaptureStream>, String> {
        Err("denied".into())
    }

    fn start_play(
        &self,
        pcm: Vec<Vec<f32>>,
        rate: u32,
        start: usize,
        end: usize,
        looping: bool,
    ) -> Result<Box<dyn PlaybackStream>, String> {
        if looping || start >= end || pcm.is_empty() || pcm.iter().any(|c| c.len() != end) {
            return Err("invalid".into());
        }
        Ok(Box::new(Clock {
            at: Instant::now(),
            rate,
            start,
            end,
        }))
    }
}

pub(super) fn serve(silent: bool) -> ExitCode {
    fn run<B: AudioBackend>(backend: B) -> ExitCode {
        let result = transport::serve_controlled(|bytes| {
            let player = PreviewPlayer::start(&backend, bytes).map_err(preview_error)?;
            Ok(Output(player, backend))
        });
        if result.is_ok() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        }
    }
    if silent {
        run(Silent)
    } else {
        run(SystemBackend)
    }
}

#[derive(Clone)]
pub(super) struct Player {
    ui: Handle,
    control: Arc<Mutex<Option<PeerControl>>>,
    pub(super) controls: Arc<Mutex<Controls>>,
}

impl Player {
    pub fn new(ui: &Handle) -> Self {
        Self {
            ui: ui.clone(),
            control: Arc::default(),
            controls: Arc::default(),
        }
    }

    pub fn control(&self) -> Option<PeerControl> {
        self.control
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn send_seek(&self, op: &str, frame: u64) -> Result<(), Error> {
        if self.control().is_some_and(|ctrl| ctrl.seek(frame).is_ok()) {
            return Ok(());
        }
        let delivery = self
            .controls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .seek_write_failed(op);
        if let Some(update) = delivery {
            update.send(&self.ui);
        }
        Err(Error::Unavailable)
    }

    fn play(&self, input: AdmittedInput, report: &Reporter) -> Result<Outcome, Error> {
        let mut bytes = Vec::new();
        input
            .open()?
            .read_to_end(&mut bytes)
            .map_err(|_| Error::Denied)?;
        if report.cancel_requested() {
            return Ok(Outcome::Cancelled);
        }
        let mut command = Command::new(env::current_exe().map_err(|_| Error::Unavailable)?);
        #[cfg(not(test))]
        command.arg("--workbench-player");
        #[cfg(test)]
        command
            .args(["--ignored", "--exact", "host::tests::isolated_player"])
            .env("WORKBENCH_CHILD", "1");
        let peer = Peer::spawn(&mut command).map_err(|_| Error::Unavailable)?;
        let op = report.id().to_string();
        peer.play_controlled_with_seek_acks(
            &op,
            &bytes,
            report.cancel_flag(),
            |ctrl| {
                *self.control.lock().unwrap_or_else(PoisonError::into_inner) = Some(ctrl.clone());
                if !report.running() || report.cancel_requested() {
                    ctrl.cancel()
                }
            },
            |s, seek_ack| {
                let (delivery, epoch) = {
                    let mut controls = self.controls.lock().unwrap_or_else(PoisonError::into_inner);
                    let delivery = controls.progress(&op, s, seek_ack);
                    (delivery, controls.seek_epoch())
                };
                if let Some(update) = delivery {
                    update.send(&self.ui);
                }
                self.ui.send(
                    SHELL,
                    Data::map([
                        ("op", op.clone().into()),
                        (
                            "state",
                            if s.playing {
                                "playing"
                            } else {
                                "paused"
                            }
                            .into(),
                        ),
                        ("position", (s.position as i64).into()),
                        ("seek_epoch", epoch.into()),
                        ("duration", (s.total as i64).into()),
                        ("rate", i64::from(s.sample_rate).into()),
                    ]),
                )
            },
        )
        .map_err(|_| Error::Unavailable)
    }
}

impl CommandHandler for Player {
    fn start(&self, input: AdmittedInput, report: Reporter) -> Result<(), Error> {
        let player = self.clone();

        thread::Builder::new()
            .name("workbench-player".into())
            .spawn(move || {
                player.ui.send(
                    SHELL,
                    Data::map([
                        ("op", report.id().to_string().into()),
                        ("state", "opening".into()),
                    ]),
                );
                let result = player.play(input, &report);
                *player
                    .control
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = None;
                *player
                    .controls
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = Controls::default();
                let (state, problem) = match result {
                    Ok(Outcome::Completed) => {
                        report.complete();
                        ("completed", None)
                    },
                    Ok(Outcome::Cancelled) => {
                        report.cancelled();
                        ("cancelled", None)
                    },
                    Ok(Outcome::Unknown) => {
                        report.unknown();
                        ("unknown", Some(Error::Unavailable))
                    },
                    other => {
                        let e = match other {
                            Err(e) => e,
                            Ok(Outcome::Failed(s)) if s == "invalid" => Error::Invalid,
                            Ok(Outcome::Failed(s)) if s == "too_large" => Error::TooLarge,
                            _ => Error::DeviceFailed,
                        };
                        report.fail(e);
                        ("failed", Some(e))
                    },
                };
                player.ui.send(
                    SHELL,
                    Data::map([
                        ("op", report.id().to_string().into()),
                        ("state", state.into()),
                        ("problem", problem.map_or(Data::Nil, |e| e.code().into())),
                    ]),
                );
            })
            .map_err(|_| Error::Unavailable)?;
        Ok(())
    }
}

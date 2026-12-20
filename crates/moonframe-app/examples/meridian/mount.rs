//! A view of Studio's transport, hosted in the Artwork tool strip.
use {
    super::{
        Data,
        sound::{self, Deck},
    },
    moonframe_desktop::{
        ComponentId, ComponentSpec, Error, InstanceId, LocalComponent, MountBinding, MountId,
        Sequence, SizeConstraints, StateSchema, TransportCommand, TransportCommandKind,
        private_folder,
    },
    std::{env, io::Write, path::PathBuf},
};

pub(super) const HEIGHT: i32 = 68;

pub(super) struct Controls {
    export: LocalComponent<TransportCommand>,
    id: MountId,
    viewer: InstanceId,
    sound: Data,
    visible: bool,
    // One command per displayed transport state. The playhead may advance
    // through several component deliveries before that command arrives.
    button_seq: Sequence,
    delivered: Sequence,
}

impl Controls {
    pub(super) fn new(viewer: InstanceId) -> Result<Self, Error> {
        use TransportCommandKind::*;
        // Seed the schema only. Desk publishes the live deck before first delivery.
        let (fields, values) = Deck::default()
            .projection()
            .map(|(key, v)| (key.to_owned(), v))
            .unzip();
        let spec = ComponentSpec {
            id: ComponentId::new("studio.transport")?,
            version: 1,
            title_key: "studio.transport".into(),
            size: SizeConstraints {
                min_width: 272,
                default_width: 440,
                min_height: HEIGHT as u16,
                default_height: HEIGHT as u16,
                max_width: None,
                max_height: None,
            },
            state_schema: StateSchema {
                name: "studio.transport".into(),
                version: 1,
                fields,
            },
            commands: vec![Pause, Resume, Seek, Stop],
        };
        let binding = MountBinding {
            viewer: viewer.clone(),
            allowed_commands: spec.commands.iter().copied().collect(),
            supported_versions: 1..=1,
            visible: false,
        };
        let mut export = LocalComponent::new(spec, values)?;
        let id = export.mount(binding)?;
        Ok(Self {
            export,
            viewer,
            id,
            sound: Data::Nil,
            visible: false,
            button_seq: 0,
            delivered: 0,
        })
    }

    pub(super) fn close(mut self) {
        self.export.revoke(&self.id);
    }

    pub(super) fn update(
        &mut self,
        deck: &Deck,
        visible: bool,
        progress_only: bool,
    ) -> Result<bool, Error> {
        // Hiding retires the button ticket immediately. With a paused deck,
        // showing again can yield no component update at all.
        let hiding = self.visible && !visible;
        self.export.set_visible(&self.id, visible)?;
        self.visible = visible;
        self.export
            .publish(deck.projection().map(|(_, v)| v).collect())?;
        let update = self.export.take_update(&self.id)?;
        if hiding || (update.is_some() && (!progress_only || self.button_seq == 0)) {
            self.button_seq = self.button_seq.checked_add(1).ok_or(Error::Unavailable)?;
        }
        let Some(update) = update else {
            return Ok(false);
        };
        self.delivered = update.seq;
        let fields = update
            .fields
            .iter()
            .zip(update.values)
            .map(|(key, value)| (key.as_str(), sound::scalar(value)));
        self.sound = Data::map(fields);
        Ok(true)
    }

    pub(super) fn snapshot(&self) -> Data {
        Data::map([
            ("mount", self.id.as_str().into()),
            ("version", i64::from(self.export.spec().version).into()),
            ("seq", self.button_seq.to_string().into()),
            ("sound", self.sound.clone()),
        ])
    }

    pub(super) fn dispatch(&mut self, m: &Data, deck: &mut Deck) -> Result<(), Error> {
        let field = |key| m.get(key).and_then(Data::as_str).ok_or(Error::Invalid);
        if field("mount")? != self.id.as_str() {
            return Err(Error::Stale);
        }
        let seq: Sequence = field("seq")?.parse().map_err(|_| Error::Invalid)?;
        if seq != self.button_seq || seq == 0 {
            return Err(Error::Stale);
        }
        if m.get("version").and_then(Data::as_f64) != Some(1.) {
            return Err(Error::Unsupported);
        }
        let command = match field("op")? {
            "pause" => TransportCommand::Pause,
            "resume" => TransportCommand::Resume,
            "stop" => TransportCommand::Stop,
            "seek" => {
                let ms = m
                    .get("ms")
                    .and_then(Data::as_f64)
                    .filter(|ms| (0.0..=sound::DURATION_MS as f64).contains(ms))
                    .ok_or(Error::Invalid)?;
                TransportCommand::Seek {
                    frame: ms.round() as u64 * sound::FRAMES_PER_MS as u64,
                }
            },
            _ => return Err(Error::Invalid),
        };
        // Only SHELL reaches Desk::event. The message cannot name another viewer.
        self.export.dispatch(
            &self.id,
            self.viewer.as_str(),
            1,
            self.delivered,
            command,
            |command| {
                deck.transport(command);
                Ok(())
            },
        )
    }
}

// Only the slot's presence survives. Restoring it never creates a binding.
pub(super) fn folder() -> Option<PathBuf> {
    let path = if let Some(dir) = env::var_os("MERIDIAN_DATA_DIR") {
        PathBuf::from(dir)
    } else {
        let root = if cfg!(windows) {
            env::var_os("LOCALAPPDATA").map(PathBuf::from)
        } else if cfg!(target_os = "macos") {
            env::home_dir().map(|p| p.join("Library/Application Support"))
        } else {
            env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .or_else(|| env::home_dir().map(|p| p.join(".local/share")))
        }?;
        root.join("dev.moonframe.meridian")
    };
    path.is_absolute()
        .then(|| private_folder(&path).ok())
        .flatten()
}

const SLOT: &str = "artwork-recorder-v1";

pub(super) fn restore(dir: &std::path::Path) -> bool {
    dir.join(SLOT)
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() == 1)
}

pub(super) fn save(dir: &std::path::Path, pinned: bool) -> std::io::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    if pinned {
        file.write_all(b"1")?;
    }
    file.persist(dir.join(SLOT))?;
    Ok(())
}

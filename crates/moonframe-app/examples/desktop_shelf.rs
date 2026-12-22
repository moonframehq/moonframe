//! Run with cargo run -p moonframe-app --example desktop_shelf --no-default-features --features gpui,desktop.
//! Both receivers decode in memory. No real files, sound device or installed apps are involved.

#[cfg(not(feature = "rune"))]
use moonframe::Moonframe;
#[cfg(feature = "rune")]
use moonframe_rune::Moonframe;
use {
    moonframe_audio::{BitDepth, decode_wav, encode_wav},
    moonframe_core::SHELL,
    moonframe_desktop::{
        AdmittedInput, AppDescriptor, AppDirectory, AppId, AppIdentity, AppPolicy, BytesSource,
        CommandHandler, CommandSpec, Description, Error, ExportRegistry, ObjectRef, Registry,
        Reporter, Resolution, ResolvedObject, Shelf, ShelfOwner,
    },
    moonframe_providers::desktop::shelf::DesktopShelfHost,
    std::{collections::BTreeMap, fs, io::Read, process::ExitCode, sync::Arc},
};

struct Recording {
    object: ObjectRef,
    name: &'static str,
    samples: Vec<u8>,
}

impl Recording {
    fn description(&self) -> Description {
        Description::new(self.name, vec!["audio/wav".into()])
    }
}

impl ShelfOwner for Recording {
    fn resolve(&self, item: &ObjectRef) -> Result<Resolution, Error> {
        if item != &self.object {
            return Err(Error::Stale);
        }
        Ok(Resolution::Ready(ResolvedObject {
            object: item.clone(),
            description: self.description(),
            source: Arc::new(BytesSource::wav(self.name, self.samples.clone())?),
        }))
    }
}

struct Decoder(&'static str);

impl CommandHandler for Decoder {
    fn start(&self, input: AdmittedInput, reporter: Reporter) -> Result<(), Error> {
        let mut bytes = Vec::new();
        input
            .open()?
            .read_to_end(&mut bytes)
            .map_err(|_| Error::Denied)?;
        let decoded = decode_wav(&bytes).map_err(|_| Error::Invalid)?;
        reporter.running();
        println!("{} decoded {} Hz audio", self.0, decoded.sample_rate);
        reporter.complete();
        Ok(())
    }
}

fn main() -> Result<ExitCode, Box<dyn std::error::Error>> {
    let shelf = Shelf::new();
    let apps = AppDirectory::new(Registry::new(), AppPolicy::trusted_children());
    let mut owners = Vec::new();
    for (origin, name, sample) in [
        ("Cabinet", "Pacific.wav", 0.25),
        ("Studio", "Overdub.wav", 0.5),
    ] {
        let recording = Arc::new(Recording {
            object: ObjectRef::wav(origin, "audio", "1")?,
            name,
            samples: encode_wav(&[vec![sample; 4800]], 48_000, BitDepth::Float32)?,
        });
        let lease = shelf.register_owner(
            recording.object.origin.clone(),
            recording.object.provider.clone(),
            recording.clone(),
        )?;
        lease.stage(recording.object.clone(), recording.description(), None)?;
        owners.push(lease);
    }
    let mut players = Vec::new();
    for (id, name) in [("player", "Player"), ("monitor", "Studio Monitor")] {
        let spec = CommandSpec::play_wav();
        let handler: Arc<dyn CommandHandler> = Arc::new(Decoder(name));
        players.push(apps.register(
            id,
            AppIdentity::TrustedChild,
            AppDescriptor {
                app: AppId::new(id)?,
                title: name.into(),
                commands: vec![spec.clone()],
            },
            BTreeMap::from([(spec.id, handler)]),
        )?);
    }
    // Keep the native manifest local to this host. The same profile should
    // still open in a standalone app without a registered shelf provider.
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::create_dir(root.join("components"))?;
    fs::create_dir_all(root.join("providers/desktop_shelf"))?;
    fs::write(
        root.join("main.luau"),
        include_bytes!("../../../examples/desktop-shelf/main.luau"),
    )?;
    fs::write(
        root.join("components/typed-shelf.luau"),
        include_bytes!("../../../examples/desktop-shelf/components/typed-shelf.luau"),
    )?;
    fs::write(
        root.join("providers/desktop_shelf/provider.toml"),
        "kind = \"native\"\n",
    )?;
    let host = DesktopShelfHost::new(apps, shelf, ExportRegistry::standard());
    Ok(Moonframe::new("desktop-shelf")
        .title("Shared Shelf")
        .app_id("dev.moonframe.desktop-shelf")
        .app_dir(root)
        .native("desktop_shelf", move || {
            host.provider(
                SHELL,
                Arc::new(|payload| {
                    println!(
                        "External receiver got {} bytes of {}",
                        payload.bytes.len(),
                        payload.media_type
                    );
                }),
            )
        })
        .run())
}

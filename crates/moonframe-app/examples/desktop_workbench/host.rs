use {
    moonframe::Moonframe,
    moonframe_audio::{BitDepth, encode_wav},
    moonframe_core::SHELL,
    moonframe_desktop::{
        Documents, EntryId, FileDocuments, FileDrafts, HostId, Kind, ObjectId, ObjectRef,
        ProviderId, Revision, SessionFile, SessionPolicy, ViewSchema,
    },
    moonframe_providers::desktop::session::DesktopSessionHost,
    std::{
        env, fs,
        path::{Path, PathBuf},
        process::ExitCode,
        sync::Arc,
    },
};

// keep-sorted start
mod cabinet;
mod controls;
mod player;
mod review;
#[path = "../desktop_session/storage.rs"]
mod storage;
#[cfg(test)]
mod tests;
mod workbench;
// keep-sorted end

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn profile(data: &Path) -> Result<PathBuf> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let root = storage::stage(
        &source.join("desktop-workbench"),
        data,
        "desktop-workbench",
        &["desktop_session", review::NAME, "workbench"],
    )?;
    fs::create_dir_all(root.join("components"))?;
    fs::copy(
        source.join("player/components/player-transport.luau"),
        root.join("components/player-transport.luau"),
    )?;
    Ok(root)
}

fn notes(data: &Path) -> Result<DesktopSessionHost> {
    let session = data.join("session.json");
    let note = data.join("Listening notes.md");
    storage::seed(
        &session,
        &note,
        b"Pacific\n\nListen for the change in pitch.\n",
    )?;
    let origin = HostId::new("workbench")?;
    let provider = ProviderId::new("notes")?;
    let id = ObjectId::new("listening")?;
    let files = Arc::new(FileDocuments::new());
    files.bind(id.clone(), note);
    files.bind(ObjectId::new("copy")?, data.join("Listening notes copy.md"));
    let documents = Documents::new(
        origin.clone(),
        provider.clone(),
        Kind::text(),
        files,
        Some(Arc::new(FileDrafts::open(data.join("drafts"))?)),
    );
    let mut policy = SessionPolicy::new();
    policy.allow_provider(origin.clone(), provider.clone());
    policy.allow_view(ViewSchema::new("note.editor", 1)?)?;
    Ok(DesktopSessionHost::new(SessionFile::new(session, policy))
        .with_object(EntryId::new("note")?, ObjectRef {
            origin: origin.clone(),
            provider: provider.clone(),
            id,
            kind: Kind::text(),
            revision: Revision::new("1")?,
        })
        .with_documents(origin, provider, documents)
        .with_save_target(Arc::new(|_| ObjectId::new("copy").ok())))
}

fn fixture(data: &Path) -> Result<PathBuf> {
    let dir = storage::private_folder(&data.join("Recordings"))?;
    let marker = data.join("seeded");
    if !marker.try_exists()? {
        let rate = 24_000;
        for (name, pitch) in [("Pacific.wav", 220.), ("Breakwater.wav", 330.)] {
            let samples = (0..rate * 24)
                .map(|i| {
                    let t = f64::from(i) / f64::from(rate);
                    let phase = t * std::f64::consts::TAU;
                    (0.06
                        * (pitch * phase + 3. * (phase / 3.).sin()).sin()
                        * (phase / 4.).sin().powi(2)) as f32
                })
                .collect();
            storage::seed(
                &marker,
                &dir.join(name),
                &encode_wav(&[samples], rate, BitDepth::Pcm16)?,
            )?;
        }
        storage::seed(
            &marker,
            &dir.join("Read me.txt"),
            b"Drop regular WAV files in this folder.\n",
        )?;
        storage::seed(&marker, &marker, b"1")?;
    }
    Ok(dir)
}

pub(super) fn run() -> Result<ExitCode> {
    let silent = env::var_os("MOONFRAME_WORKBENCH_SILENT").is_some_and(|v| v == "1");
    if env::args_os()
        .nth(1)
        .is_some_and(|v| v == "--workbench-player")
    {
        return Ok(player::serve(silent));
    }
    let base = storage::default_folder(env::var_os("MOONFRAME_WORKBENCH_DIR"))?;
    let data = storage::private_folder(&if env::var_os("MOONFRAME_WORKBENCH_DIR")
        .is_some_and(|v| !v.is_empty())
    {
        base
    } else {
        base.with_file_name("moonframe-desktop-workbench")
    })?;
    let dir = fixture(&data)?;
    let notes = notes(&data)?;
    let root = profile(&data)?;
    println!("Cabinet watches {}", dir.display());
    let source = root.join("main.luau");
    let app = Moonframe::new("desktop-workbench")
        .title("Listening Room")
        .app_id("dev.moonframe.desktop-workbench")
        .app_dir(root)
        .native("desktop_session", move || notes.provider(SHELL))
        .native("workbench", move || {
            workbench::Host::new(dir.clone(), silent)
        });
    Ok(review::install(app, source)?.run())
}

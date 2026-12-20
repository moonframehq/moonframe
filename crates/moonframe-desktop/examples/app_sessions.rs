//! Run `cargo run -p moonframe-desktop --example app_sessions`.
//! Two launches over private files. No GUI, sound device or real user data.
use {
    moonframe_audio::{BitDepth, encode_wav},
    moonframe_desktop::{
        AdmittedInput, AppDescriptor, AppId, AppIdentity, AppPolicy, AppSessions, Availability,
        Checkpoint, CommandHandler, CommandId, CommandSpec, ComponentId, DesktopRuntime, Document,
        DocumentEntry, Documents, Effect, EntryId, Error, FieldKind, FileDocuments, FileDrafts,
        Frame, HostId, InputSpec, Kind, ObjectId, ObjectRef, Placement, ProviderEntry, ProviderId,
        Reporter, RestoreHost, Revision, Scope, SessionDisplay, SessionFile, SessionPolicy,
        ViewEntry, ViewSchema, ViewValue, WindowState,
    },
    std::{
        collections::BTreeMap,
        env, fs,
        path::Path,
        process::Command,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
    },
};

type Outcome<T = ()> = Result<T, Box<dyn std::error::Error>>;

// Both apps register real receivers. Count any unexpected dispatch, including Play.
#[derive(Default)]
struct Receiver(AtomicUsize);

impl CommandHandler for Receiver {
    fn start(&self, _: AdmittedInput, _: Reporter) -> Result<(), Error> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Err(Error::Disabled)
    }
}

struct Owner {
    object: ObjectRef,
    documents: Documents,
    open: Option<Document>,
}

impl RestoreHost for Owner {
    fn provider(&mut self, entry: &ProviderEntry) -> Result<(), Error> {
        if entry != &ProviderEntry::of(&self.object) {
            return Err(Error::Unavailable);
        }
        Ok(())
    }

    fn document(&mut self, entry: &DocumentEntry, asked: bool) -> Result<ObjectRef, Error> {
        // Checkpoint data alone can neither bind a file nor read a draft.
        if !asked || entry.object.id != self.object.id || entry.object.kind != self.object.kind {
            return Err(Error::Denied);
        }
        let document = match self.documents.recover(&entry.object.id)? {
            Some(draft) => draft,
            None => self.documents.open(&entry.object)?,
        };
        let found = document.reference().ok_or(Error::Stale)?;
        if found.kind == Kind::text() {
            assert_eq!(document.content().1.as_slice(), b"unsaved sleeve notes");
            println!("  recovered private draft");
        }
        self.open = Some(document);
        Ok(found)
    }

    fn view(
        &mut self,
        view: &ViewEntry,
        document: Option<(Availability, Option<&ObjectRef>)>,
    ) -> Result<(), Error> {
        let (status, _) = document.ok_or(Error::Invalid)?;
        let Some(ViewValue::Number(position)) = view.state.get("position") else {
            return Err(Error::Invalid);
        };
        // Position is only presentation data, never a seek or play command.
        println!(
            "  {}: {} at {position}",
            self.object.provider,
            status.as_str()
        );
        Ok(())
    }

    fn place(&mut self, placement: &Placement) -> Result<(), Error> {
        println!("  {}: fitted {:?}", self.object.provider, placement.frame);
        Ok(())
    }
}

fn display(name: &str, x: f32, width: f32) -> Result<SessionDisplay, Error> {
    let bounds = Frame {
        x,
        y: 0.,
        width,
        height: 800.,
    };
    Ok(SessionDisplay {
        id: ObjectId::new(name)?,
        bounds,
        work_area: bounds,
    })
}

fn checkpoint(object: ObjectRef, screen: &SessionDisplay) -> Result<Checkpoint, Error> {
    // Identical document and view IDs are local to their owner.
    let mut checkpoint = Checkpoint::new();
    let document = EntryId::new("current")?;
    let view = EntryId::new("main")?;
    let player = object.kind == Kind::audio();
    checkpoint.views.push(ViewEntry {
        id: view.clone(),
        component: ComponentId::new(object.provider.as_str())?,
        version: 1,
        document: Some(document.clone()),
        anchors: vec![object.id.clone()],
        selected: Some(object.id.clone()),
        position: None,
        state: BTreeMap::from([(
            "position".into(),
            ViewValue::Number(if player {
                24000
            } else {
                7
            }),
        )]),
    });
    checkpoint.add_document(document, object);
    let origin = if cfg!(target_os = "macos") {
        0.
    } else {
        screen.bounds.x
    };
    checkpoint.placements.push(Placement {
        view,
        state: WindowState::Windowed,
        frame: Frame {
            x: origin + 40.,
            y: if player {
                500.
            } else {
                40.
            },
            width: 600.,
            height: 240.,
        },
        display: Some(screen.id.clone()),
        screen: Some(screen.bounds),
    });
    Ok(checkpoint)
}

fn launch(dir: &Path, first: bool) -> Outcome {
    let mut runtime = DesktopRuntime::new(AppPolicy::trusted_children());
    let mut sessions = AppSessions::default();
    let receiver = Arc::new(Receiver::default());
    let primary = display("primary", 0., 1024.)?;
    let external = display("external", 1024., 1440.)?;
    let notes = AppId::new("notes")?;
    let player = AppId::new("player")?;
    let mut access = BTreeMap::new();
    for (app, command, kind, filename, screen) in [
        (
            &notes,
            CommandSpec {
                id: CommandId::new("notes.preview")?,
                scope: Scope::App,
                title_key: "notes.preview".into(),
                input: InputSpec::None,
                effect: Effect::Preview,
            },
            Kind::text(),
            "sleeve.txt",
            &primary,
        ),
        (
            &player,
            CommandSpec::play_wav(),
            Kind::audio(),
            "take.wav",
            &external,
        ),
    ] {
        let name = app.as_str();
        runtime.install(AppIdentity::TrustedChild, AppDescriptor {
            app: app.clone(),
            title: name.into(),
            commands: vec![command.clone()],
        })?;
        let handler: Arc<dyn CommandHandler> = receiver.clone();
        let instance = runtime.start(app, BTreeMap::from([(command.id, handler)]))?;
        let object = ObjectRef {
            origin: HostId::new("studio")?,
            provider: ProviderId::new(name)?,
            kind,
            id: ObjectId::new("item")?,
            revision: Revision::new("initial")?,
        };
        let files = Arc::new(FileDocuments::new());
        let path = dir.join(filename);
        let drafts = if app == &notes {
            Some(Arc::new(FileDrafts::open(dir.join("drafts"))?) as Arc<_>)
        } else {
            None
        };
        let documents = Documents::new(
            object.origin.clone(),
            object.provider.clone(),
            object.kind.clone(),
            files.clone(),
            drafts,
        );
        let mut policy = SessionPolicy::new();
        policy.allow_provider(object.origin.clone(), object.provider.clone());
        policy.allow_view(
            ViewSchema::new(name, 1)?
                .anchors()
                .field("position", FieldKind::Number),
        )?;
        sessions.bind(
            &runtime,
            app.clone(),
            AppIdentity::TrustedChild,
            instance,
            SessionFile::new(dir.join(format!("{name}.json")), policy),
            Owner {
                object: object.clone(),
                documents: documents.clone(),
                open: None,
            },
        )?;
        if first {
            files.bind(object.id.clone(), path);
            let document = documents.open(&object)?;
            if app == &notes {
                document.edit(document.snapshot().edit, b"unsaved sleeve notes".to_vec())?;
                document.keep_draft()?;
            }
            let saved = checkpoint(document.reference().ok_or(Error::Stale)?, screen)?;
            let revision = sessions.save(&runtime, app, 0, saved)?;
            println!("  saved {name} revision {revision}");
        } else {
            access.insert(app.clone(), (files, object.id, path));
        }
    }
    if !first {
        // Only the primary display remains. Both documents initially lack access.
        let revisions = sessions.restore(&runtime, &[primary]);
        let current = EntryId::new("current")?;
        for app in [&notes, &player] {
            assert_eq!(revisions[app], Ok(1));
            assert_eq!(
                sessions.session(&runtime, app)?.document(&current),
                Some((Availability::Denied, None))
            );
        }
        for app in [&notes, &player] {
            // Simulated separate Allow clicks. Bind the host-selected file,
            // never a path or ID supplied by the checkpoint.
            println!("Allow {}", app.as_str());
            let (files, id, path) = &access[app];
            files.bind(id.clone(), path);
            let shown = sessions
                .session(&runtime, app)?
                .checkpoint()
                .documents
                .first()
                .ok_or(Error::Invalid)?
                .clone();
            assert_eq!(
                sessions.authorize(&runtime, app, &shown)?,
                Availability::Ready
            );
        }
        assert_eq!(receiver.0.load(Ordering::Relaxed), 0);
        println!("  no commands dispatched, player paused");
    }
    Ok(())
}

fn main() -> Outcome {
    let mut args = env::args_os().skip(1);
    if let (Some(role), Some(dir)) = (args.next(), args.next()) {
        return launch(Path::new(&dir), role == "save");
    }
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("sleeve.txt"), "saved note")?;
    fs::write(
        dir.path().join("take.wav"),
        encode_wav(&[vec![0.; 48_000]], 48_000, BitDepth::Pcm16)?,
    )?;
    for role in ["save", "restart"] {
        println!("{role}");
        if !Command::new(env::current_exe()?)
            .arg(role)
            .arg(dir.path())
            .status()?
            .success()
        {
            return Err(format!("{role} failed").into());
        }
    }
    Ok(())
}

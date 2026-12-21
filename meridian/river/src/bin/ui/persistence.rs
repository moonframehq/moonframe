//! Bridge the trusted app state to durable checkpoints. A task draft and
//! Tally's undo stack are deliberately local to a single window.
use {
    super::{
        Host, Scene,
        storage::{Checkpoint, Storage},
    },
    moonframe_core::{Action, Data, SHELL, Workspace},
    std::{io, path::Path},
};

#[cfg(test)]
mod tests;

pub(super) struct Persistence {
    store: Storage,
    committed: Checkpoint,
}

impl Checkpoint {
    fn message(&self) -> Data {
        let state = match self {
            Self::Tasks(items) => Data::List(
                items
                    .iter()
                    .map(|(label, done)| {
                        Data::map([
                            ("label", Data::String(label.clone())),
                            ("done", Data::Bool(*done)),
                        ])
                    })
                    .collect(),
            ),
            Self::Tally { count, step } => Data::map([
                ("count", Data::Integer(*count)),
                ("step", Data::Integer(*step)),
            ]),
        };
        Data::map([("restore", state)])
    }

    fn snapshot(&self, app: &Workspace) -> Option<Self> {
        let shell = app.shell();
        match self {
            Self::Tasks(_) => {
                let rows = match shell.state_field("rows")? {
                    // Luau's {} has no array entries until the first addition.
                    Data::Map(map) if map.is_empty() => Vec::new(),
                    Data::List(items) if items.len() <= 24 => items
                        .into_iter()
                        .map(|item| {
                            let label = item.get("label")?.as_str()?.to_owned();
                            Some((label, item.get("done")?.as_bool()?))
                        })
                        .collect::<Option<_>>()?,
                    _ => return None,
                };
                Some(Self::Tasks(rows))
            },
            Self::Tally { .. } => Some(Self::Tally {
                count: shell.state_field("count")?.as_i64()?,
                step: shell.state_field("step")?.as_i64()?,
            }),
        }
    }
}

impl Host {
    pub(super) fn persistent(root: &Path, home: &Path, id: &str) -> io::Result<Self> {
        let mut app = Workspace::open(root, true);
        let Ok(store) = Storage::open(home, id) else {
            // Keep the window visible with a read-only message, even if a
            // malformed file or competing writer prevented startup.
            let scene = Scene::with_state(&app, 0, Some("unavailable"))
                .ok_or(io::ErrorKind::InvalidData)?;
            return Ok(Self {
                app: None,
                scene,
                revision: 0,
                persistence: None,
            });
        };
        let saved = store.load();
        let state = saved.as_ref().map(|_| "restored");
        if let Some(checkpoint) = &saved {
            app.send("host", SHELL, checkpoint.message());
        }
        let committed = match (id, saved) {
            (_, Some(checkpoint)) => checkpoint,
            ("tasks", None) => Checkpoint::Tasks(Vec::new()),
            ("tally", None) => Checkpoint::Tally { count: 0, step: 1 },
            _ => return Err(io::ErrorKind::InvalidInput.into()),
        };
        if committed.snapshot(&app).as_ref() != Some(&committed) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let scene = Scene::build(
            &app,
            0,
            state,
            matches!(committed, Checkpoint::Tally { .. }),
        )
        .ok_or(io::ErrorKind::InvalidData)?;
        Ok(Self {
            app: Some(app),
            scene,
            revision: 0,
            persistence: Some(Persistence { store, committed }),
        })
    }
}

impl Persistence {
    pub(super) fn repeatable(&self, action: &Action) -> bool {
        matches!(self.committed, Checkpoint::Tally { .. })
            && matches!(
                action,
                Action::Send { to: None, msg } if super::scene::tally_step(msg)
            )
    }

    pub(super) fn commit(&mut self, app: &Workspace, next: u64) -> Option<Scene> {
        let checkpoint = self.committed.snapshot(app)?;
        let tally = matches!(checkpoint, Checkpoint::Tally { .. });
        if self.committed == checkpoint {
            return Scene::build(app, next, None, tally);
        }
        // Prove the new view can be sent before writing. Publish only
        // after the replacement and its directory are both synced.
        let scene = Scene::build(app, next, Some("saved"), tally)?;
        self.store.save(&checkpoint).ok()?;
        self.committed = checkpoint;
        Some(scene)
    }
}

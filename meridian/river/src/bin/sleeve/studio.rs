//! One replacement budget for both stdout EOF and a failed view write.
use super::{Result, Session, Surface};
use std::path::Path;

#[derive(Default)]
pub(super) struct Studio {
    surface: Option<Surface>,
    replaced: bool,
}

impl Studio {
    pub fn owns(&self, id: u64) -> bool {
        self.surface.as_ref().is_some_and(|s| s.id() == id)
    }

    pub fn start(&mut self, spawn: impl FnOnce() -> Result<Surface>) -> Result<()> {
        if self.surface.is_some() {
            return Err("Studio already running".into());
        }
        self.surface = Some(spawn()?);
        Ok(())
    }

    pub fn kill(&mut self) -> Result<()> {
        self.surface.as_mut().ok_or("no Studio")?.kill()
    }

    pub fn present(
        &mut self,
        session: &mut Session,
        root: &Path,
        exit: Option<u64>,
        spawn: impl FnOnce() -> Result<Surface>,
    ) -> Result<()> {
        if let Some(id) = exit {
            if !self.owns(id) {
                return Ok(());
            }
        } else if let Some(surface) = &mut self.surface {
            let view = studio_view(session)?;
            match surface.draw(view) {
                Ok(()) => return Ok(()),
                Err(error) => eprintln!("Studio draw failed: {error}"),
            }
        } else {
            return Ok(());
        }

        // Reap before mapping the replacement. Any queued events from this
        // pipe now have a retired id and cannot affect its successor.
        drop(self.surface.take());
        if self.replaced {
            return Err("replacement lost".into());
        }
        self.replaced = true;
        session.replacement(root)?;
        let mut replacement = spawn()?;
        replacement.draw(studio_view(session)?)?;
        self.surface = Some(replacement);
        Ok(())
    }
}

fn studio_view(session: &Session) -> Result<serde_json::Value> {
    let mut view = session.studio.view()?;
    view["ticket"] = serde_json::json!(session.token);
    Ok(view)
}

//! One host-owned shelf selection. Only the paired child can receive its bytes.
use moonframe_desktop::{
    AdmittedInput, AppCandidate, AppDescriptor, AppId, AppIdentity, AppPolicy, BytesSource, Choice,
    Client, CommandHandler, CommandSpec, Description, DesktopClient, DesktopRuntime, Error, Grant,
    Invocation, ObjectRef, Reporter, RequestId, Resolution, ResolvedObject, ShelfItem, ShelfOwner,
    State,
};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    os::unix::net::UnixStream,
    sync::Arc,
};

// Two frames of unsigned 8-bit mono PCM. No file access or sound device.
const CLIP: &[u8] = b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x40\x1f\0\0\x01\0\x08\0data\x02\0\0\0\x7f\x81";

struct Cabinet(ObjectRef);

impl ShelfOwner for Cabinet {
    fn resolve(&self, object: &ObjectRef) -> Result<Resolution, Error> {
        if object != &self.0 {
            return Err(Error::Denied);
        }
        Ok(Resolution::Ready(ResolvedObject {
            object: object.clone(),
            description: Description::wav("Nightfall"),
            source: Arc::new(BytesSource::wav("Nightfall", CLIP.to_vec())?),
        }))
    }

    fn relink(&self, _: &ObjectRef, _: Option<&ObjectRef>) -> Result<ResolvedObject, Error> {
        Err(Error::Denied)
    }
}

struct Preview(UnixStream);

impl CommandHandler for Preview {
    fn start(&self, input: AdmittedInput, reporter: Reporter) -> Result<(), Error> {
        let mut bytes = [0; CLIP.len()];
        input
            .open()?
            .read_exact(&mut bytes)
            .map_err(|_| Error::Unavailable)?;
        reporter.running();
        let mut pipe = &self.0;
        pipe.write_all(&bytes).map_err(|_| Error::Unavailable)?;
        let mut ack = [0];
        pipe.read_exact(&mut ack).map_err(|_| Error::Unavailable)?;
        if ack != *b"Y" {
            return Err(Error::Invalid);
        }
        reporter.complete();
        Ok(())
    }
}

pub(super) struct Host {
    runtime: DesktopRuntime,
    app: AppId,
    item: ShelfItem,
    client: Client,
}

impl Host {
    pub(super) fn new() -> Result<Self, Error> {
        let play = CommandSpec::play_wav();
        let mut runtime =
            DesktopRuntime::new(AppPolicy::trusted_children().allow_command(play.id.clone()));
        let app = AppId::new("studio")?;
        runtime.install(
            AppIdentity::TrustedChild,
            AppDescriptor {
                app: app.clone(),
                title: "Studio".into(),
                commands: vec![play],
            },
        )?;
        let object = ObjectRef::wav("cabinet", "recordings", "nightfall")?;
        runtime.register_owner(
            object.origin.clone(),
            object.provider.clone(),
            Arc::new(Cabinet(object.clone())),
        )?;
        let item = runtime
            .shelf()
            .stage(object, Description::wav("Nightfall"), None)?;
        let client = runtime.registry().client();
        Ok(Self {
            runtime,
            app,
            item,
            client,
        })
    }

    fn call(&self, chosen: &AppCandidate) -> Invocation {
        Invocation {
            request: RequestId::random(),
            target: chosen.offer.target.clone(),
            object: Some(self.item.object.clone()),
        }
    }

    pub(super) fn attach(&mut self, stream: UnixStream) -> Result<AppCandidate, Error> {
        let command = CommandSpec::play_wav().id;
        let handler: Arc<dyn CommandHandler> = Arc::new(Preview(stream));
        let id = self
            .runtime
            .start(&self.app, BTreeMap::from([(command.clone(), handler)]))?;
        let Choice::Single(chosen) = self.runtime.choose(&self.item.id, &command)? else {
            return Err(Error::Conflict);
        };
        if chosen.instance != id
            || !self.client.discover(&self.item.object)?.is_empty()
            || self.client.invoke(self.call(&chosen)) != Err(Error::Denied)
        {
            return Err(Error::Denied);
        }
        Ok(chosen)
    }

    pub(super) fn preview(&self, chosen: &AppCandidate) -> Result<Grant, Error> {
        let approve = || self.runtime.offer_checked(&self.client, &self.item, chosen);
        let first = approve()?;
        let id = self.client.invoke(self.call(chosen))?;
        if self.client.status(id)?.state != State::Completed {
            return Err(Error::Unavailable);
        }
        // Hold a second, unused permission across the crash. A spent
        // single-use grant alone cannot demonstrate revocation.
        drop(first);
        let pending = approve()?;
        if self.client.discover(&self.item.object)? != [chosen.offer.clone()] {
            return Err(Error::Denied);
        }
        Ok(pending)
    }

    pub(super) fn retire(&mut self, chosen: &AppCandidate) -> Result<(), Error> {
        self.runtime.stop(&chosen.instance)?;
        if self.runtime.choose(&self.item.id, &chosen.offer.spec.id)? != Choice::None
            || !self.client.discover(&self.item.object)?.is_empty()
            || self.client.invoke(self.call(chosen)) != Err(Error::Stale)
        {
            return Err(Error::Conflict);
        }
        Ok(())
    }

    pub(super) fn check_replacement(
        &mut self,
        old: &AppCandidate,
        new: &AppCandidate,
    ) -> Result<(), Error> {
        if old.instance == new.instance
            || old.offer.target == new.offer.target
            || self.runtime.stop(&old.instance) != Err(Error::Stale)
            || self.client.invoke(self.call(old)) != Err(Error::Stale)
            || !matches!(
                self.runtime.offer_checked(&self.client, &self.item, old),
                Err(Error::Stale)
            )
            || self.client.invoke(self.call(new)) != Err(Error::Denied)
        {
            return Err(Error::Conflict);
        }
        Ok(())
    }
}

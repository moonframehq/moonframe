//! Studio owns immutable recordings. Artwork receives one explicit WAV export.
use {
    super::{
        Data,
        sound::{self, NAMES},
    },
    moonframe_audio::{BitDepth, decode_wav, encode_wav},
    moonframe_desktop::{
        BytesSource, Description, Error, ExportRegistry, ObjectRef, OwnerLease, Resolution,
        ResolvedObject, Shelf, ShelfItemId, ShelfOwner,
    },
    std::sync::Arc,
};

struct Studio(Vec<ObjectRef>);

impl Studio {
    fn track(&self, object: &ObjectRef) -> Result<usize, Error> {
        self.0.iter().position(|r| r == object).ok_or(Error::Stale)
    }
}

impl ShelfOwner for Studio {
    fn resolve(&self, object: &ObjectRef) -> Result<Resolution, Error> {
        let track = self.track(object)?;
        let bytes = encode_wav(
            &[sound::samples(track as i32)],
            sound::RATE as u32,
            BitDepth::Float32,
        )
        .map_err(|_| Error::Invalid)?;
        Ok(Resolution::Ready(ResolvedObject {
            object: object.clone(),
            description: Description::wav(NAMES[track]),
            source: Arc::new(BytesSource::wav(NAMES[track], bytes)?),
        }))
    }
}

pub(super) struct Tray {
    shelf: Shelf,
    studio: Arc<Studio>,
    lease: OwnerLease,
}

impl Tray {
    pub(super) fn new() -> Result<Self, Error> {
        let shelf = Shelf::new();
        let studio = Arc::new(Studio(
            NAMES
                .iter()
                .map(|_| ObjectRef::wav("studio", "recorder", "1"))
                .collect::<Result<_, _>>()?,
        ));
        let lease = shelf.register_owner(
            studio.0[0].origin.clone(),
            studio.0[0].provider.clone(),
            studio.clone(),
        )?;
        Ok(Self {
            shelf,
            studio,
            lease,
        })
    }

    pub(super) fn stage(&self, track: usize) -> Result<(), Error> {
        let object = self.studio.0.get(track).ok_or(Error::Invalid)?;
        if !self
            .shelf
            .list(None, NAMES.len())?
            .items
            .iter()
            .any(|item| &item.object == object)
        {
            self.lease
                .stage(object.clone(), Description::wav(NAMES[track]), None)?;
        }
        Ok(())
    }

    pub(super) fn remove(&self, id: &ShelfItemId) -> Result<(), Error> {
        self.shelf.remove(id).map(|_| ())
    }

    pub(super) fn load(&self, id: &ShelfItemId, deck: &mut sound::Deck) -> Result<(), Error> {
        let track = self.studio.track(&self.shelf.get(id)?.object)?;
        let wav = ExportRegistry::standard().export_from_shelf(
            &self.shelf,
            id,
            "audio/wav",
            sound::END * 4 + 4096,
        )?;
        let decoded = decode_wav(&wav.bytes).map_err(|_| Error::Invalid)?;
        if decoded.sample_rate != sound::RATE as u32 || decoded.channels.len() != 1 {
            return Err(Error::Invalid);
        }
        let samples = decoded.channels.into_iter().next().ok_or(Error::Invalid)?;
        if samples.len() != sound::END {
            return Err(Error::Invalid);
        }
        deck.load(track as i32, samples);
        Ok(())
    }

    pub(super) fn snapshot(&self) -> Data {
        let items = self
            .shelf
            .list(None, NAMES.len())
            .into_iter()
            .flat_map(|page| page.items);
        Data::List(
            items
                .map(|item| {
                    Data::map([
                        ("item", item.id.as_str().into()),
                        ("label", item.label.into()),
                    ])
                })
                .collect(),
        )
    }
}

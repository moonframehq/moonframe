//! Worker-owned local components. The host authenticates senders and routes
//! only a mount's declared scalar projection to its viewer.
use {
    super::{
        BTreeMap, ComponentSpec, Error, MAX_MOUNTS_PER_EXPORT, MountBinding, MountId, Sequence,
        TransportCommand, TransportCommandKind,
    },
    crate::valid_label,
};

/// A closed command enum defined by trusted host code. Validate any arguments
/// while decoding the viewer message, before submitting it here.
pub trait LocalCommand {
    type Kind: Copy + Ord;
    fn kind(&self) -> Self::Kind;
}

impl LocalCommand for TransportCommand {
    type Kind = TransportCommandKind;

    fn kind(&self) -> Self::Kind {
        (*self).kind()
    }
}

/// Values are ordered as in StateSchema. The first projection fixes each type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocalValue {
    // keep-sorted start
    Bool(bool),
    Text(String),
    Unsigned(u64),
    // keep-sorted end
}

#[derive(Debug, PartialEq, Eq)]
pub struct LocalUpdate<'a> {
    pub seq: Sequence,
    pub version: u16,
    pub fields: &'a [String],
    pub values: &'a [LocalValue],
}

struct View<K> {
    binding: MountBinding<K>,
    delivered: Sequence,
}

/// A single export owned by one worker. No callbacks on publish, no queue
/// and no handle to the owner's resources. Drop to revoke all views.
pub struct LocalComponent<C: LocalCommand> {
    spec: ComponentSpec<C::Kind>,
    values: Vec<LocalValue>,
    seq: Sequence,
    views: BTreeMap<MountId, View<C::Kind>>,
}

impl<C: LocalCommand> LocalComponent<C> {
    pub fn new(spec: ComponentSpec<C::Kind>, values: Vec<LocalValue>) -> Result<Self, Error> {
        if spec.version != 1 || spec.state_schema.version != 1 {
            return Err(Error::Unsupported);
        }
        spec.validate()?;
        validate(&values, spec.state_schema.fields.len())?;
        Ok(Self {
            spec,
            values,
            seq: 1,
            views: BTreeMap::new(),
        })
    }

    pub fn spec(&self) -> &ComponentSpec<C::Kind> {
        &self.spec
    }

    pub fn mount(&mut self, mut binding: MountBinding<C::Kind>) -> Result<MountId, Error> {
        if !binding.supported_versions.contains(&self.spec.version) {
            return Err(Error::Unsupported);
        }
        if self.views.len() >= MAX_MOUNTS_PER_EXPORT {
            return Err(Error::Busy);
        }
        binding
            .allowed_commands
            .retain(|k| self.spec.commands.contains(k));
        let id = MountId::random();
        self.views.insert(id.clone(), View {
            binding,
            delivered: 0,
        });
        Ok(id)
    }

    pub fn revoke(&mut self, id: &MountId) -> bool {
        self.views.remove(id).is_some()
    }

    pub fn set_visible(&mut self, id: &MountId, visible: bool) -> Result<(), Error> {
        let view = self.views.get_mut(id).ok_or(Error::Stale)?;
        view.binding.visible = visible;
        Ok(())
    }

    pub fn publish(&mut self, values: Vec<LocalValue>) -> Result<bool, Error> {
        validate(&values, self.values.len())?;
        if values
            .iter()
            .zip(&self.values)
            .any(|(a, b)| std::mem::discriminant(a) != std::mem::discriminant(b))
        {
            return Err(Error::Invalid);
        }
        if self.values == values {
            return Ok(false);
        }
        self.seq = self.seq.checked_add(1).ok_or(Error::Unavailable)?;
        self.values = values;
        Ok(true)
    }

    /// Drain once after mounting, publishing, dispatching or showing a view.
    /// Hidden mounts retain no pending messages and skip intermediate revisions.
    pub fn take_update(&mut self, id: &MountId) -> Result<Option<LocalUpdate<'_>>, Error> {
        let view = self.views.get_mut(id).ok_or(Error::Stale)?;
        if !view.binding.visible || view.delivered == self.seq {
            return Ok(None);
        }
        view.delivered = self.seq;
        Ok(Some(LocalUpdate {
            seq: self.seq,
            version: self.spec.version,
            fields: &self.spec.state_schema.fields,
            values: &self.values,
        }))
    }

    /// Use the authenticated sender, never a viewer name supplied in a message.
    /// Consume a revision before invoking the owner, even on ambiguous failure.
    /// Drain updates again after a callback so a replay cannot repeat an effect.
    pub fn dispatch<T>(
        &mut self,
        id: &MountId,
        sender: &str,
        version: u16,
        expected_seq: Sequence,
        command: C,
        apply: impl FnOnce(C) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let view = self.views.get(id).ok_or(Error::Stale)?;
        if view.binding.viewer.as_str() != sender
            || !view.binding.visible
            || !view.binding.allowed_commands.contains(&command.kind())
        {
            return Err(Error::Denied);
        }
        if version != self.spec.version {
            return Err(Error::Unsupported);
        }
        if expected_seq != self.seq || view.delivered != self.seq {
            return Err(Error::Stale);
        }
        self.seq = self.seq.checked_add(1).ok_or(Error::Unavailable)?;
        apply(command)
    }
}

fn validate(values: &[LocalValue], len: usize) -> Result<(), Error> {
    if values.len() != len
        || values
            .iter()
            .any(|v| matches!(v, LocalValue::Text(s) if !valid_label(s)))
    {
        return Err(Error::Invalid);
    }
    Ok(())
}

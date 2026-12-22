//! A reference identifies an object. The authority to read one snapshot
//! is issued separately and never serialized.
use {
    crate::{Error, OperationId, identifiers, operation::ReadGuard},
    serde::{Deserialize, Serialize},
    std::{
        io::{self, Cursor, Read},
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
    },
};

identifiers!(HostId, Kind, ObjectId, ProviderId, Revision);

impl Revision {
    pub(crate) fn from_edit(edit: crate::EditRevision) -> Self {
        Self(edit.to_string())
    }
}

impl Kind {
    pub fn audio() -> Self {
        Self("audio".into())
    }

    pub fn text() -> Self {
        Self("text".into())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectRef {
    pub origin: HostId,
    pub provider: ProviderId,
    pub kind: Kind,
    pub id: ObjectId,
    pub revision: Revision,
}

impl ObjectRef {
    /// Each selection gets a fresh opaque identity, even at the same revision.
    pub fn wav(origin: &str, provider: &str, revision: &str) -> Result<Self, Error> {
        Ok(Self {
            origin: HostId::new(origin)?,
            provider: ProviderId::new(provider)?,
            kind: Kind::new("audio")?,
            id: ObjectId::random(),
            revision: Revision::new(revision)?,
        })
    }
}

pub struct DescribePermit(pub(crate) ObjectRef);

impl DescribePermit {
    pub fn object(&self) -> &ObjectRef {
        &self.0
    }
}

pub struct ReadOnce {
    pub(crate) object: ObjectRef,
    pub(crate) operation: OperationId,
}

impl ReadOnce {
    pub fn object(&self) -> &ObjectRef {
        &self.object
    }

    pub fn operation(&self) -> OperationId {
        self.operation
    }
}

#[derive(Clone, Debug)]
pub struct Description {
    pub label: String,
    pub representations: Vec<String>,
}

impl Description {
    pub fn new(label: impl Into<String>, representations: Vec<String>) -> Self {
        Self {
            label: label.into(),
            representations,
        }
    }

    pub fn wav(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            representations: vec!["audio/wav".into()],
        }
    }
}

pub trait ObjectSource: Send + Sync {
    fn describe(&self, permit: &DescribePermit) -> Result<Description, Error>;
    fn open(&self, permit: ReadOnce) -> Result<BoundedReader, Error>;
}

/// Maximum size of the first, audio/wav, representation.
pub const MAX_BYTES: usize = 256 * 1024 * 1024;

type ReadCheck = Box<dyn Fn() -> Result<(), Error> + Send + Sync>;

/// An immutable snapshot. Cloning a reader would allow a second consumption.
pub struct BoundedReader {
    data: Cursor<Arc<Vec<u8>>>,
    guard: Option<(Arc<AtomicBool>, ReadGuard)>,
    extra_check: Option<ReadCheck>,
}

impl BoundedReader {
    pub fn new(bytes: Vec<u8>) -> Result<Self, Error> {
        if bytes.len() > MAX_BYTES {
            return Err(Error::TooLarge);
        }
        Ok(Self {
            data: Cursor::new(Arc::new(bytes)),
            guard: None,
            extra_check: None,
        })
    }

    pub(crate) fn bind(&mut self, revoked: Arc<AtomicBool>, operation: ReadGuard) {
        self.guard = Some((revoked, operation));
    }

    pub(crate) fn bind_check(
        &mut self,
        check: impl Fn() -> Result<(), Error> + Send + Sync + 'static,
    ) {
        self.extra_check = Some(Box::new(check));
    }
}

impl Read for BoundedReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if let Some(check) = &self.extra_check
            && let Err(err) = check()
        {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, err));
        }
        if self.guard.as_ref().is_some_and(|(revoked, operation)| {
            revoked.load(Ordering::Acquire) || operation.stopped()
        }) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                Error::Denied,
            ));
        }
        let position = self.data.position() as usize;
        let bytes = &self.data.get_ref()[position..];
        let count = buf.len().min(bytes.len()).min(64 * 1024);
        buf[..count].copy_from_slice(&bytes[..count]);
        self.data.set_position((position + count) as u64);
        Ok(count)
    }
}

pub struct BytesSource {
    bytes: Arc<Vec<u8>>,
    description: Description,
}

impl BytesSource {
    pub fn new(description: Description, bytes: Vec<u8>) -> Result<Self, Error> {
        if bytes.len() > MAX_BYTES {
            return Err(Error::TooLarge);
        }
        Ok(Self {
            bytes: Arc::new(bytes),
            description,
        })
    }

    pub fn wav(label: impl Into<String>, bytes: Vec<u8>) -> Result<Self, Error> {
        Self::new(Description::wav(label), bytes)
    }
}

impl ObjectSource for BytesSource {
    fn describe(&self, _: &DescribePermit) -> Result<Description, Error> {
        Ok(self.description.clone())
    }

    fn open(&self, _: ReadOnce) -> Result<BoundedReader, Error> {
        Ok(BoundedReader {
            data: Cursor::new(self.bytes.clone()),
            guard: None,
            extra_check: None,
        })
    }
}

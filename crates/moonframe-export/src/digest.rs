//! SHA-256, as what an export is known by.

use {
    crate::{Cancel, Error, at},
    serde::{Deserialize, Serialize},
    sha2::{Digest as _, Sha256},
    std::{
        fmt,
        fs::{self, File},
        io::{self, Read, Write},
        path::Path,
        str::FromStr,
    },
};

/// Written as 64 lowercase hex digits.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(into = "String", try_from = "String")]
pub struct Digest([u8; 32]);

#[derive(Debug, thiserror::Error)]
#[error("not a digest")]
pub struct NotADigest;

impl fmt::Display for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl FromStr for Digest {
    type Err = NotADigest;

    fn from_str(text: &str) -> Result<Self, NotADigest> {
        let digits = |byte: &u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
        if text.len() != 64 || !text.as_bytes().iter().all(digits) {
            return Err(NotADigest);
        }
        let mut bytes = [0; 32];
        for (at, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&text[at * 2..at * 2 + 2], 16).map_err(|_| NotADigest)?;
        }
        Ok(Self(bytes))
    }
}

impl TryFrom<String> for Digest {
    type Error = NotADigest;

    fn try_from(text: String) -> Result<Self, NotADigest> {
        text.parse()
    }
}

impl From<Digest> for String {
    fn from(digest: Digest) -> Self {
        digest.to_string()
    }
}

/// One digest of several things, each apart from the next.
#[derive(Default)]
pub(crate) struct Parts(Sha256);

impl Parts {
    pub(crate) fn add(&mut self, part: &[u8]) {
        self.0.update((part.len() as u64).to_le_bytes());
        self.0.update(part);
    }

    pub(crate) fn digest(self) -> Digest {
        Digest(self.0.finalize().into())
    }
}

/// The digest of the file at `path`; `None` when its folder is there and it
/// is not. An error means that nobody can tell, such as on a disk that is
/// away, and nothing may be concluded from it.
pub fn digest(path: &Path) -> Result<Option<Digest>, Error> {
    match path.symlink_metadata() {
        Ok(about) if about.is_file() => {
            let mut file = File::open(path).map_err(at(path))?;
            copy(&mut file, &mut io::sink(), &Cancel::default())
                .map(Some)
                .map_err(|error| error.at(path))
        },
        Ok(_) => Err(at(path)(io::Error::other("not a file"))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let folder = path.parent().unwrap_or(path);
            fs::read_dir(folder).map_err(at(folder))?;
            Ok(None)
        },
        Err(error) => Err(at(path)(error)),
    }
}

pub(crate) enum Stopped {
    Cancelled,
    Io(io::Error),
}

impl Stopped {
    pub(crate) fn at(self, path: &Path) -> Error {
        match self {
            Self::Cancelled => Error::Cancelled,
            Self::Io(error) => at(path)(error),
        }
    }
}

/// Copies all of `from`, and says what it was.
pub(crate) fn copy(
    from: &mut impl Read,
    to: &mut impl Write,
    cancel: &Cancel,
) -> Result<Digest, Stopped> {
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        if cancel.is_cancelled() {
            return Err(Stopped::Cancelled);
        }
        let size = match from.read(&mut buffer) {
            Ok(0) => return Ok(Digest(hash.finalize().into())),
            Ok(size) => size,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(Stopped::Io(error)),
        };
        hash.update(&buffer[..size]);
        to.write_all(&buffer[..size]).map_err(Stopped::Io)?;
    }
}

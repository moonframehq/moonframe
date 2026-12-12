//! Local profile state, including private feed addresses.
use {
    serde_json::Value,
    sha2::{Digest, Sha256},
    std::{
        fs,
        io::{self, Write},
        path::Path,
    },
};

pub(crate) fn id(url: &str) -> String {
    Sha256::digest(url)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub(crate) fn load(file: &Path, default: Value) -> Result<Value, String> {
    match fs::read(file) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|_| format!("Invalid settings at {}", file.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(default),
        Err(e) => Err(e.to_string()),
    }
}

pub(crate) fn save(file: &Path, value: &Value) -> Result<(), String> {
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    let write = || -> io::Result<()> {
        if let Some(dir) = file.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut options = fs::OpenOptions::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut out = options.write(true).create_new(true).open(&tmp)?;
        out.write_all(value.to_string().as_bytes())?;
        drop(out);
        fs::rename(&tmp, file)
    };
    write().map_err(|e| {
        let _ = fs::remove_file(tmp);
        e.to_string()
    })
}

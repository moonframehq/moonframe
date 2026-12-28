//! Where a provider's `storage` and `secrets` are kept, for what tells the
//! user how much they take.

use std::path::{Path, PathBuf};

/// The files the provider `name`, in `folder`, may have in `data`
/// ([`ProviderOptions::data_dir`](crate::ProviderOptions::data_dir)),
/// whether or not they are there. Secrets are in the system's keyring where
/// it has one.
pub fn kept_files(data: &Path, name: &str, folder: &Path) -> Vec<PathBuf> {
    #[cfg(any(feature = "storage", feature = "secrets"))]
    {
        let slot = crate::builtin::slot(name, folder);
        let stored = ["sqlite", "sqlite-wal", "sqlite-shm"]
            .map(|end| data.join("storage").join(format!("{slot}.{end}")));
        let mut files = Vec::from(stored);
        files.push(data.join("secrets").join(format!("{slot}.json")));
        files
    }
    #[cfg(not(any(feature = "storage", feature = "secrets")))]
    {
        let _ = (data, name, folder);
        Vec::new()
    }
}

#[cfg(all(test, feature = "storage"))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn what_a_provider_stores_is_among_its_files() {
        let data = tempfile::tempdir().unwrap();
        let folder = Path::new("/plugins/weather/providers/weather");
        let slot = crate::builtin::slot("weather", folder);
        let mut storage =
            crate::storage::Storage::new(Some(data.path().join("storage").join(slot)));
        storage
            .call("set", r#"{ "key": "place", "value": "Paris" }"#)
            .unwrap();
        let files = kept_files(data.path(), "weather", folder);
        assert!(files[0].is_file(), "{files:?}");
        let others = kept_files(data.path(), "weather", Path::new("/other"));
        assert!(others.iter().all(|file| !file.exists()));
    }
}

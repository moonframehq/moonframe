use {
    crate::{
        native::Native,
        qbit::Failure,
        storage::{folder, invalid, key, relative, shared},
    },
    std::{collections::BTreeSet, path::Path},
};

impl Native {
    pub(crate) fn export(&self, hash: &str) -> Result<Vec<u8>, Failure> {
        self.engine.export_torrent(hash).map_err(|e| invalid(&e))
    }

    /// Re-read file names at operation time. This also covers API callers
    /// and seeds added outside the cross-seed dialog.
    pub(crate) fn exclusive(&self, ids: &[String]) -> Result<(), Failure> {
        let rows = self.engine.statuses();
        let mut owned = BTreeSet::new();
        for id in ids {
            let row = rows
                .iter()
                .find(|s| &s.hash == id)
                .ok_or_else(|| invalid("Missing torrent"))?;
            let files = self.engine.files(id);
            if files.is_empty() {
                return Err(invalid("Wait for metadata before changing files"));
            }
            for file in files {
                let path = Path::new(&row.save_path).join(file.path);
                if !owned.insert(key(&path, true)) {
                    return Err(shared());
                }
            }
        }
        for row in rows.iter().filter(|s| !ids.contains(&s.hash)) {
            for file in self.engine.files(&row.hash) {
                if owned.contains(&key(&Path::new(&row.save_path).join(file.path), true)) {
                    return Err(shared());
                }
            }
        }
        Ok(())
    }

    pub(crate) fn relocate(&mut self, ids: &[String], path: &str) -> Result<String, Failure> {
        folder(path)?;
        self.exclusive(ids)?;
        for id in ids {
            self.engine
                .move_storage(id, path)
                .map_err(|e| invalid(&e))?;
        }
        Ok(String::new())
    }

    pub(crate) fn rename(&mut self, id: &str, old: &str, name: &str) -> Result<String, Failure> {
        if !relative(name) || Path::new(old).parent() != Path::new(name).parent() {
            return Err(invalid("Invalid file name"));
        }
        self.exclusive(&[id.to_owned()])?;
        let file = self
            .engine
            .files(id)
            .into_iter()
            .find(|f| f.path == old)
            .ok_or_else(|| invalid("File no longer exists"))?;
        let row = self
            .engine
            .statuses()
            .into_iter()
            .find(|s| s.hash == id)
            .ok_or_else(|| invalid("Missing torrent"))?;
        if !matches!(Path::new(&row.save_path).join(name).try_exists(), Ok(false)) {
            return Err(invalid("Destination exists or is inaccessible"));
        }
        self.engine
            .rename_file(id, file.index, name)
            .map_err(|e| invalid(&e))?;
        Ok(String::new())
    }
}

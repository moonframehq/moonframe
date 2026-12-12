//! A read-only preview, then one stopped import per tick. Never stop an
//! existing duplicate. A failed handoff leaves the destination stopped.
use {
    crate::{
        Provider, account,
        actions::Api,
        metainfo,
        qbit::{Client, Failure},
        storage::{folder, invalid, local, relative},
    },
    serde_json::{Value, json},
    std::{
        collections::{BTreeMap, VecDeque},
        path::Path,
    },
};

pub(crate) struct Migration {
    remote: Client,
    stop_path: &'static str,
    queue: VecDeque<Value>,
    total: usize,
    copied: usize,
    skipped: usize,
    issues: Vec<String>,
    running: bool,
    stop: bool,
    categories: Value,
}

fn validate_files(root: &Path, files: &Value) -> Result<(), Failure> {
    let files = files
        .as_array()
        .filter(|a| !a.is_empty())
        .ok_or_else(|| invalid("No file list"))?;
    for file in files {
        if file["priority"] == 0 {
            continue;
        }
        let name = file["name"]
            .as_str()
            .filter(|n| relative(n))
            .ok_or_else(|| invalid("Unsafe file name"))?;
        let path = root.join(name);
        if !path.is_file() || path.metadata().ok().map(|m| m.len()) != file["size"].as_u64() {
            return Err(invalid(
                "Local files missing or incomplete. Finish downloading in qBittorrent first.",
            ));
        }
    }
    Ok(())
}

impl Migration {
    #[cfg(test)]
    pub(crate) fn into_source(self) -> Client {
        self.remote
    }

    pub(crate) fn preview(mut remote: Client) -> Result<Self, Failure> {
        if !local(remote.url()) {
            return Err(invalid(
                "Import requires a local qBittorrent and local files",
            ));
        }

        if !remote.is_open() {
            remote.login()?;
        }
        let categories = remote.get_json("torrents/categories")?;
        let queue: VecDeque<Value> = serde_json::from_value(remote.get_json("torrents/info")?)
            .map_err(|_| invalid("No torrent list"))?;
        let stop_path = if Api::parse(&remote.get_text("app/webapiVersion")?).stop_start() {
            "torrents/stop"
        } else {
            "torrents/pause"
        };
        Ok(Self {
            remote,
            stop_path,
            total: queue.len(),
            queue,
            copied: 0,
            skipped: 0,
            issues: Vec::new(),
            running: false,
            stop: false,
            categories,
        })
    }

    pub(crate) fn json(&self) -> Value {
        let sample: Vec<_> = self
            .queue
            .iter()
            .take(5)
            .map(|row| json!({"name":row["name"],"path":row["save_path"]}))
            .collect();
        json!({
            "total":self.total, "sample":sample, "running":self.running,
            "done":self.total-self.queue.len(), "copied":self.copied, "skipped":self.skipped,
            "issues":self.issues.len(), "last":self.issues.last(), "source":self.remote.url(),
            "report":self.issues.iter().take(100).cloned().collect::<Vec<_>>().join("\n"),
        })
    }

    fn copy(&mut self, native: &mut Client, item: &Value) -> Result<(), Failure> {
        let text = |key: &str| item[key].as_str().unwrap_or("");
        let hash = text("hash");
        if hash.len() != 40 || !hash.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(invalid("Invalid torrent ID"));
        }
        let save = text("save_path");
        folder(save)?;
        if !Path::new(save).is_dir() {
            return Err(invalid("Local download folder missing"));
        }
        let current = self
            .remote
            .get_json(&format!("torrents/info?hashes={hash}"))?;
        let live = &current[0];
        if live["hash"] != hash
            || live["save_path"] != save
            || live["progress"].as_f64() != Some(1.0)
        {
            return Err(invalid(
                "Changed or incomplete since preview. Preview again when complete.",
            ));
        }
        let files = self
            .remote
            .get_json(&format!("torrents/files?hash={hash}"))?;
        validate_files(Path::new(save), &files)?;
        let bytes = self.remote.export(hash)?;
        let info = metainfo::read(&bytes).map_err(|e| invalid(&e))?;
        if info.hash != hash {
            return Err(invalid("Exported hash differs from preview"));
        }
        let category = text("category");
        if !category.is_empty()
            && native
                .get_json("torrents/categories")?
                .get(category)
                .is_none()
        {
            let path = self.categories[category]["savePath"].as_str().unwrap_or("");
            if !path.is_empty() {
                folder(path)?;
            }
            native.post_form("torrents/createCategory", &[
                ("category", category),
                ("savePath", path),
            ])?;
        }
        let reply = native.post_multipart(
            "torrents/add",
            &[
                ("savepath", save),
                ("category", category),
                ("tags", text("tags")),
                ("stopped", "true"),
            ],
            &[("torrents", "export.torrent", &bytes)],
        )?;
        let answer: Value =
            serde_json::from_str(&reply).map_err(|_| invalid("Could not verify import"))?;
        if answer["added_torrent_ids"][0] != hash {
            return Err(invalid("Unexpected import ID. Check the stopped copy."));
        }
        let mut configure = || -> Result<(), Failure> {
            let actual = native.get_json(&format!("torrents/files?hash={hash}"))?;
            let layout = |rows: &Value| {
                rows.as_array()
                    .into_iter()
                    .flatten()
                    .map(|f| (f["index"].clone(), f["name"].clone(), f["size"].clone()))
                    .collect::<Vec<_>>()
            };
            if layout(&actual) != layout(&files) {
                return Err(invalid(
                    "File layout differs. Check renamed files in qBittorrent.",
                ));
            }
            for (priority, ids) in priorities(&files) {
                native.post_form("torrents/filePrio", &[
                    ("hash", hash),
                    ("id", &ids.join("|")),
                    ("priority", &priority.to_string()),
                ])?;
            }
            Ok(())
        };
        if let Err(problem) = configure() {
            native.post_form("torrents/delete", &[
                ("hashes", hash),
                ("deleteFiles", "false"),
            ])?;
            return Err(problem);
        }
        self.copied += 1;
        if self.stop {
            self.remote
                .post_form(self.stop_path, &[("hashes", hash)])
                .map_err(|_| {
                    invalid("Copied. Stop the original manually before starting this copy.")
                })?;
        }
        Ok(())
    }
}

impl Provider {
    pub(crate) fn import(&mut self, command: &Value) {
        let result = match command.as_str() {
            Some("preview") if matches!(self.client, Some(Client::Native(_))) => {
                self.migration = None;
                Migration::preview(Client::new(account(&self.settings)))
                    .map(|plan| self.migration = Some(plan))
            },
            Some("cancel") => {
                self.migration = None;
                Ok(())
            },
            Some(kind @ ("copy" | "move")) if self.connected => {
                if let Some(plan) = &mut self.migration
                    && !plan.running
                    && !plan.queue.is_empty()
                {
                    plan.running = true;
                    plan.stop = kind == "move";
                    Ok(())
                } else {
                    Err(invalid("Preview the import first"))
                }
            },
            _ => Err(invalid("Import requires Riptide’s native engine")),
        };
        if let Err(error) = result {
            self.notify("error", "Import unavailable".to_owned(), error.to_string());
        }
    }

    pub(crate) fn import_step(&mut self) {
        let (Some(plan), Some(client @ Client::Native(_))) =
            (&mut self.migration, &mut self.client)
        else {
            return;
        };
        if !plan.running
            || !self.connected
            || self.guard.as_ref().is_some_and(crate::vpn::Guard::holds)
        {
            return;
        }
        if let Some(row) = plan.queue.pop_front() {
            if row["hash"]
                .as_str()
                .is_some_and(|hash| self.data.torrents.contains_key(hash))
                || row["has_metadata"] == false
            {
                plan.skipped += 1;
            } else if let Err(e) = plan.copy(client, &row) {
                plan.issues.push(format!(
                    "{}: {e}",
                    row["name"].as_str().unwrap_or("Torrent")
                ));
            }
        }
        plan.running = !plan.queue.is_empty();
    }
}

/// qBittorrent's `torrents/files`, as the file indexes of each priority
/// other than normal (1): 0 skip, 6 high, 7 maximum.
fn priorities(files: &Value) -> BTreeMap<i64, Vec<String>> {
    let mut out: BTreeMap<i64, Vec<String>> = BTreeMap::new();
    for (position, file) in files.as_array().into_iter().flatten().enumerate() {
        let priority = file.get("priority").and_then(Value::as_i64).unwrap_or(1);
        if priority == 1 {
            continue;
        }
        let index = file
            .get("index")
            .and_then(Value::as_u64)
            .map_or(position.to_string(), |i| i.to_string());
        out.entry(priority).or_default().push(index);
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::migrate::{priorities, validate_files},
        serde_json::json,
    };

    #[test]
    fn migration_requires_complete_local_files() {
        let dir = std::env::temp_dir().join(format!("riptide-validate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let list = json!([{"name":"movie","size":3},{"name":"extra","priority":0}]);
        assert!(validate_files(&dir, &list).is_err());
        std::fs::write(dir.join("movie"), b"abc").unwrap();
        assert!(validate_files(&dir, &list).is_ok());
        assert!(validate_files(&dir, &json!([{"name":"../movie","size":3}])).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn priorities_other_than_normal_are_kept_by_index() {
        let files = json!([
            { "index": 0, "priority": 1 },
            { "index": 1, "priority": 0 },
            { "index": 2, "priority": 7 },
            { "priority": 0 },
        ]);
        let got = priorities(&files);
        assert_eq!(got.get(&0), Some(&vec!["1".to_owned(), "3".to_owned()]));
        assert_eq!(got.get(&7), Some(&vec!["2".to_owned()]));
        assert!(!got.contains_key(&1));
    }
}

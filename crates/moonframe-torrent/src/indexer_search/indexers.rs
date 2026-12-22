//! The indexers the user added and the searches made, kept in
//! `riptide-search.json` beside the VPN settings, readable by the user
//! alone: it holds the indexers' API keys, which no mod ever sees.

use {
    serde_json::{Value, json},
    std::{fs, path::PathBuf},
};

/// Searches remembered.
const HISTORY: usize = 20;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Indexer {
    pub id: u64,
    pub name: String,
    /// Without its key.
    pub url: String,
    pub key: String,
    pub enabled: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Saved {
    file: PathBuf,
    pub indexers: Vec<Indexer>,
    pub history: Vec<String>,
}

impl Saved {
    pub(crate) fn file() -> PathBuf {
        crate::vpn::file().with_file_name("riptide-search.json")
    }

    /// What `file` holds; nothing when it is missing or unreadable.
    pub(crate) fn load(file: PathBuf) -> Self {
        let value: Value = fs::read_to_string(&file)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let text = |item: &Value, key: &str| item[key].as_str().unwrap_or("").to_owned();
        let indexers = value["indexers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| {
                Some(Indexer {
                    id: item["id"].as_u64()?,
                    name: text(item, "name"),
                    url: text(item, "url"),
                    key: text(item, "key"),
                    enabled: item["enabled"].as_bool().unwrap_or(true),
                })
            })
            .collect();
        let history = value["history"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .take(HISTORY)
            .collect();
        Self {
            file,
            indexers,
            history,
        }
    }

    pub(crate) fn save(&self) -> Result<(), String> {
        if let Some(folder) = self.file.parent() {
            fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        }
        let indexers: Vec<Value> = self
            .indexers
            .iter()
            .map(|i| json!({ "id": i.id, "name": i.name, "url": i.url, "key": i.key, "enabled": i.enabled }))
            .collect();
        let text = serde_json::to_string_pretty(&json!({
            "indexers": indexers,
            "history": self.history,
        }))
        .map_err(|e| e.to_string())?;
        let temporary = self.file.with_extension("json.tmp");
        write_private(&temporary, &text)?;
        fs::rename(&temporary, &self.file).map_err(|e| e.to_string())
    }

    pub(crate) fn add(&mut self, name: &str, url: &str, key: String) -> Result<(), String> {
        let (url, typed) = super::torznab::split_key(url);
        let key = if key.is_empty() {
            typed
        } else {
            key
        };
        if !matches!(url.split_once("://"), Some(("http" | "https", rest)) if !rest.is_empty()) {
            return Err("Give the indexer's address, starting with http:// or https://".to_owned());
        }
        if key.is_empty() {
            return Err("Give the indexer's API key".to_owned());
        }
        let id = self.indexers.iter().map(|i| i.id).max().unwrap_or(0) + 1;
        let name = match name.trim() {
            "" => crate::format::tracker_name(&url),
            name => name.to_owned(),
        };
        self.indexers.push(Indexer {
            id,
            name,
            url,
            key,
            enabled: true,
        });
        Ok(())
    }

    /// Put `query` first in the history.
    pub(crate) fn remember(&mut self, query: &str) {
        self.history.retain(|q| q != query);
        self.history.insert(0, query.to_owned());
        self.history.truncate(HISTORY);
    }

    /// The indexers as shown: no key, and the address masked as a
    /// tracker's.
    pub(crate) fn json(&self) -> Value {
        self.indexers
            .iter()
            .map(|i| {
                json!({
                    "id": i.id,
                    "name": i.name,
                    "url": crate::format::mask_tracker(&i.url),
                    "enabled": i.enabled,
                })
            })
            .collect()
    }
}

#[cfg(unix)]
fn write_private(path: &PathBuf, text: &str) -> Result<(), String> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| e.to_string())?;
    file.write_all(text.as_bytes()).map_err(|e| e.to_string())
}

#[cfg(not(unix))]
fn write_private(path: &PathBuf, text: &str) -> Result<(), String> {
    fs::write(path, text).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn indexers_and_history_survive_a_save_and_keys_stay_out_of_the_page() {
        let folder = std::env::temp_dir().join(format!("riptide-search-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let file = folder.join("riptide-search.json");
        let mut saved = Saved::load(file.clone());
        assert!(saved.add("", "ftp://x", "k".to_owned()).is_err());
        assert!(saved.add("", "http://h:9696/1/api", String::new()).is_err());
        saved
            .add("", "http://h:9696/1/api?apikey=SECRET", String::new())
            .unwrap();
        saved.remember("debian");
        saved.remember("arch");
        saved.remember("debian");
        saved.save().unwrap();
        let again = Saved::load(file);
        assert_eq!(again.indexers, saved.indexers);
        assert_eq!(again.indexers[0].key, "SECRET");
        assert_eq!(again.indexers[0].url, "http://h:9696/1/api");
        assert_eq!(again.history, ["debian", "arch"]);
        assert!(!again.json().to_string().contains("SECRET"));
        let _ = fs::remove_dir_all(&folder);
    }
}

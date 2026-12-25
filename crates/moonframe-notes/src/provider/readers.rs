//! Who may read the vault, and what everyone else sees of it.
//!
//! With `[settings] readers`, only the mods it names may watch or run a live
//! block. `app.notes`, which every mod can read, then says no more than
//! whether the vault is there: a reader watches the whole summary instead,
//! as `{ watch = { id, kind = "summary" } }`.

use {
    super::{Provider, send},
    crate::digest,
    moonframe_providers::Handle,
    serde_json::{Value, json},
};

impl Provider {
    /// Whether `from`, or the mod that drew it, may read the vault's notes.
    fn may_read(&self, from: &str) -> bool {
        let owner = from.split('/').next().unwrap_or(from);
        (self.readers.as_ref()).is_none_or(|readers| readers.contains(owner))
    }

    /// Answers a message that reads the vault, whatever else it holds, from
    /// a mod that may not; whether it was one.
    pub(super) fn refuse_reader(&self, host: &Handle, from: &str, message: &Value) -> bool {
        let reads = message.get("watch").is_some() || message.get("live").is_some();
        if !reads || self.may_read(from) {
            return false;
        }
        let id = message["watch"]["id"].as_str().unwrap_or("view");
        let problem = format!("{from} may not read the vault (providers/notes [settings] readers)");
        send(
            host,
            from,
            json!({ "view": id, "data": { "error": problem } }),
        );
        true
    }

    fn summary(&self) -> Value {
        let Some(vault) = &self.vault else {
            return json!({ "available": false, "missing": self.missing_path(), "reason": self.reason.clone().unwrap_or_else(|| "no vault".to_string()) });
        };
        let Some(index) = vault.reader() else {
            return json!({ "available": false, "reason": "no index" });
        };
        let count = |folder: &str| index.count(folder).unwrap_or(0);
        let today = self.today();
        let import = self
            .import
            .lock()
            .ok()
            .map(|state| state.clone())
            .unwrap_or_default();
        json!({
            "available": true,
            "vault": { "path": vault.root().display().to_string(), "name": vault.root().file_name().map(|name| name.to_string_lossy().into_owned()) },
            "status": if self.indexing { "indexing" } else { "ready" },
            "counts": { "all": count(""), "notes": count("notes"), "wiki": count("wiki"), "briefings": count("briefings"), "raw": count("raw"), "journal": count("journal"), "files": index.file_count().unwrap_or(0) },
            "types": index.types(false).unwrap_or_default().into_iter().take(24).collect::<Vec<_>>(),
            "tags": index.tags().unwrap_or_default().into_iter().take(40).collect::<Vec<_>>(),
            "today": today,
            "today_path": format!("journal/{today}.md"),
            "import": if import.running || import.report.is_some() || import.error.is_some() {
                json!({ "running": import.running, "phase": import.phase, "done": import.done, "total": import.total, "report": import.report, "error": import.error })
            } else { Value::Null },
            "enhancing": self.enhancing(),
            "version": self.version,
        })
    }

    /// Publishes the summary, or what anyone may know of it, and sends the
    /// whole to the readers watching it.
    pub(super) fn publish(&mut self, host: &Handle) {
        let summary = self.summary();
        let line = summary.to_string();
        let hash = digest(&line);
        for view in self.views.values_mut() {
            if view.query["kind"] == "summary" && view.sent.as_ref() != Some(&hash) {
                view.sent = Some(hash.clone());
                send(
                    host,
                    &view.owner,
                    json!({ "view": view.id, "data": summary }),
                );
            }
        }
        let shown = match &self.readers {
            None => summary,
            Some(_) => json!({ "available": summary["available"], "status": summary["status"] }),
        };
        let line = shown.to_string();
        if self.published.as_ref() != Some(&line) {
            host.publish_json(&shown);
            self.published = Some(line);
        }
    }
}

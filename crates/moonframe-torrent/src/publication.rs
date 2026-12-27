//! The provider topic. Metadata is bounded as usual, and rows and checked
//! hashes cross to the UI as immutable virtual lists.
#[cfg(feature = "native")]
use crate::migrate;
use {
    crate::{Notice, Provider, format, model, now, options, qbit::Client, tools, view, vpn},
    moonframe_core::Data,
    moonframe_providers::Handle,
    serde_json::{Value, json},
};

impl Provider {
    pub(crate) fn snapshot(&self) -> Result<Data, moonframe_core::Error> {
        let mut built = self.built.borrow_mut();
        built.update(&self.data);
        let policies = self
            .policies
            .index(&self.data, self.choice.page == "trackers");
        let table = built.table(
            &self.data,
            &self.choice,
            &self.list,
            &self.checked,
            &policies,
        );
        let filters = built.filters(&self.data);
        let all = built.torrents();
        let selected = self
            .choice
            .selected
            .as_ref()
            .and_then(|hash| all.iter().find(|t| &t.hash == hash))
            .map(|torrent| {
                let mut out = json!({
                    "id": torrent.hash,
                    "name": torrent.name,
                    "general": view::general(torrent, now()),
                    "private": torrent.private == Some(true),
                    "ratio": format::ratio(torrent.ratio),
                    "seeded": format::duration(torrent.seeding_time),
                    "hit_and_run": policies.risk(torrent),
                    "stopped": torrent.activity() == model::Activity::Stopped,
                    "save_path":torrent.save_path,
                    "category": torrent.category,
                    "tags": torrent.tags,
                    "options": self.data.torrents.get(&torrent.hash).map(options::tab),
                });
                if let Some((hash, tab, rows)) = &self.details
                    && hash == &torrent.hash
                {
                    out[tab.as_str()] = rows.clone();
                }
                out["speed"] = self.stats_speed(&torrent.hash);
                out
            });
        #[cfg(feature = "native")]
        let migration = self.migration.as_ref().map(migrate::Migration::json);
        #[cfg(not(feature = "native"))]
        let migration = Value::Null;
        let name = self.client.as_ref().map_or("qBittorrent", Client::name);
        let url = self
            .client
            .as_ref()
            .map(|c| c.url().to_owned())
            .unwrap_or_default();
        let metadata = json!({
            "engine": {
                "kind": if name == "qBittorrent" { "qbittorrent" } else { "native" },
                "name": name,
                "version": self.version,
                "url": url,
                "connected": self.connected,
                "connecting":self.connecting(),
                "error": self.error,
            },
            "status": view::status(&self.data.server),
            "filters": filters,
            "choice": {
                "filter": { "kind": self.choice.filter_kind, "id": self.choice.filter_id },
                "query": self.choice.query,
                "sort": self.choice.sort.word(),
                "descending": self.choice.descending,
                "selected": self.choice.selected,
                "tab": self.choice.tab,
                "page": self.choice.page,
            },
            "selection":table.selection,
            "list": self.list.json(),
            "menu": self.menu_json(all),
            "shown": table.shown,
            "summary": table.summary,
            "action_error": self.action_error,
            "preferences":self.preferences,
            "settings": self.settings_json(),
            "add_stopped": self.adds_stopped(),
            "queueing":self.queueing,
            "total": all.len(),
            "selected": selected,
            "notices": self.notices.iter().map(Notice::json).collect::<Vec<_>>(),
            "vpn": self.guard.as_ref().map(vpn::Guard::json),
            "paused": self.pause.count(),
            "creating": self.creating.as_ref().map(tools::job_json),
            "migration":migration,
            "rss": if self.choice.page=="rss"{&self.rss}else{&Value::Null},
            "servers": if self.choice.page=="servers" {self.server_page()}else{Value::Null},
            "automation": if self.choice.page=="automation" {self.automation.page()}else{Value::Null},
            "desktop": self.desktop_json(),
            "statistics": self.stats_page(),
            "acted": { "seq": self.acted.0, "kind": self.acted.1 },
            "fixes": self.fixes.json(self.choice.page == "fixes"),
            "library": if self.choice.page == "library" { self.library.page(self.client.as_ref()) } else { Value::Null },
            "trackers": if self.choice.page == "trackers" { policies.page(all, &self.choice) } else { Value::Null },
        });
        let mut value = moonframe_providers::from_json(&metadata)?;
        if let Data::Map(map) = &mut value {
            map.insert("rows".into(), table.rows.into());
            map.insert("checked".into(), table.checked);
            let page =
                |name, data: fn(&Self) -> Data| (self.choice.page == name).then(|| data(self));
            map.insert(
                "search".into(),
                page("search", |p| p.search.page()).unwrap_or(Data::Nil),
            );
            map.insert(
                "log".into(),
                page("log", |p| p.engine_log.page()).unwrap_or(Data::Nil),
            );
        }
        Ok(value)
    }

    pub(crate) fn changed(&mut self) -> Result<Option<Data>, moonframe_core::Error> {
        let value = self.snapshot()?;
        if self.last.as_ref() == Some(&value) {
            return Ok(None);
        }
        self.last = Some(value.clone());
        Ok(Some(value))
    }

    pub(crate) fn publish(&mut self, host: &Handle) {
        match self.changed() {
            Ok(Some(value)) => host.publish(value),
            Ok(None) => {},
            Err(error) => host.fail(error.to_string()),
        }
    }
}

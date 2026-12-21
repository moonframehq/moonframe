//! Execute writer actions after applying the guard and cross-seed policy.
use {
    crate::{Provider, actions, qbit::Failure, tools, vpn},
    serde_json::{Value, json},
    std::time::Instant,
};

impl Provider {
    /// Only a control for the current selection can resolve its batch.
    /// Reject stale dialogs instead of applying them to a different set.
    pub(crate) fn expand_batch(&self, message: &mut Value) -> bool {
        for key in [
            "start",
            "stop",
            "recheck",
            "reannounce",
            "tags",
            "set_category",
            "remove",
            "manage",
            "options",
            "queue",
        ] {
            let Some(value) = message.get_mut(key) else {
                continue;
            };
            let target = if value.get("hashes").is_some() {
                &mut value["hashes"]
            } else {
                value
            };
            let Some(token) = target.get("batch") else {
                continue;
            };
            let Some(token) = crate::gate::whole(token) else {
                return false;
            };
            let built = self.built.borrow();
            let Some(hashes) = built.batch(u64::from(token)) else {
                return false;
            };
            *target = json!(hashes);
        }
        true
    }

    pub(crate) fn visible_hashes(&self, only_checked: bool) -> std::collections::BTreeSet<String> {
        let mut built = self.built.borrow_mut();
        built.update(&self.data);
        built
            .torrents()
            .iter()
            .filter(|row| {
                (!only_checked || self.checked.contains(&row.hash))
                    && crate::view::shown(&self.data, &self.choice, row)
            })
            .map(|row| row.hash.clone())
            .collect()
    }

    /// A keyboard or menu command has no explicit hashes. Apply it to the
    /// same visible selection as the toolbar, never to hidden checkmarks.
    pub(crate) fn bulk_action(&self, mut message: Value) -> Value {
        if !self.checked.is_empty() {
            for key in ["start", "stop", "recheck", "reannounce"] {
                if message[key] == true {
                    message[key] = json!(self.visible_hashes(true));
                    break;
                }
            }
        }
        message
    }

    pub(crate) fn act(&mut self, action: &actions::Action) -> bool {
        // The kill switch holds: what is added stays stopped, nothing starts.
        let holds = self.guard.as_ref().is_some_and(vpn::Guard::holds);
        // A cross-seed's folder is the matched torrent's, found here.
        let crossed;
        let action = match action {
            actions::Action::Add(add) if !add.cross_from.is_empty() => {
                if holds {
                    // Added stopped, it would skip its check: started later,
                    // it could download over the other torrent's files.
                    self.notify(
                        "error",
                        "Not cross-seeded".to_owned(),
                        "The VPN is down: cross-seed once it is back".to_owned(),
                    );
                    return false;
                }
                match tools::cross_folder(&add.files, &add.cross_from, &self.data) {
                    Ok(folder) => {
                        // Only the checked .torrent goes in that folder: no
                        // links, no skipped check, whatever else came with it.
                        crossed = actions::Action::Add(actions::Add {
                            files: add.files.clone(),
                            category: add.category.clone(),
                            tags: add.tags.clone(),
                            save_path: folder,
                            cross_seed: true,
                            ..actions::Add::default()
                        });
                        &crossed
                    },
                    Err(problem) => {
                        self.notify("error", "Not cross-seeded".to_owned(), problem);
                        return false;
                    },
                }
            },
            _ => action,
        };
        let held;
        let action = match action {
            actions::Action::Start(_)
            | actions::Action::Recheck(_)
            | actions::Action::Reannounce(_)
                if holds =>
            {
                self.notify(
                    "error",
                    "The VPN is down".to_owned(),
                    "Torrents stay stopped until it is back".to_owned(),
                );
                return false;
            },
            actions::Action::Add(add)
                if holds
                    && add
                        .links
                        .iter()
                        .any(|link| !link.to_ascii_lowercase().starts_with("magnet:")) =>
            {
                self.notify(
                    "error",
                    "VPN unavailable".to_owned(),
                    "URL downloads must wait for the VPN".to_owned(),
                );
                return false;
            },
            actions::Action::Add(add) if holds && (!add.stopped || add.cross_seed) => {
                held = actions::Action::Add(actions::Add {
                    stopped: true,
                    cross_seed: false,
                    ..add.clone()
                });
                &held
            },
            _ => action,
        };
        let result = match &mut self.client {
            Some(client) if self.connected => actions::run(client, self.api, action),
            _ => Err(Failure::Network("not connected".to_owned())),
        };
        if let (Ok(_), actions::Action::Add(add)) = (&result, action)
            && add.cross_seed
        {
            let now = Instant::now();
            self.cross_seeds.extend(
                tools::hashes(&add.files)
                    .into_iter()
                    .map(|hash| (hash, now)),
            );
        }
        let (level, title, body) = match result {
            Ok(done) => ("success", done, self.subject(action)),
            Err(failure) => ("error", "That didn't work".to_owned(), failure.to_string()),
        };
        if let actions::Action::Remove { hashes, .. } = action
            && level == "success"
            && self
                .choice
                .selected
                .as_ref()
                .is_some_and(|hash| hashes.contains(hash))
        {
            self.choice.selected = None;
        }
        if level == "success"
            && let Some(guard) = &mut self.guard
            && let actions::Action::Stop(ids) | actions::Action::Remove { hashes: ids, .. } = action
        {
            guard.forget(ids);
        }
        self.notify(level, title, body);
        level == "success"
    }

    /// The torrent an action was about, by name, for its notice.
    fn subject(&self, action: &actions::Action) -> String {
        let hashes = match action {
            actions::Action::Start(h)
            | actions::Action::Stop(h)
            | actions::Action::Reannounce(h)
            | actions::Action::Recheck(h)
            | actions::Action::Remove { hashes: h, .. }
            | actions::Action::Category { hashes: h, .. }
            | actions::Action::Tags { hashes: h, .. } => h.clone(),
            actions::Action::FilePriority { hash, .. } => vec![hash.clone()],
            actions::Action::Add(add) => return add.category.clone(),
            actions::Action::ToggleAltSpeeds => return String::new(),
        };
        let names: Vec<String> = hashes
            .iter()
            .filter_map(|hash| self.data.torrents.get(hash))
            .filter_map(|fields| {
                fields
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .collect();
        match names.as_slice() {
            [] => String::new(),
            [one] => one.clone(),
            [first, rest @ ..] => format!("{first} and {} more", rest.len()),
        }
    }
}

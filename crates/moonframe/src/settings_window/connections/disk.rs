//! How much disk space each connection takes: asked of its service once its
//! rows show, as that may walk a whole archive.

use {super::*, moonframe_packages::space::in_words};

#[derive(Default)]
pub(super) struct Disk {
    /// In bytes, as last measured; none where the service can't tell.
    taken: HashMap<Key, Option<u64>>,
    /// The services being measured, and whether to measure each again after.
    measuring: HashMap<String, bool>,
    /// Add has the window, which shows none of it.
    pub(super) hidden: bool,
}

impl ConnectionsPage {
    /// Measures what the user added of `service`; what was measured before
    /// shows meanwhile.
    pub(super) fn measure(&mut self, service: String, cx: &mut Context<Self>) {
        if let Some(again) = self.disk.measuring.get_mut(&service) {
            *again = true;
            return;
        }
        let keys: Vec<Key> = added(&self.listed)
            .map(|(key, _)| key)
            .filter(|key| key.0 == service)
            .collect();
        if keys.is_empty() {
            return;
        }
        self.disk.measuring.insert(service.clone(), false);
        let connections = self.connections.clone();
        self.on_thread(
            move || {
                (keys.into_iter())
                    .map(|key| {
                        let taken = connections.disk(&key.0, &key.1);
                        (key, taken)
                    })
                    .collect::<Vec<_>>()
            },
            move |this, measured, cx| {
                let again = this.disk.measuring.remove(&service).unwrap_or_default();
                let before = this.disk_words();
                for (key, taken) in measured.into_iter().flatten() {
                    this.disk.taken.insert(key, taken);
                }
                if !this.disk.hidden && this.disk_words() != before {
                    cx.notify();
                }
                if again {
                    this.measure(service, cx);
                }
            },
            cx,
        );
    }

    /// What the one that shows takes, in words.
    pub(super) fn disk_words(&self) -> String {
        let taken = (self.selected.as_ref()).and_then(|key| self.disk.taken.get(key));
        match taken {
            None => "Measuring…".to_owned(),
            Some(None) => "Not known".to_owned(),
            Some(Some(bytes)) => in_words(*bytes),
        }
    }
}

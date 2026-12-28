//! Reading the connections: each service on its own, so a slow one holds up
//! only its own rows.

use {super::*, std::time::Duration};

/// How long the first read may take before the list says it goes on.
const SLOW: Duration = Duration::from_millis(500);

impl ConnectionsPage {
    /// Asks every service, on threads, as any may take its time. The window
    /// does as the page shows.
    pub(in crate::settings_window) fn read(&mut self, cx: &mut Context<Self>) {
        let services = self.connections.names();
        if services != self.services {
            self.services = services;
            self.listed
                .retain(|listed| self.services.contains(&listed.service));
            self.settle();
            cx.notify();
        }
        for service in self.services.clone() {
            self.read_one(service, cx);
        }
    }

    fn read_one(&mut self, service: String, cx: &mut Context<Self>) {
        if let Some(again) = self.reading.get_mut(&service) {
            *again = true;
            return;
        }
        self.reading.insert(service.clone(), false);
        let (connections, name) = (self.connections.clone(), service.clone());
        self.on_thread(
            move || connections.one(&name),
            move |this, read, cx| {
                let again = this.reading.remove(&service).unwrap_or_default();
                if let Some(read) = read.flatten() {
                    this.show(read, !again && !this.busy, cx);
                }
                if again {
                    this.read_one(service, cx);
                } else {
                    this.measure(service, cx);
                }
                this.look_elsewhere(cx);
            },
            cx,
        );
    }

    /// Takes what a service answered. `latest` says it was asked after the
    /// last act was done; before that a switch keeps where the user put it.
    fn show(&mut self, mut read: Listed, latest: bool, cx: &mut Context<Self>) {
        // It left while it was asked.
        if !self.services.contains(&read.service) {
            return;
        }
        if let Some((key, act)) = self.turned.take_if(|(key, _)| key.0 == read.service)
            && !latest
        {
            turn(std::slice::from_mut(&mut read), &key, &act);
            self.turned = Some((key, act));
        }
        let place = (self.listed.iter()).position(|listed| listed.service == read.service);
        match place {
            Some(place) if self.listed[place].connections == read.connections => return,
            Some(place) => self.listed[place] = read,
            None => self.listed.push(read),
        }
        let services = &self.services;
        self.listed
            .sort_by_key(|listed| services.iter().position(|name| *name == listed.service));
        self.settle();
        cx.notify();
    }

    /// Keeps what is selected, also while its service can't be read, or
    /// selects the first there is.
    fn settle(&mut self) {
        let service = (self.selected.as_ref())
            .and_then(|(service, _)| self.listed.iter().find(|listed| listed.service == *service));
        let unread = service.is_some_and(|service| service.connections.is_err());
        if !unread && self.shown().is_none() {
            self.selected = self.first();
            self.confirm = false;
        }
        if unread {
            self.confirm = false;
        }
    }

    /// The first connection, once every service before its own answered: one
    /// that came earlier would show, then give way under the pointer.
    fn first(&self) -> Option<Key> {
        for service in &self.services {
            let listed = self
                .listed
                .iter()
                .find(|listed| listed.service == *service)?;
            if let Some((key, _)) = added(std::slice::from_ref(listed)).next() {
                return Some(key);
            }
        }
        None
    }

    pub(super) fn shown(&self) -> Option<&Connection> {
        let selected = self.selected.as_ref()?;
        added(&self.listed)
            .find(|(key, _)| key == selected)
            .map(|(_, connection)| connection)
    }

    /// Whether a service has yet to answer for the first time.
    pub(super) fn unanswered(&self) -> bool {
        self.listed.len() < self.services.len()
    }

    /// Says the first read is slow, if it still goes on by then.
    pub(super) fn say_if_slow(cx: &Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SLOW).await;
            let _ = this.update(cx, |this, cx| {
                this.slow = true;
                if this.unanswered() {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Shows a switch where the user put it, before its service answers;
    /// false when `act` is of no switch.
    pub(super) fn turned(&mut self, key: &Key, act: &Act) -> bool {
        let turned = turn(&mut self.listed, key, act);
        if turned {
            self.turned = Some((key.clone(), act.clone()));
        }
        turned
    }

    /// Puts a switch back, as what it asked failed.
    pub(super) fn turn_back(&mut self) {
        let Some((key, act)) = self.turned.take() else {
            return;
        };
        let back = match act {
            Act::Turn(on) => Act::Turn(!on),
            Act::Allow { who, allowed } => Act::Allow {
                who,
                allowed: !allowed,
            },
            _ => return,
        };
        turn(&mut self.listed, &key, &back);
    }
}

/// Does to `listed` what the switch `act` is of asks; false for any other act.
fn turn(listed: &mut [Listed], (service, id): &Key, act: &Act) -> bool {
    let connection = (listed.iter_mut())
        .filter(|listed| listed.service == *service)
        .flat_map(|listed| listed.connections.iter_mut().flatten())
        .find(|connection| connection.id == *id);
    let Some(connection) = connection else {
        return false;
    };
    match act {
        Act::Turn(on) => connection.on = Some(*on),
        Act::Allow { who, allowed } => {
            let Some(reader) = (connection.readers.iter_mut()).find(|reader| reader.who == *who)
            else {
                return false;
            };
            reader.allowed = *allowed;
        },
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests;

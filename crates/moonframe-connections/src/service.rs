//! The app's services, and who hears when one of them changed.

use {
    crate::{Act, Connection, ask::Asking},
    std::sync::{
        Arc, LazyLock, Mutex, MutexGuard, PoisonError, Weak,
        atomic::{AtomicU64, Ordering},
    },
};

/// Where connections come from. Its calls may take long (a server, the
/// system's own question), so they are never made on the main thread.
pub trait Service: Send + Sync + 'static {
    fn connections(&self) -> Result<Vec<Connection>, String>;
    /// An error says why not, in words for the user.
    fn act(&self, id: &str, act: Act) -> Result<(), String>;
    /// Lists tools on request or changes their permissions in native Settings.
    fn configure_tools(
        &self,
        _id: &str,
        _binding: &str,
        _action: crate::ToolAction,
    ) -> Result<(), String> {
        Err("This connection has no tool settings.".to_owned())
    }
    /// Whether other apps on this computer have some it could import, which
    /// the app's own page of what can be added lists.
    fn importable(&self) -> bool {
        false
    }
    /// How much of this computer's disk the connection `id` takes, in bytes;
    /// nothing if that can't be told. It may walk many files.
    fn disk(&self, _id: &str) -> Option<u64> {
        None
    }
}

/// What one service has, or why that is not known.
#[derive(Clone, Debug)]
pub struct Listed {
    pub service: String,
    pub connections: Result<Vec<Connection>, String>,
}

type Heard = Arc<dyn Fn() + Send + Sync>;
type Identify = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

struct Entry {
    number: u64,
    name: String,
    service: Arc<dyn Service>,
}

#[derive(Default)]
pub(crate) struct Inner {
    services: Mutex<Vec<Entry>>,
    watchers: Mutex<Vec<(u64, Heard)>>,
    next: AtomicU64,
    identify: Mutex<Option<Identify>>,
    pub asking: Mutex<Asking>,
}

impl Inner {
    pub fn number(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed)
    }

    pub fn changed(&self) {
        // Called with no lock held: a watcher may ask for the list.
        let watchers: Vec<Heard> = lock(&self.watchers)
            .iter()
            .map(|(_, heard)| Arc::clone(heard))
            .collect();
        for heard in watchers {
            heard();
        }
    }
}

pub(crate) fn lock<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The services of an app. Clones are the same list.
#[derive(Clone, Default)]
pub struct Connections(pub(crate) Arc<Inner>);

/// The list of the app this process runs.
pub fn shared() -> &'static Connections {
    static SHARED: LazyLock<Connections> = LazyLock::new(Connections::default);
    &SHARED
}

impl Connections {
    /// Adds a service under `name`, in place of one that had it, for as long
    /// as what it returns is kept.
    #[must_use = "the service leaves when this is dropped"]
    pub fn add(&self, name: &str, service: impl Service) -> Added {
        let number = self.0.number();
        {
            let mut services = lock(&self.0.services);
            services.retain(|entry| entry.name != name);
            services.push(Entry {
                number,
                name: name.to_owned(),
                service: Arc::new(service),
            });
        }
        self.0.changed();
        Added {
            number,
            inner: Arc::downgrade(&self.0),
        }
    }

    /// How the app tells its parts apart when a name can be used again: what
    /// `identify` returns must differ for a later part of the same name, and
    /// is nothing for a name that has no part. It may read the disk.
    pub fn identify_parts(
        &self,
        identify: impl Fn(&str) -> Option<String> + Send + Sync + 'static,
    ) {
        *lock(&self.0.identify) = Some(Arc::new(identify));
    }

    /// Which part has `name` now. A service keeps this with the user's yes,
    /// and asks again once it differs. In an app that never said
    /// ([`Self::identify_parts`]) it is the name.
    pub fn identity(&self, name: &str) -> Option<String> {
        let identify = lock(&self.0.identify).clone();
        match identify {
            Some(identify) => identify(name),
            None => Some(name.to_owned()),
        }
    }

    pub fn is_empty(&self) -> bool {
        lock(&self.0.services).is_empty()
    }

    /// Every service's connections, in the order they were added; waits for
    /// each.
    pub fn list(&self) -> Vec<Listed> {
        let services: Vec<_> = lock(&self.0.services)
            .iter()
            .map(|entry| (entry.name.clone(), Arc::clone(&entry.service)))
            .collect();
        services
            .into_iter()
            .map(|(name, service)| Listed {
                service: name,
                connections: service.connections(),
            })
            .collect()
    }

    /// The names of the services, in the order they were added.
    pub fn names(&self) -> Vec<String> {
        let services = lock(&self.0.services);
        services.iter().map(|entry| entry.name.clone()).collect()
    }

    /// The connections of `service` alone, if it is there; waits for it.
    pub fn one(&self, service: &str) -> Option<Listed> {
        let found = self.service(service)?;
        Some(Listed {
            service: service.to_owned(),
            connections: found.connections(),
        })
    }

    /// Whether a service has some to import from other apps; waits for each.
    pub fn importable(&self) -> bool {
        // Asked with no lock held, as a service may take its time.
        let services: Vec<_> = lock(&self.0.services)
            .iter()
            .map(|entry| Arc::clone(&entry.service))
            .collect();
        services.iter().any(|service| service.importable())
    }

    fn service(&self, name: &str) -> Option<Arc<dyn Service>> {
        let services = lock(&self.0.services);
        let entry = services.iter().find(|entry| entry.name == name)?;
        Some(Arc::clone(&entry.service))
    }

    /// Does `act` to the connection `id` of `service`, and waits for it.
    pub fn act(&self, service: &str, id: &str, act: Act) -> Result<(), String> {
        self.service(service)
            .ok_or_else(|| "this connection is not here any more".to_owned())?
            .act(id, act)
    }

    pub fn configure_tools(
        &self,
        service: &str,
        id: &str,
        binding: &str,
        action: crate::ToolAction,
    ) -> Result<(), String> {
        self.service(service)
            .ok_or("This connection is no longer available.")?
            .configure_tools(id, binding, action)
    }

    /// How much disk space the connection `id` of `service` takes, in bytes,
    /// if it can tell; waits for it.
    pub fn disk(&self, service: &str, id: &str) -> Option<u64> {
        self.service(service)?.disk(id)
    }

    /// A service says so when what [`Self::list`] gives would differ.
    pub fn changed(&self) {
        self.0.changed();
    }

    /// Calls `heard` at each change, on whichever thread made it. It must
    /// only wake something: the service that changed may be waiting on it.
    #[must_use = "it hears nothing once this is dropped"]
    pub fn watch(&self, heard: impl Fn() + Send + Sync + 'static) -> Watching {
        let number = self.0.number();
        lock(&self.0.watchers).push((number, Arc::new(heard)));
        Watching {
            number,
            inner: Arc::downgrade(&self.0),
        }
    }
}

/// Keeps a service in the list.
pub struct Added {
    number: u64,
    inner: Weak<Inner>,
}

impl Added {
    /// Keeps it there until the app ends.
    pub fn forever(mut self) {
        self.inner = Weak::new();
    }
}

impl Drop for Added {
    fn drop(&mut self) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        // Dropped after the lock: a service may add or watch as it ends.
        let gone: Vec<Entry> = lock(&inner.services)
            .extract_if(.., |entry| entry.number == self.number)
            .collect();
        if !gone.is_empty() {
            inner.changed();
        }
    }
}

/// Keeps a watcher hearing.
pub struct Watching {
    number: u64,
    inner: Weak<Inner>,
}

impl Drop for Watching {
    fn drop(&mut self) {
        if let Some(inner) = self.inner.upgrade() {
            lock(&inner.watchers).retain(|(number, _)| *number != self.number);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, crate::State};

    #[test]
    fn a_part_is_its_name_until_the_app_tells_them_apart() {
        let connections = Connections::default();
        assert_eq!(connections.identity("a").as_deref(), Some("a"));
        connections.identify_parts(|name| (name == "a").then(|| "a, the second".to_owned()));
        assert_eq!(connections.identity("a").as_deref(), Some("a, the second"));
        assert_eq!(connections.identity("b"), None);
    }

    /// One connection, whose state the user's acts change.
    struct One(Mutex<State>);

    impl Service for One {
        fn connections(&self) -> Result<Vec<Connection>, String> {
            Ok(vec![Connection {
                state: lock(&self.0).clone(),
                ..Connection::new("one", "mail", "Mail")
            }])
        }

        fn act(&self, id: &str, act: Act) -> Result<(), String> {
            assert_eq!(id, "one");
            *lock(&self.0) = match act {
                Act::Connect => State::Connected,
                _ => return Err("cannot".to_owned()),
            };
            Ok(())
        }
    }

    fn one() -> One {
        One(Mutex::new(State::Available))
    }

    fn states(connections: &Connections) -> Vec<State> {
        connections
            .list()
            .into_iter()
            .flat_map(|listed| listed.connections.unwrap())
            .map(|connection| connection.state)
            .collect()
    }

    #[test]
    fn acts_reach_the_service_they_name() {
        let connections = Connections::default();
        let _first = connections.add("first", one());
        let _second = connections.add("second", one());
        connections.act("second", "one", Act::Connect).unwrap();
        assert_eq!(states(&connections), [State::Available, State::Connected]);
        assert_eq!(connections.names(), ["first", "second"]);
        let one = connections.one("second").unwrap().connections.unwrap();
        assert_eq!(one[0].state, State::Connected);
        assert!(connections.one("third").is_none());
        assert!(connections.act("second", "one", Act::SignIn).is_err());
        assert!(connections.act("third", "one", Act::Connect).is_err());
    }

    #[test]
    fn a_service_started_again_takes_its_place_and_the_old_one_leaves_it() {
        let connections = Connections::default();
        let old = connections.add("mail", one());
        connections.act("mail", "one", Act::Connect).unwrap();
        let new = connections.add("mail", one());
        assert_eq!(states(&connections), [State::Available]);
        drop(old);
        assert!(!connections.is_empty(), "the new one stays");
        drop(new);
        assert!(connections.is_empty());
        connections.add("mail", one()).forever();
        assert!(!connections.is_empty());
    }

    #[test]
    fn a_watcher_hears_until_it_is_dropped_and_may_ask_for_the_list() {
        let connections = Connections::default();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let (told, asked) = (Arc::clone(&heard), connections.clone());
        let watching = connections.watch(move || lock(&told).push(asked.list().len()));
        let added = connections.add("mail", one());
        connections.changed();
        drop(added);
        drop(watching);
        connections.changed();
        assert_eq!(*lock(&heard), [1, 1, 0]);
    }
}

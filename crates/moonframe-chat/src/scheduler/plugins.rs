//! The service as the `jobs` provider uses it: the same process and folder,
//! whether or not the user enabled schedules for chats. What it asks, only
//! the operator may, and no agent holds that credential.
use {
    super::*,
    std::sync::{Mutex, PoisonError},
};

/// There once a plugin had a job: until then the service isn't started for it.
const USED: &str = "jobs";

fn unknown(reply: &Result<V>) -> bool {
    matches!(reply, Err(e) if e.to_string().ends_with("unsupported"))
}

impl Home {
    pub(crate) fn has_jobs(&self) -> bool {
        self.dir.join(USED).is_file()
    }

    /// Asks the service `operation`, one of its `jobs_*`, starting it if it
    /// is not running. Chats' schedules stay as they are, enabled or not.
    pub(crate) fn jobs(&self, operation: &str, args: &V) -> Result<V> {
        self.prepare()?;
        if !self.has_jobs() {
            save(&self.dir.join(USED), "1")?;
        }
        self.current(operation, args)
    }

    /// Asks this version's service: one an older version of the app started,
    /// and left running, does not know `operation` and is replaced.
    fn current(&self, operation: &str, args: &V) -> Result<V> {
        static ONE: Mutex<()> = Mutex::new(());
        let reply = self.admin(operation, args.clone());
        if !unknown(&reply) {
            return reply;
        }
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        // Another thread may have replaced it meanwhile.
        let reply = self.admin(operation, args.clone());
        if !unknown(&reply) {
            return reply;
        }
        self.replace_service()?;
        self.admin(operation, args.clone())
    }

    /// Tells the service of plugins' streams. Replacing it ends the schedule
    /// tools of the chats that run, so without a stream an old one stays.
    #[cfg(feature = "events")]
    pub(super) fn tell_streams(&self, operation: &str, args: &V) -> Result<V> {
        if !args["streams"].as_array().is_some_and(Vec::is_empty) {
            return self.current(operation, args);
        }
        let reply = self.admin(operation, args.clone());
        if unknown(&reply) {
            return Ok(json!({ "watched": [] }));
        }
        reply
    }
}

#[cfg(all(test, feature = "events"))]
#[allow(clippy::unwrap_used)]
#[test]
fn an_older_service_stays_while_no_plugin_publishes() {
    use std::{
        io::{BufRead as _, BufReader, Write as _},
        os::unix::net::UnixListener,
    };
    let folder = tempfile::tempdir_in("/tmp").unwrap();
    let home = Home::new(&folder.path().join("a.json")).unwrap();
    fs::create_dir_all(&home.dir).unwrap();
    save(&home.dir.join("operator"), "key").unwrap();
    let service = UnixListener::bind(home.dir.join("s")).unwrap();
    let old = thread::spawn(move || {
        let (mut socket, _) = service.accept().unwrap();
        let lines = BufReader::new(socket.try_clone().unwrap()).lines();
        assert_eq!(lines.take(2).count(), 2);
        let refusal = json!({"ok":false,"error":{"code":"unsupported","message":"unsupported"}});
        writeln!(socket, "{refusal}").unwrap();
    });
    let reply = home.tell_streams("streams", &json!({"streams":[]}));
    assert_eq!(reply.unwrap(), json!({"watched":[]}));
    old.join().unwrap();
}

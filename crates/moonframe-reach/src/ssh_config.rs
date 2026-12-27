//! The computers `~/.ssh/config` names. Only names are read: `ssh` itself
//! reads the rest as it connects.

use std::{
    fs,
    path::{Path, PathBuf},
};

/// How many files deep `Include` is followed, the most of them that are read,
/// and the largest, in bytes.
const DEEP: usize = 4;
const FILES: usize = 64;
const LARGEST: u64 = 1 << 20;

/// Hosts that serve Git and have no shell.
const FORGES: &[&str] = &[
    // keep-sorted start
    "bitbucket.org",
    "codeberg.org",
    "git.sr.ht",
    "github.com",
    "gitlab.com",
    "ssh.dev.azure.com",
    "ssh.github.com",
    // keep-sorted end
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Host {
    pub(crate) alias: String,
    /// Its `HostName`, if that is said beside it.
    pub(crate) address: Option<String>,
    /// Its `User`, likewise.
    pub(crate) user: Option<String>,
}

impl Host {
    /// Whether `target`, `[user@]host`, is surely this same account: another
    /// user of one computer has chats of their own.
    pub(crate) fn is(&self, target: &str) -> bool {
        if target == self.alias {
            return true;
        }
        let (user, host) = target
            .rsplit_once('@')
            .map_or((None, target), |(user, host)| (Some(user), host));
        let same = host == self.alias || Some(host) == self.address.as_deref();
        same && user == self.user.as_deref()
    }
}

pub(crate) fn hosts(home: Option<&Path>) -> Vec<Host> {
    let Some(home) = home else {
        return Vec::new();
    };
    let mut read = Read {
        home,
        left: FILES,
        hosts: Vec::new(),
    };
    read.file(&home.join(".ssh/config"), DEEP);
    let forge = |name: &str| FORGES.contains(&name.to_ascii_lowercase().as_str());
    read.hosts
        .retain(|host| !forge(&host.alias) && !host.address.as_deref().is_some_and(forge));
    read.hosts
}

struct Read<'a> {
    home: &'a Path,
    left: usize,
    hosts: Vec<Host>,
}

impl Read<'_> {
    fn file(&mut self, path: &Path, deep: usize) {
        let plain = |about: fs::Metadata| about.is_file() && about.len() <= LARGEST;
        if self.left == 0 || !fs::metadata(path).is_ok_and(plain) {
            return;
        }
        self.left -= 1;
        let Ok(text) = fs::read_to_string(path) else {
            return;
        };
        // Where the hosts of the block it is in begin.
        let mut block = self.hosts.len();
        for line in text.lines() {
            let Some((key, value)) = setting(line) else {
                continue;
            };
            match key.to_ascii_lowercase().as_str() {
                "host" => {
                    block = self.hosts.len();
                    for alias in words(value) {
                        self.add(alias);
                    }
                },
                "match" => block = self.hosts.len(),
                "hostname" => {
                    for host in &mut self.hosts[block..] {
                        // `%h` is the alias itself.
                        let address = value.trim_matches('"').replace("%h", &host.alias);
                        host.address.get_or_insert(address);
                    }
                },
                "user" => {
                    for host in &mut self.hosts[block..] {
                        let user = value.trim_matches('"').to_owned();
                        host.user.get_or_insert(user);
                    }
                },
                "include" if deep > 0 => {
                    for pattern in words(value) {
                        for path in self.included(pattern) {
                            self.file(&path, deep - 1);
                        }
                    }
                    block = self.hosts.len();
                },
                _ => {},
            }
        }
    }

    fn add(&mut self, alias: &str) {
        // A pattern is no computer, and what starts with a dash is an option.
        let plain = |c: char| c.is_ascii_alphanumeric() || "._-@".contains(c);
        let named = !alias.starts_with('-') && alias.chars().all(plain);
        if named && !self.hosts.iter().any(|host| host.alias == alias) {
            self.hosts.push(Host {
                alias: alias.to_owned(),
                address: None,
                user: None,
            });
        }
    }

    /// The files `pattern` names; a `*` may be in the last part of it.
    fn included(&self, pattern: &str) -> Vec<PathBuf> {
        let path = match pattern.strip_prefix("~/") {
            Some(rest) => self.home.join(rest),
            None => self.home.join(".ssh").join(pattern),
        };
        let name = path.file_name().and_then(|name| name.to_str());
        let Some((start, end)) = name.and_then(|name| name.split_once('*')) else {
            return vec![path];
        };
        let folder = path.parent().map(fs::read_dir);
        let entries = folder.into_iter().flatten().flatten().flatten();
        let mut found: Vec<PathBuf> = entries
            .filter(|entry| {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                name.len() >= start.len() + end.len()
                    && name.starts_with(start)
                    && name.ends_with(end)
            })
            .map(|entry| entry.path())
            .collect();
        found.sort();
        found
    }
}

/// `Key value` or `Key=value`; nothing for a comment.
fn setting(line: &str) -> Option<(&str, &str)> {
    let line = line.trim();
    if line.starts_with('#') {
        return None;
    }
    let (key, value) = line.split_once(|c: char| c.is_whitespace() || c == '=')?;
    let value = value.trim_start_matches(|c: char| c.is_whitespace() || c == '=');
    (!value.is_empty()).then_some((key, value))
}

fn words(value: &str) -> impl Iterator<Item = &str> {
    value.split_whitespace().map(|word| word.trim_matches('"'))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_computers_named_are_found_and_forges_and_patterns_are_not() {
        let home = tempfile::tempdir().unwrap();
        let ssh = home.path().join(".ssh");
        fs::create_dir_all(ssh.join("more")).unwrap();
        let config = "Include more/*.conf\n# Host commented\nHost box  \"tower\"\n  \
                      HostName 10.0.0.2\n  User sam\nHost *\n  User me\nHost github.com\nHost work\n  \
                      HostName=github.com\nMatch host x\n  HostName no.where\nhost=last\nHost \
                      -oProxyCommand=x !no 10.*\n";
        fs::write(ssh.join("config"), config).unwrap();
        fs::write(ssh.join("more/a.conf"), "Host orb\n  HostName 127.0.0.1\n").unwrap();
        fs::write(ssh.join("more/b.txt"), "Host unread\n").unwrap();
        let found = hosts(Some(home.path()));
        let names: Vec<&str> = found.iter().map(|host| host.alias.as_str()).collect();
        assert_eq!(names, ["orb", "box", "tower", "last"]);
        assert_eq!(found[1].address.as_deref(), Some("10.0.0.2"));
        assert_eq!(found[1].user.as_deref(), Some("sam"));
        assert_eq!((&found[3].address, &found[3].user), (&None, &None));
        assert_eq!(hosts(None), []);
    }

    #[test]
    fn another_account_of_one_computer_is_another() {
        let host = |user: Option<&str>| Host {
            alias: "box".to_owned(),
            address: Some("server.example".to_owned()),
            user: user.map(str::to_owned),
        };
        let alice = host(Some("alice"));
        assert!(alice.is("box") && alice.is("alice@server.example") && alice.is("alice@box"));
        assert!(!alice.is("bob@server.example") && !alice.is("bob@box"));
        // Whose it is there is not said, so they may differ.
        assert!(!alice.is("server.example") && !host(None).is("bob@server.example"));
        assert!(host(None).is("server.example") && !host(None).is("other"));
    }

    #[test]
    fn a_file_that_includes_itself_ends() {
        let home = tempfile::tempdir().unwrap();
        fs::create_dir_all(home.path().join(".ssh")).unwrap();
        fs::write(
            home.path().join(".ssh/config"),
            "Include config\nHost box\n",
        )
        .unwrap();
        assert_eq!(hosts(Some(home.path())).len(), 1);
    }
}

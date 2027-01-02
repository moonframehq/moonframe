//! Streams of events plugins publish, as sources of `source.latest`. The host
//! names the streams there are, and hands over the newest event of those a
//! schedule watches. A version counts events, so the difference between two
//! checks is how many came.
use {
    super::{store::fields, *},
    std::collections::{BTreeMap, BTreeSet},
};

const PREFIX: &str = "event:";
/// What the catalog allows in one page, and those of one plugin among them: it
/// can't push out the streams of others.
const MAX_STREAMS: usize = 1000;
const MAX_THEIRS: usize = 64;

/// The stream a source stands for, `<plugin>/<name>`.
pub(super) fn stream(source: &str) -> Option<&str> {
    source.strip_prefix(PREFIX)
}

fn owner(stream: &str) -> &str {
    stream.split('/').next().unwrap_or_default()
}

fn valid(stream: &str) -> bool {
    let word = |w: &str, also: &[u8]| {
        !w.is_empty()
            && w.bytes()
                .all(|c| c.is_ascii_alphanumeric() || also.contains(&c))
    };
    // A mod a host added has a name of two parts: `acme:notes`.
    stream.len() + PREFIX.len() <= 200
        && stream
            .split_once('/')
            .is_some_and(|(owner, name)| word(owner, b"_-.:") && word(name, b"_-."))
}

/// What a review says approving lets the schedule read.
pub(super) fn permission(source: &str, package: &V) -> String {
    let Some(stream) = stream(source) else {
        return format!("Read {source}");
    };
    let from = package.as_str().unwrap_or("not an installed package");
    format!(
        "Read the events {stream} of the plugin {} ({from}). Their contents are up to the plugin",
        owner(stream)
    )
}

impl Store<'_> {
    fn streams(&self) -> Result<Vec<String>> {
        let Some(mut list) = self.find("stream_list", "all")? else {
            return Ok(vec![]);
        };
        Ok(serde_json::from_value(list["streams"].take())?)
    }

    pub fn has_stream(&self, stream: &str) -> Result<bool> {
        Ok(self.streams()?.iter().any(|s| s == stream))
    }

    /// The package a stream's mod comes from: none (`null`) for one of the
    /// app's or the user's own, or a source that is no stream. A schedule is
    /// approved for that package, as another may take the mod's name.
    pub fn package(&self, source: &str) -> Result<V> {
        let Some(stream) = stream(source) else {
            return Ok(V::Null);
        };
        let mut list = self.find("stream_list", "all")?.unwrap_or_default();
        Ok(list["packages"][stream].take())
    }

    /// Why `job` may not read its source, if it may not.
    pub fn taken_over(&self, job: &V, source: &str) -> Result<Option<String>> {
        let Some(stream) = stream(source) else {
            return Ok(None);
        };
        if !self.has_stream(stream)? || self.package(source)? == job["package"] {
            return Ok(None);
        }
        Ok(Some(format!(
            "The events {stream} come from another plugin than the one you approved. Edit the schedule to approve this one."
        )))
    }

    /// What `schedule_actions` shows an agent it can watch.
    pub fn stream_sources(&self) -> Result<V> {
        let sources = self
            .streams()?
            .into_iter()
            .map(|stream| json!({"source":format!("{PREFIX}{stream}"),"plugin":owner(&stream)}));
        Ok(sources.collect())
    }

    /// Why a check has nothing to read.
    pub fn unavailable(&self, source: &str) -> Result<String> {
        let Some(stream) = stream(source) else {
            return Ok("source unavailable".into());
        };
        if self.has_stream(stream)? {
            return Ok(format!("The events {stream} could not be read yet."));
        }
        Ok(format!(
            "There are no events {stream} anymore. The plugin {} may have been removed or turned off.",
            owner(stream)
        ))
    }

    /// Takes the names of all streams there are, with the `packages` of those
    /// that come from one, withdraws the sources of
    /// those gone, and tells which ones a schedule or open review watches.
    pub fn set_streams(&self, a: &V) -> Result<V> {
        let mut streams: Vec<String> = serde_json::from_value(a["streams"].clone())?;
        streams.retain(|s| valid(s));
        streams.sort_unstable();
        streams.dedup();
        let of = |stream: &str| a["packages"][stream].as_str().unwrap_or_default();
        let watched: BTreeSet<String> = (self.watched()?.iter())
            .filter_map(|source| stream(source).map(str::to_owned))
            .collect();
        // Those a schedule watches come first: they are kept whatever comes.
        streams.sort_by_key(|stream| !watched.contains(stream));
        let mut theirs: BTreeMap<String, usize> = BTreeMap::new();
        streams.retain(|stream| {
            let package = of(stream);
            if package.is_empty() {
                return true;
            }
            let count = theirs.entry(package.to_owned()).or_default();
            *count += 1;
            *count <= MAX_THEIRS || watched.contains(stream)
        });
        streams.truncate(MAX_STREAMS);
        streams.sort_unstable();
        let mut packages = json!({});
        for stream in &streams {
            let package = of(stream);
            if !package.is_empty() {
                packages[stream] = json!(package);
            }
        }
        let before = self.find("stream_list", "all")?.unwrap_or_default();
        // The event kept here is the last package's: it goes with it.
        let same =
            |source: &String| stream(source).is_some_and(|s| before["packages"][s] == packages[s]);
        let list = json!({"streams":streams,"packages":packages});
        self.put("stream_list", "all", &list, None)?;
        let listed =
            |source: &String| stream(source).is_some_and(|s| streams.iter().any(|l| l == s));
        for source in self.sources(
            "SELECT key FROM records WHERE scope=? AND kind='source' AND key LIKE 'event:%'",
        )? {
            if !listed(&source) || !same(&source) {
                self.withdraw(&source)?;
            }
        }
        let mut watched = self.watched()?;
        watched.retain(listed);
        let watched: Vec<_> = watched.iter().filter_map(|s| stream(s)).collect();
        Ok(json!({"watched":watched}))
    }

    /// The streams an active schedule or an open review watches, as sources.
    fn watched(&self) -> Result<Vec<String>> {
        self.sources(
            "SELECT DISTINCT json_extract(body,'$.plan.action.input.source') AS source FROM records
             WHERE scope=? AND source LIKE 'event:%'
               AND ((kind='job' AND json_extract(body,'$.state')='active')
                 OR (kind='review' AND json_extract(body,'$.status')='pending'))",
        )
    }

    fn sources(&self, query: &str) -> Result<Vec<String>> {
        let mut q = self.db.prepare_cached(query)?;
        let rows = q.query_map([self.scope], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Takes the newest event of a stream: its `seq`, when it was published
    /// (`at`) and the `result` a check reads. A `seq` of 0 is a stream with
    /// none. One already here, or older, changes nothing. One of another
    /// `package` than the stream's is `refused`: two copies of the app may each
    /// have one of that name, and a schedule is approved for the listed one.
    pub fn publish_event(&self, a: &V) -> Result<V> {
        let name = text(a, "stream");
        ensure!(self.has_stream(name)?, "not_found");
        ensure!(
            a["result"].is_object() && a["result"].to_string().len() <= 32768,
            "invalid"
        );
        let (seq, at) = (number(a, "seq"), number(a, "at"));
        ensure!(seq >= 0, "invalid");
        let key = format!("{PREFIX}{name}");
        if self.package(&key)?.as_str().unwrap_or_default() != text(a, "package") {
            return Ok(json!({"refused":true}));
        }
        let current = self.find("source", &key)?;
        let kept = current.is_some();
        let old = current.or(self.find("withdrawn", &key)?);
        let source = match old {
            None => json!({"version":seq + 1,"seq":seq,"at":at,"result":a["result"]}),
            Some(old) => {
                let (version, last) = (number(&old, "version"), number(&old, "seq"));
                let new = if seq > last {
                    seq - last
                } else if seq > 0 && at > number(&old, "at") {
                    // Published later under an earlier number: the stream was
                    // removed and began again.
                    seq
                } else {
                    0
                };
                if new == 0 && kept {
                    return Ok(json!({"version":version}));
                }
                let mut source = if new == 0 {
                    fields(&old, "seq at")
                } else {
                    json!({"seq":seq,"at":at})
                };
                source["version"] = json!(version + new);
                source["result"] = a["result"].clone();
                source
            },
        };
        self.delete("withdrawn", &key)?;
        self.put("source", &key, &source, None)?;
        Ok(json!({"version":source["version"]}))
    }

    /// Takes a source away, and keeps what its next versions go on from.
    pub fn withdraw(&self, source: &str) -> Result<()> {
        if let Some(s) = self.find("source", source)? {
            self.put("withdrawn", source, &fields(&s, "version seq at"), None)?;
        }
        self.delete("source", source)
    }
}

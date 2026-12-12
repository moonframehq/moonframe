//! One bounded HTTP request at a time, never on the engine thread.
//! RSS state is private. Only the projections in rss.rs leave the provider.
use {
    crate::{native::Native, profiles, qbit::Failure, storage::invalid},
    serde_json::{Value, json},
    std::{
        collections::{BTreeMap, BTreeSet},
        path::PathBuf,
        sync::mpsc,
        thread,
        time::{Duration, Instant},
    },
};

const INTERVAL: Duration = Duration::from_secs(900);

fn http(url: &str) -> Option<ureq::http::Uri> {
    let uri = url.parse::<ureq::http::Uri>().ok()?;
    (matches!(uri.scheme_str(), Some("http" | "https"))
        && uri.host().is_some()
        && !url.contains(['\r', '\n', '#'])
        && !uri.authority()?.as_str().contains('@')
        && url.len() <= 8192)
        .then_some(uri)
}

fn parse(bytes: &[u8]) -> Option<Vec<Value>> {
    let doc = moonframe_core::xml::parse(std::str::from_utf8(bytes).ok()?, 30_000).ok()?;
    let root = doc.root_element();
    let (channel, kind) = match root.tag_name().name() {
        "feed" => (root, "entry"),
        "rss" => (
            root.children().find(|n| n.tag_name().name() == "channel")?,
            "item",
        ),
        _ => return None,
    };
    let mut ids = BTreeSet::new();
    let mut articles = Vec::new();
    for node in channel.children().filter(|n| n.tag_name().name() == kind) {
        let field = |key: &str| {
            node.children()
                .find(|c| c.tag_name().name() == key)?
                .text()
                .map(str::trim)
                .filter(|v| !v.is_empty())
        };
        let enclosure = node.children().find_map(|c| match c.tag_name().name() {
            "enclosure" => c.attribute("url"),
            "link" if c.attribute("rel") == Some("enclosure") => c.attribute("href"),
            _ => None,
        });
        let link = enclosure
            .or_else(|| field("magnetURI"))
            .or_else(|| field("link"))
            .or_else(|| {
                node.children()
                    .find(|c| c.tag_name().name() == "link")?
                    .attribute("href")
            })
            .unwrap_or("");
        let id = field("guid").or_else(|| field("id")).unwrap_or(link);
        if id.is_empty() || id.len() > 8192 || !ids.insert(id) {
            continue;
        }
        let link = if http(link).is_some() || magnet(link) {
            link
        } else {
            ""
        };
        let display = |s: &str| {
            crate::format::mask_addresses(s)
                .chars()
                .take(256)
                .collect::<String>()
        };
        let date = field("pubDate")
            .or_else(|| field("published"))
            .or_else(|| field("updated"));
        articles.push(json!({
            "id":profiles::id(id),
            "title":display(field("title").unwrap_or("Untitled")),
            "date":display(date.unwrap_or("")),
            "torrentURL":link,
            "isRead":false
        }));
        if articles.len() == 50 {
            break;
        }
    }
    Some(articles)
}

fn magnet(link: &str) -> bool {
    link.starts_with("magnet:?") && link.len() <= 8192 && !link.contains(['\n', '\r', '\0'])
}

fn matches(rule: &Value, url: &str, title: &str) -> bool {
    let title = title.to_lowercase();
    let must = rule["mustContain"].as_str().unwrap_or("");
    let exclude = rule["mustNotContain"].as_str().unwrap_or("");
    rule["enabled"] == true
        && rule["affectedFeeds"]
            .as_array()
            .is_some_and(|feeds| feeds.iter().any(|f| f == url))
        && (must.trim().is_empty()
            || must.split('|').any(|group| {
                !group.trim().is_empty()
                    && group
                        .split_whitespace()
                        .all(|word| title.contains(&word.to_lowercase()))
            }))
        && !exclude
            .split([' ', '|'])
            .any(|word| !word.is_empty() && title.contains(&word.to_lowercase()))
}

struct Request {
    path: String,
    // An article ID for a .torrent fetch, absent for the feed itself.
    article: Option<String>,
    result: mpsc::Receiver<Option<Vec<u8>>>,
}

pub(crate) struct Feeds {
    file: PathBuf,
    state: Value,
    fetched: BTreeMap<String, Instant>,
    request: Option<Request>,
    blocked: bool,
    dirty: bool,
}

impl Feeds {
    pub(crate) fn open(file: PathBuf) -> Result<Self, String> {
        let state = profiles::load(
            &file,
            json!({"items":{},"rules":{},"enabled":false,"auto":false}),
        )?;
        if !state["items"].is_object() || !state["rules"].is_object() {
            return Err("Invalid native feed settings".into());
        }
        Ok(Self {
            file,
            state,
            fetched: BTreeMap::new(),
            request: None,
            blocked: false,
            dirty: true,
        })
    }

    pub(crate) fn enabled(&self) -> bool {
        self.state["enabled"] == true
    }

    pub(crate) fn auto(&self) -> bool {
        self.state["auto"] == true
    }

    pub(crate) fn read(&self, route: &str) -> Result<Value, Failure> {
        match route {
            "rss/items" => {
                let mut items = self.state["items"].clone();
                if let Some(req) = &self.request {
                    items[&req.path]["isLoading"] = json!(true);
                }
                Ok(items)
            },
            "rss/rules" => Ok(self.state["rules"].clone()),
            _ => Err(Failure::Status(404)),
        }
    }

    fn commit(&mut self, next: Value) -> Result<(), Failure> {
        profiles::save(&self.file, &next).map_err(|e| invalid(&e))?;
        self.state = next;
        self.dirty = true;
        Ok(())
    }

    pub(crate) fn configure(&mut self, prefs: &Value) -> Result<(), Failure> {
        let mut next = self.state.clone();
        for (field, key) in [
            ("rss_processing_enabled", "enabled"),
            ("rss_auto_downloading_enabled", "auto"),
        ] {
            if let Some(flag) = prefs.get(field).and_then(Value::as_bool) {
                next[key] = json!(flag);
            }
        }
        self.commit(next)?;
        self.request = None;
        self.fetched.clear();
        Ok(())
    }

    pub(crate) fn act(
        &mut self,
        path: &str,
        field: impl Fn(&str) -> String,
    ) -> Result<String, Failure> {
        let mut next = self.state.clone();
        let name = field("ruleName");
        let item = field("itemPath");
        match path {
            "rss/addFeed" => {
                let url = field("url");
                let uri = http(&url).ok_or_else(|| invalid("Enter an HTTP or HTTPS feed URL"))?;
                let items = next["items"]
                    .as_object_mut()
                    .ok_or_else(|| invalid("Invalid feed list"))?;
                if items.len() >= 16 || items.values().any(|f| f["url"] == url) {
                    return Err(invalid("Feed already added or 16 feed limit reached"));
                }
                let host = uri.host().unwrap_or("Feed");
                let mut key = host.to_owned();
                let mut n = 2;
                while items.contains_key(&key) {
                    key = format!("{host} ({n})");
                    n += 1;
                }
                items.insert(key, json!({"url":url,"articles":[],"seen":[]}));
            },
            "rss/removeItem" => {
                let key = field("path");
                if let Some(items) = next["items"].as_object_mut()
                    && let Some(removed) = items.remove(&key)
                {
                    for rule in next["rules"]
                        .as_object_mut()
                        .into_iter()
                        .flat_map(|r| r.values_mut())
                    {
                        if let Some(feeds) = rule["affectedFeeds"].as_array_mut() {
                            feeds.retain(|v| v != &removed["url"]);
                        }
                    }
                }
                self.fetched.remove(&key);
            },
            "rss/refreshItem" => {
                self.fetched.remove(&item);
                return Ok(String::new());
            },
            "rss/markAsRead" => {
                let id = field("articleId");
                if let Some(feed) = next["items"].get_mut(&item) {
                    for a in feed["articles"].as_array_mut().into_iter().flatten() {
                        if id.is_empty() || a["id"] == id {
                            a["isRead"] = json!(true);
                        }
                    }
                }
            },
            "rss/removeRule" => {
                if let Some(rules) = next["rules"].as_object_mut() {
                    rules.remove(&name);
                }
            },
            "rss/setRule" => {
                let rule: Value =
                    serde_json::from_str(&field("ruleDef")).map_err(|_| invalid("Invalid rule"))?;
                if rule["useRegex"] == true {
                    return Err(invalid("Regular expressions require qBittorrent"));
                }
                if !rule["affectedFeeds"]
                    .as_array()
                    .is_some_and(|a| !a.is_empty())
                {
                    return Err(invalid("Choose at least one feed"));
                }
                if name.len() > 100
                    || (next["rules"].get(&name).is_none()
                        && next["rules"].as_object().is_some_and(|r| r.len() >= 32))
                {
                    return Err(invalid(
                        "Choose a shorter name or remove a rule (32 maximum)",
                    ));
                }
                next["rules"][name] = rule;
            },
            _ => return Err(Failure::Status(404)),
        }
        self.commit(next)?;
        if path != "rss/markAsRead"
            && let Some(req) = self.request.take()
        {
            self.fetched.remove(&req.path);
        }
        Ok(String::new())
    }

    fn fetch(&mut self, path: String, article: Option<String>, url: String) -> Result<(), Failure> {
        let (tx, result) = mpsc::channel();
        let limit = if article.is_some() {
            16 * 1024 * 1024
        } else {
            2 * 1024 * 1024
        };
        thread::Builder::new()
            .name("riptide-feed".into())
            .spawn(move || {
                let agent = ureq::Agent::config_builder()
                    .max_redirects(0)
                    .timeout_global(Some(Duration::from_secs(12)))
                    .build()
                    .new_agent();
                let body = agent
                    .get(url)
                    .call()
                    .ok()
                    .filter(|r| r.status().is_success())
                    .and_then(|mut r| r.body_mut().with_config().limit(limit).read_to_vec().ok());
                let _ = tx.send(body);
            })
            .map_err(|_| invalid("Could not start feed request"))?;
        self.request = Some(Request {
            path,
            article,
            result,
        });
        Ok(())
    }

    fn update(&mut self, path: &str, bytes: Option<Vec<u8>>) -> Result<(), Failure> {
        let mut next = self.state.clone();
        let feed = &mut next["items"][path];
        let Some(mut articles) = bytes.as_deref().and_then(parse) else {
            feed["hasError"] = json!(true);
            self.commit(next)?;
            return Err(invalid("Cannot read the feed. Check its URL and format."));
        };
        for article in &mut articles {
            if let Some(old) = feed["articles"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|a| a["id"] == article["id"])
            {
                article["isRead"] = old["isRead"].clone();
            }
        }
        feed["articles"] = Value::Array(articles);
        feed["hasError"] = json!(false);
        self.commit(next)
    }

    fn due(&self) -> Option<(&String, &Value)> {
        self.state["items"].as_object()?.iter().find(|(path, _)| {
            self.fetched
                .get(*path)
                .is_none_or(|at| at.elapsed() >= INTERVAL)
        })
    }

    fn candidate(&self) -> Option<(String, String, String, String)> {
        if !self.auto() {
            return None;
        }
        for (path, feed) in self.state["items"].as_object()? {
            let url = feed["url"].as_str()?;
            for a in feed["articles"].as_array()? {
                if a["isRead"] == true || feed["seen"].as_array()?.contains(&a["id"]) {
                    continue;
                }
                let link = a["torrentURL"].as_str()?;
                if link.is_empty() {
                    continue;
                }
                let title = a["title"].as_str()?;
                if let Some(rule) = self.state["rules"]
                    .as_object()?
                    .values()
                    .find(|r| matches(r, url, title))
                {
                    return Some((
                        path.clone(),
                        a["id"].as_str()?.to_owned(),
                        link.to_owned(),
                        rule["assignedCategory"].as_str().unwrap_or("").to_owned(),
                    ));
                }
            }
        }
        None
    }

    fn remember(&mut self, path: &str, id: &str) -> Result<(), Failure> {
        let mut next = self.state.clone();
        let seen = next["items"][path]["seen"]
            .as_array_mut()
            .ok_or_else(|| invalid("Invalid feed history"))?;
        seen.insert(0, json!(id));
        seen.truncate(512);
        self.commit(next)
    }
}

impl Native {
    pub(crate) fn poll_feeds(&mut self, held: bool) -> Option<(&'static str, String)> {
        if !self.feeds.enabled() {
            return None;
        }
        if self.feeds.request.is_none() && !self.feeds.dirty && self.feeds.due().is_none() {
            return None;
        }
        if held || !self.http_allowed() {
            if let Some(req) = self.feeds.request.take() {
                self.feeds.fetched.remove(&req.path);
            }
            if !self.feeds.blocked {
                self.feeds.blocked = true;
                return Some((
                    "error",
                    "RSS waiting for a protected default route".to_owned(),
                ));
            }
            return None;
        }
        self.feeds.blocked = false;
        match self.feed_step() {
            Ok(true) => Some(("success", "Added from RSS".to_owned())),
            Ok(false) => None,
            Err(e) => Some(("error", e.to_string())),
        }
    }

    fn feed_step(&mut self) -> Result<bool, Failure> {
        let mut payload = None;
        if let Some(req) = self.feeds.request.take() {
            let bytes = match req.result.try_recv() {
                Ok(bytes) => bytes,
                Err(mpsc::TryRecvError::Empty) => {
                    self.feeds.request = Some(req);
                    return Ok(false);
                },
                Err(mpsc::TryRecvError::Disconnected) => None,
            };
            if let Some(id) = req.article {
                payload = Some((req.path, id, bytes));
            } else {
                self.feeds.update(&req.path, bytes)?;
                return Ok(false);
            }
        }
        if payload.is_none()
            && let Some((path, feed)) = self.feeds.due()
        {
            let path = path.clone();
            let url = feed["url"].as_str().unwrap_or("").to_owned();
            self.feeds.fetched.insert(path.clone(), Instant::now());
            self.feeds.fetch(path, None, url)?;
            return Ok(false);
        }
        let Some((path, id, link, category)) = self.feeds.candidate() else {
            self.feeds.dirty = false;
            return Ok(false);
        };
        let mut fields = vec![("category", category.as_str())];
        let mut files = Vec::new();
        if let Some((ref source, ref key, ref bytes)) = payload {
            if *source != path || *key != id {
                return Ok(false);
            }
            self.feeds.remember(&path, &id)?;
            let bytes = bytes
                .as_deref()
                .ok_or_else(|| invalid("RSS torrent fetch failed. Retry manually."))?;
            files.push(("torrents", "feed.torrent", bytes));
        } else if magnet(&link) {
            self.feeds.remember(&path, &id)?;
            fields.push(("urls", &link));
        } else {
            let source = self.feeds.state["items"][&path]["url"]
                .as_str()
                .and_then(http);
            let allowed = source
                .zip(http(&link))
                .is_some_and(|(s, l)| s.scheme() == l.scheme() && s.authority() == l.authority());
            if !allowed {
                self.feeds.remember(&path, &id)?;
                return Err(invalid(
                    "RSS link has a different origin. Review it manually.",
                ));
            }
            self.feeds.fetch(path, Some(id), link)?;
            return Ok(false);
        }
        self.post_multipart("torrents/add", &fields, &files)
            .map_err(|_| invalid("RSS add failed. Retry manually."))?;
        self.feeds.act("rss/markAsRead", |k| {
            if k == "itemPath" {
                path.clone()
            } else {
                id.clone()
            }
        })?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use {
        crate::{
            native::{
                Native,
                feeds::{Feeds, matches, parse},
            },
            qbit::Client,
            rss,
        },
        serde_json::json,
        std::{fs, time::Instant},
    };

    #[test]
    fn native_feed_decodes_atom_and_limits_untrusted_xml() {
        let atom = br#"<feed xmlns="http://www.w3.org/2005/Atom"><entry>
        <title>Moon &amp; Stars</title><id>one</id><link href="https://example.com/item"/>
        <link rel="enclosure" href="https://example.com/file?token=x&amp;y=1"/>
        </entry><entry><id>one</id></entry></feed>"#;
        let articles = parse(atom).unwrap();
        assert_eq!(articles.len(), 1);
        assert_eq!(articles[0]["title"], "Moon & Stars");
        assert_eq!(
            articles[0]["torrentURL"],
            "https://example.com/file?token=x&y=1"
        );
        assert!(parse(b"<!DOCTYPE feed [<!ENTITY x 'test'>]><feed>&x;</feed>").is_none());
        assert!(parse(b"<html/>").is_none());
        let rule = json!({"enabled":true,"affectedFeeds":["a"],"mustContain":"1080p moon | stars","mustNotContain":"cam | sample"});
        assert!(matches(&rule, "a", "Moon.1080p"));
        assert!(matches(&rule, "a", "STARS"));
        assert!(!matches(&rule, "b", "STARS"));
        assert!(!matches(&rule, "a", "moon.1080p.sample"));
    }

    #[test]
    fn native_feed_scoped_rule_adds_once_and_keeps_secrets_private() {
        if !moonframe_libtorrent::available() {
            return;
        }
        let root = std::env::temp_dir().join(format!("moonframe-feed-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::write(
            root.join("native.json"),
            json!({
                "interface":if cfg!(target_os="macos"){"lo0"}else{"lo"},"listen_port":0,
                "lsd":false,"upnp":false,"dht":false,"save_path":root,
            })
            .to_string(),
        )
        .unwrap();
        let mut client = Client::Native(Box::new(Native::start(&root, false).unwrap()));
        for message in [
            json!({"rss_enable":true}),
            json!({"rss_add_feed":{"url":"https://example.org/rss?token=feedsecret"}}),
            json!({"rss_rule":{"name":"Documentaries","must":"moon","category":"Docs","feeds":["example.org"]}}),
        ] {
            rss::act(&mut client, &message).unwrap().unwrap();
        }
        let hash = "1111222233334444555566667777888899990000";
        let xml = format!(
            r#"<rss><channel><item><guid>privateitem</guid><title>Moon</title>
            <enclosure url="magnet:?xt=urn:btih:{hash}&amp;dn=hiddenlink"/></item></channel></rss>"#
        );
        let Client::Native(engine) = &mut client else {
            panic!()
        };
        engine
            .feeds
            .update("example.org", Some(xml.clone().into_bytes()))
            .unwrap();
        engine
            .feeds
            .fetched
            .insert("example.org".into(), Instant::now());
        assert!(engine.poll_feeds(true).is_some());
        assert!(engine.store.torrents.is_empty());
        assert!(engine.feed_step().unwrap());
        assert_eq!(engine.store.torrents[hash].0, "Docs");
        let published = rss::read(&mut client).unwrap();
        crate::tests::draw_riptide(
            "rss",
            &json!({"rss":published,"filters":{"categories":[]}}),
            &[
                json!({"feed":"example.org"}),
                json!({"edit_rule":published["rules"][0]}),
            ],
        );
        assert_eq!(published["feeds"][0]["unread"], 0);
        for secret in ["feedsecret", "privateitem", "hiddenlink"] {
            assert!(!published.to_string().contains(secret));
        }
        let mut feeds = Feeds::open(root.join("rss.json")).unwrap();
        feeds.update("example.org", Some(xml.into_bytes())).unwrap();
        assert!(feeds.candidate().is_none());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(root.join("rss.json"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
        rss::act(&mut client, &json!({"rss_remove":"example.org"}))
            .unwrap()
            .unwrap();
        assert!(
            !client
                .get_json("rss/rules")
                .unwrap()
                .to_string()
                .contains("feedsecret")
        );
        drop(client);
        fs::remove_dir_all(root).unwrap();
    }
}

//! Asking GitHub for the newest release, and reading what it answers: its
//! version, compared with the running one, and the build for this platform.

use {
    super::{
        Reach, Source, Target,
        notes::{self, Notes},
    },
    flate2::read::MultiGzDecoder,
    serde::{
        Deserialize, Deserializer,
        de::{DeserializeSeed, MapAccess, SeqAccess, Visitor},
    },
    std::{
        cmp::Ordering,
        fmt,
        io::{BufReader, Read},
        time::Duration,
    },
};

/// A release newer than the running version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// Its version, without the tag's prefix (`v`, `apps-v` or the app's own).
    pub version: String,
    /// Its page on GitHub, with the notes and every download.
    pub page: String,
    /// The download for this platform, if it has one.
    pub asset: Option<Asset>,
    /// Its `SHA256SUMS`, if it has one.
    pub sums: Option<String>,
    /// What is new since the running version, a line each: this release's
    /// first, then those between, as far as the check read.
    pub notes: Vec<String>,
}

/// A file attached to a release.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Asset {
    pub(crate) name: String,
    #[serde(rename = "browser_download_url")]
    pub url: String,
}

/// What GitHub says of a release.
struct GithubRelease {
    tag_name: String,
    html_url: String,
    assets: Assets,
    draft: bool,
    prerelease: bool,
    notes: Vec<String>,
}

/// What a check found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// The running version is the newest (or newer: a build from source).
    UpToDate {
        latest: String,
    },
    /// The repository has published no release yet.
    NoRelease,
    Newer(Release),
}

impl Release {
    /// Whether it is a later version than `other`.
    pub fn newer_than(&self, other: &Self) -> bool {
        newer(&self.version, &other.version)
    }

    /// Whether it can replace the running app in place on this platform.
    /// Requires a `SHA256SUMS` asset so every in-place update is integrity-checked.
    pub fn installable(&self, source: &Source) -> bool {
        let Some(asset) = &self.asset else {
            return false;
        };
        if self.sums.is_none() {
            return false;
        }
        let name = asset.name.to_ascii_lowercase();
        match &source.target {
            Some(Target::MacApp(_)) => name.ends_with(".dmg") || name.ends_with(".zip"),
            Some(Target::LinuxPrefix { .. } | Target::LinuxFlat { .. }) => {
                name.ends_with(".tar.gz") || name.ends_with(".tgz")
            },
            Some(Target::WindowsDir { .. }) => name.ends_with(".exe") || name.ends_with(".zip"),
            None => false,
        }
    }
}

/// A client whose whole answer must arrive within `body`: short for
/// GitHub's answers, long for a download, never unbounded.
pub(super) fn agent(body: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(body))
        .user_agent(format!(
            "{}/{} (+https://moonframe.dev)",
            crate::identity().name,
            crate::identity().version
        ))
        .build()
        .new_agent()
}

/// How long GitHub's answer, or `SHA256SUMS`, may take to arrive.
pub(super) const ANSWER: Duration = Duration::from_secs(60);

/// The text at `url`, at most `most` bytes. Blocks on the network.
pub(crate) fn text(url: &str, most: u64) -> Result<String, String> {
    agent(ANSWER)
        .get(url)
        .call()
        .and_then(|mut answer| answer.body_mut().with_config().limit(most).read_to_string())
        .map_err(|error| error.to_string())
}

/// How long a download may take: a disk image over a slow line, but not a
/// connection that stalled for good.
pub(super) const DOWNLOAD: Duration = Duration::from_secs(30 * 60);

/// Asks GitHub for `source`'s newest release: the newest published one,
/// or with `beta`, the newest pre-release too. `reach` is how many of a
/// shared repository's releases it reads. Blocks on the network.
pub fn check(source: &Source, beta: bool, reach: Reach) -> Result<Found, String> {
    let client = agent(ANSWER);
    let pages = match reach {
        Reach::Newest => 1,
        Reach::Full => PAGES,
    };
    check_pages(source, beta, pages, |url| ask(&client, url))
}

/// The most GitHub puts on a page: each page is a request, and it answers
/// only so many an hour.
const PER_PAGE: usize = 100;

/// How many pages of releases a scan reads at most: about a thousand
/// releases, so a repository with years of nightlies still answers.
const PAGES: usize = 10;

fn check_pages(
    source: &Source,
    beta: bool,
    pages: usize,
    mut fetch: impl FnMut(&str) -> Result<Option<ureq::Body>, String>,
) -> Result<Found, String> {
    let url = format!("https://api.github.com/repos/{}/releases", source.repo);
    let tag_prefixes = source.tag_prefixes.as_slice();
    let asset_prefix = source.asset_prefix.as_deref();
    let release = if beta || !tag_prefixes.is_empty() {
        // GitHub orders by date. A backport or another tag stream can push
        // a higher version onto a later page, so carry just the best release
        // across pages.
        let mut releases = Releases {
            best: None,
            beta,
            tag_prefixes,
            asset_prefix,
            current: &source.version,
            notes: Notes::default(),
        };
        for page in 1..=pages {
            let Some(body) = fetch(&format!("{url}?per_page={PER_PAGE}&page={page}"))? else {
                break;
            };
            let count = releases
                .read_page(body.into_reader())
                .map_err(answer_error)?;
            if count < PER_PAGE {
                break;
            }
        }
        let Releases { best, notes, .. } = releases;
        best.map(|best| GithubRelease {
            notes: notes.newest_first(),
            ..best
        })
    } else {
        let Some(body) = fetch(&format!("{url}/latest"))? else {
            return Ok(Found::NoRelease);
        };
        let mut json = serde_json::Deserializer::from_reader(BufReader::new(body.into_reader()));
        let release = ReleaseSeed { asset_prefix }
            .deserialize(&mut json)
            .map_err(answer_error)?;
        json.end().map_err(answer_error)?;
        Some(release)
    };
    Ok(release.map_or(Found::NoRelease, |release| {
        found(release, &source.version, tag_prefixes)
    }))
}

fn answer_error(error: serde_json::Error) -> String {
    if error.is_io() {
        format!("cannot read GitHub's answer: {error}")
    } else {
        format!("unexpected answer from GitHub: {error}")
    }
}

/// GitHub's answer at `url`, or `None` when it has none (404: no published
/// release yet).
fn ask(client: &ureq::Agent, url: &str) -> Result<Option<ureq::Body>, String> {
    let response = client
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        // A page of releases is megabytes, a fifteenth of that compressed.
        // This ureq is built without `gzip` (Cargo.toml).
        .header("Accept-Encoding", "gzip")
        .call();
    match response {
        Ok(response) => Ok(Some(unzipped(response))),
        Err(ureq::Error::StatusCode(404)) => Ok(None),
        Err(ureq::Error::StatusCode(403 | 429)) => {
            Err("GitHub is limiting requests; try again later".to_owned())
        },
        Err(error) => Err(format!("cannot reach GitHub: {error}")),
    }
}

/// What `response` holds, decompressed as it is read.
fn unzipped(response: ureq::http::Response<ureq::Body>) -> ureq::Body {
    let gzip = response
        .headers()
        .get("content-encoding")
        .is_some_and(|encoding| encoding.as_bytes().eq_ignore_ascii_case(b"gzip"));
    let body = response.into_body();
    if !gzip {
        return body;
    }
    ureq::Body::builder().reader(MultiGzDecoder::new(body.into_reader()))
}

/// Stream both arrays. Neither the page nor a release's entire list of
/// assets needs to fit in memory.
struct Releases<'a> {
    best: Option<GithubRelease>,
    beta: bool,
    tag_prefixes: &'a [String],
    asset_prefix: Option<&'a str>,
    /// The running version: the notes of the releases since are kept.
    current: &'a str,
    notes: Notes,
}

impl Releases<'_> {
    fn read_page(&mut self, reader: impl Read) -> serde_json::Result<usize> {
        let mut json = serde_json::Deserializer::from_reader(BufReader::new(reader));
        let count = json.deserialize_seq(self)?;
        json.end()?;
        Ok(count)
    }
}

impl<'de> Visitor<'de> for &mut Releases<'_> {
    type Value = usize;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a page of GitHub releases")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut page: A) -> Result<usize, A::Error> {
        let mut count = 0;
        let seed = ReleaseSeed {
            asset_prefix: self.asset_prefix,
        };
        while let Some(mut release) = page.next_element_seed(seed)? {
            // Drafts and non-version tags still take up space on the page.
            count += 1;
            if release.draft || (release.prerelease && !self.beta) {
                continue;
            }
            let Some(version) = tag_version(&release.tag_name, self.tag_prefixes) else {
                continue;
            };
            if parse(version).is_some() && newer(version, self.current) {
                self.notes.add(version, std::mem::take(&mut release.notes));
            }
            if parse(version).is_some()
                && self.best.as_ref().is_none_or(|best| {
                    tag_version(&best.tag_name, self.tag_prefixes)
                        .is_none_or(|best_v| newer(version, best_v))
                })
            {
                self.best = Some(release);
            }
        }
        Ok(count)
    }
}

#[derive(Clone, Copy)]
struct ReleaseSeed<'a> {
    asset_prefix: Option<&'a str>,
}

impl<'de> DeserializeSeed<'de> for ReleaseSeed<'_> {
    type Value = GithubRelease;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for ReleaseSeed<'_> {
    type Value = GithubRelease;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a GitHub release object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut tag_name = None;
        let mut html_url = None;
        let mut assets = Assets::default();
        let mut draft = false;
        let mut prerelease = false;
        let mut notes = Vec::new();
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "tag_name" => tag_name = Some(map.next_value()?),
                "html_url" => html_url = Some(map.next_value()?),
                "assets" => {
                    assets = map.next_value_seed(AssetsSeed {
                        prefix: self.asset_prefix,
                    })?;
                },
                "draft" => draft = map.next_value()?,
                "prerelease" => prerelease = map.next_value()?,
                // Null for a release without a word.
                "body" => {
                    notes = map
                        .next_value::<Option<String>>()?
                        .map(|body| notes::lines(&body))
                        .unwrap_or_default();
                },
                _ => {
                    let _ = map.next_value::<serde::de::IgnoredAny>()?;
                },
            }
        }
        Ok(GithubRelease {
            tag_name: tag_name.ok_or_else(|| serde::de::Error::missing_field("tag_name"))?,
            html_url: html_url.ok_or_else(|| serde::de::Error::missing_field("html_url"))?,
            assets,
            draft,
            prerelease,
            notes,
        })
    }
}

#[derive(Default)]
struct Assets {
    build: Option<(u32, Asset)>,
    sums: Option<String>,
}

impl Assets {
    fn consider(
        &mut self,
        asset: Asset,
        prefix: Option<&str>,
        score: &impl Fn(&Asset) -> Option<u32>,
    ) {
        if asset.name == "SHA256SUMS" {
            self.sums.get_or_insert(asset.url);
            return;
        }
        if let Some(prefix) = prefix
            && !asset
                .name
                .to_ascii_lowercase()
                .starts_with(&prefix.to_ascii_lowercase())
        {
            return;
        }
        if let Some(rank) = score(&asset)
            && self.build.as_ref().is_none_or(|(best, _)| rank >= *best)
        {
            self.build = Some((rank, asset));
        }
    }
}

struct AssetsSeed<'a> {
    prefix: Option<&'a str>,
}

impl<'de> DeserializeSeed<'de> for AssetsSeed<'_> {
    type Value = Assets;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_seq(self)
    }
}

impl<'de> Visitor<'de> for AssetsSeed<'_> {
    type Value = Assets;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a list of release assets")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut assets: A) -> Result<Assets, A::Error> {
        let mut selected = Assets::default();
        let score = build_score(std::env::consts::OS, std::env::consts::ARCH);
        while let Some(asset) = assets.next_element::<Asset>()? {
            selected.consider(asset, self.prefix, &score);
        }
        Ok(selected)
    }
}

/// What `release` means for a run of `current`.
fn found(release: GithubRelease, current: &str, tag_prefixes: &[String]) -> Found {
    let version = tag_version(&release.tag_name, tag_prefixes)
        .unwrap_or_else(|| strip_v(&release.tag_name))
        .to_owned();
    if !newer(&version, current) {
        return Found::UpToDate { latest: version };
    }
    Found::Newer(Release {
        version,
        page: release.html_url,
        asset: release.assets.build.map(|(_, asset)| asset),
        sums: release.assets.sums,
        notes: release.notes,
    })
}

fn tag_version<'a>(tag: &'a str, prefixes: &[String]) -> Option<&'a str> {
    let tag = tag.trim();
    if prefixes.is_empty() {
        return Some(strip_v(tag));
    }
    prefixes
        .iter()
        .find_map(|prefix| tag.strip_prefix(prefix.as_str()))
}

fn strip_v(tag: &str) -> &str {
    let tag = tag.trim();
    tag.strip_prefix(['v', 'V']).unwrap_or(tag)
}

/// A version's numbers and pre-release, as semver orders them; build
/// metadata (`+…`) is left out.
fn parse(version: &str) -> Option<(Vec<u64>, Option<&str>)> {
    let version = strip_v(version);
    let version = version.split_once('+').map_or(version, |(core, _)| core);
    let (core, pre) = match version.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (version, None),
    };
    let numbers = core
        .split('.')
        .map(|part| part.parse().ok())
        .collect::<Option<Vec<u64>>>()?;
    Some((numbers, pre))
}

/// Whether `latest` is a newer version than `current`. A version that does
/// not read as one is never newer: no offer beats a wrong one.
pub(crate) fn newer(latest: &str, current: &str) -> bool {
    let (Some((mut a, a_pre)), Some((mut b, b_pre))) = (parse(latest), parse(current)) else {
        return false;
    };
    let len = a.len().max(b.len());
    a.resize(len, 0);
    b.resize(len, 0);
    match a.cmp(&b) {
        Ordering::Greater => true,
        Ordering::Less => false,
        Ordering::Equal => match (a_pre, b_pre) {
            // 1.0.0 is newer than 1.0.0-beta.
            (None, Some(_)) => true,
            (Some(a), Some(b)) => compare_pre(a, b) == Ordering::Greater,
            _ => false,
        },
    }
}

/// Orders two pre-releases as semver does: dot by dot, numbers below words.
fn compare_pre(a: &str, b: &str) -> Ordering {
    let mut a = a.split('.');
    let mut b = b.split('.');
    loop {
        match (a.next(), b.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                let order = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(x), Ok(y)) => x.cmp(&y),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => x.cmp(y),
                };
                if order != Ordering::Equal {
                    return order;
                }
            },
        }
    }
}

/// Score compatible downloads by file type, platform and architecture.
/// A higher score wins, with ties going to the last matching asset.
fn build_score<'a>(os: &'a str, arch: &'a str) -> impl Fn(&Asset) -> Option<u32> + 'a {
    const ARCHES: &[(&str, &[&str])] = &[
        ("aarch64", &["aarch64", "arm64"]),
        ("x86_64", &["x86_64", "x64", "amd64", "intel"]),
    ];
    let own: &[&str] = ARCHES
        .iter()
        .find(|(name, _)| *name == arch)
        .map_or(&[], |(_, words)| words);
    move |asset: &Asset| {
        let name = asset.name.to_ascii_lowercase();
        let has = |words: &[&str]| words.iter().any(|word| name.contains(word));
        let (kind, hinted) = match os {
            "macos" => {
                let hinted = has(&["darwin", "macos", "mac", "osx", "universal"]);
                match () {
                    () if name.ends_with(".dmg") => (3, hinted),
                    // A zip is the Mac's only when its name says so.
                    () if name.ends_with(".zip") && hinted => (2, true),
                    () => return None,
                }
            },
            "linux" => {
                let hinted = has(&["linux"]);
                match () {
                    () if name.ends_with(".appimage") => (3, hinted),
                    () if (name.ends_with(".tar.gz") || name.ends_with(".tgz")) && hinted => {
                        (2, true)
                    },
                    () => return None,
                }
            },
            "windows" => {
                let hinted = has(&["windows", "win64", "win32", "msvc"]);
                match () {
                    () if name.ends_with(".exe")
                        && hinted
                        && (name.contains("setup") || name.contains("installer")) =>
                    {
                        (4, true)
                    },
                    () if name.ends_with(".msi") => (3, hinted),
                    () if name.ends_with(".zip") && hinted => (2, true),
                    () if name.ends_with(".exe") && hinted => (1, true),
                    () => return None,
                }
            },
            _ => return None,
        };
        let universal = name.contains("universal");
        let ours = has(own);
        // Another architecture's build is no use here.
        if !ours
            && !universal
            && ARCHES
                .iter()
                .any(|(other, words)| *other != arch && has(words))
        {
            return None;
        }
        Some(kind * 10 + u32::from(hinted) * 4 + u32::from(ours || universal) * 2)
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests;

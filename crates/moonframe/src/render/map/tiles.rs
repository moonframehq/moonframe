//! Map tiles: fetched in the background from the provider a `ui.map`
//! names, kept on disk under the cache folder, and shown from there.
//!
//! Tile servers ask for a client that identifies itself, keeps what it
//! fetched (a week at least, by OpenStreetMap's policy) and holds few
//! connections open, so a few workers fetch, newest request first, only
//! two of them from OpenStreetMap's volunteers, and a tile that failed is not asked for again for a while. A tile past its
//! week still shows while the server is asked whether it changed; a
//! request no map has wanted for a while is dropped unfetched.

use {
    moonframe_core::{MapProvider, TileSource},
    std::{
        collections::{HashMap, VecDeque},
        io::Read as _,
        path::PathBuf,
        sync::{Condvar, LazyLock, Mutex},
        time::{Duration, Instant, SystemTime},
    },
};

/// Connections open to tile servers at once, across every map. A screen of
/// tiles takes a quarter of the time it takes over two.
const WORKERS: usize = 8;
/// Connections open to OpenStreetMap's own servers, which ask for few.
const OSM_WORKERS: usize = 2;
/// How much sooner a high-density screen moves to a finer level, in zoom steps.
const FINER_ON_DENSE_SCREENS: f64 = 0.5;
/// Requests waiting beyond this drop the oldest: the map moved on.
const MOST_WAITING: usize = 256;
/// How long a tile on disk is used before it is fetched again (and shown
/// meanwhile).
const FRESH: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// How long a tile that failed is left before it is asked for again.
const RETRY: Duration = Duration::from_secs(30);
/// The largest tile read; a real one is tens of kilobytes.
const MOST_BYTES: u64 = 4 * 1024 * 1024;
/// A waiting request no map asked for again within this is dropped: the
/// map moved on. Visible tiles are asked for on every frame.
const UNWANTED: Duration = Duration::from_secs(3);

/// One tile of one provider's map.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Tile {
    pub(super) provider: MapProvider,
    /// The `@2x` tile, for a high-density screen.
    pub(super) retina: bool,
    pub(super) z: u8,
    pub(super) x: u32,
    pub(super) y: u32,
}

impl Tile {
    /// The same tile of the provider it is fetched from: without
    /// `map-vector`, a `vector-*` map's tiles are OpenStreetMap's, so they
    /// share its connections, its requests and its files on disk.
    fn fetched(&self) -> Self {
        Self {
            provider: fetched_from(self.provider),
            ..self.clone()
        }
    }

    /// Where it is kept: by provider and density, never by key, so a key
    /// stays out of file names.
    fn file(&self) -> PathBuf {
        let density = if self.retina {
            "@2x"
        } else {
            ""
        };
        super::disk::folder()
            .join(format!("{}{density}", self.provider.name()))
            .join(self.z.to_string())
            .join(self.x.to_string())
            .join(format!("{}.png", self.y))
    }

    fn url(&self, key: Option<&str>) -> String {
        let source = source(self.provider);
        let retina = if self.retina {
            "@2x"
        } else {
            ""
        };
        source
            .url
            .replace("{z}", &self.z.to_string())
            .replace("{x}", &self.x.to_string())
            .replace("{y}", &self.y.to_string())
            .replace("{r}", retina)
            .replace("{key}", key.unwrap_or_default())
    }
}

/// The tile level to draw `zoom` with. A high-density screen takes the next
/// finer level early when the provider has no `@2x` tiles, so a tile's pixel
/// never covers more than two of the screen's.
pub(super) fn level(provider: MapProvider, zoom: f64, scale: f32) -> u8 {
    let finer = if scale > 1.5 && !has_retina(provider) {
        FINER_ON_DENSE_SCREENS
    } else {
        0.0
    };
    (zoom + finer)
        .round()
        .clamp(0.0, f64::from(source(provider).max_zoom)) as u8
}

/// Whether the provider has `@2x` tiles.
pub(super) fn has_retina(provider: MapProvider) -> bool {
    source(provider).url.contains("{r}")
}

/// Where the provider's raster tiles come from, and whose they are. Built
/// without `map-vector`, a `vector-*` provider has none of its own:
/// OpenStreetMap's stand in, so the map still shows streets.
pub(super) fn source(provider: MapProvider) -> TileSource {
    fetched_from(provider).source()
}

/// The provider whose server `provider`'s tiles are fetched from.
fn fetched_from(provider: MapProvider) -> MapProvider {
    if cfg!(feature = "map-vector") || !provider.vector() {
        provider
    } else {
        MapProvider::OpenStreetMap
    }
}

/// What is known of a tile this run.
enum State {
    /// Available as a stand-in, but not yet checked for freshness.
    Unchecked(PathBuf),
    Waiting,
    Ready(PathBuf),
    Failed(Instant),
}

/// A tile to fetch, its key, and the date of the copy it already has.
type Job = (Tile, Option<String>, Option<SystemTime>);

#[derive(Default)]
struct Shared {
    tiles: HashMap<Tile, State>,
    /// When a map last asked for each waiting tile.
    wanted: HashMap<Tile, Instant>,
    /// Newest last; workers take from the back. With the tile, its key and
    /// the file it already has, past its week, to revalidate.
    queue: VecDeque<Job>,
    /// Fetches under way, by provider.
    running: HashMap<MapProvider, usize>,
    /// What to wake once a tile arrives.
    waiters: Vec<futures::channel::oneshot::Sender<()>>,
    /// The last failure, by provider: a wrong key says so on the map.
    failures: HashMap<MapProvider, String>,
    started: bool,
}

static SHARED: LazyLock<(Mutex<Shared>, Condvar)> =
    LazyLock::new(|| (Mutex::new(Shared::default()), Condvar::new()));

fn shared() -> std::sync::MutexGuard<'static, Shared> {
    SHARED
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The file to show for `tile`, if there is one yet; asks for it (in the
/// background) when it is missing or old. `key` is the provider's API key.
pub(super) fn tile(tile: &Tile, key: Option<&str>) -> Option<PathBuf> {
    let tile = tile.fetched();
    tile_in(&mut shared(), &tile, key, || tile.file())
}

fn tile_in(
    shared: &mut Shared,
    tile: &Tile,
    key: Option<&str>,
    file: impl FnOnce() -> PathBuf,
) -> Option<PathBuf> {
    match shared.tiles.get(tile) {
        Some(State::Ready(path)) => return Some(path.clone()),
        Some(State::Waiting) => {
            shared.wanted.insert(tile.clone(), Instant::now());
            return None;
        },
        Some(State::Failed(at)) if at.elapsed() < RETRY => return None,
        _ => {},
    }
    let file = file();
    let modified = std::fs::metadata(&file)
        .and_then(|metadata| metadata.modified())
        .ok();
    let age = modified.map(|modified| {
        SystemTime::now()
            .duration_since(modified)
            .unwrap_or_default()
    });
    match age {
        Some(age) if age < FRESH => {
            shared
                .tiles
                .insert(tile.clone(), State::Ready(file.clone()));
            Some(file)
        },
        // Old: shown while the server says whether it changed.
        Some(_) => {
            ask(shared, tile, key, modified);
            shared
                .tiles
                .insert(tile.clone(), State::Ready(file.clone()));
            Some(file)
        },
        None => {
            ask(shared, tile, key, None);
            None
        },
    }
}

/// The file for `tile` if it is already at hand, in memory or on disk at
/// any age, without asking for it: what a coarser zoom can show while
/// finer tiles arrive.
pub(super) fn ready(tile: &Tile) -> Option<PathBuf> {
    let tile = tile.fetched();
    ready_in(&mut shared(), &tile, || tile.file())
}

fn ready_in(shared: &mut Shared, tile: &Tile, file: impl FnOnce() -> PathBuf) -> Option<PathBuf> {
    match shared.tiles.get(tile) {
        Some(State::Ready(path) | State::Unchecked(path)) => return Some(path.clone()),
        Some(State::Waiting | State::Failed(_)) => return None,
        None => {},
    }
    let file = file();
    if !file.is_file() {
        return None;
    }
    // Availability is not freshness: a stand-in may be years old. Leave
    // it unchecked so a later `tile` call still revalidates it, without
    // statting the same stand-in on every animation frame meanwhile.
    shared
        .tiles
        .insert(tile.clone(), State::Unchecked(file.clone()));
    Some(file)
}

/// Asks for `tile` ahead of need, unless it is at hand or on its way:
/// the ring around what shows, so panning finds it ready.
pub(super) fn prefetch(tile: &Tile, key: Option<&str>) {
    let _ = self::tile(tile, key);
}

/// What went wrong fetching `provider`'s tiles last, if anything.
pub(super) fn failure(provider: MapProvider) -> Option<String> {
    // Asking for nothing is no failure.
    super::offline::check().ok()?;
    shared().failures.get(&fetched_from(provider)).cloned()
}

/// Wakes every map waiting for something to arrive (a tile, a route),
/// to draw again.
pub(super) fn wake() {
    for waiter in shared().waiters.drain(..) {
        let _ = waiter.send(());
    }
}

/// Resolves once a tile arrives (or fails), to draw again.
pub(super) fn arrival() -> futures::channel::oneshot::Receiver<()> {
    let (sender, receiver) = futures::channel::oneshot::channel();
    shared().waiters.push(sender);
    receiver
}

fn ask(shared: &mut Shared, tile: &Tile, key: Option<&str>, since: Option<SystemTime>) {
    shared.tiles.insert(tile.clone(), State::Waiting);
    shared.wanted.insert(tile.clone(), Instant::now());
    shared
        .queue
        .push_back((tile.clone(), key.map(str::to_owned), since));
    while shared.queue.len() > MOST_WAITING {
        if let Some((dropped, ..)) = shared.queue.pop_front() {
            forget(shared, &dropped);
        }
    }
    if !shared.started {
        shared.started = true;
        // Once a run, the cache is brought under its size.
        let pruning = std::thread::Builder::new()
            .name("map-tiles-prune".to_owned())
            .spawn(|| super::disk::prune(&super::disk::folder()));
        if let Err(error) = pruning {
            tracing::warn!("map tiles: no pruning: {error}");
        }
        for index in 0..WORKERS {
            let spawned = std::thread::Builder::new()
                .name(format!("map-tiles-{index}"))
                .spawn(work);
            if let Err(error) = spawned {
                tracing::warn!("map tiles: no worker: {error}");
            }
        }
    }
    SHARED.1.notify_one();
}

/// Drops a request: a map that still wants the tile asks again.
fn forget(shared: &mut Shared, tile: &Tile) {
    shared.wanted.remove(tile);
    // A tile past its week that is still shown stays shown.
    if matches!(shared.tiles.get(tile), Some(State::Waiting)) {
        shared.tiles.remove(tile);
    }
}

/// The most tiles fetched from `provider` at once.
fn connections(provider: MapProvider) -> usize {
    match fetched_from(provider) {
        MapProvider::OpenStreetMap => OSM_WORKERS,
        _ => WORKERS,
    }
}

/// The newest request its provider has a connection for, counted as running.
/// One nobody asked for lately goes: the map moved on, and drawing again lets
/// a map that still shows it ask anew.
fn next(shared: &mut Shared) -> Option<Job> {
    let mut index = shared.queue.len();
    while index > 0 {
        index -= 1;
        let tile = shared.queue[index].0.clone();
        let unwanted = shared
            .wanted
            .get(&tile)
            .is_none_or(|at| at.elapsed() > UNWANTED);
        if unwanted {
            shared.queue.remove(index);
            forget(shared, &tile);
            for waiter in shared.waiters.drain(..) {
                let _ = waiter.send(());
            }
        } else if shared.running.get(&tile.provider).copied().unwrap_or(0)
            < connections(tile.provider)
        {
            *shared.running.entry(tile.provider).or_default() += 1;
            return shared.queue.remove(index);
        }
    }
    None
}

/// A worker: takes the newest request, fetches it, and says it arrived.
fn work() {
    let agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .user_agent(concat!(
            "Moonframe/",
            env!("CARGO_PKG_VERSION"),
            " (+https://moonframe.dev)"
        ))
        .build()
        .new_agent();
    loop {
        let (tile, key, since) = {
            let mut shared = shared();
            loop {
                match next(&mut shared) {
                    Some(job) => break job,
                    None => {
                        shared = SHARED
                            .1
                            .wait(shared)
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                    },
                }
            }
        };
        let fetched = fetch(&agent, &tile, key.as_deref(), since);
        let mut shared = shared();
        shared.wanted.remove(&tile);
        if let Some(running) = shared.running.get_mut(&tile.provider) {
            *running = running.saturating_sub(1);
        }
        // A request held back for this connection can go now.
        SHARED.1.notify_all();
        match fetched {
            Ok(path) => {
                shared.failures.remove(&tile.provider);
                shared.tiles.insert(tile, State::Ready(path));
            },
            Err(problem) => {
                tracing::debug!("map tile {tile:?}: {problem}");
                // An old copy on disk still shows.
                let file = tile.file();
                let state = if file.is_file() {
                    State::Ready(file)
                } else {
                    State::Failed(Instant::now())
                };
                shared.failures.insert(tile.provider, problem);
                shared.tiles.insert(tile, state);
            },
        }
        for waiter in shared.waiters.drain(..) {
            let _ = waiter.send(());
        }
    }
}

/// Downloads `tile` to its file, whole or not at all. With `since`, the
/// date of the copy on disk, an unchanged tile costs the server nothing:
/// it answers 304, and the copy counts as fetched now.
fn fetch(
    agent: &ureq::Agent,
    tile: &Tile,
    key: Option<&str>,
    since: Option<SystemTime>,
) -> Result<PathBuf, String> {
    super::offline::check()?;
    let mut request = agent.get(&tile.url(key));
    if let Some(since) = since {
        request = request.header("If-Modified-Since", super::disk::http_date(since));
    }
    let mut response = request
        .call()
        .map_err(|error| format!("{} is not reachable: {error}", tile.provider.name()))?;
    let status = response.status().as_u16();
    if status == 304 {
        let file = tile.file();
        std::fs::File::options()
            .write(true)
            .open(&file)
            .and_then(|open| open.set_modified(SystemTime::now()))
            .map_err(|error| error.to_string())?;
        return Ok(file);
    }
    if status != 200 {
        let why = match status {
            401 | 403 => "refused the key",
            404 => "has no such tile",
            429 => "asks to slow down",
            _ => "failed",
        };
        return Err(format!("{} {why} ({status})", tile.provider.name()));
    }
    let mut bytes = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(MOST_BYTES)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if imagesize::blob_size(&bytes).is_err() {
        return Err(format!(
            "{} sent something that is not a picture",
            tile.provider.name()
        ));
    }
    let file = tile.file();
    let folder = file.parent().ok_or("no folder")?;
    std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    let mut temporary =
        tempfile::NamedTempFile::new_in(folder).map_err(|error| error.to_string())?;
    std::io::Write::write_all(&mut temporary, &bytes).map_err(|error| error.to_string())?;
    temporary
        .persist(&file)
        .map_err(|error| error.to_string())?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dense_screens_take_finer_tiles_without_2x() {
        let plain = MapProvider::OpenStreetMap;
        assert_eq!(level(plain, 15.3, 1.0), 15);
        assert_eq!(level(plain, 15.3, 2.0), 16);
        assert_eq!(level(plain, 15.0, 2.0), 16);
        assert_eq!(level(plain, 14.9, 2.0), 15);
        assert_eq!(level(MapProvider::CartoLight, 15.3, 2.0), 15);
        let most = plain.source().max_zoom;
        assert_eq!(level(plain, f64::from(most), 2.0), most);
    }

    #[test]
    fn a_tile_fills_in_its_address_and_keeps_its_key_out_of_its_file() {
        let tile = Tile {
            provider: MapProvider::MaptilerStreets,
            retina: true,
            z: 14,
            x: 2620,
            y: 6332,
        };
        assert_eq!(
            tile.url(Some("abc")),
            "https://api.maptiler.com/maps/streets-v2/256/14/2620/6332@2x.png?key=abc"
        );
        let file = tile.file();
        assert!(file.ends_with("tiles/maptiler-streets@2x/14/2620/6332.png"));
        assert!(!file.to_string_lossy().contains("abc"));
        let osm = Tile {
            provider: MapProvider::OpenStreetMap,
            retina: false,
            ..tile
        };
        assert_eq!(
            osm.url(None),
            "https://tile.openstreetmap.org/14/2620/6332.png"
        );
        assert!(!has_retina(MapProvider::OpenStreetMap));
        assert!(has_retina(MapProvider::CartoLight));
    }

    #[test]
    fn an_old_stand_in_is_still_revalidated_when_requested()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let file = folder.path().join("tile.png");
        std::fs::write(&file, b"cached tile")?;
        let old = SystemTime::now() - FRESH * 2;
        std::fs::File::options()
            .write(true)
            .open(&file)?
            .set_modified(old)?;
        let modified = std::fs::metadata(&file)?.modified()?;
        let tile = Tile {
            provider: MapProvider::OpenStreetMap,
            retina: false,
            z: 1,
            x: 0,
            y: 0,
        };
        // Inspect the queue without starting workers or reaching the network.
        let mut shared = Shared {
            started: true,
            ..Shared::default()
        };
        assert_eq!(
            ready_in(&mut shared, &tile, || file.clone()),
            Some(file.clone())
        );
        assert_eq!(
            tile_in(&mut shared, &tile, None, || file.clone()),
            Some(file.clone())
        );
        assert_eq!(
            shared.queue.front(),
            Some(&(tile.clone(), None, Some(modified)))
        );
        // The stale copy stays visible; drawing again must not queue a duplicate.
        assert_eq!(
            tile_in(&mut shared, &tile, None, || file.clone()),
            Some(file)
        );
        assert_eq!(shared.queue.len(), 1);
        Ok(())
    }

    #[test]
    fn openstreetmap_keeps_to_two_connections_while_others_take_more() {
        let tile = |provider, x| Tile {
            provider,
            retina: false,
            z: 3,
            x,
            y: 1,
        };
        let mut shared = Shared::default();
        for x in 0..3 {
            let osm = tile(MapProvider::OpenStreetMap, x);
            shared.wanted.insert(osm.clone(), Instant::now());
            shared.queue.push_back((osm, None, None));
        }
        let voyager = tile(MapProvider::CartoVoyager, 0);
        shared.wanted.insert(voyager.clone(), Instant::now());
        shared.queue.push_front((voyager.clone(), None, None));

        let taken: Vec<Tile> = std::iter::from_fn(|| next(&mut shared))
            .map(|(tile, ..)| tile)
            .collect();

        // The newest two from OpenStreetMap; the third waits, and what is
        // behind it does not wait with it.
        assert_eq!(taken, [
            tile(MapProvider::OpenStreetMap, 2),
            tile(MapProvider::OpenStreetMap, 1),
            voyager,
        ]);
        assert_eq!(shared.queue.len(), 1);
    }

    #[cfg(not(feature = "map-vector"))]
    #[test]
    fn a_fallback_vector_map_shares_openstreetmaps_tiles_and_connections() {
        let tile = |provider, x| Tile {
            provider,
            retina: false,
            z: 3,
            x,
            y: 1,
        };
        let dark = tile(MapProvider::VectorDark, 0).fetched();
        assert_eq!(dark, tile(MapProvider::OpenStreetMap, 0));
        assert_eq!(dark.file(), tile(MapProvider::OpenStreetMap, 0).file());

        let mut shared = Shared::default();
        for job in [
            tile(MapProvider::OpenStreetMap, 0),
            tile(MapProvider::VectorDark, 1).fetched(),
            tile(MapProvider::VectorLiberty, 2).fetched(),
        ] {
            shared.wanted.insert(job.clone(), Instant::now());
            shared.queue.push_back((job, None, None));
        }
        // Two connections to OpenStreetMap, whichever map asked.
        assert_eq!(
            std::iter::from_fn(|| next(&mut shared)).count(),
            OSM_WORKERS
        );
    }
}

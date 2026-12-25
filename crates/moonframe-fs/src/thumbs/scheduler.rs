//! Bounded parallel priority scheduler with cooperative cancellation,
//! deduplication, in-flight byte budget, and off-thread cache maintenance.

use {
    super::{
        Config, Stats, bucket_for,
        cache::{DiskCache, MemoryIndex},
        decode::{DecodeError, decode_and_downsample},
        safe_open::{FileStamp, OpenError, open_regular_file, quick_stamp},
    },
    std::{
        collections::HashSet,
        path::{Path, PathBuf},
        sync::{Arc, Condvar, Mutex},
        thread,
    },
};

/// Run disk eviction check every N writes (or immediately if over budget).
const EVICT_EVERY_WRITES: u64 = 16;

#[derive(Clone, Debug)]
struct LiveItem {
    path: PathBuf,
    requested_size: u32,
    bucket: u32,
    verified: bool,
    failed: bool,
}

struct State {
    config: Config,
    epoch: u64,
    live: Vec<LiveItem>,
    in_flight: HashSet<(PathBuf, u32)>,
    mem: MemoryIndex,
    inflight_bytes: usize,
    active_decoders: usize,
    writes_since_evict: u64,
    disk_bytes: u64,
    purge_disk: bool,
    shutdown: bool,
    completed: u64,
    cache_hits_mem: u64,
    cache_hits_disk: u64,
    decoded: u64,
    canceled: u64,
    failed: u64,
    unsupported: u64,
}

impl State {
    fn new(config: Config) -> Self {
        Self {
            config,
            epoch: 0,
            live: Vec::new(),
            in_flight: HashSet::new(),
            mem: MemoryIndex::default(),
            inflight_bytes: 0,
            active_decoders: 0,
            writes_since_evict: 0,
            disk_bytes: 0,
            purge_disk: false,
            shutdown: false,
            completed: 0,
            cache_hits_mem: 0,
            cache_hits_disk: 0,
            decoded: 0,
            canceled: 0,
            failed: 0,
            unsupported: 0,
        }
    }

    fn is_live(&self, path: &Path, bucket: u32) -> bool {
        self.live
            .iter()
            .any(|item| item.bucket == bucket && item.path == path)
    }

    /// Pick the highest-priority `(path, bucket)` that needs work:
    /// Pass 1: uncached misses (not in `mem`, not failed, not `in_flight`).
    /// Pass 2: cached entries that have not yet been freshness-verified this epoch.
    fn pick_next(&self) -> Option<(PathBuf, u32, bool)> {
        for item in &self.live {
            if item.failed || item.verified {
                continue;
            }
            let key = (item.path.clone(), item.bucket);
            if self.in_flight.contains(&key) {
                continue;
            }
            if self.mem.peek_cached(&item.path, item.bucket).is_none() {
                return Some((item.path.clone(), item.bucket, false));
            }
        }
        for item in &self.live {
            if item.failed || item.verified {
                continue;
            }
            let key = (item.path.clone(), item.bucket);
            if self.in_flight.contains(&key) {
                continue;
            }
            return Some((item.path.clone(), item.bucket, true));
        }
        None
    }

    fn queued_count(&self) -> usize {
        self.live
            .iter()
            .filter(|item| {
                !item.failed
                    && !item.verified
                    && !self.in_flight.contains(&(item.path.clone(), item.bucket))
            })
            .count()
    }
}

pub(super) struct Shared {
    state: Mutex<State>,
    cvar: Condvar,
    disk: DiskCache,
    // Workers only: a cache commit and its eviction accounting are atomic
    // relative to other commits. Decoding never takes this lock.
    commit: Mutex<()>,
    notify: Arc<dyn Fn() + Send + Sync + 'static>,
}

/// RAII guard that releases reserved in-flight decode bytes on drop.
struct ByteGuard {
    shared: Arc<Shared>,
    bytes: usize,
}

impl Drop for ByteGuard {
    fn drop(&mut self) {
        let mut st = lock_state(&self.shared.state);
        st.inflight_bytes = st.inflight_bytes.saturating_sub(self.bytes);
        st.active_decoders = st.active_decoders.saturating_sub(1);
        self.shared.cvar.notify_all();
    }
}

pub(super) struct Scheduler {
    shared: Arc<Shared>,
}

impl Scheduler {
    pub(super) fn new(config: Config, notify: impl Fn() + Send + Sync + 'static) -> Self {
        let workers = config.workers.max(1);
        let disk = DiskCache::new(
            config.cache_dir.clone(),
            config.max_disk_bytes,
            config.persist,
        );
        let shared = Arc::new(Shared {
            state: Mutex::new(State::new(config)),
            cvar: Condvar::new(),
            commit: Mutex::new(()),
            disk,
            notify: Arc::new(notify),
        });

        for idx in 0..workers {
            let shared_clone = Arc::clone(&shared);
            let _ = thread::Builder::new()
                .name(format!("moonframe-thumb-{idx}"))
                .spawn(move || worker_loop(&shared_clone));
        }

        Self { shared }
    }

    pub(super) fn replace(&self, demand: Vec<(PathBuf, u32)>) {
        let mut seen = HashSet::with_capacity(demand.len());
        let mut live = Vec::with_capacity(demand.len());
        for (path, requested_size) in demand {
            if seen.insert((path.clone(), requested_size)) {
                let bucket = bucket_for(requested_size);
                live.push(LiveItem {
                    path,
                    requested_size,
                    bucket,
                    verified: false,
                    failed: false,
                });
            }
        }

        let mut st = lock_state(&self.shared.state);
        st.epoch = st.epoch.saturating_add(1);
        st.live = live;
        self.shared.cvar.notify_all();
    }

    pub(super) fn ready(&self) -> Vec<(PathBuf, u32, PathBuf)> {
        let st = lock_state(&self.shared.state);
        let mut out = Vec::new();
        for item in &st.live {
            if item.failed {
                continue;
            }
            if let Some(entry) = st.mem.peek_cached(&item.path, item.bucket) {
                out.push((
                    item.path.clone(),
                    item.requested_size,
                    entry.cache_path.clone(),
                ));
            }
        }
        out
    }

    pub(super) fn stats(&self) -> Stats {
        let st = lock_state(&self.shared.state);
        let ready = st
            .live
            .iter()
            .filter(|item| !item.failed && st.mem.peek_cached(&item.path, item.bucket).is_some())
            .count();
        Stats {
            epoch: st.epoch,
            queued: st.queued_count(),
            in_flight: st.in_flight.len(),
            ready,
            completed: st.completed,
            cache_hits_mem: st.cache_hits_mem,
            cache_hits_disk: st.cache_hits_disk,
            decoded: st.decoded,
            canceled: st.canceled,
            failed: st.failed,
            unsupported: st.unsupported,
            mem_bytes: st.mem.bytes(),
            disk_bytes: st.disk_bytes,
            inflight_bytes: st.inflight_bytes,
        }
    }

    pub(super) fn clear_cache(&self) {
        let mut st = lock_state(&self.shared.state);
        st.mem.clear();
        // Cancel demand before waking workers; otherwise the visible set
        // immediately repopulates the cache while its files are being purged.
        st.live.clear();
        st.purge_disk = true;
        st.disk_bytes = 0;
        self.shared.cvar.notify_all();
    }
}

impl Drop for Scheduler {
    fn drop(&mut self) {
        // Non-blocking shutdown: wake all workers without joining threads.
        let mut st = lock_state(&self.shared.state);
        st.shutdown = true;
        st.live.clear();
        self.shared.cvar.notify_all();
    }
}

fn worker_loop(shared: &Arc<Shared>) {
    loop {
        let job = {
            let mut st = lock_state(&shared.state);
            loop {
                if st.shutdown {
                    return;
                }
                if st.purge_disk {
                    drop(st);
                    let _commit = shared.commit.lock().unwrap_or_else(|e| e.into_inner());
                    st = lock_state(&shared.state);
                    if st.purge_disk {
                        drop(st);
                        shared.disk.purge();
                        st = lock_state(&shared.state);
                        st.disk_bytes = 0;
                        st.purge_disk = false;
                        shared.cvar.notify_all();
                    }
                    continue;
                }
                if let Some((path, bucket, is_verify)) = st.pick_next() {
                    st.in_flight.insert((path.clone(), bucket));
                    break (path, bucket, is_verify);
                }
                st = wait_state(&shared.cvar, st);
            }
        };

        let (path, bucket, is_verify) = job;
        let should_notify = process_job(shared, &path, bucket, is_verify);

        {
            let mut st = lock_state(&shared.state);
            st.in_flight.remove(&(path, bucket));
            shared.cvar.notify_all();
        }

        if should_notify {
            (shared.notify)();
        }
    }
}

fn process_job(shared: &Arc<Shared>, path: &Path, bucket: u32, is_verify: bool) -> bool {
    let is_canceled = || {
        let st = lock_state(&shared.state);
        st.shutdown || !st.is_live(path, bucket)
    };

    if is_canceled() {
        bump_canceled(shared);
        return false;
    }

    let Some(stamp) = quick_stamp(path) else {
        mark_live_failed(shared, path, bucket, true);
        return false;
    };

    // Fast path 1: check in-memory freshness + negative cache.
    {
        let mut st = lock_state(&shared.state);
        if st.shutdown || !st.is_live(path, bucket) {
            st.canceled += 1;
            return false;
        }
        if st.mem.get_fresh(path, bucket, stamp).is_some() {
            mark_verified_locked(&mut st, path, bucket);
            st.cache_hits_mem += 1;
            if !is_verify {
                st.completed += 1;
                return true;
            }
            return false;
        }
        if st.mem.is_negative(path, stamp) {
            mark_failed_locked(&mut st, path, bucket, true);
            return false;
        }
    }

    // Fast path 2: persistent private disk cache hit.
    if let Some(cache_path) = shared.disk.lookup(path, stamp, bucket) {
        let byte_cost = (bucket as usize)
            .saturating_mul(bucket as usize)
            .saturating_mul(4);
        let mut st = lock_state(&shared.state);
        if st.shutdown || !st.is_live(path, bucket) {
            st.canceled += 1;
            return false;
        }
        let max_mem = st.config.max_memory_bytes;
        st.mem.insert(
            path.to_path_buf(),
            bucket,
            stamp,
            cache_path,
            byte_cost,
            max_mem,
        );
        mark_verified_locked(&mut st, path, bucket);
        st.cache_hits_disk += 1;
        st.completed += 1;
        return true;
    }

    // Cold path: safe regular-file open + decode + downsample + atomic disk write.
    let (max_source_bytes, max_source_pixels) = {
        let st = lock_state(&shared.state);
        (st.config.max_source_bytes, st.config.max_source_pixels)
    };

    let (file, open_stamp) = match open_regular_file(path, max_source_bytes) {
        Ok(pair) => pair,
        Err(OpenError::Unsupported | OpenError::TooLarge) => {
            mark_negative_and_failed(shared, path, bucket, stamp, true);
            return false;
        },
        Err(OpenError::Io) => {
            mark_live_failed(shared, path, bucket, false);
            return false;
        },
    };

    let decoded =
        match decode_and_downsample(file, bucket, max_source_pixels, &is_canceled, |needed| {
            reserve_inflight_bytes(shared, needed, path, bucket)
        }) {
            Ok(d) => d,
            Err(DecodeError::Canceled) => {
                bump_canceled(shared);
                return false;
            },
            Err(DecodeError::Unsupported) => {
                mark_negative_and_failed(shared, path, bucket, open_stamp, true);
                return false;
            },
            Err(DecodeError::Failed) => {
                mark_negative_and_failed(shared, path, bucket, open_stamp, false);
                return false;
            },
        };

    if is_canceled() {
        bump_canceled(shared);
        return false;
    }

    let _commit = shared.commit.lock().unwrap_or_else(|e| e.into_inner());
    if is_canceled() {
        bump_canceled(shared);
        return false;
    }
    let Ok(cache_path) = shared
        .disk
        .store(path, open_stamp, bucket, &decoded.png_bytes)
    else {
        mark_live_failed(shared, path, bucket, false);
        return false;
    };

    let written_len = decoded.png_bytes.len() as u64;
    let should_evict;
    let notify = {
        let mut st = lock_state(&shared.state);
        st.disk_bytes = st.disk_bytes.saturating_add(written_len);
        st.writes_since_evict = st.writes_since_evict.saturating_add(1);
        should_evict =
            st.writes_since_evict >= EVICT_EVERY_WRITES || st.disk_bytes > st.config.max_disk_bytes;
        if should_evict {
            st.writes_since_evict = 0;
        }
        if st.shutdown || !st.is_live(path, bucket) {
            st.canceled += 1;
            false
        } else {
            let max_mem = st.config.max_memory_bytes;
            st.mem.insert(
                path.to_path_buf(),
                bucket,
                open_stamp,
                cache_path,
                decoded.decoded_bytes,
                max_mem,
            );
            mark_verified_locked(&mut st, path, bucket);
            st.decoded += 1;
            st.completed += 1;
            true
        }
    };

    if should_evict {
        let remaining = shared.disk.evict_if_needed();
        let mut st = lock_state(&shared.state);
        st.disk_bytes = remaining;
    }

    notify
}

fn reserve_inflight_bytes(
    shared: &Arc<Shared>,
    needed: usize,
    path: &Path,
    bucket: u32,
) -> Option<ByteGuard> {
    let mut st = lock_state(&shared.state);
    loop {
        if st.shutdown || !st.is_live(path, bucket) {
            return None;
        }
        // Always allow progress when no other decoder is active so a single
        // valid image larger than `max_inflight_bytes` cannot deadlock.
        if st.active_decoders == 0
            || st.inflight_bytes.saturating_add(needed) <= st.config.max_inflight_bytes
        {
            st.inflight_bytes = st.inflight_bytes.saturating_add(needed);
            st.active_decoders = st.active_decoders.saturating_add(1);
            return Some(ByteGuard {
                shared: Arc::clone(shared),
                bytes: needed,
            });
        }
        st = wait_state(&shared.cvar, st);
    }
}

fn bump_canceled(shared: &Arc<Shared>) {
    let mut st = lock_state(&shared.state);
    st.canceled += 1;
}

fn mark_verified_locked(st: &mut State, path: &Path, bucket: u32) {
    for item in &mut st.live {
        if item.bucket == bucket && item.path == path {
            item.verified = true;
            item.failed = false;
        }
    }
}

fn mark_failed_locked(st: &mut State, path: &Path, bucket: u32, unsupported: bool) {
    for item in &mut st.live {
        if item.bucket == bucket && item.path == path {
            item.failed = true;
            item.verified = true;
        }
    }
    if unsupported {
        st.unsupported += 1;
    } else {
        st.failed += 1;
    }
}

fn mark_live_failed(shared: &Arc<Shared>, path: &Path, bucket: u32, unsupported: bool) {
    let mut st = lock_state(&shared.state);
    mark_failed_locked(&mut st, path, bucket, unsupported);
}

fn mark_negative_and_failed(
    shared: &Arc<Shared>,
    path: &Path,
    bucket: u32,
    stamp: FileStamp,
    unsupported: bool,
) {
    let mut st = lock_state(&shared.state);
    st.mem.mark_negative(path.to_path_buf(), stamp);
    mark_failed_locked(&mut st, path, bucket, unsupported);
}

fn lock_state(mutex: &Mutex<State>) -> std::sync::MutexGuard<'_, State> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn wait_state<'a>(
    cvar: &Condvar,
    guard: std::sync::MutexGuard<'a, State>,
) -> std::sync::MutexGuard<'a, State> {
    cvar.wait(guard)
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

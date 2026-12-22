//! Release timings without file creation. Run with:
//! `cargo test --release -p moonframe-fs --features desktop collection_bench -- --ignored --nocapture`
#![allow(clippy::unwrap_used)]
use {
    super::{FolderCollections, Publisher},
    crate::{
        dir::Entry,
        identity::Anchor,
        listing::{Cache, Options},
    },
    moonframe_core::{Data, ListSource as _},
    moonframe_desktop::{
        CollectionAccess, CollectionAnchor, CollectionQuery, CollectionRegistry, Error, HostId,
        MAX_COLLECTION_PAGE, ProviderId,
    },
    std::{
        hint::black_box,
        path::Path,
        time::{Duration, Instant},
    },
};

fn entry(i: usize) -> Entry {
    let name = format!("item-{i}.txt");
    Entry {
        id: i as u64 + 1,
        born: i as u64 + 1,
        stamp: None,
        provisional: false,
        folded: name.clone(),
        path: format!("/bench/{name}"),
        name,
        dir: false,
        package: false,
        symlink: false,
        hidden: false,
        extension: Some("txt".into()),
        kind: "Plain Text".into(),
        size: Some(i as u64),
        modified: None,
    }
}

fn time<T>(samples: &mut Vec<Duration>, work: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let result = black_box(work());
    samples.push(start.elapsed());
    result
}

fn report(name: &str, mut samples: Vec<Duration>) {
    samples.sort_unstable();
    let at = |p: usize| samples[(samples.len() - 1) * p / 100];
    let (p50, p95, p99) = (at(50), at(95), at(99));
    eprintln!(
        "collection_bench {name:<32} n={} p50={p50:?} p95={p95:?} p99={p99:?}",
        samples.len()
    );
}

#[test]
#[ignore = "release timing of 10,000 and 100,000 row collections"]
fn collection_bench() {
    for rows in [10_000, 100_000] {
        // Any readable folder names the scope. Its contents are not used.
        let path = Path::new(env!("CARGO_MANIFEST_DIR"));
        let registry = CollectionRegistry::new();
        let client = registry.client();
        let folders = FolderCollections::register(
            &registry,
            HostId::new("host").unwrap(),
            ProviderId::new("cabinet").unwrap(),
        )
        .unwrap();
        let mut publisher = Publisher::default();
        publisher.install(Some(folders.clone()));
        let mut cache = Cache::default();
        let mut entries: Vec<_> = (0..rows).map(entry).collect();
        cache.store(path.into(), Ok(entries.clone()));
        publisher.publish(path, &cache);
        let scope = folders.current().unwrap();
        let _grant = registry
            .grant(&client, scope.clone(), CollectionAccess::default())
            .unwrap();
        let query = CollectionQuery::all(scope.clone());

        let [mut open, mut page, mut seek, mut stale] = [const { Vec::new() }; 4];
        let [mut update, mut locate, mut eager] = [const { Vec::new() }; 3];
        for _ in 0..20 {
            let handle = time(&mut open, || client.open(query.clone()).unwrap()).handle;
            client.close(&handle).unwrap();
        }
        let handle = client.open(query).unwrap().handle;
        let middle = (rows / 2) as u64;
        let sample = client.page(&handle, 1, middle, 1).unwrap();
        let anchor = CollectionAnchor::new(scope, sample.items[0].id.clone(), middle);
        for i in 0..500_u64 {
            let start = i * 37 % (rows as u64 - 256);
            time(&mut page, || {
                client.page(&handle, 1, start, MAX_COLLECTION_PAGE).unwrap()
            });
        }
        for _ in 0..100 {
            assert_eq!(
                time(&mut seek, || client.seek(&handle, 1, &anchor).unwrap()),
                Some(middle)
            );
        }
        // One row appears at the top, and the selection is found again.
        let mut watch = client.watch(&handle, 1).unwrap();
        for i in 0..20 {
            entries.insert(0, entry(rows + i));
            cache.store(path.into(), Ok(entries.clone()));
            publisher.publish(path, &cache);
            time(&mut stale, || {
                assert_eq!(client.page(&handle, 1, 0, 256), Err(Error::Stale));
            });
            time(&mut update, || {
                let revision = watch.recv().unwrap().revision;
                client.page(&handle, revision, 0, 256).unwrap();
                client.seek(&handle, revision, &anchor).unwrap().unwrap()
            });
        }
        // What following a Cabinet selection adds to a changed listing.
        cache.view(path, &Options::default()).unwrap();
        let listing = cache.current(path).unwrap();
        let chosen = listing.get(rows / 2).unwrap();
        let field = |name| chosen.get(name).and_then(Data::as_str);
        let born = chosen.get("born").and_then(Data::as_i64).unwrap() as u64;
        let followed = Anchor::new(field("id").unwrap(), Some(born)).unwrap();
        for _ in 0..100 {
            assert_eq!(
                time(&mut locate, || listing.locate(&followed)),
                Some(rows / 2)
            );
        }
        // The alternative this avoids: converting every row for a reader.
        for _ in 0..5 {
            time(&mut eager, || {
                (0..listing.len())
                    .map(|i| listing.get(i).unwrap())
                    .collect::<Vec<_>>()
            });
        }
        for (name, samples) in [
            ("open + sort", open),
            ("page 256", page),
            ("seek middle", seek),
            ("stale page refused", stale),
            ("update: watch + page + seek", update),
            ("Cabinet selection locate", locate),
            ("eager conversion (avoided)", eager),
        ] {
            report(&format!("{rows} {name}"), samples);
        }
    }
}

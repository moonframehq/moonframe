//! The details pane's calls on two real engines, offline, on loopback: one
//! seeds, the other connects to it by address, and each sees the other.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    moonframe_libtorrent::{Engine, Settings, available, piece},
    std::{
        env, fs, thread,
        time::{Duration, Instant},
    },
};

fn settings(state: &std::path::Path, port: u16) -> Settings {
    Settings {
        listen_interfaces: format!("127.0.0.1:{port}"),
        fingerprint: "-RT0100-".to_owned(),
        user_agent: "Riptide/test".to_owned(),
        state_dir: state.display().to_string(),
        ..Settings::default()
    }
}

/// A one-file v1 torrent of `data` in 16 KiB pieces, bencoded by hand.
fn torrent(name: &str, data: &[u8], private: bool) -> Vec<u8> {
    use sha1_smol::Sha1;
    let piece = 16 * 1024;
    let mut pieces = Vec::new();
    for chunk in data.chunks(piece) {
        pieces.extend_from_slice(&Sha1::from(chunk).digest().bytes());
    }
    let mut info = format!(
        "d6:lengthi{}e4:name{}:{name}12:piece lengthi{piece}e6:pieces{}:",
        data.len(),
        name.len(),
        pieces.len()
    )
    .into_bytes();
    info.extend_from_slice(&pieces);
    if private {
        info.extend_from_slice(b"7:privatei1e");
    }
    info.extend_from_slice(b"e");
    let mut out = b"d7:comment5:hello10:created by6:Tester4:info".to_vec();
    out.extend_from_slice(&info);
    out.extend_from_slice(b"e");
    out
}

fn wait(engines: &mut [&mut Engine], mut done: impl FnMut(&[&mut Engine]) -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(15) {
        for engine in engines.iter_mut() {
            engine.poll();
        }
        if done(engines) {
            return true;
        }
        thread::sleep(Duration::from_millis(50));
    }
    false
}

#[test]
fn peers_pieces_web_seeds_and_bans() {
    if !available() {
        eprintln!("no libtorrent in this build: skipped");
        return;
    }
    let id = std::process::id();
    let root = env::temp_dir().join(format!("riptide-details-{id}"));
    let _ = fs::remove_dir_all(&root);
    let (seed_dir, leech_dir) = (root.join("seed"), root.join("leech"));
    fs::create_dir_all(&seed_dir).unwrap();
    fs::create_dir_all(&leech_dir).unwrap();
    let content: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
    // The seed's last piece is damaged: neither side ever completes, so
    // they stay connected rather than part as two seeds.
    let mut damaged = content.clone();
    *damaged.last_mut().unwrap() ^= 1;
    fs::write(seed_dir.join("sample.bin"), &damaged).unwrap();
    let bytes = torrent("sample.bin", &content, false);
    let port = 40_000 + u16::try_from(id % 20_000).unwrap();

    let mut seed = Engine::new(&settings(&root.join("seed-state"), port)).unwrap();
    let mut leech = Engine::new(&settings(&root.join("leech-state"), port + 1)).unwrap();
    let hash = seed
        .add_torrent(&bytes, &seed_dir.display().to_string(), false, false, false)
        .unwrap();
    leech
        .add_torrent(
            &bytes,
            &leech_dir.display().to_string(),
            false,
            false,
            false,
        )
        .unwrap();
    let mut six = vec![piece::HAVE; 7];
    six[6] = piece::MISSING;
    assert!(wait(&mut [&mut seed], |e| e[0].piece_states(&hash) == six));

    let details = seed.torrent_details(&hash);
    assert!(details.found);
    assert_eq!((details.pieces, details.piece_size), (7, 16 * 1024));
    assert_eq!(details.pieces_have, 6);
    assert_eq!(details.info_hash_v1, hash);
    assert!(details.info_hash_v2.is_empty());
    assert_eq!(details.created_by, "Tester");
    assert_eq!(details.comment, "hello");
    assert!(!seed.torrent_details("00").found);

    assert!(leech.connect_peer(&hash, "127.0.0.1", port));
    assert!(!leech.connect_peer(&hash, "not an address", port));
    assert!(wait(&mut [&mut seed, &mut leech], |e| {
        !e[0].peer_details(&hash).is_empty() && e[1].piece_states(&hash) == six
    }));
    let peer = seed.peer_details(&hash).remove(0);
    assert_eq!(peer.ip, "127.0.0.1");
    assert!(peer.flags.contains('I'), "an incoming peer: {}", peer.flags);
    assert!(matches!(peer.connection.as_str(), "BT" | "μTP"));
    // Neither has the last piece: neither can give the other anything now.
    assert!(peer.relevance.abs() < f32::EPSILON, "{peer:?}");
    assert_eq!(leech.piece_availability(&hash), vec![1, 1, 1, 1, 1, 1, 0]);
    let seen = leech.peer_details(&hash).remove(0);
    assert!(seen.downloaded >= 6 * 16 * 1024, "{seen:?}");

    let url = "http://127.0.0.1:9/seed/";
    assert!(seed.add_web_seed(&hash, url));
    assert_eq!(seed.web_seeds(&hash), vec![url.to_owned()]);
    assert!(seed.remove_web_seed(&hash, url));
    assert!(seed.web_seeds(&hash).is_empty());

    // A banned address is dropped at once.
    seed.set_banned(&["127.0.0.1".to_owned()]);
    assert!(wait(&mut [&mut seed, &mut leech], |e| e[0]
        .peer_details(&hash)
        .is_empty()));
    seed.set_banned(&[]);

    // A private torrent takes peers from its tracker alone.
    let private = torrent("private.bin", &content, true);
    fs::write(seed_dir.join("private.bin"), &content).unwrap();
    let secret = seed
        .add_torrent(
            &private,
            &seed_dir.display().to_string(),
            false,
            true,
            false,
        )
        .unwrap();
    assert!(!leech.connect_peer(&secret, "127.0.0.1", port));
    assert!(!seed.connect_peer(&secret, "127.0.0.1", port + 1));
    assert!(!seed.add_web_seed(&secret, "https://a.example/x"));
    assert!(seed.web_seeds(&secret).is_empty());
    #[allow(clippy::drop_non_drop)] // the stub build's engines hold nothing
    drop((seed, leech));
    let _ = fs::remove_dir_all(&root);
}

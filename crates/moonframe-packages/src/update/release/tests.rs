use super::*;

fn pick(assets: &[Asset], os: &str, arch: &str) -> Option<String> {
    pick_with_prefix(assets, os, arch, None)
}

fn pick_with_prefix(
    assets: &[Asset],
    os: &str,
    arch: &str,
    prefix: Option<&str>,
) -> Option<String> {
    let score = build_score(os, arch);
    let mut selected = Assets::default();
    for asset in assets {
        selected.consider(asset.clone(), prefix, &score);
    }
    selected.build.map(|(_, asset)| asset.name)
}

fn asset(name: &str) -> Asset {
    Asset {
        name: name.to_owned(),
        url: format!("https://example.com/{name}"),
    }
}

#[test]
fn versions_order_as_semver() {
    assert!(newer("0.2.0", "0.1.0"));
    assert!(newer("v1.0.0", "0.9.9"));
    assert!(newer("1.10.0", "1.9.0"));
    assert!(newer("1.0.1", "1.0"));
    assert!(newer("1.0.0", "1.0.0-beta.2"));
    assert!(newer("1.0.0-beta.10", "1.0.0-beta.2"));
    assert!(newer("1.0.0-rc.1", "1.0.0-beta.9"));
    assert!(!newer("1.0.0", "1.0.0"));
    assert!(!newer("1.0.0+build.5", "1.0.0"));
    assert!(!newer("0.9.0", "1.0.0"));
    assert!(!newer("1.0.0-beta", "1.0.0"));
    assert!(!newer("nightly", "1.0.0"));
    assert!(!newer("2.0.0", "dev"));
}

#[test]
fn picks_the_build_for_the_platform() {
    let assets = [
        asset("Moonframe-0.2.0-universal-apple-darwin.dmg"),
        asset("Moonframe-0.2.0-universal-apple-darwin.dmg.sigstore.json"),
        asset("Moonframe-0.2.0-x86_64-unknown-linux-gnu.tar.gz"),
        asset("Moonframe-0.2.0-aarch64-unknown-linux-gnu.tar.gz"),
        asset("Moonframe-0.2.0-x86_64-pc-windows-msvc.zip"),
        asset("SHA256SUMS"),
    ];
    let name = |os, arch| pick(&assets, os, arch);
    assert_eq!(
        name("macos", "aarch64").as_deref(),
        Some("Moonframe-0.2.0-universal-apple-darwin.dmg")
    );
    assert_eq!(
        name("linux", "aarch64").as_deref(),
        Some("Moonframe-0.2.0-aarch64-unknown-linux-gnu.tar.gz")
    );
    assert_eq!(
        name("linux", "x86_64").as_deref(),
        Some("Moonframe-0.2.0-x86_64-unknown-linux-gnu.tar.gz")
    );
    assert_eq!(
        name("windows", "x86_64").as_deref(),
        Some("Moonframe-0.2.0-x86_64-pc-windows-msvc.zip")
    );
    assert_eq!(name("windows", "aarch64").as_deref(), None);

    // When a Windows setup installer is present alongside the zip, prefer setup.exe.
    let with_setup = [
        asset("Moonframe-0.2.0-x86_64-pc-windows-msvc.zip"),
        asset("Moonframe-0.2.0-x86_64-pc-windows-msvc-setup.exe"),
    ];
    assert_eq!(
        pick(&with_setup, "windows", "x86_64").as_deref(),
        Some("Moonframe-0.2.0-x86_64-pc-windows-msvc-setup.exe")
    );
}

#[test]
fn filters_shared_apps_release_by_asset_prefix() {
    let assets = [
        asset("Commonplace-1.10.0-universal-apple-darwin.dmg"),
        asset("Commonplace-1.10.0-x86_64-pc-windows-msvc-setup.exe"),
        asset("Folio-1.10.0-universal-apple-darwin.dmg"),
        asset("Folio-1.10.0-x86_64-pc-windows-msvc-setup.exe"),
        asset("SHA256SUMS"),
    ];
    assert_eq!(
        pick_with_prefix(&assets, "macos", "aarch64", Some("Commonplace-")).as_deref(),
        Some("Commonplace-1.10.0-universal-apple-darwin.dmg")
    );
    assert_eq!(
        pick_with_prefix(&assets, "windows", "x86_64", Some("Folio-")).as_deref(),
        Some("Folio-1.10.0-x86_64-pc-windows-msvc-setup.exe")
    );
}

#[test]
fn prefers_the_mac_build_for_this_architecture() {
    let assets = [
        asset("App-1.0-x86_64.dmg"),
        asset("App-1.0-arm64.dmg"),
        asset("App-1.0-windows.zip"),
    ];
    assert_eq!(
        pick(&assets, "macos", "aarch64").as_deref(),
        Some("App-1.0-arm64.dmg")
    );
    assert_eq!(
        pick(&assets, "macos", "x86_64").as_deref(),
        Some("App-1.0-x86_64.dmg")
    );
    // A zip with no Mac in its name is not taken for the Mac's.
    assert_eq!(pick(&[asset("App-1.0.zip")], "macos", "aarch64"), None);
    assert_eq!(
        pick(&[asset("App.dmg")], "macos", "aarch64").as_deref(),
        Some("App.dmg")
    );
}

fn parse_release(json: &str, prefix: Option<&str>) -> GithubRelease {
    let mut de = serde_json::Deserializer::from_str(json);
    ReleaseSeed {
        asset_prefix: prefix,
    }
    .deserialize(&mut de)
    .expect("a release")
}

#[test]
fn reads_a_release() {
    let release = parse_release(
        r#"{
            "tag_name": "v0.3.0",
            "html_url": "https://github.com/moonframehq/moonframe/releases/tag/v0.3.0",
            "draft": false,
            "assets": [
                {"name": "Moonframe-0.3.0-universal-apple-darwin.dmg",
                 "browser_download_url": "https://github.com/d/Moonframe-0.3.0-universal-apple-darwin.dmg",
                 "size": 10},
                {"name": "SHA256SUMS", "browser_download_url": "https://github.com/d/SHA256SUMS"}
            ]
        }"#,
        None,
    );
    let Found::Newer(newer) = found(release, "0.1.0", &[]) else {
        panic!("0.3.0 is newer than 0.1.0");
    };
    assert_eq!(newer.version, "0.3.0");
    assert_eq!(
        newer.sums.as_deref(),
        Some("https://github.com/d/SHA256SUMS")
    );
    let release = parse_release(r#"{"tag_name": "0.1.0", "html_url": "u"}"#, None);
    assert_eq!(found(release, "0.1.0", &[]), Found::UpToDate {
        latest: "0.1.0".to_owned()
    });
}

fn check_with(
    source: &Source,
    beta: bool,
    fetch: impl FnMut(&str) -> Result<Option<ureq::Body>, String>,
) -> Result<Found, String> {
    check_pages(source, beta, PAGES, fetch)
}

#[test]
fn the_newest_page_alone_is_one_request() {
    let mut requests = 0;
    let result = check_pages(&source(), true, 1, |_| {
        requests += 1;
        let page = full_page(r#"{"tag_name":"v1.1.0","html_url":"url"}"#);
        Ok(Some(ureq::Body::builder().data(page)))
    })
    .expect("read one page");
    assert_eq!(requests, 1);
    assert!(matches!(result, Found::Newer(release) if release.version == "1.1.0"));
}

#[test]
fn a_gzipped_answer_is_decompressed() {
    use std::io::Write as _;
    let mut zip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    zip.write_all(b"[1, 2]").expect("compress");
    let zipped = zip.finish().expect("compress");
    for (encoding, sent) in [("gzip", zipped), ("identity", b"[1, 2]".to_vec())] {
        let response = ureq::http::Response::builder()
            .header("Content-Encoding", encoding)
            .body(ureq::Body::builder().data(sent))
            .expect("response");
        let text = unzipped(response).read_to_string().expect("read");
        assert_eq!(text, "[1, 2]", "{encoding}");
    }
}

fn source() -> Source {
    Source {
        repo: "owner/app".to_owned(),
        version: "1.0.0".to_owned(),
        tag_prefixes: Vec::new(),
        asset_prefix: None,
        target: None,
    }
}

#[test]
fn stable_reads_only_latest() {
    let result = check_with(&source(), false, |url| {
        assert_eq!(
            url,
            "https://api.github.com/repos/owner/app/releases/latest"
        );
        let release = r#"{"tag_name":"v1.0.0","html_url":"stable"}"#;
        Ok(Some(ureq::Body::builder().data(release)))
    })
    .expect("read the stable release");
    assert_eq!(result, Found::UpToDate {
        latest: "1.0.0".to_owned()
    });
}

#[test]
fn bundled_app_scans_apps_v_releases_and_skips_prereleases_when_stable() {
    let src = Source {
        repo: "moonframehq/moonframe".to_owned(),
        version: "1.9.0".to_owned(),
        tag_prefixes: vec!["apps-v".to_owned()],
        asset_prefix: Some("Folio-".to_owned()),
        target: None,
    };
    let page = r#"[
        {"tag_name": "v2.0.0", "html_url": "moonframe-itself", "assets": []},
        {"tag_name": "apps-v1.11.0-beta.1", "html_url": "beta", "prerelease": true, "assets": []},
        {"tag_name": "apps-v1.10.0", "html_url": "apps-stable", "prerelease": false, "assets": [
            {"name": "Commonplace-1.10.0-universal-apple-darwin.dmg", "browser_download_url": "c-mac"},
            {"name": "Folio-1.10.0-universal-apple-darwin.dmg", "browser_download_url": "f-mac"},
            {"name": "Folio-1.10.0-x86_64-unknown-linux-gnu.tar.gz", "browser_download_url": "f-lin-x64"},
            {"name": "Folio-1.10.0-aarch64-unknown-linux-gnu.tar.gz", "browser_download_url": "f-lin-arm"},
            {"name": "Folio-1.10.0-x86_64-pc-windows-msvc-setup.exe", "browser_download_url": "f-win"},
            {"name": "SHA256SUMS", "browser_download_url": "sums"}
        ]}
    ]"#;
    let result = check_with(&src, false, |_| Ok(Some(ureq::Body::builder().data(page))))
        .expect("scan apps-v releases");
    let Found::Newer(release) = result else {
        panic!("expected apps-v1.10.0");
    };
    assert_eq!(release.version, "1.10.0");
    assert_eq!(release.page, "apps-stable");
    assert_eq!(release.sums.as_deref(), Some("sums"));
    if let Some(asset) = release.asset {
        assert!(asset.name.starts_with("Folio-"), "{}", asset.name);
    }
}

#[test]
fn an_app_sharing_a_repository_reads_only_its_own_tags() {
    let shared = Source {
        tag_prefixes: vec!["moonmap-v".to_owned()],
        version: "1.0.1".to_owned(),
        ..source()
    };
    let releases = r#"[
        {"tag_name": "v9.0.0", "html_url": "moonframe"},
        {"tag_name": "moonmail-v8.0.0", "html_url": "another app"},
        {"tag_name": "moonmap-v1.0.2", "html_url": "own"},
        {"tag_name": "apps-v7.0.0", "html_url": "examples"}
    ]"#;
    let found = check_with(&shared, false, |_| {
        Ok(Some(ureq::Body::builder().data(releases)))
    })
    .expect("scan");
    let Found::Newer(release) = found else {
        panic!("expected moonmap-v1.0.2");
    };
    assert_eq!(
        (release.version.as_str(), release.page.as_str()),
        ("1.0.2", "own")
    );
}

#[test]
fn a_bundled_app_takes_the_newest_of_the_shared_and_its_own_releases() {
    let simple = Source {
        tag_prefixes: vec!["apps-v".to_owned(), "simple-v".to_owned()],
        asset_prefix: Some("Simple-".to_owned()),
        ..source()
    };
    let newest = |shared: &str, own: &str| {
        let releases = format!(
            r#"[
                {{"tag_name": "folio-v9.0.0", "html_url": "another app"}},
                {{"tag_name": "simple-notes-v8.0.0", "html_url": "a longer name"}},
                {{"tag_name": "apps-v{shared}", "html_url": "shared"}},
                {{"tag_name": "simple-v{own}", "html_url": "own"}}
            ]"#
        );
        let found = check_with(&simple, false, |_| {
            Ok(Some(ureq::Body::builder().data(releases.clone())))
        });
        match found.expect("scan") {
            Found::Newer(release) => (release.version, release.page),
            other => panic!("expected a newer release, not {other:?}"),
        }
    };
    assert_eq!(
        newest("1.11.58", "1.11.60"),
        ("1.11.60".to_owned(), "own".to_owned())
    );
    assert_eq!(
        newest("1.11.61", "1.11.60"),
        ("1.11.61".to_owned(), "shared".to_owned())
    );
}

fn full_page(release: &str) -> String {
    format!("[{}]", vec![release; PER_PAGE].join(","))
}

#[test]
fn beta_reads_asset_heavy_pages_and_finds_a_later_version() {
    // Large asset lists can exceed the old 4 MiB limit several times over.
    let asset = format!(
        r#"{{"name":"build","browser_download_url":"url","label":"{}"}}"#,
        "x".repeat(4_000)
    );
    let builds = vec![asset.as_str(); 30].join(",");
    let release = format!(r#"{{"tag_name":"v1.1.0","html_url":"old","assets":[{builds}]}}"#);
    let first = full_page(&release);
    assert!(first.len() > 10 * 1024 * 1024);
    let second = r#"[
        {"tag_name":"v2.0.0","html_url":"draft","draft":true},
        {"tag_name":"v1.2.0-beta.1","html_url":"beta","prerelease":true,"assets":[
            {"name":"App.dmg","browser_download_url":"macos"},
            {"name":"App.AppImage","browser_download_url":"linux"},
            {"name":"App.msi","browser_download_url":"windows"},
            {"name":"SHA256SUMS","browser_download_url":"sums"}
        ]}
    ]"#;
    let mut pages = [first, second.to_owned()].into_iter().enumerate();
    let result = check_with(&source(), true, |url| {
        let (index, page) = pages.next().expect("stop at the short page");
        assert!(url.ends_with(&format!("?per_page={PER_PAGE}&page={}", index + 1)));
        Ok(Some(ureq::Body::builder().data(page)))
    })
    .expect("read both pages");
    let Found::Newer(release) = result else {
        panic!("expected the newer beta");
    };
    assert_eq!(release.version, "1.2.0-beta.1");
    assert_eq!(release.sums.as_deref(), Some("sums"));
    let os = std::env::consts::OS;
    if matches!(os, "macos" | "linux" | "windows") {
        assert_eq!(release.asset.expect("platform build").url, os);
    }
}

#[test]
fn beta_stops_at_the_page_bound_and_keeps_an_earlier_winner() {
    let mut requests = 0;
    let result = check_with(&source(), true, |_| {
        requests += 1;
        assert!(requests <= PAGES);
        let tag = if requests == 1 {
            "v2.0.0"
        } else {
            "v1.1.0"
        };
        let release = format!(r#"{{"tag_name":"{tag}","html_url":"url"}}"#);
        Ok(Some(ureq::Body::builder().data(full_page(&release))))
    })
    .expect("bounded scan");
    assert_eq!(requests, PAGES);
    assert!(matches!(result, Found::Newer(release) if release.version == "2.0.0"));
}

#[test]
fn beta_rejects_incomplete_pages_and_trailing_data() {
    for page in [r#"[{"tag_name":"v2.0.0","html_url":"beta"}"#, "[] garbage"] {
        let result = check_with(&source(), true, |_| {
            Ok(Some(ureq::Body::builder().data(page)))
        });
        assert!(result.is_err());
    }
}

fn newest(page: &str) -> Option<GithubRelease> {
    let mut releases = Releases {
        best: None,
        beta: true,
        tag_prefixes: &[],
        asset_prefix: None,
        current: "1.1.0",
        notes: Notes::default(),
    };
    releases.read_page(page.as_bytes()).expect("releases");
    releases.best
}

#[test]
fn beta_takes_the_newest_release_with_pre_releases() {
    let all = r#"[
        {"tag_name": "v1.2.0-beta.1", "html_url": "b1", "prerelease": true},
        {"tag_name": "v1.3.0-beta.1", "html_url": "draft", "draft": true},
        {"tag_name": "v1.1.0", "html_url": "stable"},
        {"tag_name": "nightly", "html_url": "nightly", "prerelease": true},
        {"tag_name": "v1.2.0-beta.2", "html_url": "b2", "prerelease": true}
    ]"#;
    let release = newest(all).expect("a release");
    assert_eq!(release.html_url, "b2");
    let Found::Newer(newer) = found(release, "1.1.0", &[]) else {
        panic!("1.2.0-beta.2 is newer than 1.1.0");
    };
    assert_eq!(newer.version, "1.2.0-beta.2");
    // Once the stable release is out, it beats its betas.
    let all = r#"[
        {"tag_name": "v1.2.0", "html_url": "stable"},
        {"tag_name": "v1.2.0-rc.1", "html_url": "rc", "prerelease": true}
    ]"#;
    assert_eq!(newest(all).map(|r| r.html_url).as_deref(), Some("stable"));
    assert!(newest("[]").is_none());
}

#[test]
fn it_gathers_the_notes_since_the_running_version() {
    let result = check_with(&source(), true, |_| {
        Ok(Some(ureq::Body::builder().data(
            r#"[
                {"tag_name": "v9.1.0", "html_url": "b", "body": "* Two by @a in https://x"},
                {"tag_name": "v9.2.0", "html_url": "c", "body": "* Three"},
                {"tag_name": "v9.0.0", "html_url": "a", "body": null},
                {"tag_name": "v0.0.1", "html_url": "old", "body": "* Old"}
            ]"#,
        )))
    });
    let Ok(Found::Newer(release)) = result else {
        panic!("9.2.0 is newer: {result:?}");
    };
    assert_eq!(release.version, "9.2.0");
    assert_eq!(release.notes, ["Three", "Two"]);
}

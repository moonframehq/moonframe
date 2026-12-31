use crate::packages::{
    git::git,
    install, link,
    publish::{Snapshot, checked_branch, previous, run},
    tests::{
        repo, run_git,
        wasm::{WASM_CRATE, WASM_LOCK, WASM_MANIFEST, WIT, wasm_source},
        write,
    },
    update,
};

const MAIN: &str = "return mod { view = function() return ui.text 'Hello' end }";
const GUEST: &[u8] =
    include_bytes!("../../../../moonframe-providers/tests/fixtures/desktop-guest/provider.wasm");
const BYTECODE: &str = "providers/hello/provider.wasm";
const MANIFEST: &str = "providers/hello/provider.toml";

#[test]
fn prebuilt_requires_a_wasm_provider_and_an_unambiguous_runtime() {
    use crate::packages::Contents;

    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path();
    write(folder, MANIFEST, "kind = 'process'\ncommand = ['echo']");
    std::fs::write(folder.join(BYTECODE), GUEST).unwrap();
    assert!(Contents::read(folder, "hello").is_err());
    write(folder, MANIFEST, "kind = 'wasm'");
    std::fs::write(folder.join("other.wasm"), GUEST).unwrap();
    assert!(Contents::read(folder, "hello").is_err());
    std::fs::remove_file(folder.join("other.wasm")).unwrap();
    std::fs::write(folder.join(BYTECODE), b"\0asm\x01\0\0\0").unwrap();
    assert!(Contents::read(folder, "hello").is_err());
    std::fs::write(folder.join(BYTECODE), GUEST).unwrap();
    assert!(Contents::read(folder, "hello").is_ok());
    write(folder, "providers/hello/Cargo.toml", WASM_CRATE);
    assert!(Contents::read(folder, "hello").is_err());
}

#[cfg(feature = "wasm")]
#[test]
fn prebuilt_publishes_installs_and_runs_without_cargo() {
    use {
        moonframe_providers::{Event, Providers},
        std::{
            fs,
            sync::{Arc, mpsc},
            time::Duration,
        },
    };

    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path().join("author");
    let remote = temp.path().join("hello");
    let user = temp.path().join("reader");
    write(
        &folder,
        MANIFEST,
        "kind = 'wasm'\ncapabilities = ['http']\n[http]\nhosts = ['example.com']\n[settings]\nauto = true\nobject = 'example'",
    );
    write(&folder, "providers/hello/source/Cargo.toml", WASM_CRATE);
    write(
        &folder,
        "providers/hello/source/src/lib.rs",
        "compile_error!(\"never build this\");",
    );
    fs::write(folder.join(BYTECODE), GUEST).unwrap();
    fs::create_dir(&remote).unwrap();
    run_git(&remote, &["init", "--bare"]);
    let url = remote.to_str().unwrap();
    let published = Snapshot::new(&folder, "hello").unwrap();
    published
        .push(url, "main", "local/hello", None, "123+alice")
        .unwrap();
    install(&user, url, &|contents| {
        assert!(contents.trusted().next().is_none());
        assert!(
            contents
                .asks
                .iter()
                .any(|(name, asks)| name == "hello" && asks.iter().any(|(key, _)| key == "http"))
        );
        Ok(())
    })
    .unwrap();
    let installed = user.join("packages/local/hello");
    assert_eq!(fs::read(installed.join(BYTECODE)).unwrap(), GUEST);
    assert!(installed.join("providers/hello/source/Cargo.toml").exists());
    let cache = temp.path().join("builds");
    let (send, receive) = mpsc::channel();
    let mut providers = Providers::start(
        installed.as_path().into(),
        &cache,
        Arc::new(move |event| {
            if !matches!(event, Event::State { .. }) {
                let _ = send.send(event);
            }
        }),
    );
    let event = receive.recv_timeout(Duration::from_secs(20)).unwrap();
    assert!(
        matches!(&event, Event::Published { provider, .. } if provider == "hello"),
        "{event:?}"
    );
    providers.shutdown();
    assert!(!cache.exists());
}

#[test]
fn third_party_bytecode_requires_consent_even_without_capabilities() {
    use crate::packages::plugins::{DECLINED, Meets, install_address_with};

    let temp = tempfile::tempdir().unwrap();
    let folder = repo(temp.path(), "hello", &[(MANIFEST, "kind = 'wasm'")]);
    std::fs::write(folder.join(BYTECODE), GUEST).unwrap();
    run_git(&folder, &["add", "--force", BYTECODE]);
    run_git(&folder, &["commit", "-m", "Ship bytecode"]);
    let user = temp.path().join("reader");
    let error = install_address_with(
        &user,
        &[],
        folder.to_str().unwrap(),
        &|asks| {
            let notice = asks
                .iter()
                .find(|ask| ask.title == "Run precompiled WebAssembly")
                .unwrap();
            assert!(notice.what.contains("hello"));
            assert!(notice.what.contains("cannot verify"));
            false
        },
        &Meets {
            on: &[],
            ask: &|_| true,
        },
    )
    .unwrap_err();
    assert_eq!(error, DECLINED);
    assert!(!user.join("packages/local/hello").exists());
}

#[test]
fn invalid_prebuilt_cannot_be_published_or_replace_a_working_install() {
    let temp = tempfile::tempdir().unwrap();
    let folder = repo(temp.path(), "hello", &[("mods/hello/main.luau", MAIN)]);
    let user = temp.path().join("user");
    install(&user, folder.to_str().unwrap(), &|_| Ok(())).unwrap();
    write(&folder, MANIFEST, "kind = 'wasm'");
    // A well-formed empty component has no provider exports.
    std::fs::write(folder.join(BYTECODE), b"\0asm\x0d\0\x01\0").unwrap();
    assert!(Snapshot::new(&folder, "hello").is_err());
    run_git(&folder, &["add", "--force", "providers"]);
    run_git(&folder, &["commit", "-m", "Invalid component"]);
    let results = update(&user, Some("hello"), &[], &|_| Ok(())).unwrap();
    let problem = results[0].1.as_ref().unwrap_err();
    assert!(problem.replace('\\', "/").contains(BYTECODE), "{problem}");
    assert!(!user.join("packages/local/hello").join(BYTECODE).exists());
    assert!(
        user.join("packages/local/hello/mods/hello/main.luau")
            .exists()
    );
}

#[test]
fn publishing_respects_parent_and_private_exclusions_even_for_tracked_files() {
    let temp = tempfile::tempdir().unwrap();
    let parent = repo(temp.path(), "private", &[
        ("plugin/main.luau", MAIN),
        ("plugin/tests/tracked.luau", "private"),
        ("plugin/tests/public.luau", "public"),
    ]);
    let plugin = parent.join("plugin");
    write(&parent, ".gitignore", "/plugin/tests/tracked.luau\n");
    write(&parent, ".git/info/exclude", "plugin/tests/token.txt\n");
    write(&plugin, ".gitignore", "tests/local.txt\n");
    write(&plugin, "tests/local.txt", "private");
    write(&plugin, "tests/token.txt", "private");
    let before = git(&parent, &["ls-files", "--stage"]).unwrap();
    let snapshot = Snapshot::new(&plugin, "plugin").unwrap();
    assert_eq!(
        git(snapshot.temp.path(), &["ls-files"]).unwrap(),
        "main.luau\ntests/public.luau"
    );
    assert_eq!(git(&parent, &["ls-files", "--stage"]).unwrap(), before);
}

#[test]
fn only_the_named_public_repository_can_receive_a_plugin() {
    let data = r#"{"full_name":"Owner/hello","visibility":"public","default_branch":"trunk"}"#;
    assert_eq!(checked_branch("owner/hello", data).unwrap(), "trunk");
    assert!(checked_branch("other/hello", data).is_err());
    for visibility in ["private", "internal"] {
        assert!(checked_branch("owner/hello", &data.replace("public", visibility)).is_err());
    }
}

#[test]
fn preview_of_a_plain_link_is_local_and_bound_to_the_files_and_destination() {
    let temp = tempfile::tempdir().unwrap();
    let user = temp.path().join("user");
    let folder = temp.path().join("My Plugins/hello");
    write(&folder, "main.luau", MAIN);
    write(&folder, ".env", "SECRET");
    write(&folder, "notes.txt", "private");
    write(&folder, ".gitignore", "tests/local.luau\n");
    write(&folder, "tests/local.luau", "secret");
    write(&folder, "tests/test.luau", "return {}");
    write(&folder, "providers/hello/target/output", "local");
    write(&folder, "providers/hello/.env", "token");
    write(&folder, "providers/hello/credentials.json", "{}");
    write(&folder, "providers/hello/server.KEY", "private");
    link(&user, folder.to_str().unwrap(), &|_| Ok(())).unwrap();
    run(&user, &["hello", "owner/hello"]).unwrap();
    let snapshot = Snapshot::new(&folder, "hello").unwrap();
    let files = git(snapshot.temp.path(), &["ls-files"]).unwrap();
    assert_eq!(files, "main.luau\ntests/test.luau");
    assert!(!folder.join(".git").exists());
    let code = snapshot.review("local/hello", "owner/hello", None, None);
    assert_ne!(
        code,
        snapshot.review("local/hello", "other/hello", None, None)
    );
    assert_ne!(
        code,
        snapshot.review("local/hello", "owner/hello", Some("main"), None)
    );
    write(&folder, "main.luau", "return mod {}");
    let error = run(&user, &["local/hello", "owner/hello", "--public", &code]).unwrap_err();
    assert!(error.contains("preview does not match"), "{error}");
    assert!(run(&user, &["hello", "-x/hello"]).is_err());
    assert!(run(&user, &["hello", "owner/hello", "--public"]).is_err());
}

#[test]
fn publishing_excalidraw_installs_the_complete_editor_without_its_build_tree() {
    use std::{fs, path::Path};

    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins/excalidraw");
    let snapshot = Snapshot::new(&folder, "excalidraw").unwrap();
    assert!(
        snapshot
            .omitted_pages
            .iter()
            .any(|page| page == "page/src/index.html")
    );
    let temp = tempfile::tempdir().unwrap();
    let remote = temp.path().join("excalidraw");
    fs::create_dir(&remote).unwrap();
    run_git(&remote, &["init", "--bare"]);
    let url = remote.to_str().unwrap();
    snapshot
        .push(url, "main", "local/excalidraw", None, "123+alice")
        .unwrap();
    let user = temp.path().join("reader");
    install(&user, url, &|_| Ok(())).unwrap();
    let installed = user.join("packages/local/excalidraw");
    assert!(installed.join("components/excalidraw.luau").is_file());
    assert!(installed.join("web/index.html").is_file());
    assert!(!installed.join("page").exists());
    for file in fs::read_dir(folder.join("web")).unwrap() {
        let file = file.unwrap();
        let shipped = installed.join("web").join(file.file_name());
        // The author's checkout and a fresh clone may use different line endings.
        let text = |path| fs::read_to_string(path).unwrap().replace("\r\n", "\n");
        assert!(text(file.path()) == text(shipped), "{:?}", file.file_name());
    }
}

#[test]
fn web_pages_cannot_silently_disappear_from_the_reviewed_snapshot() {
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path();
    write(folder, "main.luau", MAIN);
    write(folder, "editor/index.html", "editor");
    let error = Snapshot::new(folder, "hello").err().unwrap();
    assert!(error.contains("editor/index.html"), "{error}");
    write(folder, ".gitignore", "editor/\nweb/index.html\n");
    write(folder, "web/index.html", "editor");
    let error = Snapshot::new(folder, "hello").err().unwrap();
    assert!(error.contains("web/index.html"), "{error}");
    write(folder, ".gitignore", "editor/\nweb/private.js\n");
    write(folder, "web/private.js", "private");
    write(folder, "web/.env", "private");
    write(folder, "web/credentials.json", "private");
    let first = Snapshot::new(folder, "hello").unwrap();
    let files = git(first.temp.path(), &["ls-files"]).unwrap();
    assert_eq!(files, "main.luau\nweb/index.html");
    write(folder, "web/editor.js", "updated");
    let next = Snapshot::new(folder, "hello").unwrap();
    assert_ne!(first.tree, next.tree);
    write(folder, "another/index.html", "source");
    let changed = Snapshot::new(folder, "hello").unwrap();
    assert_eq!(changed.tree, next.tree);
    assert_ne!(
        changed.review("local/hello", "owner/hello", None, None),
        next.review("local/hello", "owner/hello", None, None)
    );
}

#[test]
fn published_snapshots_install_and_update_without_exposing_private_history() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let folder = repo(dir, "local", &[
        ("private.txt", "not for sharing"),
        ("main.luau", MAIN),
    ]);
    let before = git(&folder, &["rev-parse", "HEAD"]).unwrap();
    let remote = dir.join("hello");
    std::fs::create_dir(&remote).unwrap();
    run_git(&remote, &["init", "--bare"]);
    let url = remote.to_str().unwrap();
    let id = "local/hello";
    let author = "123+alice";
    let first = Snapshot::new(&folder, "hello").unwrap();
    assert!(
        previous(first.temp.path(), url, "main", id)
            .unwrap()
            .is_none()
    );
    let published = first.push(url, "main", id, None, author).unwrap();
    assert_eq!(git(&remote, &["rev-list", "--all"]).unwrap(), published);
    assert_eq!(
        git(&remote, &["ls-tree", "--name-only", "HEAD"]).unwrap(),
        "main.luau"
    );
    assert_eq!(
        git(&remote, &["log", "-1", "--format=%ae"]).unwrap(),
        "123+alice@users.noreply.github.com"
    );
    let user = dir.join("reader");
    install(&user, url, &|_| Ok(())).unwrap();
    let installed = user.join("packages/local/hello");
    assert_eq!(
        std::fs::read_to_string(installed.join("main.luau")).unwrap(),
        MAIN
    );

    write(&folder, "README.md", "Hello!");
    let second = Snapshot::new(&folder, "hello").unwrap();
    let parent = previous(second.temp.path(), url, "main", id).unwrap();
    assert_eq!(parent.as_deref(), Some(published.as_str()));
    assert!(previous(second.temp.path(), url, "main", "local/other").is_err());
    second
        .push(url, "main", id, parent.as_deref(), author)
        .unwrap();
    assert_eq!(git(&remote, &["rev-parse", "HEAD^"]).unwrap(), published);
    assert_eq!(git(&remote, &["show", "HEAD:README.md"]).unwrap(), "Hello!");
    update(&user, Some("hello"), &[], &|_| Ok(())).unwrap();
    assert_eq!(
        std::fs::read_to_string(installed.join("README.md")).unwrap(),
        "Hello!"
    );
    assert_eq!(git(&folder, &["rev-parse", "HEAD"]).unwrap(), before);
    assert!(git(&folder, &["remote"]).unwrap().is_empty());

    let edited = repo(dir, "unrelated", &[("README.md", "Someone's edits")]);
    assert!(previous(second.temp.path(), edited.to_str().unwrap(), "main", id).is_err());
}

#[cfg(unix)]
#[test]
fn publishing_never_follows_a_link_out_of_the_plugin() {
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path().join("hello");
    write(temp.path(), "private", MAIN);
    std::fs::create_dir(&folder).unwrap();
    std::os::unix::fs::symlink("../private", folder.join("main.luau")).unwrap();
    assert!(Snapshot::new(&folder, "hello").is_err());
}

#[test]
fn a_source_publication_includes_the_crate_and_lockfile() {
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path();
    write(folder, "mods/hello/main.luau", MAIN);
    write(folder, "providers/hello/provider.toml", "kind = 'wasm'");
    write(folder, "providers/hello/provider.wasm", "\0asm");
    assert!(Snapshot::new(folder, "hello").is_err());
    std::fs::remove_file(folder.join("providers/hello/provider.wasm")).unwrap();
    write(folder, "providers/hello/Cargo.toml", WASM_MANIFEST);
    write(folder, "providers/hello/Cargo.lock", WASM_LOCK);
    write(folder, "providers/hello/provider.wit", WIT);
    write(folder, "providers/hello/src/lib.rs", &wasm_source());
    let published = Snapshot::new(folder, "hello").unwrap();
    let files = git(published.temp.path(), &["ls-files"]).unwrap();
    assert!(files.contains("providers/hello/Cargo.lock"));
    assert!(files.contains("providers/hello/src/lib.rs"));
    assert!(!files.contains("provider.wasm"));
    let user = tempfile::tempdir().unwrap();
    let remote = user.path().join("hello");
    std::fs::create_dir(&remote).unwrap();
    run_git(&remote, &["init", "--bare"]);
    let url = remote.to_str().unwrap();
    published
        .push(url, "main", "local/hello", None, "123+alice")
        .unwrap();
    install(&user.path().join("profile"), url, &|_| Ok(())).unwrap();
}

#[cfg(feature = "wasm")]
#[test]
fn failed_validation_and_checkout_preserve_both_approval_files() {
    use {
        crate::packages::{Contents, approve},
        std::fs,
    };

    let temp = tempfile::tempdir().unwrap();
    let folder = repo(temp.path(), "hello", &[
        ("mods/hello/main.luau", MAIN),
        ("components/dialog.luau", "return {}"),
        (
            MANIFEST,
            "kind = 'wasm'\ncapabilities = ['http']\n[http]\nhosts = ['old.example.com']",
        ),
    ]);
    fs::write(folder.join(BYTECODE), GUEST).unwrap();
    run_git(&folder, &["add", "--force", BYTECODE]);
    run_git(&folder, &["commit", "-m", "Initial guest"]);
    let user = temp.path().join("reader");
    let allow = |contents: &Contents| approve(contents, &["drawn/dialog".into()], true, &user);
    install(&user, folder.to_str().unwrap(), &allow).unwrap();
    let permissions =
        || ["capabilities.toml", "replaces.toml"].map(|file| fs::read(user.join(file)).unwrap());
    let before = permissions();
    let installed = user.join("packages/local/hello");
    let change = || {
        update(&user, Some("hello"), &[], &allow)
            .unwrap()
            .remove(0)
            .1
    };
    write(
        &folder,
        MANIFEST,
        "kind = 'wasm'\ncapabilities = ['http']\n[http]\nhosts = ['new.example.com']",
    );
    fs::remove_file(folder.join("components/dialog.luau")).unwrap();
    fs::write(folder.join(BYTECODE), b"\0asm\x0d\0\x01\0").unwrap();
    run_git(&folder, &[
        "commit",
        "-am",
        "Invalid provider with new reach",
    ]);
    let problem = change().unwrap_err();
    assert!(problem.replace('\\', "/").contains(BYTECODE), "{problem}");
    assert_eq!(permissions(), before);
    fs::write(folder.join(BYTECODE), GUEST).unwrap();
    run_git(&folder, &["commit", "-am", "Valid provider"]);
    // A real local edit makes Git reject the final checkout after approval.
    write(
        &installed,
        "components/dialog.luau",
        "return { local_edit = true }",
    );
    assert!(change().unwrap_err().contains("cannot check out"));
    assert_eq!(permissions(), before);
    write(&installed, "components/dialog.luau", "return {}");
    change().unwrap();
    let after = permissions();
    assert_ne!(after[0], before[0]);
    assert_ne!(after[1], before[1]);
    assert!(
        String::from_utf8(after[0].clone())
            .unwrap()
            .contains("new.example.com")
    );
}

#[cfg(feature = "wasm")]
#[test]
fn wasm_builds_only_after_approval_and_a_bad_update_never_goes_live() {
    use crate::packages::plugins::{DECLINED, Meets, install_address_with, update_address};

    let temp = tempfile::tempdir().unwrap();
    let user = temp.path().join("user");
    let source = "providers/hello/src/lib.rs";
    let broken = "compile_error!(\"broken guest\");";
    let folder = repo(temp.path(), "hello", &[
        ("mods/hello/main.luau", MAIN),
        ("providers/hello/provider.toml", "kind = 'wasm'"),
        ("providers/hello/Cargo.toml", WASM_CRATE),
        (source, broken),
    ]);
    let url = folder.to_str().unwrap();
    let install = |yes| {
        install_address_with(&user, &[], url, &|_| yes, &Meets {
            on: &[],
            ask: &|_| true,
        })
    };
    let installed = user.join("packages/local/hello");
    assert_eq!(install(false).unwrap_err(), DECLINED);
    let error = install(true).unwrap_err();
    assert!(error.contains("broken guest"), "{error}");
    assert!(!installed.exists());
    assert!(!user.join("capabilities.toml").exists());
    write(&folder, source, "");
    run_git(&folder, &["commit", "-am", "Buildable"]);
    let problem = install(true).unwrap_err();
    assert!(problem.contains("Invalid Wasm provider"), "{problem}");
    assert!(!installed.exists());
    write(&folder, source, &wasm_source());
    write(&folder, "providers/hello/Cargo.toml", WASM_MANIFEST);
    write(&folder, "providers/hello/Cargo.lock", WASM_LOCK);
    write(&folder, "providers/hello/provider.wit", WIT);
    run_git(&folder, &["add", "providers"]);
    run_git(&folder, &["commit", "-m", "Working provider"]);
    install(true).unwrap();
    let installed_source = std::fs::read(installed.join(source)).unwrap();
    assert!(!installed.join("providers/hello/provider.wasm").exists());
    assert!(!installed.join("providers/hello/target").exists());
    write(&folder, source, broken);
    run_git(&folder, &["commit", "-am", "Broken again"]);
    let error = update_address(&user, &[], "local/hello", &|_| true).unwrap_err();
    assert!(error.contains("broken guest"), "{error}");
    let results = update(&user, Some("hello"), &[], &|_| Ok(())).unwrap();
    assert!(results[0].1.as_ref().unwrap_err().contains("broken guest"));
    write(&folder, source, "");
    run_git(&folder, &["commit", "-am", "Missing exports"]);
    let error = update_address(&user, &[], "local/hello", &|_| true).unwrap_err();
    assert!(error.contains("Invalid Wasm provider"), "{error}");
    assert_eq!(
        std::fs::read(installed.join(source)).unwrap(),
        installed_source
    );
}

use {
    super::*,
    crate::packages::{
        link,
        plugins::{ANY, bundled, install, install_from, installed, remove},
        tests::{repo, run_git, write},
    },
    std::cell::RefCell,
};

const MOD: &str = "return mod { view = function() return ui.text 'hi' end }";

fn main_of(own: &Path, id: &str) -> String {
    fs::read_to_string(own.join(DIR).join(id).join("mods/notes/main.luau")).unwrap()
}

fn never(asks: Vec<Ask>) -> bool {
    panic!("asked {asks:?}")
}

/// Ships the version `version` of the plugin `notes` in `shelf`.
fn ship(shelf: &Path, version: &str, more: &str) -> Vec<Listing> {
    let notes = shelf.join("notes");
    let manifest = format!("[plugin]\nversion = '{version}'\nnews = 'Is {version}'\n{more}");
    write(&notes, "moonframe.toml", &manifest);
    let main = format!("-- {version}\n{MOD}");
    write(&notes, "mods/notes/main.luau", &main);
    bundled(&[notes])
}

#[test]
fn a_shipped_plugin_follows_the_app_and_goes_back() {
    let dir = tempfile::tempdir().unwrap();
    let (own, shelf) = (dir.path().join("own"), dir.path().join("shelf"));
    let id = "bundled/notes";
    let first = ship(&shelf, "1.0.0", "");
    install(&own, &[], &first[0], &never).unwrap();
    let found = versions(&own, &first).unwrap();
    assert!(found.automatic && found.newer.is_empty() && found.before.is_empty());
    assert_eq!(found.here[id], "1.0.0");
    assert_eq!(update_all(&own, &[], &first).unwrap(), Updated::default());

    let second = ship(&shelf, "1.10", "");
    let found = versions(&own, &second).unwrap();
    let newer = &found.newer[id];
    assert_eq!(newer.version.as_deref(), Some("1.10"));
    assert_eq!(newer.news.as_deref(), Some("Is 1.10"));
    assert!(!newer.edited && !newer.left && newer.needs.is_none());

    let done = update_all(&own, &[], &second).unwrap();
    assert_eq!(done.updated, ["Notes"]);
    assert!(main_of(&own, id).contains("1.10"));
    let found = versions(&own, &second).unwrap();
    assert!(found.newer.is_empty());
    assert_eq!(found.before[id].as_deref(), Some("1.0.0"));
    assert!(installed(&own).unwrap()[0].enabled);

    // Gone back from, it is offered, but never comes by itself.
    go_back(&own, &[], id, &never).unwrap();
    assert!(main_of(&own, id).contains("1.0.0"));
    assert!(versions(&own, &second).unwrap().newer[id].left);
    assert_eq!(update_all(&own, &[], &second).unwrap(), Updated::default());
    assert!(main_of(&own, id).contains("1.0.0"));
    // The one after that does.
    let third = ship(&shelf, "1.11", "");
    assert_eq!(update_all(&own, &[], &third).unwrap().updated, ["Notes"]);

    // An older copy of the app offers nothing.
    let older = ship(&shelf, "1.0.0", "");
    assert!(versions(&own, &older).unwrap().newer.is_empty());

    remove(&own, id).unwrap();
    assert!(!own.join(DIR).join(BEFORE).join(id).exists());
    assert_eq!(Record::read(&own).unwrap().of(id), None);
}

#[test]
fn a_version_that_asks_for_more_waits_and_is_told_of_once() {
    let dir = tempfile::tempdir().unwrap();
    let (own, shelf) = (dir.path().join("own"), dir.path().join("shelf"));
    let id = "bundled/notes";
    let reads = "permissions = ['chats.read']";
    install(&own, &[], &ship(&shelf, "1", reads)[0], &|_| true).unwrap();

    // What it was allowed is not asked about again.
    let same = ship(&shelf, "2", reads);
    assert_eq!(update_all(&own, &[], &same).unwrap().updated, ["Notes"]);

    let more = ship(&shelf, "3", "permissions = ['chats.read', 'chats.suggest']");
    let done = update_all(&own, &[], &more).unwrap();
    assert_eq!(
        (done.updated.len(), done.waiting),
        (0, vec!["Notes".to_owned()])
    );
    assert_eq!(update_all(&own, &[], &more).unwrap(), Updated::default());
    assert!(main_of(&own, id).starts_with("-- 2"));

    let asked = RefCell::new(Vec::new());
    let refuse = |lines: Vec<Ask>| {
        *asked.borrow_mut() = lines;
        false
    };
    assert_eq!(
        update(&own, &[], &more[0], &refuse),
        Err(DECLINED.to_owned())
    );
    assert_eq!(asked.borrow().len(), 1, "{asked:?}");
    assert!(
        asked.borrow()[0].what.starts_with("Put messages"),
        "{asked:?}"
    );
    assert!(main_of(&own, id).starts_with("-- 2"));
    update(&own, &[], &more[0], &|_| true).unwrap();
    assert!(main_of(&own, id).starts_with("-- 3"));
}

#[test]
fn edits_and_the_user_s_choice_keep_a_version_until_a_click() {
    let dir = tempfile::tempdir().unwrap();
    let (own, shelf) = (dir.path().join("own"), dir.path().join("shelf"));
    let id = "bundled/notes";
    install(&own, &[], &ship(&shelf, "1", "")[0], &never).unwrap();
    let second = ship(&shelf, "2", "");
    set_automatic(&own, false).unwrap();
    assert!(!versions(&own, &second).unwrap().automatic);
    assert_eq!(update_all(&own, &[], &second).unwrap().waiting, ["Notes"]);
    set_automatic(&own, true).unwrap();

    write(&own.join(DIR).join(id), "mods/notes/main.luau", "-- mine");
    assert!(versions(&own, &second).unwrap().newer[id].edited);
    assert!(update_all(&own, &[], &second).unwrap().updated.is_empty());
    assert_eq!(main_of(&own, id), "-- mine");
    // The edits are kept with the version before.
    update(&own, &[], &second[0], &never).unwrap();
    go_back(&own, &[], id, &never).unwrap();
    assert_eq!(main_of(&own, id), "-- mine");
    // Back, they still count as edits: the version after waits too.
    let third = ship(&shelf, "3", "");
    assert!(versions(&own, &third).unwrap().newer[id].edited);
    let done = update_all(&own, &[], &third).unwrap();
    assert!(done.updated.is_empty() && done.waiting == ["Notes"]);
    assert_eq!(main_of(&own, id), "-- mine");
}

#[test]
fn a_version_is_asked_about_with_what_is_linked_inside_it() {
    let dir = tempfile::tempdir().unwrap();
    let (own, shelf) = (dir.path().join("own"), dir.path().join("shelf"));
    let id = "bundled/notes";
    write(&shelf, "notes/more/mods/more/main.luau", MOD);
    install(&own, &[], &ship(&shelf, "1", "")[0], &never).unwrap();
    let more = own.join(DIR).join(id).join("more");
    link(&own, more.to_str().unwrap(), &|_| Ok(())).unwrap();

    write(
        &shelf,
        "notes/more/providers/run/provider.toml",
        "kind = 'process'\ncommand = ['./run']\n",
    );
    let second = ship(&shelf, "2", "");
    let done = update_all(&own, &[], &second).unwrap();
    assert!(done.updated.is_empty() && done.waiting == ["Notes"]);
    assert!(main_of(&own, id).starts_with("-- 1"));
    let asked = RefCell::new(Vec::new());
    let agree = |asks: Vec<Ask>| {
        *asked.borrow_mut() = asks;
        true
    };
    update(&own, &[], &second[0], &agree).unwrap();
    assert!(asked.borrow()[0].what.contains("./run"), "{asked:?}");
    // Allowed once, it is not asked about again.
    let third = ship(&shelf, "3", "");
    assert_eq!(update_all(&own, &[], &third).unwrap().updated, ["Notes"]);
}

#[test]
fn files_changed_while_a_version_is_fetched_are_not_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let (own, shelf) = (dir.path().join("own"), dir.path().join("shelf"));
    let id = "bundled/notes";
    install(&own, &[], &ship(&shelf, "1", "")[0], &never).unwrap();
    // As they are after `update_all` looked, and before it put it in place.
    write(&own.join(DIR).join(id), "mods/notes/main.luau", "-- mine");
    let second = ship(&shelf, "2", "");
    let done = put(&own, &[], &second[0], true, &never);
    assert_eq!(done, Err(DECLINED.to_owned()));
    assert_eq!(main_of(&own, id), "-- mine");
}

#[cfg(unix)]
#[test]
fn a_version_that_cannot_be_kept_is_not_replaced() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let (own, shelf) = (dir.path().join("own"), dir.path().join("shelf"));
    let id = "bundled/notes";
    install(&own, &[], &ship(&shelf, "1", "")[0], &never).unwrap();
    let kept = own.join(DIR).join(BEFORE).join("bundled");
    fs::create_dir_all(&kept).unwrap();
    let let_write = |mode| fs::set_permissions(&kept, fs::Permissions::from_mode(mode)).unwrap();
    let_write(0o500);
    let second = ship(&shelf, "2", "");
    // Root may write there all the same.
    let locked = fs::write(kept.join("probe"), "").is_err();
    let done = update(&own, &[], &second[0], &never);
    let_write(0o700);
    if locked {
        assert!(done.is_err());
        assert!(main_of(&own, id).starts_with("-- 1"));
    }
}

#[test]
fn a_version_for_a_later_moonframe_waits_for_it() {
    let dir = tempfile::tempdir().unwrap();
    let (own, shelf) = (dir.path().join("own"), dir.path().join("shelf"));
    install(&own, &[], &ship(&shelf, "1", "")[0], &never).unwrap();
    // Its manifest is refused, and says why, whatever else it holds: it is
    // only listed.
    let later = ship(&shelf, "2", "moonframe = '999.0'\nhums = true");
    assert_eq!(later[0].needs().as_deref(), Some("Moonframe 999.0"));
    let problem = Contents::read(&shelf.join("notes"), "notes").unwrap_err();
    assert_eq!(problem, "it needs Moonframe 999.0 or newer");

    let mut listing = ship(&shelf, "2", "").remove(0);
    listing.moonframe = Some("999.0".to_owned());
    let listings = [listing];
    let found = versions(&own, &listings).unwrap();
    assert_eq!(
        found.newer["bundled/notes"].needs.as_deref(),
        Some("Moonframe 999.0")
    );
    assert_eq!(
        update_all(&own, &[], &listings).unwrap(),
        Updated::default()
    );
    assert!(update(&own, &[], &listings[0], &never).is_err());

    // Nor does one that asks for what only a later one knows.
    let listings = ship(&shelf, "2", "permissions = ['chats.hum']");
    let found = versions(&own, &listings).unwrap();
    let needs = found.newer["bundled/notes"].needs.as_deref();
    assert_eq!(needs, Some("a newer Moonframe"));
    assert_eq!(
        update_all(&own, &[], &listings).unwrap(),
        Updated::default()
    );
    assert!(update(&own, &[], &listings[0], &never).is_err());
}

#[test]
fn a_repository_added_by_its_address_is_always_asked_about() {
    let dir = tempfile::tempdir().unwrap();
    let own = dir.path().join("own");
    let origin = repo(dir.path(), "notes", &[("mods/notes/main.luau", "-- 1")]);
    let id = "local/notes";
    let address = origin.to_str().unwrap();
    install_from(&own, &[], address, true, &|_| true, &ANY).unwrap();
    assert_eq!(update_address(&own, &[], id, &never), Ok(false));

    write(&origin, "mods/notes/main.luau", "-- 2");
    run_git(&origin, &["commit", "--quiet", "-am", "Two"]);
    let asked = RefCell::new(0);
    let answer = |yes: bool| {
        let asked = &asked;
        move |_: Vec<Ask>| {
            *asked.borrow_mut() += 1;
            yes
        }
    };
    let refused = update_address(&own, &[], id, &answer(false));
    assert_eq!(refused, Err(DECLINED.to_owned()));
    assert_eq!(main_of(&own, id), "-- 1");
    assert_eq!(update_address(&own, &[], id, &answer(true)), Ok(true));
    assert_eq!((main_of(&own, id).as_str(), *asked.borrow()), ("-- 2", 2));
    go_back(&own, &[], id, &never).unwrap();
    assert_eq!(main_of(&own, id), "-- 1");
    let left: Vec<_> = fs::read_dir(own.join(DIR))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert!(!left.iter().any(|name| {
        let name = name.to_string_lossy();
        name.starts_with(".incoming") || name.starts_with(".outgoing")
    }));
}

#[test]
fn a_reviewed_plugin_follows_the_list_alone() {
    let dir = tempfile::tempdir().unwrap();
    let own = dir.path().join("own");
    let origin = repo(dir.path(), "notes", &[("mods/notes/main.luau", "-- 1")]);
    let id = "github.com/someone/notes";
    let commit = |text: &str| {
        write(&origin, "mods/notes/main.luau", text);
        run_git(&origin, &["commit", "--quiet", "-am", text]);
        head(&origin).unwrap()
    };
    let first = head(&origin).unwrap();
    // As installing it from GitHub leaves it.
    let folder = own.join(DIR).join(id);
    fs::create_dir_all(folder.parent().unwrap()).unwrap();
    clone(origin.to_str().unwrap(), Some(&first), &folder).unwrap();
    let mut list = List::default();
    list.package.insert(id.to_owned(), Entry {
        url: origin.display().to_string(),
        reference: Some(first.clone()),
        link: false,
        bundled: false,
        enabled: true,
    });
    list.write(&own).unwrap();
    let reviewed = commit("-- 2");
    commit("-- 3");
    let listing: Listing = serde_json::from_value(serde_json::json!({
        "repository": "Someone/Notes", "commit": reviewed, "apps": ["simple"],
        "title": "Notes", "description": "Notes", "version": "2.0",
    }))
    .unwrap();
    let listings = [listing];

    // Not one the user pinned to a commit of their own.
    note(&own, id, false, Was::Gone).unwrap();
    let found = versions(&own, &listings).unwrap();
    assert!(found.newer.is_empty() && found.by_address.contains(id));
    // One from before versions were kept waits for a click, told of or not.
    forget(&own, id).unwrap();
    for waiting in [1, 0] {
        let found = versions(&own, &listings).unwrap();
        assert!(found.newer[id].edited && found.by_address.is_empty());
        let done = update_all(&own, &[], &listings).unwrap();
        assert_eq!((done.updated.len(), done.waiting.len()), (0, waiting));
    }
    note(&own, id, true, Was::Gone).unwrap();
    // Looking runs nothing that was written there, as git would.
    let ran = dir.path().join("ran");
    let planted = format!("touch '{}'; cat", ran.display());
    run_git(&folder, &["config", "core.fsmonitor", &planted]);
    run_git(&folder, &["config", "filter.x.clean", &planted]);
    write(&folder, ".git/info/attributes", "* filter=x");
    // What a build leaves is no edit.
    write(&folder, "providers/x/target/out", "built");
    assert!(!versions(&own, &listings).unwrap().newer[id].edited);
    assert_eq!(update_all(&own, &[], &listings).unwrap().updated, ["Notes"]);
    assert!(!ran.exists());
    assert_eq!(main_of(&own, id), "-- 2");
    let pinned = |own: &Path| List::read(own).unwrap().package[id].reference.clone();
    assert_eq!(pinned(&own), Some(reviewed));
    go_back(&own, &[], id, &never).unwrap();
    assert_eq!(pinned(&own), Some(first));
    assert!(versions(&own, &listings).unwrap().newer[id].left);
}

#[test]
fn a_shipped_version_refused_while_another_changes_is_tried_again() {
    let dir = tempfile::tempdir().unwrap();
    let (own, shelf) = (dir.path().join("own"), dir.path().join("shelf"));
    install(&own, &[], &ship(&shelf, "1", "")[0], &never).unwrap();
    let second = ship(&shelf, "2", "");
    let busy = alone(&own, || update_all(&own, &[], &second)).unwrap();
    assert!(busy.retry && busy.updated.is_empty());
    let done = update_all(&own, &[], &second).unwrap();
    assert!(!done.retry && done.updated == ["Notes"]);
}

#[test]
fn a_change_that_cannot_be_kept_is_taken_back() {
    let dir = tempfile::tempdir().unwrap();
    let (own, shelf) = (dir.path().join("own"), dir.path().join("shelf"));
    let id = "bundled/notes";
    install(&own, &[], &ship(&shelf, "1", "")[0], &never).unwrap();
    update(&own, &[], &ship(&shelf, "2", "")[0], &never).unwrap();
    let list = List::read(&own).unwrap();
    let change = Change::of(&own, &[], &list, id).unwrap();
    let full = || Err("the disk is full".to_owned());
    let before = before(&own, id);
    let incoming = Incoming::new(&own).unwrap();
    copy(&shelf.join("notes"), &incoming.0).unwrap();
    for from in [&incoming.0, &before] {
        assert!(change.swap(from, Asks::New, &never, full).is_err());
        assert!(main_of(&own, id).starts_with("-- 2"));
        assert_eq!(version_of(&before).as_deref(), Some("1"));
        assert!(change.as_installed());
    }
}

#[cfg(unix)]
#[test]
fn a_version_that_only_lets_a_script_run_is_newer() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let (own, shelf) = (dir.path().join("own"), dir.path().join("shelf"));
    let allow = |folder: &Path| {
        fs::set_permissions(folder.join("run"), fs::Permissions::from_mode(0o755)).unwrap();
    };
    write(&shelf, "notes/run", "echo");
    install(&own, &[], &ship(&shelf, "1", "")[0], &never).unwrap();
    allow(&shelf.join("notes"));
    let same = ship(&shelf, "1", "");
    assert_eq!(update_all(&own, &[], &same).unwrap().updated, ["Notes"]);
    assert_eq!(update_all(&own, &[], &same).unwrap(), Updated::default());

    let origin = repo(dir.path(), "clock", &[
        ("mods/clock/main.luau", MOD),
        ("run", "echo"),
    ]);
    let address = origin.to_str().unwrap();
    install_from(&own, &[], address, true, &|_| true, &ANY).unwrap();
    allow(&origin);
    run_git(&origin, &["commit", "--quiet", "-am", "Let it run"]);
    let update = || update_address(&own, &[], "local/clock", &|_| true);
    assert_eq!((update(), update()), (Ok(true), Ok(false)));
}

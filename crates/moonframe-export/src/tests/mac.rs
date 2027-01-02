//! With the Mac's own tools, and a script for a player.

use {
    super::*,
    std::{
        process::Command,
        sync::mpsc,
        thread,
        time::{Duration, Instant},
    },
};

/// Writes to its store, as the player does, and answers its check.
const PLAYER: &str = r##"#!/bin/sh
[ "$1" = --store ] && [ -d "$2" ] || { echo "no store" >&2; exit 1; }
[ -z "$MOONFRAME_PLAYER_KIT$MOONFRAME_EXPORT_TEST" ] || { echo "it hears of Simple" >&2; exit 1; }
echo edited > "$2/state"
case "$XDG_STATE_HOME" in "$2"/*) ;; *) echo "not its own folders" >&2; exit 1 ;; esac
[ "$3" = --check ] || exec sleep 60
echo "starting"
echo '{"ok":true,"problems":[],"exercised":["#shown"]}'
"##;
const WAIT: Duration = Duration::from_secs(20);

fn app(desk: &Desk) -> Staged {
    let window = desk.path("window");
    stage(
        &desk.kit(),
        &request(&window),
        &desk.work(),
        &Cancel::default(),
    )
    .unwrap()
}

/// A desk whose player runs `script`.
fn staged(script: &str) -> (Desk, Staged) {
    let desk = Desk::with_player(script);
    let staged = app(&desk);
    (desk, staged)
}

/// What is in the private folder besides the app.
fn beside(staged: &Staged) -> usize {
    fs::read_dir(staged.folder.path()).unwrap().count() - 1
}

#[test]
fn a_check_answers_from_a_store_of_its_own() {
    let (_desk, staged) = staged(PLAYER);
    let report = staged.check(&Cancel::default()).unwrap();
    assert!(report.ok);
    assert_eq!(report.exercised, ["#shown"]);
    assert_eq!(beside(&staged), 0);
}

#[test]
fn a_check_that_fails_is_told_from_one_that_breaks() {
    let (_desk, failing) = staged(
        "#!/bin/sh\necho '{\"ok\":false,\"problems\":[{\"message\":\"it forgets\"}]}'\nexit 1\n",
    );
    let report = failing.check(&Cancel::default()).unwrap();
    assert!(!report.ok);
    assert_eq!(report.problems[0].message, "it forgets");
    assert_eq!(report.problems[0].fix, None);
    for broken in ["echo no window >&2; exit 3", "echo '{\"ok\":true}'; exit 1"] {
        let (_desk, broken) = staged(&format!("#!/bin/sh\n{broken}\n"));
        let error = broken.check(&Cancel::default());
        assert!(matches!(error, Err(Error::Tool { .. })));
        assert_eq!(beside(&broken), 0);
    }
}

#[test]
fn cancelling_ends_a_check_even_one_that_takes_no_notice() {
    cancelled("#!/bin/sh\nexec sleep 60\n");
    cancelled("#!/bin/sh\ntrap '' TERM\nexec sleep 60\n");
}

fn cancelled(script: &str) {
    let (_desk, staged) = staged(script);
    let cancel = Cancel::default();
    let asked = cancel.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(200));
        asked.cancel();
    });
    let start = Instant::now();
    assert!(matches!(staged.check(&cancel), Err(Error::Cancelled)));
    assert!(start.elapsed() < WAIT);
    assert_eq!(beside(&staged), 0);
}

#[test]
fn a_preview_is_gone_with_all_it_wrote_once_stopped() {
    let (desk, staged) = staged(PLAYER);
    let (said, hear) = mpsc::channel();
    let preview = Preview::start(&staged, move |exit| {
        let _ = said.send(exit);
    })
    .unwrap();
    assert!(preview.is_running());
    // Even the app goes only after it.
    let folder = staged.folder.path().to_owned();
    drop(staged);
    assert!(folder.exists());
    preview.stop();
    assert!(!preview.is_running());
    assert!(!folder.exists());
    assert!(!hear.recv_timeout(WAIT).unwrap().ok);
    drop(preview);
    assert!(hear.recv().is_err(), "it is told once");
    assert_eq!(desk.left(), 0);
}

#[test]
fn a_preview_that_ends_by_itself_says_why() {
    let (_desk, staged) = staged("#!/bin/sh\necho no display >&2\nexit 1\n");
    let (said, hear) = mpsc::channel();
    let preview = Preview::start(&staged, move |exit| {
        let _ = said.send(exit);
    })
    .unwrap();
    let exit = hear.recv_timeout(WAIT).unwrap();
    assert_eq!(exit, Exit {
        ok: false,
        said: "no display".to_owned()
    });
    assert!(!preview.is_running());
    assert_eq!(beside(&staged), 0);
}

fn run(command: &mut Command) -> String {
    let output = command.output().unwrap();
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{command:?}: {error}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn an_image_holds_a_signed_app_to_copy_out() {
    let (desk, staged) = staged(PLAYER);
    let out = desk.path("out");
    fs::create_dir(&out).unwrap();
    let image = staged.image(&out, &Cancel::default()).unwrap();
    let dmg = desk.path("Sales.dmg");
    publish(&image, &dmg, &Grant::New).unwrap();
    drop(image);
    drop(staged);
    assert_eq!(fs::read_dir(&out).unwrap().count(), 0);
    assert_eq!(desk.left(), 0);

    let (mount, copied) = (desk.path("mount"), desk.path("Copied.app"));
    let hdiutil = || Command::new("/usr/bin/hdiutil");
    run(hdiutil()
        .args(["attach", "-quiet", "-nobrowse", "-readonly", "-mountpoint"])
        .arg(&mount)
        .arg(&dmg));
    let links = fs::read_link(mount.join("Applications"));
    let copy = Command::new("/usr/bin/ditto")
        .arg(mount.join("Sales.app"))
        .arg(&copied)
        .status();
    run(hdiutil().args(["detach", "-quiet", "-force"]).arg(&mount));
    assert_eq!(links.unwrap(), Path::new("/Applications"));
    assert!(copy.unwrap().success());
    run(Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(&copied));
    moonframe_player_kit::validate(&copied.join("Contents/Resources")).unwrap();
}

#[test]
fn an_app_changed_since_it_was_signed_makes_no_image() {
    let (desk, staged) = staged(PLAYER);
    let window = "Contents/Resources/content/window/main.luau";
    fs::write(staged.app().join(window), "return mod {}").unwrap();
    let image = staged.image(desk.0.path(), &Cancel::default());
    assert!(matches!(image, Err(Error::Tool { .. })));
}

#[test]
fn a_cancelled_or_lost_image_leaves_nothing_where_it_was_to_go() {
    let (desk, staged) = staged(PLAYER);
    let out = desk.path("out");
    assert!(staged.image(&out, &Cancel::default()).is_err(), "no folder");
    fs::create_dir(&out).unwrap();
    // Before its tools start, and as one runs.
    for after in [0, 300] {
        let cancel = Cancel::default();
        let asked = cancel.clone();
        let ask = thread::spawn(move || {
            thread::sleep(Duration::from_millis(after));
            asked.cancel();
        });
        match staged.image(&out, &cancel) {
            Err(Error::Cancelled) => {},
            // Done before it was asked to stop.
            Ok(image) => drop(image),
            Err(error) => panic!("{error}"),
        }
        ask.join().unwrap();
        assert_eq!(fs::read_dir(&out).unwrap().count(), 0, "after {after} ms");
    }
    // Nothing stays mounted either.
    let mounted = run(Command::new("/usr/bin/hdiutil").arg("info"));
    let private = desk.0.path().to_str().unwrap();
    assert!(!mounted.contains(private), "{mounted}");
}

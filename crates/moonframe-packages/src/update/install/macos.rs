//! macOS `.dmg` / `.zip` update staging, codesign verification, atomic swap,
//! and relaunch.

use {
    super::{Lock, Plan, Staged, run},
    crate::relaunch::launch_args,
    std::{
        fs,
        path::{Path, PathBuf},
        process::Command,
    },
};

pub(super) fn stage(
    file: &Path,
    asset_name: &str,
    work: &Path,
    target: &Path,
) -> Result<Staged, String> {
    let lock = Lock::take(target)?;
    let unpacked = work.join("unpacked");
    let app = if asset_name.ends_with(".dmg") {
        let mount = work.join("mount");
        run(Command::new("hdiutil")
            .args([
                "attach",
                "-nobrowse",
                "-readonly",
                "-noautoopen",
                "-mountpoint",
            ])
            .arg(&mount)
            .arg(file))?;
        // Copied out of the image, which is detached whatever happens.
        let copied = find_app(&mount, target).and_then(|app| {
            let to = unpacked.join(app.file_name().unwrap_or_default());
            run(Command::new("ditto").arg(&app).arg(&to)).map(|()| to)
        });
        let _ = run(Command::new("hdiutil")
            .args(["detach", "-quiet"])
            .arg(&mount));
        copied?
    } else {
        run(Command::new("ditto")
            .args(["-x", "-k"])
            .arg(file)
            .arg(&unpacked))?;
        find_app(&unpacked, target)?
    };
    // The same app, by its id, and intact.
    let want = bundle_id(target)?;
    let got = bundle_id(&app)?;
    if want != got {
        return Err(format!("the download is {got}, not {want}"));
    }
    // Intact, and from whoever signed the running app: a Developer ID
    // app takes only an update its own team signed (never one signed ad
    // hoc). An app signed ad hoc names no signer to hold the update to;
    // the checksum and bundle id are all it has.
    let mut signature = Command::new("codesign");
    signature.args(["--verify", "--deep", "--strict"]);
    if let Some(team) = team(target) {
        signature.arg(format!(
            "-R=anchor apple generic and certificate leaf[subject.OU] = \"{team}\""
        ));
    } else {
        tracing::warn!(
            "{} has no Developer ID: the update is not held to its signer",
            target.display()
        );
    }
    run(signature.arg(&app))
        .map_err(|problem| format!("the download's signature is refused: {problem}"))?;
    // Beside the old one (in the lock), on the same volume, so it moves
    // into place.
    let new = lock.path().join("new.app");
    run(Command::new("ditto").arg(&app).arg(&new)).map_err(|problem| {
        format!(
            "cannot write beside {} ({problem}); download it from the release page",
            target.display()
        )
    })?;
    Ok(Staged {
        plan: Plan::MacApp {
            new,
            target: target.to_owned(),
        },
        lock,
    })
}

/// The helper that swaps the app in once this process exits. The old app
/// is kept until the new one opens; if the new one cannot (a newer macOS
/// than this one, say), the old one goes back and opens instead. Either
/// opens with this run's arguments (`--user`, `--profile`), and the lock
/// goes last. Paths and arguments come in as its arguments, never into its
/// text.
const HELPER: &str = r#"
pid=$1 new=$2 target=$3 lock=$4
shift 4
launch() {
    if [ $# -gt 0 ]; then open "$target" --args "$@"; else open "$target"; fi
}
while kill -0 "$pid" 2>/dev/null; do sleep 0.2; done
old="$lock/old.app"
if mv "$target" "$old"; then
    if mv "$new" "$target" && launch "$@"; then
        rm -rf "$old"
    else
        rm -rf "$target"
        mv "$old" "$target"
        launch "$@"
    fi
else
    launch "$@"
fi
rm -rf "$lock"
"#;

pub(super) fn relaunch(new: &Path, target: &Path, lock: Lock) -> Result<(), String> {
    let spawned = helper(std::process::id(), new, target, lock.path(), &launch_args())
        .spawn()
        .map_err(|error| format!("cannot start the installer: {error}"))?;
    drop(spawned);
    lock.release_to_helper();
    Ok(())
}

fn helper(
    pid: u32,
    new: &Path,
    target: &Path,
    lock: &Path,
    args: &[std::ffi::OsString],
) -> Command {
    let mut command = Command::new("/bin/sh");
    command
        .arg("-c")
        .arg(HELPER)
        .arg("moonframe-update")
        .arg(pid.to_string())
        .arg(new)
        .arg(target)
        .arg(lock)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    command
}

/// The `.app` at the top of `folder`: the one named like `target` if there
/// are several.
fn find_app(folder: &Path, target: &Path) -> Result<PathBuf, String> {
    let apps: Vec<PathBuf> = fs::read_dir(folder)
        .map_err(|error| format!("cannot read {}: {error}", folder.display()))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension().is_some_and(|ext| ext == "app")
                && !fs::symlink_metadata(path).is_ok_and(|meta| meta.is_symlink())
        })
        .collect();
    apps.iter()
        .find(|app| app.file_name() == target.file_name())
        .or_else(|| apps.first().filter(|_| apps.len() == 1))
        .cloned()
        .ok_or_else(|| "the download holds no app".to_owned())
}

/// The team that signed `app` with a Developer ID, if one did.
fn team(app: &Path) -> Option<String> {
    let output = Command::new("codesign")
        .args(["-d", "--verbose=2"])
        .arg(app)
        .output()
        .ok()?;
    // codesign describes the signature on stderr.
    team_in(&String::from_utf8_lossy(&output.stderr)).map(str::to_owned)
}

/// The `TeamIdentifier` in `codesign -dv`'s description: ten letters and
/// digits, never "not set".
fn team_in(description: &str) -> Option<&str> {
    let team = description
        .lines()
        .find_map(|line| line.strip_prefix("TeamIdentifier="))?
        .trim();
    (team.len() == 10 && team.chars().all(|c| c.is_ascii_alphanumeric())).then_some(team)
}

fn bundle_id(app: &Path) -> Result<String, String> {
    let output = Command::new("/usr/libexec/PlistBuddy")
        .args(["-c", "Print :CFBundleIdentifier"])
        .arg(app.join("Contents/Info.plist"))
        .output()
        .map_err(|error| format!("cannot read {}: {error}", app.display()))?;
    let id = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if !output.status.success() || id.is_empty() {
        return Err(format!("{} has no bundle id", app.display()));
    }
    Ok(id)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_signing_team() {
        let signed =
            "Executable=/A.app/Contents/MacOS/a\nIdentifier=so.pen.a\nTeamIdentifier=VJAHQVZ96V\n";
        assert_eq!(team_in(signed), Some("VJAHQVZ96V"));
        assert_eq!(team_in("Signature=adhoc\nTeamIdentifier=not set\n"), None);
        assert_eq!(team_in("TeamIdentifier=AB\"CD\" or 1\n"), None);
        assert_eq!(team_in("code object is not signed at all\n"), None);
    }

    /// Runs the helper as the app would, with `open` replaced by a stub
    /// that notes its arguments and fails while `fail` exists.
    #[cfg(unix)]
    fn swap(dir: &Path, fail_open: bool) -> (String, String) {
        use std::os::unix::fs::PermissionsExt as _;
        let bin = dir.join("bin");
        fs::create_dir_all(&bin).expect("bin");
        let opened = dir.join("opened");
        let fail = dir.join("fail");
        let stub = bin.join("open");
        fs::write(
            &stub,
            format!(
                "#!/bin/sh\nprintf '%s|' \"$@\" >> '{}'\necho >> '{}'\n[ ! -e '{}' ]\n",
                opened.display(),
                opened.display(),
                fail.display()
            ),
        )
        .expect("stub");
        fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).expect("chmod");
        if fail_open {
            fs::write(&fail, "").expect("fail");
        }
        let target = dir.join("App.app");
        fs::create_dir_all(&target).expect("old");
        fs::write(target.join("version"), "old").expect("old");
        let lock = Lock::take(&target).expect("lock");
        let new = lock.path().join("new.app");
        fs::create_dir_all(&new).expect("new");
        fs::write(new.join("version"), "new").expect("new");
        // A process that has already exited stands for the app.
        let mut gone = Command::new("/usr/bin/true").spawn().expect("true");
        let pid = gone.id();
        gone.wait().expect("exited");
        let path = format!("{}:/usr/bin:/bin", bin.display());
        let args = [
            "--profile".into(),
            "notes".into(),
            "--user".into(),
            "/a b".into(),
        ];
        let status = helper(pid, &new, &target, lock.path(), &args)
            .env("PATH", path)
            .status()
            .expect("the helper runs");
        assert!(status.success());
        assert!(
            !lock.release_to_helper().exists(),
            "the helper removes the lock"
        );
        (
            fs::read_to_string(target.join("version")).expect("an app is in place"),
            fs::read_to_string(&opened).unwrap_or_default(),
        )
    }

    #[cfg(unix)]
    #[test]
    fn the_helper_swaps_and_opens_with_the_same_arguments() {
        let dir = tempfile::tempdir().expect("a folder");
        let (version, opened) = swap(dir.path(), false);
        assert_eq!(version, "new");
        let target = dir.path().join("App.app");
        assert_eq!(
            opened,
            format!("{}|--args|--profile|notes|--user|/a b|\n", target.display())
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_new_app_that_cannot_open_gives_the_old_one_back() {
        let dir = tempfile::tempdir().expect("a folder");
        let (version, opened) = swap(dir.path(), true);
        assert_eq!(version, "old");
        // Tried the new one, then opened the old one again.
        assert_eq!(opened.lines().count(), 2, "{opened}");
    }
}

//! Linux `.tar.gz` update staging, surgical in-place swap (prefix or flat
//! release folder), and relaunch.

use {
    super::{Lock, Plan, Staged, run},
    crate::relaunch::launch_args,
    std::{
        fs,
        path::{Path, PathBuf},
        process::Command,
    },
};

pub(super) fn stage_prefix(
    file: &Path,
    work: &Path,
    prefix: &Path,
    bin: &str,
) -> Result<Staged, String> {
    let lock = Lock::take_in(&prefix.join("bin"), &format!(".{bin}.updating"), prefix)?;
    let extracted = extract_tar(file, work)?;
    let staged_root = lock.path().join("new");
    if let Some(source) = find_root(&extracted, |dir| dir.join("bin").join(bin).is_file()) {
        copy_dir_all(&source, &staged_root)?;
    } else if let Some(source) = find_root(&extracted, |dir| dir.join(bin).is_file()) {
        // Single-binary flat releases (such as Moonmux or msgvault) can be
        // installed into ~/.local/bin/<bin>; stage them into bin/<bin> so the
        // prefix helper replaces only that binary without touching siblings.
        let bin_dir = staged_root.join("bin");
        fs::create_dir_all(&bin_dir)
            .map_err(|error| format!("cannot create {}: {error}", bin_dir.display()))?;
        run(Command::new("cp")
            .args(["-p"])
            .arg(source.join(bin))
            .arg(bin_dir.join(bin)))?;
    } else {
        return Err(format!("the download does not hold bin/{bin} or {bin}"));
    }
    Ok(Staged {
        plan: Plan::LinuxPrefix {
            staged_root,
            prefix: prefix.to_owned(),
            bin: bin.to_owned(),
        },
        lock,
    })
}

pub(super) fn stage_flat(
    file: &Path,
    work: &Path,
    root: &Path,
    exe: &str,
) -> Result<Staged, String> {
    let lock = Lock::take_in(root, &format!(".{exe}.updating"), root)?;
    let extracted = extract_tar(file, work)?;
    let source = find_root(&extracted, |dir| dir.join(exe).is_file())
        .ok_or_else(|| format!("the download does not hold {exe}"))?;
    let staged_root = lock.path().join("new");
    copy_dir_all(&source, &staged_root)?;
    Ok(Staged {
        plan: Plan::LinuxFlat {
            staged_root,
            root: root.to_owned(),
            exe: exe.to_owned(),
        },
        lock,
    })
}

fn extract_tar(file: &Path, work: &Path) -> Result<PathBuf, String> {
    let unpacked = work.join("unpacked");
    fs::create_dir_all(&unpacked)
        .map_err(|error| format!("cannot create {}: {error}", unpacked.display()))?;
    run(Command::new("tar")
        .args(["-xzf"])
        .arg(file)
        .arg("-C")
        .arg(&unpacked))?;
    Ok(unpacked)
}

fn find_root(unpacked: &Path, matches: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    if matches(unpacked) {
        return Some(unpacked.to_owned());
    }
    let dirs: Vec<PathBuf> = fs::read_dir(unpacked)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.into_iter().find(|dir| matches(dir))
}

fn copy_dir_all(src: &Path, dst: &Path) -> Result<(), String> {
    run(Command::new("cp").args(["-RP"]).arg(src).arg(dst))
}

/// Replaces `bin/<bin>` and `share/<bin>` inside a prefix without touching any
/// sibling apps installed in the same prefix (such as `~/.local`).
const PREFIX_HELPER: &str = r#"
pid=$1 staged=$2 prefix=$3 bin=$4 lock=$5
shift 5
while kill -0 "$pid" 2>/dev/null; do sleep 0.2; done
old="$lock/old"
mkdir -p "$old"
target_bin="$prefix/bin/$bin"
new_bin="$staged/bin/$bin"
target_share="$prefix/share/$bin"
new_share="$staged/share/$bin"
swapped_share=0
if mv "$target_bin" "$old/$bin"; then
    if [ -d "$new_share" ]; then
        if [ -e "$target_share" ]; then
            mv "$target_share" "$old/share" || { mv "$old/$bin" "$target_bin"; rm -rf "$lock"; exit 1; }
            swapped_share=1
        fi
        mkdir -p "$prefix/share"
        if ! mv "$new_share" "$target_share"; then
            [ "$swapped_share" = 1 ] && mv "$old/share" "$target_share"
            mv "$old/$bin" "$target_bin"
            rm -rf "$lock"
            exit 1
        fi
    fi
    if mv "$new_bin" "$target_bin"; then
        rm -rf "$lock"
        exec "$target_bin" "$@"
    else
        [ "$swapped_share" = 1 ] && { rm -rf "$target_share"; mv "$old/share" "$target_share"; }
        mv "$old/$bin" "$target_bin"
    fi
fi
rm -rf "$lock"
exec "$target_bin" "$@"
"#;

/// Replaces `<exe>` and shipped subdirectories (`app`, `bundle`, `plugins`,
/// `toolbox`) in a flat release directory, leaving user files untouched.
const FLAT_HELPER: &str = r#"
pid=$1 staged=$2 root=$3 exe=$4 lock=$5
shift 5
while kill -0 "$pid" 2>/dev/null; do sleep 0.2; done
old="$lock/old"
mkdir -p "$old"
target_exe="$root/$exe"
if mv "$target_exe" "$old/$exe"; then
    ok=1
    for sub in app bundle plugins toolbox; do
        if [ -d "$staged/$sub" ]; then
            if [ -e "$root/$sub" ]; then
                mv "$root/$sub" "$old/$sub" || { ok=0; break; }
            fi
            mv "$staged/$sub" "$root/$sub" || { ok=0; break; }
        fi
    done
    if [ "$ok" = 1 ] && mv "$staged/$exe" "$target_exe"; then
        rm -rf "$lock"
        exec "$target_exe" "$@"
    else
        for sub in app bundle plugins toolbox; do
            if [ -e "$old/$sub" ]; then
                rm -rf "$root/$sub"
                mv "$old/$sub" "$root/$sub"
            fi
        done
        mv "$old/$exe" "$target_exe"
    fi
fi
rm -rf "$lock"
exec "$target_exe" "$@"
"#;

pub(super) fn relaunch_prefix(
    staged_root: &Path,
    prefix: &Path,
    bin: &str,
    lock: Lock,
) -> Result<(), String> {
    spawn_helper(PREFIX_HELPER, staged_root, prefix, bin, lock)
}

pub(super) fn relaunch_flat(
    staged_root: &Path,
    root: &Path,
    exe: &str,
    lock: Lock,
) -> Result<(), String> {
    spawn_helper(FLAT_HELPER, staged_root, root, exe, lock)
}

fn spawn_helper(
    script: &str,
    staged_root: &Path,
    dir: &Path,
    bin: &str,
    lock: Lock,
) -> Result<(), String> {
    let spawned = helper_cmd(
        script,
        std::process::id(),
        staged_root,
        dir,
        bin,
        lock.path(),
        &launch_args(),
    )
    .spawn()
    .map_err(|error| format!("cannot start the installer: {error}"))?;
    drop(spawned);
    lock.release_to_helper();
    Ok(())
}

fn helper_cmd(
    script: &str,
    pid: u32,
    staged_root: &Path,
    dir: &Path,
    bin: &str,
    lock: &Path,
    args: &[std::ffi::OsString],
) -> Command {
    let mut command = Command::new("/bin/sh");
    command
        .arg("-c")
        .arg(script)
        .arg("moonframe-update")
        .arg(pid.to_string())
        .arg(staged_root)
        .arg(dir)
        .arg(bin)
        .arg(lock)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    command
}

#[cfg(all(test, unix))]
#[allow(clippy::expect_used)]
mod tests {
    use {super::*, std::os::unix::fs::PermissionsExt as _};

    fn write_script(path: &Path, body: &str) {
        fs::write(path, body).expect("write script");
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod");
    }

    #[test]
    fn prefix_helper_swaps_bin_and_share_preserving_siblings() {
        let dir = tempfile::tempdir().expect("tempdir");
        let prefix = dir.path().join("prefix");
        let ran = dir.path().join("ran");
        fs::create_dir_all(prefix.join("bin")).expect("bin");
        fs::create_dir_all(prefix.join("share/moonframe-folio")).expect("share");
        fs::write(prefix.join("bin/other-tool"), "untouched").expect("sibling");
        write_script(
            &prefix.join("bin/moonframe-folio"),
            &format!("#!/bin/sh\necho old > '{}'\n", ran.display()),
        );
        fs::write(prefix.join("share/moonframe-folio/ver"), "old").expect("old ver");
        // The chat program an app ships is among its files; `bin` may hold
        // Sheprd's own, which is not the app's to replace.
        fs::write(prefix.join("share/moonframe-folio/sheprd-acp"), "old").expect("old program");
        fs::write(prefix.join("bin/sheprd-acp"), "sheprd's").expect("Sheprd's own");

        let lock =
            Lock::take_in(&prefix.join("bin"), ".moonframe-folio.updating", &prefix).expect("lock");
        let staged = lock.path().join("new");
        fs::create_dir_all(staged.join("bin")).expect("staged bin");
        fs::create_dir_all(staged.join("share/moonframe-folio")).expect("staged share");
        write_script(
            &staged.join("bin/moonframe-folio"),
            &format!("#!/bin/sh\nprintf 'new:%s' \"$*\" > '{}'\n", ran.display()),
        );
        fs::write(staged.join("share/moonframe-folio/ver"), "new").expect("new ver");
        fs::write(staged.join("share/moonframe-folio/sheprd-acp"), "new").expect("new program");

        let mut gone = Command::new("/usr/bin/true").spawn().expect("true");
        let pid = gone.id();
        gone.wait().expect("exited");

        let status = helper_cmd(
            PREFIX_HELPER,
            pid,
            &staged,
            &prefix,
            "moonframe-folio",
            lock.path(),
            &["--user".into(), "/u".into()],
        )
        .status()
        .expect("helper");
        assert!(status.success());
        assert!(!lock.release_to_helper().exists());
        assert_eq!(fs::read_to_string(&ran).expect("ran"), "new:--user /u");
        assert_eq!(
            fs::read_to_string(prefix.join("share/moonframe-folio/ver")).expect("ver"),
            "new"
        );
        assert_eq!(
            fs::read_to_string(prefix.join("share/moonframe-folio/sheprd-acp")).expect("program"),
            "new"
        );
        assert_eq!(
            fs::read_to_string(prefix.join("bin/sheprd-acp")).expect("Sheprd's own"),
            "sheprd's"
        );
        assert_eq!(
            fs::read_to_string(prefix.join("bin/other-tool")).expect("sibling"),
            "untouched"
        );
    }

    #[test]
    fn flat_helper_swaps_exe_and_app_preserving_user_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("Moonframe");
        let ran = dir.path().join("ran");
        fs::create_dir_all(root.join("app")).expect("app");
        fs::write(root.join("app/ver"), "old").expect("old");
        fs::write(root.join("notes.txt"), "keep").expect("keep");
        write_script(
            &root.join("moonframe"),
            &format!("#!/bin/sh\necho old > '{}'\n", ran.display()),
        );

        let lock = Lock::take_in(&root, ".moonframe.updating", &root).expect("lock");
        let staged = lock.path().join("new");
        fs::create_dir_all(staged.join("app")).expect("staged app");
        fs::write(staged.join("app/ver"), "new").expect("new");
        fs::create_dir_all(staged.join("plugins/notes")).expect("staged plugins");
        fs::write(staged.join("plugins/notes/ver"), "new").expect("new plugin");
        write_script(
            &staged.join("moonframe"),
            &format!("#!/bin/sh\necho new > '{}'\n", ran.display()),
        );

        let mut gone = Command::new("/usr/bin/true").spawn().expect("true");
        let pid = gone.id();
        gone.wait().expect("exited");

        let status = helper_cmd(
            FLAT_HELPER,
            pid,
            &staged,
            &root,
            "moonframe",
            lock.path(),
            &[],
        )
        .status()
        .expect("helper");
        assert!(status.success());
        assert!(!lock.release_to_helper().exists());
        assert_eq!(fs::read_to_string(&ran).expect("ran").trim(), "new");
        assert_eq!(
            fs::read_to_string(root.join("app/ver")).expect("ver"),
            "new"
        );
        assert_eq!(
            fs::read_to_string(root.join("plugins/notes/ver")).expect("plugin ver"),
            "new"
        );
        assert_eq!(
            fs::read_to_string(root.join("notes.txt")).expect("keep"),
            "keep"
        );
    }

    #[test]
    fn stage_prefix_accepts_flat_single_binary_tarball() {
        let dir = tempfile::tempdir().expect("tempdir");
        let prefix = dir.path().join("local");
        fs::create_dir_all(prefix.join("bin")).expect("bin");
        write_script(&prefix.join("bin/moonmux"), "#!/bin/sh\necho old\n");

        // Flat single-binary archive (no bin/ subdirectory, as moonmux/msgvault ship).
        let src = dir.path().join("src");
        let pkg = src.join("moonmux-0.2.0-x86_64-unknown-linux-gnu");
        fs::create_dir_all(&pkg).expect("pkg");
        write_script(&pkg.join("moonmux"), "#!/bin/sh\necho new\n");
        let tarball = dir.path().join("moonmux.tar.gz");
        let status = Command::new("tar")
            .args(["-C"])
            .arg(&src)
            .args(["-czf"])
            .arg(&tarball)
            .arg("moonmux-0.2.0-x86_64-unknown-linux-gnu")
            .status()
            .expect("tar");
        assert!(status.success());

        let work = dir.path().join("work");
        fs::create_dir_all(&work).expect("work");
        let staged = stage_prefix(&tarball, &work, &prefix, "moonmux").expect("stage flat tarball");
        match &staged.plan {
            Plan::LinuxPrefix {
                staged_root, bin, ..
            } => {
                assert_eq!(bin, "moonmux");
                assert_eq!(
                    fs::read_to_string(staged_root.join("bin/moonmux")).expect("staged bin"),
                    "#!/bin/sh\necho new\n"
                );
            },
            other => panic!("unexpected plan: {other:?}"),
        }
    }
}

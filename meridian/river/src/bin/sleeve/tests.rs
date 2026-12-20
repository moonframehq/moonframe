use super::*;

use std::{fs, path::PathBuf};

struct Lab(PathBuf);
const ROOT: &str = env!("CARGO_MANIFEST_DIR");

impl Lab {
    fn new() -> Result<Self> {
        let dir = Path::new(ROOT)
            .join("target")
            .join(moonframe_desktop::RequestId::random().as_str());
        fs::create_dir_all(&dir)?;
        fs::write(dir.join("original.txt"), "")?;
        Ok(Self(dir))
    }

    fn session(&self, restore: bool) -> Result<Session> {
        Session::new(Path::new(ROOT), &self.0, restore)
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn sleeve_workflow() -> Result<()> {
    let lab = Lab::new()?;
    let dir = &lab.0;
    let root = Path::new(ROOT);
    let original = dir.join("original.txt");
    let mut s = lab.session(false)?;
    s.input(false, "edit", "sea")?;
    s.input(true, "choose", "")?;
    let old = s.token.clone().ok_or("no ticket")?;
    s.input(true, "cancel", "")?;
    s.input(false, "drop", &old)?;
    assert!(s.player.snapshot(true).is_none());
    let current = s.token.clone().ok_or("no fresh ticket")?;
    s.input(false, "drop", &current)?;
    assert_eq!(s.art.view()?["text"][1], "Tidal Light");
    s.input(false, "pause", "")?;
    s.input(true, "seek", "")?;
    s.input(false, "preview", "")?;
    s.input(false, "approve", "")?;
    s.input(false, "seek", "")?;
    s.input(false, "edit", "sea glass")?;
    s.input(false, "undo", "")?;
    let after = s.art.view()?;
    assert_eq!(after["text"][2], "original");
    assert_eq!(after["text"][3], "00:06  /  00:24");
    assert_eq!(after["note"], "sea glass");
    s.input(false, "hide", "")?;
    let hidden = s.art.view()?;
    s.input(true, "resume", "")?;
    s.input(true, "seek", "")?;
    assert_eq!(s.art.view()?, hidden);
    s.input(false, "show", "")?;
    assert_eq!(s.art.view()?["text"][3], "00:12  /  00:24");
    fs::write(&original, "outside")?;
    s.input(false, "check", "")?;
    assert_eq!(s.art.view()?["text"][4], "conflict");
    s.input(false, "copy", "")?;
    assert_eq!(fs::read_to_string(&original)?, "outside");
    assert_eq!(fs::read_to_string(dir.join("copy.txt"))?, "sea glass");
    s.replacement(root)?;
    s.input(false, "drop", &current)?;
    assert!(s.player.snapshot(false).is_none());
    drop(s);
    let fresh = lab.session(true)?;
    assert_eq!(fresh.art.view()?["note"], "sea glass");
    assert_ne!(fresh.token, Some(current));
    assert!(fresh.player.snapshot(true).is_none());
    Ok(())
}

#[test]
fn external_updates_have_their_own_version() -> Result<()> {
    let lab = Lab::new()?;
    let mut s = lab.session(false)?;
    let original = lab.0.join("original.txt");
    s.input(false, "edit", "draft")?;
    fs::write(&original, "external")?;
    s.input(false, "check", "")?;
    s.input(false, "reload", "")?;
    assert_eq!(s.artwork_view()?["note"], "external");
    fs::write(&original, "first")?;
    s.input(false, "check", "")?;
    let first = s.artwork_view()?;
    fs::write(&original, "second")?;
    s.input(false, "check", "")?;
    let second = s.artwork_view()?;
    assert_eq!(first["text"][4], "current");
    assert_eq!(second["text"][4], "current");
    assert_eq!(second["note"], "second");
    assert_ne!(first["document_version"], second["document_version"]);
    assert_eq!(first["edits"], second["edits"]);
    s.input(false, "edit", "second local")?;
    let local = s.artwork_view()?;
    assert_eq!(local["document_version"], second["document_version"]);
    assert_ne!(local["edits"], second["edits"]);
    Ok(())
}

#[test]
fn consecutive_copies_restore_the_latest_note() -> Result<()> {
    let lab = Lab::new()?;
    let mut s = lab.session(false)?;
    s.input(true, "choose", "")?;
    s.input(false, "drop", &s.token.clone().ok_or("no ticket")?)?;
    for (path, draft, external) in [
        ("original.txt", "first draft", "first external"),
        ("copy.txt", "second draft", "second external"),
    ] {
        s.input(false, "edit", draft)?;
        fs::write(lab.0.join(path), external)?;
        s.input(false, "check", "")?;
        s.input(false, "copy", "")?;
        assert_eq!(s.artwork_view()?["text"][4], "saved");
        assert_eq!(fs::read_to_string(lab.0.join(path))?, external);
        assert!(s.player.snapshot(true).is_some());
    }
    assert_eq!(
        fs::read_to_string(lab.0.join("copy-2.txt"))?,
        "second draft"
    );
    drop(s);
    let restored = lab.session(true)?;
    assert_eq!(restored.artwork_view()?["note"], "second draft");
    assert!(restored.player.snapshot(true).is_none());
    Ok(())
}

#[test]
fn failed_save_is_retryable_without_overwriting_an_occupied_target() -> Result<()> {
    let lab = Lab::new()?;
    let mut s = lab.session(false)?;
    s.input(false, "edit", "draft")?;
    fs::write(lab.0.join("original.txt"), "external")?;
    s.input(false, "check", "")?;
    fs::write(lab.0.join("copy.txt"), "occupied")?;
    s.input(false, "copy", "")?;
    assert_eq!(s.artwork_view()?["text"][4], "save failed");
    assert_eq!(s.artwork_view()?["note"], "draft");
    s.input(true, "choose", "")?;
    let token = s.token.clone().ok_or("no ticket")?;
    s.input(false, "drop", &token)?;
    // A concurrent checkpoint wins even after the draft itself was saved.
    checkpoint::save(&lab.0, 0, s.note.reference()?, s.player.recording())?;
    s.input(false, "edit", "still editing")?;
    s.input(false, "copy", "")?;
    assert_eq!(s.artwork_view()?["text"][4], "copy only");
    assert_eq!(fs::read_to_string(lab.0.join("copy.txt"))?, "occupied");
    assert_eq!(
        fs::read_to_string(lab.0.join("copy-2.txt"))?,
        "still editing"
    );
    s.input(false, "pause", "")?;
    assert!(s.studio.view()?["buttons"]["resume"].is_string());
    Ok(())
}

#[cfg(unix)]
#[test]
fn broken_studio_pipe_before_exit_replaces_once() -> Result<()> {
    use std::{process::Command, time::Duration};
    let lab = Lab::new()?;
    let mut s = lab.session(false)?;
    s.input(false, "edit", "shore")?;
    s.input(true, "choose", "")?;
    let token = s.token.clone().ok_or("no ticket")?;
    s.input(false, "drop", &token)?;
    let (tx, rx) = mpsc::sync_channel(8);
    let spawn = || Surface::launch(Command::new("cat"), "studio", tx.clone());
    let mut studio = studio::Studio::default();
    let root = Path::new(ROOT);
    studio.start(spawn)?;
    studio.present(&mut s, root, None, spawn)?;
    let Event::Input(first, _) = rx.recv_timeout(Duration::from_secs(3))? else {
        return Err("expected first view".into());
    };
    studio.kill()?;
    // Hold EOF until after the pending Artwork event writes to the dead pipe.
    let Event::Exit(old) = rx.recv_timeout(Duration::from_secs(3))? else {
        return Err("expected exit".into());
    };
    assert_eq!(old, first);
    assert!(studio.owns(old));
    s.input(false, "pause", "")?;
    studio.present(&mut s, root, None, spawn)?;
    assert!(!studio.owns(old));
    let Event::Input(replacement, _) = rx.recv_timeout(Duration::from_secs(3))? else {
        return Err("expected replacement view".into());
    };
    assert!(studio.owns(replacement));
    assert!(s.player.snapshot(true).is_none());
    assert_eq!(s.artwork_view()?["text"][3], "Permission required");
    s.input(true, "choose", "")?;
    let next = s.token.clone().ok_or("replacement not interactive")?;
    studio.present(&mut s, root, Some(old), || Err("double replacement".into()))?;
    s.input(false, "drop", &next)?;
    s.input(false, "edit", "shore line")?;
    studio.present(&mut s, root, None, spawn)?;
    assert_eq!(s.artwork_view()?["note"], "shore line");
    assert!(s.player.snapshot(true).is_some());
    Ok(())
}

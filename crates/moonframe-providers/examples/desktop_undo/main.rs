//! Review a change to a player's spacing, seek, type, then undo the spacing.
//!
//! `cargo run -p moonframe-providers --features desktop --example desktop_undo`
//!
//! No window opens. The views, review, file writes and undo are the real ones,
//! in a temporary folder. A real host asks the person before `approve`.

mod fixture;

use {
    fixture::{Fallible, open, spacing},
    moonframe_desktop::{HistoryKind, InstanceId, OperationId, Snapshot, UndoHistory, UndoRefused},
    moonframe_providers::desktop::review::ReviewAccess,
};

fn main() -> Fallible {
    let dir = tempfile::tempdir()?;
    let (window, remote, review) = open(dir.path(), ReviewAccess::Edit)?;
    let (shown, busy) = (window.shown.clone(), window.busy.clone());
    window.run(move || {
        println!("Start      {:?}", remote.screen()?);
        let history = UndoHistory::new(
            InstanceId::new("player")?,
            HistoryKind::Layout,
            review.clone(),
        );

        let explained = review.explain(moonframe_core::SHELL)?;
        let (ticket, summary) = review.preview(&explained, spacing(24, 8))?;
        println!("Review     {}", summary.message);
        println!("Previewed  {:?}", shown.lock().map_err(|_| "poisoned")?);
        let published = review.approve(ticket)?;
        published.verified?;
        let receipt = history.record(
            &Snapshot::completed(OperationId::random()),
            published.change,
        )?;
        println!("Approved   {:?}", remote.screen()?);

        remote.seek(44_100)?;
        remote.type_note("Second take")?;
        println!("Seek, type {:?}", remote.screen()?);

        let now = history.check(&receipt)?.revision;
        let undone = history.undo(&receipt, &now)?;
        println!("Undo       {:?}", remote.screen()?);

        let redo = undone.inverse.ok_or("no redo")?;
        history.undo(&redo, &undone.revision)?;
        println!("Redo       {:?}", remote.screen()?);

        let UndoRefused { code, .. } = history
            .undo(&receipt, &now)
            .err()
            .ok_or("a used receipt worked again")?;
        println!("Old undo   refused, {code}");
        Ok(())
    })?;
    let busy = busy.lock().map_err(|_| "poisoned")?;
    println!("Window     held {:?} at most", busy.iter().max());
    Ok(())
}

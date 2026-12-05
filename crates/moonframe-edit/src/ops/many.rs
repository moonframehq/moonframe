//! Operations on many clips at once: what a gesture on a large selection
//! says as one operation, where one per clip would pass the most a step
//! holds ([`MOST_OPS`](super::MOST_OPS)) and the most a message carries.

use {
    super::MOST_CLIPS,
    crate::model::{Document, EPSILON},
    std::collections::HashSet,
};

/// The clips of `clips` and those linked to them, refusing an unknown clip
/// or one on a locked track: one pass over the edit.
fn group(doc: &Document, clips: &[String]) -> Result<HashSet<String>, String> {
    if clips.len() > MOST_CLIPS {
        return Err(format!("at most {MOST_CLIPS} clips at once"));
    }
    let all: HashSet<String> = doc.with_linked(clips).into_iter().collect();
    if let Some(missing) = clips.iter().find(|id| !all.contains(*id)) {
        return Err(format!("no clip `{missing}`"));
    }
    if let Some(track) = doc
        .tracks
        .iter()
        .find(|t| t.locked && t.clips.iter().any(|c| all.contains(&c.id)))
    {
        return Err(format!("{} is locked", track.id));
    }
    Ok(all)
}

/// Takes `clips` and those linked to them away; with `ripple`, what follows
/// on each track closes up each gap.
pub(super) fn remove(doc: &mut Document, clips: &[String], ripple: bool) -> Result<(), String> {
    let gone = group(doc, clips)?;
    for track in &mut doc.tracks {
        track.sort();
        // One pass a track: each clip kept moves up by what went before it.
        let mut cut = 0.0;
        track.clips.retain_mut(|clip| {
            if gone.contains(&clip.id) {
                if ripple {
                    cut += clip.duration;
                }
                false
            } else {
                clip.start -= cut;
                true
            }
        });
    }
    Ok(())
}

/// Moves `clips` and those linked to them by `by` seconds, all at once, so
/// none is in another's way on the way.
pub(super) fn shift(doc: &mut Document, clips: &[String], by: f64) -> Result<(), String> {
    let moving = group(doc, clips)?;
    let by = doc.snap(by);
    if by.abs() < EPSILON {
        return Ok(());
    }
    for clip in doc.tracks.iter_mut().flat_map(|t| t.clips.iter_mut()) {
        if moving.contains(&clip.id) {
            clip.start += by;
        }
    }
    Ok(())
}

use {
    crate::{Clip, Document, Edge, Editor, Media, Op, Track, TrackKind, apply},
    serde_json::json,
};

/// Take 3's picture and sound linked on V1 and A1, a B-roll on V2, two
/// captions, at 25 fps.
fn sample() -> Document {
    let mut doc = Document {
        name: "Sourdough".into(),
        ..Document::default()
    };
    doc.media.insert("m1".into(), Media {
        path: "/tmp/take3.mov".into(),
        duration: Some(100.0),
        video: true,
        audio: true,
        ..Media::default()
    });
    doc.media.insert("m2".into(), Media {
        path: "/tmp/dough.mov".into(),
        duration: Some(20.0),
        video: true,
        ..Media::default()
    });
    let mut cc = Track::new("CC", TrackKind::Caption, "Captions");
    cc.clips = vec![
        Clip::text("c1", "So this is", 0.4, 1.6),
        Clip::text("c2", "my loaf", 13.0, 2.0),
    ];
    let mut v2 = Track::new("V2", TrackKind::Video, "B-roll");
    v2.clips = vec![Clip::media("b1", "m2", 6.0, 0.0, 4.0)];
    let mut v1 = Track::new("V1", TrackKind::Video, "Camera");
    let mut a1 = Track::new("A1", TrackKind::Audio, "Voice");
    for (id, start, source, duration) in [("1", 0.0, 12.0, 8.0), ("2", 8.0, 30.0, 8.0)] {
        let mut v = Clip::media(format!("v{id}"), "m1", start, source, duration);
        v.link = Some(format!("l{id}"));
        let mut a = v.clone();
        a.id = format!("a{id}");
        v1.clips.push(v);
        a1.clips.push(a);
    }
    doc.tracks = vec![cc, v2, v1, a1];
    doc
}

fn starts(doc: &Document, track: &str) -> Vec<(String, f64, f64)> {
    doc.track(track)
        .unwrap()
        .clips
        .iter()
        .map(|c| (c.id.clone(), round(c.start), round(c.duration)))
        .collect()
}

fn round(t: f64) -> f64 {
    (t * 1000.0).round() / 1000.0
}

#[test]
fn json_round_trips_keeping_unknown_keys() {
    let text = json!({
        "name": "x", "fps": 30, "app": { "mine": 1 },
        "tracks": [ { "id": "V1", "kind": "video", "clips": [
            { "id": "v1", "media": "m1", "start": 0, "in": 2, "duration": 3, "mood": "warm" } ] } ],
        "media": { "m1": { "path": "/a.mov", "duration": 10 } }
    })
    .to_string();
    let doc = Document::from_json(&text).unwrap();
    assert_eq!(doc.fps, 30.0);
    assert_eq!(doc.tracks[0].clips[0].source, Some(2.0));
    let back = doc.to_value();
    assert_eq!(back["app"]["mine"], 1);
    assert_eq!(back["tracks"][0]["clips"][0]["mood"], "warm");
    assert_eq!(back["tracks"][0]["clips"][0]["in"], 2.0);
    assert!(doc.problems().is_empty());
}

#[test]
fn problems_name_overlaps_and_missing_media() {
    let mut doc = sample();
    doc.tracks[2].clips[1].start = 7.0;
    doc.tracks[1].clips[0].media = Some("nope".into());
    let problems = doc.problems().join("\n");
    assert!(problems.contains("overlaps"), "{problems}");
    assert!(problems.contains("`nope`"), "{problems}");
}

#[test]
fn cut_range_trims_straddlers_and_closes_the_gap() {
    let mut doc = sample();
    apply(&mut doc, &Op::CutRange {
        from: 7.0,
        to: 9.0,
        tracks: None,
    })
    .unwrap();
    // The camera's first take ends at 7, the second starts there, reading
    // its media a second later.
    assert_eq!(starts(&doc, "V1"), vec![
        ("v1".into(), 0.0, 7.0),
        ("v2".into(), 7.0, 7.0)
    ]);
    assert_eq!(doc.clip("v2").unwrap().1.source, Some(31.0));
    assert_eq!(
        starts(&doc, "A1"),
        starts(&doc, "V1")
            .iter()
            .map(|(i, s, d)| (i.replace('v', "a"), *s, *d))
            .collect::<Vec<_>>()
    );
    // The B-roll spanned the cut: a head and a tail, the tail reading on.
    assert_eq!(starts(&doc, "V2"), vec![
        ("b1".into(), 6.0, 1.0),
        ("b1-1".into(), 7.0, 1.0)
    ]);
    assert_eq!(doc.clip("b1-1").unwrap().1.source, Some(3.0));
    assert_eq!(starts(&doc, "CC")[1], ("c2".into(), 11.0, 2.0));
    assert_eq!(round(doc.duration()), 14.0);
}

#[test]
fn cut_range_keeps_a_caption_across_it_whole() {
    let mut doc = sample();
    apply(&mut doc, &Op::CutRange {
        from: 13.4,
        to: 14.0,
        tracks: None,
    })
    .unwrap();
    assert_eq!(starts(&doc, "CC")[1], ("c2".into(), 13.0, 1.4));
}

#[test]
fn ripple_remove_closes_the_gap_on_linked_tracks() {
    let mut doc = sample();
    apply(&mut doc, &Op::Remove {
        clip: "v1".into(),
        ripple: true,
    })
    .unwrap();
    assert_eq!(starts(&doc, "V1"), vec![("v2".into(), 0.0, 8.0)]);
    assert_eq!(starts(&doc, "A1"), vec![("a2".into(), 0.0, 8.0)]);
    // Unlinked tracks stay.
    assert_eq!(starts(&doc, "V2"), vec![("b1".into(), 6.0, 4.0)]);
}

#[test]
fn move_takes_linked_clips_and_refuses_overlaps() {
    let mut doc = sample();
    apply(&mut doc, &Op::Move {
        clip: "v2".into(),
        start: 9.0,
        track: None,
    })
    .unwrap();
    assert_eq!(doc.clip("a2").unwrap().1.start, 9.0);
    let err = apply(&mut doc, &Op::Move {
        clip: "v2".into(),
        start: 4.0,
        track: None,
    })
    .unwrap_err();
    assert!(err.contains("overlaps"), "{err}");
    // Nothing moved on the refusal.
    assert_eq!(doc.clip("a2").unwrap().1.start, 9.0);
}

#[test]
fn move_to_another_track_of_its_kind_only() {
    let mut doc = sample();
    apply(&mut doc, &Op::Move {
        clip: "b1".into(),
        start: 20.0,
        track: Some("V1".into()),
    })
    .unwrap();
    assert_eq!(doc.clip("b1").unwrap().0, 2);
    let err = apply(&mut doc, &Op::Move {
        clip: "b1".into(),
        start: 30.0,
        track: Some("A1".into()),
    })
    .unwrap_err();
    assert!(err.contains("not"), "{err}");
}

#[test]
fn trim_snaps_to_frames_and_ripples() {
    let mut doc = sample();
    apply(&mut doc, &Op::Trim {
        clip: "v1".into(),
        edge: Edge::End,
        to: 6.013,
        ripple: true,
    })
    .unwrap();
    assert_eq!(starts(&doc, "V1"), vec![
        ("v1".into(), 0.0, 6.0),
        ("v2".into(), 6.0, 8.0)
    ]);
    assert_eq!(starts(&doc, "A1")[1], ("a2".into(), 6.0, 8.0));
    apply(&mut doc, &Op::Trim {
        clip: "v2".into(),
        edge: Edge::Start,
        to: 7.0,
        ripple: false,
    })
    .unwrap();
    assert_eq!(doc.clip("v2").unwrap().1.source, Some(31.0));
    assert_eq!(starts(&doc, "V1")[1], ("v2".into(), 7.0, 7.0));
}

#[test]
fn trim_cannot_read_past_the_media() {
    let mut doc = sample();
    let err = apply(&mut doc, &Op::Trim {
        clip: "b1".into(),
        edge: Edge::Start,
        to: 5.0,
        ripple: false,
    })
    .unwrap_err();
    assert!(err.contains("before its start"), "{err}");
}

#[test]
fn split_pairs_linked_halves() {
    let mut doc = sample();
    apply(&mut doc, &Op::Split {
        clip: "a1".into(),
        at: 3.0,
    })
    .unwrap();
    let v = doc.clip("v1-1").unwrap().1.clone();
    let a = doc.clip("a1-1").unwrap().1.clone();
    assert_eq!((v.start, v.duration, v.source), (3.0, 5.0, Some(15.0)));
    assert_eq!(v.link, a.link);
    assert_ne!(v.link.as_deref(), Some("l1"));
    assert!(
        apply(&mut doc, &Op::Split {
            clip: "v1".into(),
            at: 9.0
        })
        .is_err()
    );
}

#[test]
fn insert_ripples_or_needs_a_gap() {
    let mut doc = sample();
    let title = Clip::text("", "Hook", 8.0, 2.0);
    assert!(
        apply(&mut doc, &Op::Insert {
            track: "V1".into(),
            clip: Box::new(title.clone()),
            ripple: false
        })
        .is_err()
    );
    apply(&mut doc, &Op::Insert {
        track: "V1".into(),
        clip: Box::new(title),
        ripple: true,
    })
    .unwrap();
    assert_eq!(starts(&doc, "V1")[2], ("v2".into(), 10.0, 8.0));
    let err = apply(&mut doc, &Op::Insert {
        track: "V1".into(),
        clip: Box::new(Clip::text("x", "x", 3.0, 1.0)),
        ripple: true,
    })
    .unwrap_err();
    assert!(err.contains("split it first"), "{err}");
}

#[test]
fn set_merges_props_and_keeps_ids() {
    let mut doc = sample();
    let props = json!({ "text": "My loaf.", "gain_db": -3, "color": { "temperature": 300 } });
    apply(&mut doc, &Op::Set {
        clip: "c2".into(),
        props: props.as_object().unwrap().clone(),
    })
    .unwrap();
    let clip = doc.clip("c2").unwrap().1;
    assert_eq!(clip.text.as_deref(), Some("My loaf."));
    assert_eq!(clip.color.as_ref().unwrap().temperature, Some(300.0));
    let id = json!({ "id": "z" });
    assert!(
        apply(&mut doc, &Op::Set {
            clip: "c2".into(),
            props: id.as_object().unwrap().clone()
        })
        .is_err()
    );
}

#[test]
fn locked_tracks_refuse_and_ripples_pass_them_by() {
    let mut doc = sample();
    let lock = json!({ "locked": true });
    apply(&mut doc, &Op::SetTrack {
        track: "CC".into(),
        props: lock.as_object().unwrap().clone(),
    })
    .unwrap();
    assert!(
        apply(&mut doc, &Op::Remove {
            clip: "c1".into(),
            ripple: false
        })
        .is_err()
    );
    apply(&mut doc, &Op::CutRange {
        from: 1.0,
        to: 2.0,
        tracks: None,
    })
    .unwrap();
    assert_eq!(starts(&doc, "CC")[1], ("c2".into(), 13.0, 2.0));
}

#[test]
fn ops_read_from_json() {
    let ops: Vec<Op> = serde_json::from_value(json!([
        { "op": "cut_range", "from": 1, "to": 2 },
        { "op": "trim", "clip": "v1", "edge": "end", "to": 5, "ripple": true },
        { "op": "mark", "marker": { "id": "", "at": 1.0, "label": "hook" } }
    ]))
    .unwrap();
    assert_eq!(ops.len(), 3);
    assert_eq!(ops[0].summary(), "Cut 0:01.00–0:02.00 (1.0 s)");
}

#[test]
fn media_comes_and_goes_with_undo() {
    let mut editor = Editor::new(sample());
    let media = Media {
        path: "/tmp/new.mov".into(),
        duration: Some(5.0),
        ..Media::default()
    };
    editor
        .apply(
            &[Op::AddMedia {
                id: String::new(),
                media: Box::new(media),
            }],
            None,
            "you",
        )
        .unwrap();
    assert!(editor.document.media.contains_key("m3"));
    let err = editor
        .apply(&[Op::RemoveMedia { id: "m1".into() }], None, "you")
        .unwrap_err();
    assert!(err.contains("still reads"), "{err}");
    assert!(editor.undo());
    assert!(!editor.document.media.contains_key("m3"));
}

#[test]
fn editor_undoes_a_batch_as_one_step() {
    let mut editor = Editor::new(sample());
    let before = editor.document.clone();
    editor
        .apply(
            &[
                Op::CutRange {
                    from: 1.0,
                    to: 2.0,
                    tracks: None,
                },
                Op::Remove {
                    clip: "b1".into(),
                    ripple: false,
                },
            ],
            Some("Tighten"),
            "agent",
        )
        .unwrap();
    assert_eq!(editor.undo_label(), Some("Tighten"));
    assert!(editor.document.clip("b1").is_none());
    assert!(editor.undo());
    assert_eq!(editor.document, before);
    assert!(editor.redo());
    assert!(editor.document.clip("b1").is_none());
    // A batch that fails part way changes nothing and leaves no step.
    let bad = [
        Op::Remove {
            clip: "c1".into(),
            ripple: false,
        },
        Op::Remove {
            clip: "zz".into(),
            ripple: false,
        },
    ];
    let err = editor.apply(&bad, None, "agent").unwrap_err();
    assert!(err.starts_with("operation 2"), "{err}");
    assert!(editor.document.clip("c1").is_some());
    assert_eq!(editor.history().len(), 1);
}

#[test]
fn cut_pieces_get_a_link_of_their_own_and_keep_their_gain_in_place() {
    let mut doc = sample();
    for id in ["v2", "a2"] {
        let props = json!({ "gain": [{ "at": 1, "db": 0 }, { "at": 6, "db": -12 }] });
        apply(&mut doc, &Op::Set {
            clip: id.into(),
            props: props.as_object().unwrap().clone(),
        })
        .unwrap();
    }
    // v2/a2 run 8-16; cut 10-12 out of the middle.
    apply(&mut doc, &Op::CutRange {
        from: 10.0,
        to: 12.0,
        tracks: None,
    })
    .unwrap();
    let (head, tail) = (
        doc.clip("v2").unwrap().1.clone(),
        doc.clip("v2-1").unwrap().1.clone(),
    );
    let audio_tail = doc.clip("a2-1").unwrap().1.clone();
    assert_eq!(head.link.as_deref(), Some("l2"));
    assert_ne!(tail.link.as_deref(), Some("l2"));
    assert_eq!(tail.link, audio_tail.link);
    // The point 6 s in now sits 2 s into the tail (4 s were skipped), and
    // the head keeps only the one inside its 2 s.
    assert_eq!(head.gain.len(), 1);
    assert_eq!(tail.gain.len(), 1);
    assert!((tail.gain[0].at - 2.0).abs() < 1e-9);
    // Removing one tail takes only its own pair.
    apply(&mut doc, &Op::Remove {
        clip: "v2-1".into(),
        ripple: false,
    })
    .unwrap();
    assert!(doc.clip("v2").is_some() && doc.clip("a2").is_some());
}

#[test]
fn a_locked_track_is_not_removed() {
    let mut doc = sample();
    let lock = json!({ "locked": true });
    apply(&mut doc, &Op::SetTrack {
        track: "V2".into(),
        props: lock.as_object().unwrap().clone(),
    })
    .unwrap();
    assert!(
        apply(&mut doc, &Op::RemoveTrack { track: "V2".into() })
            .unwrap_err()
            .contains("locked")
    );
}

#[test]
fn a_step_has_a_bounded_number_of_operations() {
    let mut doc = sample();
    let ops: Vec<Op> = (0..crate::ops::MOST_OPS + 1)
        .map(|n| Op::Mark {
            marker: crate::Marker {
                id: format!("k{n}"),
                at: 1.0,
                ..Default::default()
            },
        })
        .collect();
    let err = crate::apply_all(&mut doc, &ops).unwrap_err();
    assert!(err.contains("at most"), "{err}");
    assert!(doc.markers.is_empty());
    assert!(crate::apply_all(&mut doc, &ops[..crate::ops::MOST_OPS]).is_ok());
}

#[test]
fn undo_works_on_an_edit_past_the_clip_limit() {
    let mut doc = sample();
    let mut cc = Track::new("C2", TrackKind::Caption, "Many");
    cc.clips = (0..crate::ops::MOST_CLIPS)
        .map(|n| Clip::text(format!("x{n}"), "x", n as f64, 1.0))
        .collect();
    doc.tracks.push(cc);
    let mut editor = Editor::new(doc);
    editor
        .apply(
            &[Op::Remove {
                clip: "x0".into(),
                ripple: false,
            }],
            None,
            "you",
        )
        .unwrap();
    assert!(editor.undo());
    assert!(editor.document.clip("x0").is_some());
    assert!(editor.redo());
    assert!(editor.document.clip("x0").is_none());
}

#[test]
fn an_edit_has_a_bounded_weight() {
    let mut doc = sample();
    let huge = "x".repeat(crate::ops::MOST_BYTES);
    let props = json!({ "text": huge });
    let err = apply(&mut doc, &Op::Set {
        clip: "c1".into(),
        props: props.as_object().unwrap().clone(),
    })
    .unwrap_err();
    assert!(err.contains("MB"), "{err}");
    assert_eq!(
        doc.clip("c1").unwrap().1.text.as_deref(),
        Some("So this is")
    );
}

#[test]
fn restore_is_never_read_from_a_request() {
    let parsed = crate::ops::from_value(json!({ "op": "restore", "tracks": [], "markers": [] }));
    assert!(parsed.is_err());
}

#[test]
fn undo_keeps_within_its_budget() {
    // A heavy edit (about 1 MB) and many steps: undo keeps what fits.
    let mut doc = sample();
    let heavy = "y".repeat(1 << 20);
    let props = json!({ "notes": heavy });
    apply(&mut doc, &Op::Set {
        clip: "c2".into(),
        props: props.as_object().unwrap().clone(),
    })
    .unwrap();
    let mut editor = Editor::new(doc).with_budget(32 << 20);
    for n in 0..40 {
        let marker = crate::Marker {
            id: format!("k{n}"),
            at: 1.0,
            ..Default::default()
        };
        editor.apply(&[Op::Mark { marker }], None, "agent").unwrap();
    }
    // 32 MB of 1 MB copies: some 30 steps, not all 40.
    assert!(editor.history().len() < 40, "{}", editor.history().len());
    assert!(editor.history().len() >= 20);
    assert!(editor.undo());
}

#[test]
fn an_edit_has_a_bounded_format_and_times() {
    let mut doc = sample();
    assert!(doc.within_bounds().is_ok());
    let mut fast = doc.clone();
    fast.fps = 1e308;
    assert!(fast.within_bounds().is_err());
    let mut wide = doc.clone();
    wide.width = u32::MAX;
    assert!(wide.within_bounds().is_err());
    let mut late = doc.clone();
    late.tracks[0].clips[0].start = 1e9;
    assert!(late.within_bounds().is_err());
    // An operation cannot take it past a day either.
    let err = apply(&mut doc, &Op::Move {
        clip: "c2".into(),
        start: 1e9,
        track: None,
    })
    .unwrap_err();
    assert!(err.contains("hours"), "{err}");
    // Nor past what reopening checks: a marker a day out would save an edit
    // that never opens again.
    let far = Op::Mark {
        marker: crate::Marker {
            id: "far".into(),
            at: 90_000.0,
            label: String::new(),
            tone: None,
            extra: Default::default(),
        },
    };
    let err = apply(&mut doc, &far).unwrap_err();
    assert!(err.contains("hours"), "{err}");
    assert!(doc.within_bounds().is_ok());
}

#[test]
fn a_large_selection_is_one_operation() {
    // Thousands of clips, more than a step holds operations.
    let mut doc = Document::default();
    let mut cc = Track::new("CC", TrackKind::Caption, "Captions");
    cc.clips = (0..3_000)
        .map(|n| Clip::text(format!("c{n}"), "w", f64::from(n), 1.0))
        .collect();
    doc.tracks.push(cc);
    let all: Vec<String> = (0..3_000).map(|n| format!("c{n}")).collect();
    let mut moved = doc.clone();
    apply(&mut moved, &Op::Shift {
        clips: all.clone(),
        by: 2.0,
    })
    .unwrap();
    assert_eq!(moved.clip("c0").unwrap().1.start, 2.0);
    assert_eq!(moved.clip("c2999").unwrap().1.start, 3_001.0);
    // Past 0 is refused, all or none.
    let err = apply(&mut moved, &Op::Shift {
        clips: all,
        by: -5.0,
    })
    .unwrap_err();
    assert!(err.contains("before 0"), "{err}");
    assert_eq!(moved.clip("c0").unwrap().1.start, 2.0);
    // Every other clip, rippled: what is left closes up.
    let odd: Vec<String> = (0..3_000)
        .filter(|n| n % 2 == 1)
        .map(|n| format!("c{n}"))
        .collect();
    apply(&mut doc, &Op::RemoveClips {
        clips: odd,
        ripple: true,
    })
    .unwrap();
    assert_eq!(doc.clip_count(), 1_500);
    assert_eq!(doc.clip("c2").unwrap().1.start, 1.0);
    assert_eq!(doc.duration(), 1_500.0);
}

#[test]
fn many_clips_take_their_linked_ones_and_spare_locked_tracks() {
    let mut doc = sample();
    // v1's sound goes with it, as `remove` takes it.
    let mut gone = doc.clone();
    apply(&mut gone, &Op::RemoveClips {
        clips: vec!["v1".into(), "c1".into()],
        ripple: false,
    })
    .unwrap();
    assert!(gone.clip("a1").is_none() && gone.clip("c1").is_none());
    let mut shifted = doc.clone();
    apply(&mut shifted, &Op::Shift {
        clips: vec!["v2".into()],
        by: 1.0,
    })
    .unwrap();
    assert_eq!(shifted.clip("a2").unwrap().1.start, 9.0);
    // An unknown clip, or one on a locked track, refuses the whole.
    let err = apply(&mut doc, &Op::RemoveClips {
        clips: vec!["c1".into(), "nope".into()],
        ripple: false,
    })
    .unwrap_err();
    assert!(err.contains("nope"), "{err}");
    doc.tracks.iter_mut().find(|t| t.id == "A1").unwrap().locked = true;
    let err = apply(&mut doc, &Op::Shift {
        clips: vec!["v1".into()],
        by: 1.0,
    })
    .unwrap_err();
    assert!(err.contains("locked"), "{err}");
}

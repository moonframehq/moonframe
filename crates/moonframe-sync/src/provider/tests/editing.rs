use {
    crate::provider::{
        editing::{Change, Editor},
        tests::{TestResult, rig},
    },
    moonframe_providers::{from_json, to_json},
    serde_json::{Value, json},
    std::{sync::mpsc, time::Duration},
};

const WAIT: Duration = Duration::from_secs(5);

fn receive(editor: &mut Editor, expected: Change) -> TestResult {
    assert_eq!(editor.receive(WAIT)?, Some(expected));
    Ok(())
}

fn value(editor: &Editor) -> Result<Value, String> {
    Ok(to_json(&editor.value()?))
}

#[test]
fn two_editors_and_the_owner_merge_without_waiting_for_each_other() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut owner = rig(dir.path())?;
    owner.tell(
        "window-1#shown",
        json!({
            "doc":"plan", "set":["stops"], "value":[{"city":"Lima","done":false},{"city":"Quito"}]
        }),
    )?;
    let (_first, mut a) = owner.shared.invitations.invite("window-1", "plan")?;
    let (_second, mut b) = owner.shared.invitations.invite("window-1", "plan")?;
    // This arrives before either guest reads the snapshot.
    owner.tell(
        "window-1#shown",
        json!({"doc":"plan","move":["stops"],"from":1,"to":2}),
    )?;
    receive(&mut a, Change::Opened)?;
    receive(&mut b, Change::Opened)?;
    let lima = value(&a)?["stops"][0]["_id"]
        .as_str()
        .ok_or("no id")?
        .to_owned();
    assert!(a.edit(&from_json(
        &json!({"doc":"plan","set":[lima,"done"],"value":true})
    )?)?);
    assert!(b.edit(&from_json(
        &json!({"doc":"plan","insert":["stops"],"value":{"city":"Cusco"}})
    )?)?);
    assert_eq!(value(&a)?["stops"][0]["done"], true);
    assert_eq!(value(&b)?["stops"][0]["done"], false);
    assert_eq!(value(&b)?["stops"][2]["city"], "Cusco");
    for editor in [&mut a, &mut b] {
        receive(editor, Change::Updated)?;
    }
    receive(&mut a, Change::Accepted)?;
    receive(&mut a, Change::Updated)?;
    receive(&mut b, Change::Updated)?;
    receive(&mut b, Change::Accepted)?;
    let plan = value(&a)?;
    assert_eq!(plan, value(&b)?);
    let stops = plan["stops"].as_array().ok_or("no stops")?;
    assert_eq!(stops.len(), 3);
    assert_eq!(stops[0]["city"], "Quito");
    assert!(
        stops
            .iter()
            .any(|row| row["_id"] == lima && row["done"] == true)
    );
    assert!(stops.iter().any(|row| row["city"] == "Cusco"));
    assert_eq!(owner.settled()?["window-1"]["plan"], plan);
    drop(owner);
    assert!(a.value().is_err());
    assert_eq!(rig(dir.path())?.settled()?["window-1"]["plan"], plan);
    Ok(())
}

#[test]
fn an_editor_is_bound_to_one_existing_document_until_it_is_forgotten() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut owner = rig(dir.path())?;
    let (_missing, mut missing) = owner.shared.invitations.invite("trip", "plan")?;
    assert!(missing.receive(WAIT).is_err());
    owner.tell(
        "trip",
        json!({"doc":"plan","set":["title"],"value":"public"}),
    )?;
    let (_grant, mut guest) = owner.shared.invitations.invite("trip", "plan")?;
    receive(&mut guest, Change::Opened)?;
    owner.tell("other", json!({"doc":"plan","set":["secret"],"value":1}))?;
    owner.tell(
        "trip",
        json!({"doc":"private","set":["secret"],"value":2,"id":"saved"}),
    )?;
    owner.reply("saved")?;
    assert_eq!(guest.receive(Duration::ZERO)?, None);
    for msg in [
        json!({"doc":"private","set":["secret"],"value":3}),
        json!({"doc":"plan","forget":"trip","set":["title"],"value":"gone"}),
        json!({"doc":"plan","set":["_id"],"value":"bad"}),
    ] {
        assert!(guest.edit(&from_json(&msg)?).is_err());
    }
    assert_eq!(value(&guest)?, json!({"title":"public"}));
    owner.tell("shell", json!({"forget":"trip","id":"gone"}))?;
    owner.reply("gone")?;
    let edit = from_json(&json!({"doc":"plan","set":["title"],"value":"new"}))?;
    assert!(guest.edit(&edit).is_err());
    assert!(guest.receive(WAIT).is_err());
    owner.tell(
        "trip",
        json!({"doc":"plan","set":["title"],"value":"replacement"}),
    )?;
    let (_new, mut next) = owner.shared.invitations.invite("trip", "plan")?;
    receive(&mut next, Change::Opened)?;
    assert!(guest.edit(&edit).is_err());
    assert_eq!(value(&next)?["title"], "replacement");
    Ok(())
}

#[test]
fn an_oversized_json_document_fails_closed_at_invite() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut owner = rig(dir.path())?;
    owner.tell(
        "trip",
        json!({"doc":"oversized","set":["pad"],"value":"\u{0001}".repeat(350_000)}),
    )?;
    let (_grant, mut guest) = owner.shared.invitations.invite("trip", "oversized")?;
    assert!(guest.receive(WAIT).is_err());
    Ok(())
}

#[test]
fn revocation_discards_a_queued_edit_and_pending_reads_only_for_that_editor() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut owner = rig(dir.path())?;
    owner.tell(
        "trip",
        json!({"doc":"plan","set":["title"],"value":"first"}),
    )?;
    let (grant, mut a) = owner.shared.invitations.invite("trip", "plan")?;
    let (_kept, mut b) = owner.shared.invitations.invite("trip", "plan")?;
    receive(&mut a, Change::Opened)?;
    receive(&mut b, Change::Opened)?;
    owner.tell(
        "trip",
        json!({"doc":"plan","set":["title"],"value":"second"}),
    )?;
    receive(&mut b, Change::Updated)?;
    // Hold the real worker after it queued a's unread delta.
    let (resume, waiting) = mpsc::channel();
    let barrier = owner
        .shared
        .syncer
        .as_ref()
        .ok_or("offline")?
        .read(crate::provider::doc_id("trip", "plan")?, move |_| {
            waiting.recv_timeout(WAIT)
        })?;
    let edit = from_json(&json!({"doc":"plan","set":["late"],"value":true}))?;
    assert!(a.edit(&edit)?);
    drop(grant);
    resume.send(())?;
    barrier.recv_timeout(WAIT)??;
    assert!(a.receive(WAIT).is_err());
    assert!(a.edit(&edit).is_err());
    assert!(b.edit(&from_json(
        &json!({"doc":"plan","set":["kept"],"value":true})
    )?)?);
    receive(&mut b, Change::Accepted)?;
    assert_eq!(
        owner.settled()?["trip"]["plan"],
        json!({"title":"second","kept":true})
    );
    Ok(())
}

#[test]
fn expiry_discards_a_queued_edit_even_while_the_grant_is_still_held() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut owner = rig(dir.path())?;
    owner.tell(
        "trip",
        json!({"doc":"plan","set":["title"],"value":"first"}),
    )?;
    let (grant, mut guest) = owner.shared.invitations.invite("trip", "plan")?;
    receive(&mut guest, Change::Opened)?;
    // Hold the real sync worker, queue an edit, then expire the grant before it runs.
    let (started, sync_held) = mpsc::channel();
    let (resume, waiting) = mpsc::channel();
    let barrier = owner.shared.syncer.as_ref().ok_or("offline")?.read(
        crate::provider::doc_id("trip", "plan")?,
        move |_| {
            let _ = started.send(());
            waiting.recv_timeout(WAIT)
        },
    )?;
    sync_held.recv_timeout(WAIT)?;
    let edit = from_json(&json!({"doc":"plan","set":["late"],"value":true}))?;
    assert!(guest.edit(&edit)?);
    grant.expire_at(std::time::Instant::now());
    resume.send(())?;
    barrier.recv_timeout(WAIT)??;
    assert!(guest.edit(&edit).is_err());
    assert!(guest.receive(WAIT).is_err());
    assert_eq!(owner.settled()?["trip"]["plan"], json!({"title":"first"}));
    drop(grant);
    Ok(())
}

#[test]
fn concurrent_edits_cannot_save_a_view_past_the_json_limit() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut owner = rig(dir.path())?;
    // Each control character escapes to 6 bytes in JSON (~2,070,000 bytes),
    // while compressing tightly inside Loro's binary snapshot.
    owner.tell(
        "trip",
        json!({"doc":"plan","set":["pad"],"value":"\u{0001}".repeat(345_000)}),
    )?;
    let (_ga, mut a) = owner.shared.invitations.invite("trip", "plan")?;
    let (_gb, mut b) = owner.shared.invitations.invite("trip", "plan")?;
    receive(&mut a, Change::Opened)?;
    receive(&mut b, Change::Opened)?;
    let (started, sync_held) = mpsc::channel();
    let (resume, waiting) = mpsc::channel();
    let barrier = owner.shared.syncer.as_ref().ok_or("offline")?.read(
        crate::provider::doc_id("trip", "plan")?,
        move |_| {
            let _ = started.send(());
            waiting.recv_timeout(WAIT)
        },
    )?;
    sync_held.recv_timeout(WAIT)?;
    // Each edit adds ~18 KiB in JSON: either fits, together they exceed MAX_VIEW_BYTES.
    assert!(a.edit(&from_json(
        &json!({"doc":"plan","set":["a"],"value":"\u{0001}".repeat(3_000)})
    )?)?);
    assert!(b.edit(&from_json(
        &json!({"doc":"plan","set":["b"],"value":"\u{0001}".repeat(3_000)})
    )?)?);
    resume.send(())?;
    barrier.recv_timeout(WAIT)??;
    receive(&mut a, Change::Accepted)?;
    // Drain the broadcast from `a`, then `b`'s own edit is rejected as full.
    let refusal = loop {
        match b.receive(WAIT) {
            Ok(Some(Change::Updated)) => continue,
            Err(error) => break error,
            other => return Err(format!("expected full refusal, got {other:?}").into()),
        }
    };
    assert!(refusal.contains("full"), "{refusal}");
    let settled = owner.settled()?["trip"]["plan"].clone();
    assert!(settled.get("a").is_some());
    assert!(settled.get("b").is_none());
    let encoded = serde_json::to_vec(&settled)?;
    assert!(encoded.len() <= crate::provider::editing::MAX_VIEW_BYTES);
    // Replacing the large field with 30 KiB (more than the ~27 KiB headroom)
    // still shrinks the view and succeeds without losing the session.
    let replacement = "x".repeat(30_000);
    assert!(a.edit(&from_json(
        &json!({"doc":"plan","set":["pad"],"value":replacement})
    )?)?);
    receive(&mut a, Change::Accepted)?;
    assert_eq!(owner.settled()?["trip"]["plan"]["pad"], replacement);
    Ok(())
}

#[test]
fn a_stalled_editor_must_rejoin_without_delaying_the_others() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut owner = rig(dir.path())?;
    owner.tell("trip", json!({"doc":"plan","set":["n"],"value":0}))?;
    let (_grant, mut stalled) = owner.shared.invitations.invite("trip", "plan")?;
    let (_other, mut reader) = owner.shared.invitations.invite("trip", "plan")?;
    receive(&mut stalled, Change::Opened)?;
    receive(&mut reader, Change::Opened)?;
    for n in 1..=40 {
        owner.tell("trip", json!({"doc":"plan","set":["n"],"value":n}))?;
        receive(&mut reader, Change::Updated)?;
    }
    assert!(stalled.receive(WAIT).is_err());
    assert_eq!(value(&reader)?["n"], 40);
    let (_replacement, mut fresh) = owner.shared.invitations.invite("trip", "plan")?;
    receive(&mut fresh, Change::Opened)?;
    assert_eq!(value(&reader)?, value(&fresh)?);
    Ok(())
}

#[test]
fn a_full_send_queue_refuses_an_edit_before_the_local_copy_changes() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut owner = rig(dir.path())?;
    owner.tell("trip", json!({"doc":"plan","set":["n"],"value":0}))?;
    let (_grant, mut guest) = owner.shared.invitations.invite("trip", "plan")?;
    receive(&mut guest, Change::Opened)?;
    let set = |n| from_json(&json!({"doc":"plan","set":["n"],"value":n}));
    for n in 1..=16 {
        assert!(guest.edit(&set(n)?)?);
    }
    assert!(guest.edit(&set(17)?).is_err());
    assert_eq!(value(&guest)?["n"], 16);
    for _ in 0..16 {
        receive(&mut guest, Change::Accepted)?;
    }
    assert!(guest.edit(&set(18)?)?);
    receive(&mut guest, Change::Accepted)?;
    assert_eq!(owner.settled()?["trip"]["plan"], value(&guest)?);
    Ok(())
}

#[test]
fn edits_by_id_cannot_nest_a_document_without_end() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut owner = rig(dir.path())?;
    owner.tell("trip", json!({"doc":"plan","set":["next"],"value":{}}))?;
    let (_grant, mut guest) = owner.shared.invitations.invite("trip", "plan")?;
    receive(&mut guest, Change::Opened)?;
    let mut id = value(&guest)?["next"]["_id"]
        .as_str()
        .ok_or("no id")?
        .to_owned();
    let mut added = 0;
    loop {
        let edit = from_json(&json!({"doc":"plan","set":[id,"next"],"value":{}}))?;
        if guest.edit(&edit).is_err() {
            break;
        }
        receive(&mut guest, Change::Accepted)?;
        let plan = value(&guest)?;
        let mut node = &plan["next"];
        while node["next"].is_object() {
            node = &node["next"];
        }
        id = node["_id"].as_str().ok_or("no id")?.to_owned();
        added += 1;
        assert!(added < 64, "never refused");
    }
    // The root and the first table, then up to the limit.
    assert_eq!(added, 30);
    Ok(())
}

#[test]
fn a_guest_cannot_grow_a_document_past_what_can_be_shared() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut owner = rig(dir.path())?;
    owner.tell("trip", json!({"doc":"plan","set":["notes"],"value":[]}))?;
    let (_grant, mut guest) = owner.shared.invitations.invite("trip", "plan")?;
    receive(&mut guest, Change::Opened)?;
    // Text that doesn't compress, so the snapshot really grows.
    let mut seed = 1u64;
    let mut note = || -> String {
        (0..40_000)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                char::from(b'!' + (seed % 90) as u8)
            })
            .collect()
    };
    let mut accepted = 0;
    let refusal = loop {
        let edit = from_json(&json!({"doc":"plan","insert":["notes"],"value":note()}))?;
        if let Err(error) = guest.edit(&edit).and_then(|_| guest.receive(WAIT)) {
            break error;
        }
        accepted += 1;
        assert!(accepted < 200, "never refused");
    };
    assert!(accepted > 10);
    assert!(refusal.contains("full"), "{refusal}");
    let (_new, mut next) = owner.shared.invitations.invite("trip", "plan")?;
    receive(&mut next, Change::Opened)?;
    Ok(())
}

#[test]
fn repeated_keys_cannot_outgrow_what_a_document_is_measured_at() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut owner = rig(dir.path())?;
    owner.tell("trip", json!({"doc":"plan","set":["notes"],"value":[]}))?;
    let (_grant, mut guest) = owner.shared.invitations.invite("trip", "plan")?;
    receive(&mut guest, Change::Opened)?;
    // A key that doesn't compress, stored again by every table that has it,
    // though a change carries it once.
    let mut seed = 1u64;
    let mut accepted = 0;
    loop {
        let key: String = (0..30_000)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                char::from(b'a' + (seed % 26) as u8)
            })
            .collect();
        let row = Value::Object([(key, json!(1))].into_iter().collect());
        let rows = vec![row; 200];
        let edit = from_json(&json!({"doc":"plan","insert":["notes"],"value":rows}))?;
        if guest.edit(&edit).is_err() || guest.receive(WAIT).is_err() {
            break;
        }
        accepted += 1;
        assert!(accepted < 100, "never refused");
    }
    let (_new, mut next) = owner.shared.invitations.invite("trip", "plan")?;
    receive(&mut next, Change::Opened)?;
    Ok(())
}

#[test]
fn an_edit_too_large_to_send_is_refused_and_the_session_goes_on() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut owner = rig(dir.path())?;
    owner.tell("trip", json!({"doc":"plan","set":["n"],"value":0}))?;
    let (_grant, mut guest) = owner.shared.invitations.invite("trip", "plan")?;
    receive(&mut guest, Change::Opened)?;
    let paste = from_json(&json!({"doc":"plan","set":["n"],"value":"x".repeat(70_000)}))?;
    assert!(guest.edit(&paste).is_err());
    assert_eq!(value(&guest)?["n"], 0);
    assert!(guest.edit(&from_json(&json!({"doc":"plan","set":["n"],"value":1}))?)?);
    receive(&mut guest, Change::Accepted)?;
    Ok(())
}

#[test]
fn an_owners_edits_count_against_the_guests_cutoff() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut owner = rig(dir.path())?;
    owner.tell("trip", json!({"doc":"plan","set":["notes"],"value":[]}))?;
    let (_grant, mut guest) = owner.shared.invitations.invite("trip", "plan")?;
    receive(&mut guest, Change::Opened)?;
    // Keys a change carries once and every table that has one saves again.
    let mut seed = 1u64;
    for _ in 0..6 {
        let key: String = (0..30_000)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                char::from(b'a' + (seed % 26) as u8)
            })
            .collect();
        let row = Value::Object([(key, json!(1))].into_iter().collect());
        let rows = vec![row; 200];
        owner.tell(
            "trip",
            json!({"doc":"plan","insert":["notes"],"value":rows}),
        )?;
        receive(&mut guest, Change::Updated)?;
    }
    assert!(guest.edit(&from_json(&json!({"doc":"plan","set":["n"],"value":1}))?)?);
    assert!(
        guest.receive(WAIT).is_err(),
        "the document is past the cutoff"
    );
    Ok(())
}

#[test]
fn an_edit_just_under_the_limit_is_sent_with_its_encoding() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut owner = rig(dir.path())?;
    owner.tell("trip", json!({"doc":"plan","set":["n"],"value":0}))?;
    let (_grant, mut guest) = owner.shared.invitations.invite("trip", "plan")?;
    receive(&mut guest, Change::Opened)?;
    // The most a string at this path can be without weighing over 64 KiB.
    let paste = "x".repeat((64 << 10) - 33);
    assert!(guest.edit(&from_json(
        &json!({"doc":"plan","set":["n"],"value":paste})
    )?)?);
    receive(&mut guest, Change::Accepted)?;
    assert_eq!(owner.settled()?["trip"]["plan"], value(&guest)?);
    Ok(())
}

#[test]
fn a_refused_owner_edit_leaves_nothing_to_invite_to() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut owner = rig(dir.path())?;
    owner.tell(
        "trip",
        json!({"doc":"plan","set":["no","such"],"value":1,"id":"refused"}),
    )?;
    owner.reply("refused")?;
    let (_grant, mut guest) = owner.shared.invitations.invite("trip", "plan")?;
    assert!(guest.receive(WAIT).is_err());
    Ok(())
}

/// `cargo test -p moonframe-sync --features provider --release -- --ignored
/// --nocapture guest_edit_timings`
#[test]
#[ignore = "a timing, not a check"]
fn guest_edit_timings() -> TestResult {
    for rows in [0, 800] {
        let dir = tempfile::tempdir()?;
        let mut owner = rig(dir.path())?;
        // About 1 KiB a row that doesn't compress away.
        let notes: Vec<_> = (0..rows)
            .map(|row| json!(format!("{row:x}").repeat(300)))
            .collect();
        owner.tell("trip", json!({"doc":"plan","set":["notes"],"value":notes}))?;
        let (_grant, mut guest) = owner.shared.invitations.invite("trip", "plan")?;
        receive(&mut guest, Change::Opened)?;
        let mut times = Vec::new();
        for n in 0..60 {
            let edit = from_json(&json!({"doc":"plan","set":["n"],"value":n}))?;
            let start = std::time::Instant::now();
            assert!(guest.edit(&edit)?);
            receive(&mut guest, Change::Accepted)?;
            times.push(start.elapsed());
        }
        times.sort_unstable();
        println!(
            "guest edit to accepted, {rows} rows: median {:?}, max {:?}",
            times[30], times[59]
        );
    }
    // Near the 2 MiB JSON view ceiling, where the cached estimate crosses
    // MAX_VIEW_BYTES and re-measures json_size without exporting a snapshot.
    let dir = tempfile::tempdir()?;
    let mut owner = rig(dir.path())?;
    owner.tell(
        "trip",
        json!({"doc":"plan","set":["pad"],"value":"\u{0001}".repeat(349_400)}),
    )?;
    let (_grant, mut guest) = owner.shared.invitations.invite("trip", "plan")?;
    receive(&mut guest, Change::Opened)?;
    let mut times = Vec::new();
    for n in 0..60 {
        let edit = from_json(&json!({"doc":"plan","set":["n"],"value":n}))?;
        let start = std::time::Instant::now();
        assert!(guest.edit(&edit)?);
        receive(&mut guest, Change::Accepted)?;
        times.push(start.elapsed());
    }
    times.sort_unstable();
    println!(
        "guest edit to accepted, near 2 MiB JSON limit: median {:?}, max {:?}",
        times[30], times[59]
    );
    Ok(())
}

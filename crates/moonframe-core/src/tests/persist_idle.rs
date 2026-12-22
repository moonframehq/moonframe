use super::*;

#[test]
fn repeated_snapshots_reuse_backing_data_but_still_reach_subscribers() {
    let dir = app(&[(
        "counter",
        r#"return mod {
        subscribe = { 'provider/notice' },
        init = function() return { n = 0 } end,
        update = function(state) state.n += 1 end,
        view = function(state) return ui.text(tostring(state.n)) end,
    }"#,
    )]);
    let mut w = Workspace::open(dir.path(), false);
    w.set_host("snapshot", Data::from("ready"));
    let held = w.app_data()["snapshot"].clone();
    assert_eq!(w.set_host("snapshot", Data::from("ready")), 0);
    assert!(w.app_data()["snapshot"].ptr_eq(&held));
    w.set_host("notice", Data::from("same"));
    let subscribed = w.app_data()["notice"].clone();
    w.set_host("notice", Data::from("same"));
    assert!(w.app_data()["notice"].ptr_eq(&subscribed));
    assert_eq!(
        w.slot("counter").unwrap().state_field("n"),
        Some(Data::Integer(2))
    );
    w.set_host("notice", Data::from("changed"));
    assert!(!w.app_data()["notice"].ptr_eq(&subscribed));
    assert_eq!(w.host_value("notice"), Some(&Data::from("changed")));
    w.clear_host("snapshot", Some(crate::Error::new("failed")));
    w.set_host("snapshot", Data::from("ready"));
    assert_eq!(w.host_problems().count(), 0);
    assert!(!w.app_data()["snapshot"].ptr_eq(&held));
}

#[test]
fn persistence_observes_in_place_changes_during_view() {
    let dir = app(&[(
        "counter",
        r#"return mod {
        init = function() return { n = 0 } end,
        view = function(state, app)
            state.n = app.number or 0
            return ui.text(tostring(state.n))
        end,
    }"#,
    )]);
    let memory = Memory::default();
    let mut w = Workspace::open_with(dir.path(), false, Some(Box::new(memory.clone())));
    w.set_host("number", Data::Integer(4));
    assert_eq!(
        memory.0.borrow().0["mod:counter"].get("n"),
        Some(&Data::Integer(4))
    );
}

#[test]
#[ignore = "manual measurement of provider updates with unrelated persisted modules"]
fn idle_publication_cost() {
    let dir = app(&[]);
    for i in 0..32 {
        write(
            dir.path(),
            &format!("mods/count-{i}/main.luau"),
            r#"return mod {
            init = function() return { rows = table.create(100, 'example') } end,
            view = function(state) return ui.text(tostring(#state.rows)) end,
        }"#,
        );
    }
    let memory = Memory::default();
    let mut w = Workspace::open_with(dir.path(), false, Some(Box::new(memory.clone())));
    assert!(w.problems().is_empty());
    let saves = memory.0.borrow().1;
    assert!(saves >= 32);
    let started = std::time::Instant::now();
    for n in 0..300 {
        assert_eq!(w.set_host("unused", Data::Integer(n)), 0);
    }
    eprintln!("300 unrelated publications: {:?}", started.elapsed());
    let started = std::time::Instant::now();
    for _ in 0..300 {
        assert_eq!(w.set_host("unused", Data::Integer(299)), 0);
    }
    eprintln!("300 repeated publications: {:?}", started.elapsed());
    assert_eq!(memory.0.borrow().1, saves);
}

//! `app.shared` from Luau: a mod changes its document by sending
//! `provider:shared`, reads it back, and names a row by its `_id`.

use super::*;

const TRIP: &str = r#"
return mod {
	init = function() return { log = "" } end,
	update = function(state, msg)
		if msg == "add" then
			return state, { send "provider:shared" { doc = "plan", insert = { "stops" }, value = { title = "Lisbon" } } }
		elseif msg == "first" then
			return state, { send "provider:shared" { doc = "plan", set = { "stops" }, value = { { title = "Seville" } } } }
		elseif msg == "up" then
			return state, { send "provider:shared" { doc = "plan", move = { "stops" }, from = 2, to = 1 } }
		elseif type(msg) == "table" and msg.tick then
			return state, { send "provider:shared" { doc = "plan", set = { msg.tick, "done" }, value = true, id = "tick" } }
		elseif type(msg) == "table" and msg.reply then
			logged(state, `reply:{msg.reply}={msg.ok}`)
		end
	end,
	view = function(state, app)
		local plan = (app.shared and app.shared.shell or {}).plan or {}
		local rows = {}
		for index, stop in plan.stops or {} do
			local mark = if stop.done then "done:" else "todo:"
			table.insert(rows, ui.row { class = `stop-{index}`, msg = { tick = stop._id }, ui.text(mark .. stop.title) })
		end
		return shell(state, ui.column {
			ui.row { class = "first", msg = "first", ui.text "First" },
			ui.row { class = "add", msg = "add", ui.text "Add" },
			ui.row { class = "up", msg = "up", ui.text "Up" },
			ui.column(rows),
		})
	end,
}"#;

/// Settles until the shell's view says `what`: the provider answers from
/// threads of its own.
fn until(window: &mut Window<'_>, what: &str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        // The hub takes a provider's batch on a timer, in simulated time.
        window
            .cx
            .executor()
            .advance_clock(std::time::Duration::from_millis(2));
        window.settle();
        let view = window.view();
        if view.contains(what) {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "no {what:?} in {view}"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[gpui_kit::test]
fn a_mod_keeps_rows_in_a_shared_document(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = folder(TRIP);
    let provider = dir.path().join("providers/shared");
    std::fs::create_dir_all(&provider).unwrap();
    std::fs::write(
        provider.join("provider.toml"),
        "kind = \"native\"\npublish = \"latest\"\n",
    )
    .unwrap();
    let documents = tempfile::tempdir().unwrap();
    let kept = documents.path().to_path_buf();
    let (started, invitations) = std::sync::mpsc::channel();
    let mut natives = Natives::new();
    natives.insert(
        "shared".to_owned(),
        Arc::new(move || {
            let (native, host) = moonframe_sync::provider::native_with_editing(kept.clone());
            started.send(host).unwrap();
            native
        }),
    );
    let mut window = open_with_natives(cx, dir, Registry::default(), natives);

    window.click("first");
    until(&mut window, "todo:Seville");
    let wait = std::time::Duration::from_secs(5);
    let host = invitations.recv_timeout(wait).unwrap();
    let (grant, mut guest) = host.invite("shell", "plan").unwrap();
    use moonframe_sync::provider::editing::Change;
    assert_eq!(guest.receive(wait).unwrap(), Some(Change::Opened));
    window.click("add");
    until(&mut window, "todo:Lisbon");
    window.click("up");
    // Wait for the move itself: Lisbon first, then Seville second.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        until(&mut window, "todo:Lisbon");
        let view = window.view();
        if view.find("todo:Lisbon") < view.find("todo:Seville") {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "never moved: {view}");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // The second row is Seville, ticked by its _id.
    window.click("stop-2");
    until(&mut window, "done:Seville");
    until(&mut window, "reply:tick=true");
    assert!(window.view().contains("todo:Lisbon"));
    let view = window.view();
    let (lisbon, seville) = (view.find("Lisbon").unwrap(), view.find("Seville").unwrap());
    assert!(lisbon < seville, "moved: {view}");

    // The guest sees the add, move and click, then ticks Lisbon in the
    // owner's live window without sending a Luau message to its shell.
    for _ in 0..3 {
        assert_eq!(guest.receive(wait).unwrap(), Some(Change::Updated));
    }
    let plan = moonframe_providers::to_json(&guest.value().unwrap());
    assert_eq!(plan["stops"][1]["done"], true);
    let tick = moonframe_providers::from_json(&serde_json::json!({
        "doc": "plan", "set": [plan["stops"][0]["_id"], "done"], "value": true
    }))
    .unwrap();
    assert!(guest.edit(&tick).unwrap());
    until(&mut window, "done:Lisbon");
    assert_eq!(guest.receive(wait).unwrap(), Some(Change::Accepted));
    drop(grant);
    assert!(guest.edit(&tick).is_err());
}

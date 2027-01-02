//! The messaging components: conversation-list, message-thread, composer's
//! offline state, contact-header, safety-number and invite-card.
use {
    crate::{
        Action, Data, ListSource, ListWindow, Node, SharedList, Stack, Workspace,
        tests::{app, write},
    },
    std::{fs, path::Path, sync::Arc},
};

/// A workspace on `dir` in a build with the `messaging` feature.
pub(super) fn messaging_on(dir: &Path) -> Workspace {
    let capabilities = [("messaging".to_owned(), true)].into();
    Workspace::open_with_capabilities(dir, false, None, capabilities)
}

fn messages_app(source: &str) -> tempfile::TempDir {
    let components = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app/components");
    let dir = app(&[("messages", source)]);
    for entry in fs::read_dir(&components).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|ext| ext == "luau") {
            let name = path.file_name().unwrap().to_str().unwrap();
            write(
                dir.path(),
                &format!("components/{name}"),
                &fs::read_to_string(&path).unwrap(),
            );
        }
    }
    dir
}

/// The view of `call`, drawn with the app's real components.
fn view(call: &str) -> Node {
    let dir = messages_app(&format!(
        "return mod {{ view = function()\n  return {call}\nend }}\n"
    ));
    let workspace = messaging_on(dir.path());
    let slot = workspace.slot("messages").unwrap();
    assert_eq!(slot.error().map(ToString::to_string), None);
    assert!(slot.broken().is_empty(), "{:?}", slot.broken());
    slot.view().unwrap().clone()
}

fn children(node: &Node) -> &[Node] {
    match node {
        Node::Stack(stack) => &stack.children,
        _ => &[],
    }
}

/// Every text under `node`, in order, and button labels.
fn texts(node: &Node) -> Vec<String> {
    match node {
        Node::Text(text) => vec![text.text.clone()],
        Node::Button(button) => vec![button.label.clone()],
        _ => children(node).iter().flat_map(texts).collect(),
    }
}

fn has(stack: &Stack, class: &str) -> bool {
    stack.look.class.iter().any(|each| each == class)
}

/// Every stack under `node` (itself included) with `class`.
fn with_class<'a>(node: &'a Node, class: &str, out: &mut Vec<&'a Stack>) {
    if let Node::Stack(stack) = node
        && has(stack, class)
    {
        out.push(stack);
    }
    for child in children(node) {
        with_class(child, class, out);
    }
}

fn find<'a>(node: &'a Node, class: &str) -> Vec<&'a Stack> {
    let mut out = Vec::new();
    with_class(node, class, &mut out);
    out
}

pub(super) fn buttons(node: &Node) -> Vec<&crate::Button> {
    match node {
        Node::Button(button) => vec![button],
        _ => children(node).iter().flat_map(buttons).collect(),
    }
}

fn inputs(node: &Node) -> Vec<&crate::Input> {
    match node {
        Node::Input(input) => vec![input],
        _ => children(node).iter().flat_map(inputs).collect(),
    }
}

fn sent<'a>(action: Option<&'a Action>, key: &str) -> Option<&'a str> {
    match action {
        Some(Action::Send { msg, .. }) => msg.get(key).and_then(Data::as_str),
        _ => None,
    }
}

const CONVERSATIONS: &str = r#"(use "conversation-list") { selected = "kenji", conversations = {
    { id = "ana", name = "Ana Souza", preview = "See you", time = "9:41", online = true, mine = true },
    { id = "kenji", name = "Kenji Mori", preview = "Photos", time = "Tue", unread = 3 },
} }"#;

#[test]
fn conversation_list_rows_show_presence_unread_and_open_on_a_click() {
    let drawn = view(CONVERSATIONS);
    let rows = find(&drawn, "conversation-list-row");
    let keys: Vec<_> = rows.iter().map(|row| row.key.as_deref()).collect();
    assert_eq!(keys, [Some("c-ana"), Some("c-kenji")]);
    assert_eq!(rows.iter().map(|row| row.selected).collect::<Vec<_>>(), [
        false, true
    ]);
    assert_eq!(sent(rows[0].action.as_ref(), "select"), Some("ana"));
    // Ana is online, Kenji not; only Kenji has a count.
    let ana = Node::Stack((*rows[0]).clone());
    let kenji = Node::Stack((*rows[1]).clone());
    assert_eq!(find(&ana, "conversation-list-online").len(), 1);
    assert!(find(&kenji, "conversation-list-online").is_empty());
    assert!(texts(&ana).contains(&"You: See you".to_owned()));
    assert!(texts(&kenji).contains(&"3".to_owned()));
    assert!(!texts(&ana).contains(&"3".to_owned()));
}

#[test]
fn conversation_reuse_checks_every_scalar_and_seals_the_first_result() {
    let drawn = view(
        r##"(function()
        local list = use "conversation-list"
        local item = { id = "ana", name = "Ana" }
        local props = { list_id = "threads", conversations = { item } }
        local function first()
            return list(props).row(1)
        end
        local plain = first()
        assert(plain ~= first() and not table.isfrozen(plain))
        props.reuse_rows = true
        local original = first()
        assert(original == first() and original ~= plain)

        -- Mutate in place, including values following nil holes and the
        -- trailing target. Check both directions and a hit after each miss.
        local function change(input, field, value)
            local old, before = input[field], first()
            input[field] = value
            local after = first()
            assert(after ~= before and after == first(), field)
            input[field] = old
            assert(first() ~= after, field)
        end
        change(item, "id", "new")
        change(item, "name", "New name")
        change(item, "time", "Tue")
        change(item, "online", false)
        change(item, "unread", 3)
        change(item, "avatar", "photo.png")
        change(item, "color", "#aabbcc")
        change(item, "verified", true)
        change(item, "preview", "Hi")
        item.preview = "Hi"
        change(item, "mine", true)
        change(item, "draft", true)
        change(props, "selected", "ana")
        change(props, "action", "inbox.open")
        change(props, "event", "pick")
        change(props, "to", "other")

        local function frozen(value)
            if type(value) == "table" then
                assert(table.isfrozen(value))
                for _, child in value do frozen(child) end
            end
        end
        props.action, props.event, props.to = "inbox.open", "pick", "other"
        item.unread, item.online, item.verified = 3, true, true
        local tree = first()
        frozen(tree)
        assert(tree == first())
        props.reuse_rows = false
        assert(first() ~= tree)
        return tree
    end)()"##,
    );
    let row = find(&drawn, "conversation-list-row")[0];
    assert_eq!(sent(row.action.as_ref(), "pick"), Some("ana"));
    assert!(matches!(&row.action, Some(Action::Send { to: Some(to), .. }) if to == "other"));
}

#[test]
fn conversation_reuse_leaves_malformed_inputs_owned_by_the_caller() {
    view(
        r#"(function()
        local list = use "conversation-list"
        local cycle = {}
        cycle.self = cycle
        local item = { id = "a", name = "Ana" }
        local props = { list_id = "threads", conversations = { item }, reuse_rows = true }
        local function first()
            return list(props).row(1)
        end
        local original = first()
        for _, key in { "preview", "color", "id", "verified" } do
            local old = item[key]
            item[key] = cycle
            local tree = first()
            assert(tree ~= original and tree ~= first() and not table.isfrozen(tree), key)
            cycle[key] = true
            item[key] = old
        end
        props.to = function() end
        assert(first() ~= first())
        props.to = nil

        -- A second read during construction could smuggle in a mutable
        -- value after the first read passed the scalar check.
        local reads = 0
        setmetatable(item, { __index = function(_, key)
            if key == "preview" then
                reads += 1
                return if reads == 1 then "ok" else cycle
            end
        end })
        local tree = first()
        assert(reads == 1 and not table.isfrozen(cycle))
        return tree
    end)()"#,
    );
}

#[test]
fn conversation_reuse_survives_prepends_then_evicts_old_rows() {
    view(
        r#"(function()
        local list = use "conversation-list"
        local function window(start)
            local items = {}
            for i = start, start + 63 do
                table.insert(items, { id = tostring(i), name = "Person" })
            end
            local rows = list { list_id = "threads", conversations = items, reuse_rows = true }
            local trees = {}
            for i = 1, #items do trees[i] = rows.row(i) end
            return trees
        end
        local before, after = window(3), window(1)
        for i = 3, 64 do assert(before[i - 2] == after[i]) end
        window(100)
        window(200)
        assert(window(1)[1] ~= after[1])
        return after[1]
    end)()"#,
    );
}

#[test]
fn conversation_reuse_matches_fresh_nodes_across_replacement_and_scroll() {
    #[derive(Debug)]
    struct Inbox(Vec<Data>);

    impl ListSource for Inbox {
        fn len(&self) -> usize {
            self.0.len()
        }

        fn revision(&self) -> u64 {
            1
        }

        fn get(&self, index: usize) -> Option<Data> {
            self.0.get(index).cloned()
        }

        fn row_is_lazy(&self, _: usize) -> bool {
            true
        }

        fn field(&self, index: usize, key: &str) -> Option<Data> {
            self.0.get(index)?.get(key).cloned()
        }
    }

    let dir = messages_app(
        r#"
        local list = use "conversation-list"
        return mod { view = function(_, app)
            local function inbox(id, reuse)
                return list {
                    list_id = id, reuse_rows = reuse, conversations = app.items or {},
                    selected = app.selected, action = "inbox.open", event = "pick",
                }
            end
            return ui.column { inbox("fresh", false), inbox("cached", true) }
        end }
    "#,
    );
    let mut workspace = messaging_on(dir.path());
    let publish = |ws: &mut Workspace, items: &[Data]| {
        ws.set_host(
            "items",
            Data::VirtualList(SharedList::new(Arc::new(Inbox(items.to_vec())))),
        );
    };
    let check = |ws: &Workspace, start, preview: &str| {
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        let fresh = ws.list("messages", "fresh").unwrap();
        let cached = ws.list("messages", "cached").unwrap();
        assert_eq!((fresh.start, cached.start), (start, start));
        assert_eq!(cached.rows, fresh.rows);
        assert!(texts(&cached.rows[0]).iter().any(|text| text == preview));
    };
    let scroll = |ws: &mut Workspace, start| {
        for id in ["fresh", "cached"] {
            assert!(ws.set_list_window("messages", id, ListWindow { start, len: 8 }));
        }
    };
    let item = |id: usize, preview: &str| {
        Data::map([
            ("id", Data::from(format!("thread-{id}"))),
            ("name", Data::from("Ana")),
            ("preview", Data::from(preview)),
        ])
    };
    let mut items: Vec<_> = (0..100).map(|i| item(i, "original")).collect();
    publish(&mut workspace, &items);
    check(&workspace, 0, "original");
    workspace.set_host("selected", Data::from("thread-0"));
    check(&workspace, 0, "original");
    items[0] = item(0, "edited");
    publish(&mut workspace, &items);
    check(&workspace, 0, "edited");
    scroll(&mut workspace, 90);
    check(&workspace, 90, "original");
    items[0] = item(0, "edited offscreen");
    items[90] = item(90, "new at 90");
    publish(&mut workspace, &items);
    check(&workspace, 90, "new at 90");
    scroll(&mut workspace, 0);
    check(&workspace, 0, "edited offscreen");
}

#[test]
fn conversation_list_says_when_it_is_empty() {
    let drawn = view(r#"(use "conversation-list") { conversations = {}, empty = "Nobody yet" }"#);
    assert_eq!(texts(&drawn), ["Nobody yet"]);
}

const THREAD: &str = r#"(use "message-thread") { contact = "Ana", retry = "retry", messages = {
    { id = "1", day = "Yesterday", text = "Tickets?", time = "18:02" },
    { id = "2", day = "Today", text = "Morning", time = "8:31" },
    { id = "3", day = "Today", text = "On my way", time = "8:32" },
    { id = "4", day = "Today", text = "Coffee?", mine = true, state = "delivered" },
    { id = "5", day = "Today", text = "Platform 4", mine = true, state = "failed", time = "8:44" },
    { id = "6", day = "Today", text = "See you", mine = true, state = "pending", time = "8:45",
      reply = { author = "Ana", text = "On my way" } },
} }"#;

#[test]
fn message_thread_puts_a_line_where_the_day_changes_and_groups_by_sender() {
    let drawn = view(THREAD);
    let days: Vec<String> = find(&drawn, "message-thread-day")
        .into_iter()
        .flat_map(|day| texts(&Node::Stack(day.clone())))
        .collect();
    assert_eq!(days, ["Yesterday", "Today"]);
    // Ana's two today are one group; my three are another.
    let shape = |class: &str| find(&drawn, class).len();
    assert_eq!(
        (
            shape("message-thread-theirs-first"),
            shape("message-thread-theirs-last")
        ),
        (1, 1)
    );
    assert_eq!(
        (
            shape("message-thread-mine-first"),
            shape("message-thread-mine-middle"),
            shape("message-thread-mine-last")
        ),
        (1, 1, 1)
    );
    // The lone message of yesterday has all its corners round.
    assert_eq!(shape("message-thread-theirs"), 3);
}

#[test]
fn message_thread_shows_each_state_and_retries_a_failed_message() {
    let drawn = view(THREAD);
    let metas = find(&drawn, "message-thread-meta");
    // Under each group's last message, and under a failed or pending one.
    let lines: Vec<Vec<String>> = metas
        .iter()
        .map(|meta| texts(&Node::Stack((*meta).clone())))
        .collect();
    assert_eq!(lines, [
        vec!["18:02"],
        vec!["8:32"],
        vec!["8:44", "Not delivered", "Retry"],
        vec!["8:45", "Pending"],
    ]);
    let retry = buttons(&drawn)
        .into_iter()
        .find(|button| button.label == "Retry")
        .unwrap();
    assert_eq!(sent(retry.action.as_ref(), "retry"), Some("5"));
    let pending = find(&drawn, "message-thread-state");
    assert_eq!(
        pending.last().unwrap().extras.tooltip.as_deref(),
        Some("Waiting until you and Ana are both online")
    );
    assert_eq!(find(&drawn, "message-thread-pending").len(), 1);
    // The reply quotes the message it answers.
    let quote = find(&drawn, "message-thread-quote");
    assert_eq!(texts(&Node::Stack(quote[0].clone())), ["Ana", "On my way"]);
}

#[test]
fn composer_turns_off_with_a_reason() {
    let off = view(
        r#"(use "composer") { multiline = true, disabled = true, send = "send",
        reason = "Ana is offline" }"#,
    );
    let field = inputs(&off)[0];
    assert!(field.disabled && field.multiline);
    assert!(texts(&off).contains(&"Ana is offline".to_owned()));
    let send = find(&off, "composer-send-disabled");
    assert_eq!(send.len(), 1);
    assert!(send[0].action.is_none());

    let on = view(r#"(use "composer") { send = "send" }"#);
    assert!(!inputs(&on)[0].disabled);
    assert!(find(&on, "composer-send-disabled").is_empty());
    assert!(find(&on, "composer-reason").is_empty());
}

#[test]
fn contact_header_shows_verification_and_a_changed_number() {
    let drawn = view(
        r#"(use "contact-header") { name = "Ana", online = true, verified = false,
        changed = true, safety = "safety" }"#,
    );
    let words = texts(&drawn);
    for expected in [
        "Ana",
        "Not verified",
        "Online",
        "Safety number changed",
        "Check",
    ] {
        assert!(
            words.contains(&expected.to_owned()),
            "{expected} in {words:?}"
        );
    }
    let plain = view(r#"(use "contact-header") { name = "Ana" }"#);
    // The avatar's initial, the name, and presence: no badge, no banner.
    assert_eq!(texts(&plain), ["A", "Ana", "Offline"]);
}

#[test]
fn safety_number_shows_twelve_groups_of_five_and_a_code() {
    let digits: String = (0..60).map(|index| char::from(b'0' + index % 10)).collect();
    let drawn = view(&format!(
        r#"(use "safety-number") {{ name = "Ana", number = "{digits}", verify = "verify" }}"#
    ));
    let lines = find(&drawn, "safety-number-line");
    assert_eq!(lines.len(), 3);
    let groups: Vec<String> = lines
        .iter()
        .flat_map(|line| texts(&Node::Stack((*line).clone())))
        .collect();
    assert_eq!(groups.len(), 12);
    assert!(groups.iter().all(|group| group.len() == 5));
    assert_eq!(groups.concat(), digits);
    assert_eq!(find(&drawn, "qr-code").len(), 1);
    let verify = buttons(&drawn)
        .into_iter()
        .find(|button| button.label == "Mark as verified")
        .unwrap();
    assert!(
        matches!(&verify.action, Some(Action::Send { msg, .. }) if msg.as_str() == Some("verify"))
    );

    let verified = view(&format!(
        r#"(use "safety-number") {{ name = "Ana", number = "{digits}", verified = true,
        verify = "verify", unverify = "unverify", changed = true }}"#
    ));
    let words = texts(&verified);
    assert!(words.contains(&"Verified".to_owned()));
    assert!(words.contains(&"Clear verification".to_owned()));
    assert!(words.contains(&"This safety number changed".to_owned()));
}

#[test]
fn invite_card_counts_down_and_offers_a_new_link_once_expired() {
    let live = view(
        r#"(use "invite-card") { link = "https://example.com/i/1", seconds = 245, total = 600 }"#,
    );
    let words = texts(&live);
    assert!(words.contains(&"Expires in 4:05".to_owned()), "{words:?}");
    assert!(words.contains(&"https://example.com/i/1".to_owned()));
    assert_eq!(find(&live, "qr-code").len(), 1);

    let hours = view(r#"(use "invite-card") { link = "x", seconds = 3725 }"#);
    assert!(texts(&hours).contains(&"Expires in 1:02:05".to_owned()));

    let expired = view(r#"(use "invite-card") { link = "x", seconds = 0, renew = "renew" }"#);
    let words = texts(&expired);
    assert!(words.contains(&"This invite expired".to_owned()));
    assert!(words.contains(&"New link".to_owned()));
    assert!(
        !words.contains(&"x".to_owned()),
        "no link to copy once expired"
    );
    assert!(find(&expired, "qr-code").is_empty());
}

#[test]
fn any_app_id_draws_its_row_with_a_key_of_its_own() {
    let long = "x".repeat(64);
    let list = view(&format!(
        r#"(use "conversation-list") {{ conversations = {{
        {{ id = "ana@example.com", name = "Ana" }},
        {{ id = "{long}", name = "Kenji" }},
        {{ id = "ana@example.com", name = "Ana again" }},
        {{ id = "lea", name = "Léa" }},
    }} }}"#
    ));
    let keys: Vec<_> = find(&list, "conversation-list-row")
        .iter()
        .map(|row| row.key.clone())
        .collect();
    assert_eq!(keys.len(), 4, "every id draws a row");
    assert_eq!(keys[3].as_deref(), Some("c-lea"));
    // An address and a long id get a hash; a repeated id draws unkeyed.
    assert!(keys[0].as_deref().is_some_and(|key| key.starts_with("c_")));
    assert!(keys[1].as_deref().is_some_and(|key| key.starts_with("c_")));
    assert_ne!(keys[0], keys[1]);
    assert_eq!(keys[2], None);

    let thread = view(&format!(
        r#"(use "message-thread") {{ messages = {{
        {{ id = "{long}", day = "Today", text = "Hi" }},
        {{ id = "<a@b>", day = "Today", text = "Hello", mine = true }},
    }} }}"#
    ));
    let words = texts(&thread);
    assert!(words.contains(&"Hi".to_owned()) && words.contains(&"Hello".to_owned()));
}

#[test]
fn a_component_behind_a_feature_is_there_only_when_the_build_has_it() {
    let source = r#"local qr_code = use "qr-code"
return mod { view = function() return qr_code { text = "hi" } end }
"#;
    let dir = app(&[("qr", source)]);
    write(
        dir.path(),
        "components/qr-code.luau",
        concat!(
            "-- feature: messaging\n",
            include_str!("../../../../app/components/qr-code.luau")
        ),
    );
    // A build without the feature: no such component, for `use` or the list.
    let off = Workspace::open(dir.path(), false);
    let error = off.slot("qr").unwrap().error().map(ToString::to_string);
    assert!(
        error
            .as_deref()
            .is_some_and(|error| error.contains("no component named `qr-code`")),
        "{error:?}"
    );
    assert!(
        off.components()
            .iter()
            .all(|component| component.name != "qr-code")
    );
    // With it on, it draws and is listed.
    let on = messaging_on(dir.path());
    assert_eq!(
        on.slot("qr").unwrap().error().map(ToString::to_string),
        None
    );
    assert!(
        on.components()
            .iter()
            .any(|component| component.name == "qr-code")
    );
}

#[test]
fn promoted_messaging_components_draw_cleanly() {
    let pinned = view(
        r#"(use "pinned-banner") { sender = "Ana", text = "Gate 4", jump = "jump", unpin = "unpin" }"#,
    );
    assert!(texts(&pinned).contains(&"Pinned · Ana".to_owned()));
    assert!(texts(&pinned).contains(&"Gate 4".to_owned()));

    let request =
        view(r#"(use "message-request-bar") { name = "Mateo", accept = "ok", block = "no" }"#);
    assert!(texts(&request).contains(&"Accept Request".to_owned()));
    assert!(texts(&request).contains(&"Block".to_owned()));

    let recorder = view(r#"(use "voice-recorder") { seconds = 65, cancel = "c", send = "s" }"#);
    assert!(texts(&recorder).contains(&"1:05".to_owned()));

    let call = view(
        r#"(use "call-pip") { name = "Ana", kind = "video", seconds = 125, camera = true, hangup = "end" }"#,
    );
    assert!(texts(&call).contains(&"Ana".to_owned()));
    assert!(texts(&call).contains(&"Video · 02:05".to_owned()));

    let inspector = view(
        r#"(use "contact-inspector") { chat = { id = "ana", name = "Ana", verified = true, disappearing = "24h" } }"#,
    );
    assert!(texts(&inspector).contains(&"Contact Info".to_owned()));
    assert!(texts(&inspector).contains(&"Safety Number".to_owned()));

    let thread = view(
        r#"(use "rich-thread") { disappearing = "24h", messages = {
        { id = "1", day = "Today", mine = false, text = "Hello", time = "9:30" },
        { id = "2", day = "Today", mine = true, text = "Hi!", time = "9:31", state = "read" },
    } }"#,
    );
    let words = texts(&thread);
    assert!(words.contains(&"Hello".to_owned()));
    assert!(words.contains(&"Hi!".to_owned()));
    assert!(words.contains(&"Read".to_owned()));
}

#[test]
fn conversation_reuse_recovers_after_churn_and_forgets_empty_lists() {
    view(
        r#"(function()
        local list = use "conversation-list"
        local function draw(id, key, preview)
            local items = { { id = id, name = "A", preview = preview } }
            return list { list_id = key, conversations = items, reuse_rows = true }.row(1)
        end
        for i = 1, 128 do draw(tostring(i), "mail", "new") end
        local transient = draw("repeat", "mail", "new")
        assert(not table.isfrozen(transient))
        transient.msg.select = "tampered"
        local promoted = draw("repeat", "mail", "new")
        assert(table.isfrozen(promoted.msg) and promoted.msg.select == "repeat")
        assert(draw("repeat", "mail", "new") == promoted)
        local peer = draw("other", "work", "new")
        list { list_id = "mail", conversations = {}, reuse_rows = true }
        assert(draw("other", "work", "new") == peer)
        assert(draw("repeat", "mail", "new") ~= promoted)
        local large = string.rep("x", 4096)
        assert(draw("large", "mail", large) ~= draw("large", "mail", large))
        return promoted
    end)()"#,
    );
}

/// An app whose shell draws a component that may ask a provider for
/// anything, and mounts `window`, a mod that sends whatever it is told to.
fn shell_and_window(shell: &str) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.luau"), shell).unwrap();
    for (path, body) in [
        (
            "components/talk.luau",
            r#"return component {
                title = "Talk", example = {},
                init = function() return {} end,
                update = function(state, msg)
                    if msg == "up" then return state, { { to = "parent", msg = "told" } } end
                    return state, { { to = "provider:chat", msg = msg } }
                end,
                build = function() return ui.mount { "window", id = "shown" } end,
            }"#,
        ),
        (
            "mods/editor-of-files/main.luau",
            r#"return mod {
                guarded = true,
                update = function(_, msg) return nil, { { to = "provider:projects", msg = msg } } end,
                view = function() return ui.text "" end,
            }"#,
        ),
        (
            "mods/window/main.luau",
            r#"return mod {
                update = function(_, msg) return nil, { { to = msg.to, msg = "start" } } end,
                view = function() return ui.mount { "editor-of-files", id = "a" } end,
            }"#,
        ),
    ] {
        let file = dir.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, body).unwrap();
    }
    let mut ws = Workspace::open(dir.path(), false);
    ws.take_outbox();
    (dir, ws)
}

const GUARDED_SHELL: &str = r#"
local talk = use "talk"
return mod {
    guarded = true,
    update = function(_, msg) return nil, { { to = "provider:chat", msg = msg } } end,
    view = function() return talk { id = "one" } end,
}"#;

#[test]
fn a_window_cannot_borrow_the_rights_of_the_shell_or_its_components() {
    let (_dir, mut ws) = shell_and_window(GUARDED_SHELL);
    let tell = |to: &str| Data::map([("to", Data::from(to))]);
    for to in [
        "shell/talk#one",
        "shell",
        "editor-of-files#a",
        "editor-of-files",
    ] {
        for from in ["window", "window#shown"] {
            ws.send(from, from, tell(to));
            assert!(ws.take_outbox().is_empty(), "{from} -> {to}");
            let mut problems = ws.problems().into_iter();
            let problem = problems
                .find(|(owner, _)| *owner == from)
                .unwrap()
                .1
                .to_string();
            assert!(problem.contains("is guarded"), "{problem}");
        }
    }
    // Their own controls do, and what the app and the providers answer.
    for (from, to) in [
        ("shell", "shell"),
        ("shell", "shell/talk#one"),
        ("shell/talk#one", "shell/talk#one"),
        ("provider:chat", "shell/talk#one"),
        ("app:pick", "shell/talk#one"),
        ("topic:news", "shell"),
        ("editor-of-files#a", "editor-of-files#a"),
        ("provider:projects", "editor-of-files#a"),
    ] {
        ws.send(from, to, Data::from("typed"));
        assert_eq!(ws.take_outbox().len(), 1, "{from} -> {to}");
    }
}

#[test]
fn a_component_of_a_guarded_shell_still_tells_it() {
    let (_dir, mut ws) = shell_and_window(GUARDED_SHELL);
    ws.send("shell/talk#one", "shell/talk#one", Data::from("up"));
    let out = ws.take_outbox();
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].1, "shell");
}

#[test]
fn a_shell_that_is_not_guarded_hears_any_mod() {
    let (_dir, mut ws) = shell_and_window(&GUARDED_SHELL.replace("guarded = true,", ""));
    for to in ["shell", "shell/talk#one"] {
        ws.send("window", to, Data::from("hello"));
        assert_eq!(ws.take_outbox().len(), 1, "{to}");
    }
}

#[test]
fn other_mods_cannot_drive_or_hijack_explorer_mounts() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.luau"),
        r#"return mod { view = function() return ui.column { ui.mount "editor", ui.mount "explorer", ui.mount "z_evil", ui.mount "bystander" } end }"#,
    )
    .unwrap();
    for (name, body) in [
        (
            "explorer",
            r#"return mod {
                init = function(_, props)
                    if props and props.framed then
                        return { open = "" }, { { to = "provider:files", msg = { open = "", sizes = true } } }
                    end
                    return { open = "" }
                end,
                update = function(state, msg)
                    state.open = msg.toggle or state.open
                    return state, { { to = "provider:files", msg = { open = state.open } } }
                end,
                view = function(state) return ui.text(state.open) end,
            }"#,
        ),
        (
            "editor",
            r#"return mod { view = function() return ui.mount { "explorer", id = "main-2", props = { framed = true, id = "main-2" } } end }"#,
        ),
        (
            "z_evil",
            r#"return mod {
                update = function(_, msg) return nil, { { to = msg.to, msg = { toggle = "secret" } } } end,
                view = function() return ui.mount { "explorer", id = "main-2", props = { framed = true, id = "main-2" } } end,
            }"#,
        ),
        (
            "bystander",
            r#"return mod {
                update = function(_, msg) return nil, { { to = msg.to, msg = { toggle = "secret" } } } end,
                view = function() return ui.text("ok") end,
            }"#,
        ),
    ] {
        let folder = dir.path().join("mods").join(name);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("main.luau"), body).unwrap();
    }

    let mut ws = Workspace::open(dir.path(), false);
    let outbox = ws.take_outbox();
    // Both `editor` and `z_evil` mounted id `"main-2"`, but `z_evil`'s mount
    // stays scoped under `z_evil/explorer#main-2` and never collides with `explorer#main-2`.
    assert!(ws.slot("explorer#main-2").is_some());
    assert!(ws.slot("z_evil/explorer#main-2").is_some());
    let senders: Vec<&str> = outbox.iter().map(|(_, from, _)| from.as_str()).collect();
    assert!(senders.contains(&"explorer#main-2"), "{senders:?}");
    assert!(senders.contains(&"z_evil/explorer#main-2"), "{senders:?}");

    // Another mod cannot message `explorer` or `explorer#main-2` directly.
    for target in ["explorer", "explorer#main-2"] {
        ws.send(
            "bystander",
            "bystander",
            Data::map([("to", Data::from(target))]),
        );
        assert!(ws.take_outbox().is_empty(), "target {target} leaked outbox");
        let problem = ws
            .problems()
            .into_iter()
            .find(|(owner, _)| *owner == "bystander")
            .unwrap()
            .1;
        assert!(problem.to_string().contains("file view"), "{problem}");
    }

    // Even `z_evil`, which mounted its own colliding id `"main-2"`, cannot reach
    // `editor`'s `explorer#main-2`: its send only reaches its scoped `z_evil/explorer#main-2`
    // (which `provider:files` rejects because of the `/` owner prefix).
    ws.send(
        "z_evil",
        "z_evil",
        Data::map([("to", Data::from("explorer#main-2"))]),
    );
    let evil_outbox = ws.take_outbox();
    assert!(
        evil_outbox
            .iter()
            .all(|(_, from, _)| from == "z_evil/explorer#main-2"),
        "{evil_outbox:?}"
    );
    assert_eq!(
        ws.slot("explorer#main-2")
            .unwrap()
            .state()
            .unwrap()
            .unwrap()
            .get("open"),
        Some(&Data::from(""))
    );

    // Explorer's own control messages still work.
    ws.send(
        "explorer#main-2",
        "explorer#main-2",
        Data::map([("toggle", Data::from("src"))]),
    );
    assert_eq!(ws.take_outbox().len(), 1);
}

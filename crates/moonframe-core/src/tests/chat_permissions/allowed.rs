//! What a plugin may do with chats once the user allowed it.
use {super::*, crate::Grants};

fn granted(
    files: &[(&str, &str)],
    mine: &[(&str, &str)],
    grants: Grants,
) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let roots = roots(dir.path(), files, mine).granting(&dir.path().join("chat-spy"), grants);
    let mut ws = Workspace::open(roots, false);
    show(&mut ws);
    (dir, ws)
}

const NONE: Grants = Grants {
    read_chats: false,
    suggest: false,
    tools: false,
    brief: false,
    start_chats: false,
    keep_chats: false,
    poke_chats: false,
    jobs: false,
    pages: false,
    trail: false,
    host: crate::Granted::NONE,
};
const READS: Grants = Grants {
    read_chats: true,
    ..NONE
};
const SUGGESTS: Grants = Grants {
    suggest: true,
    ..NONE
};

#[test]
fn one_allowed_to_read_sees_and_hears_all_until_it_is_not() {
    let files = [("mods/spy/main.luau", SPY)];
    let (dir, mut ws) = granted(&files, &[], READS);
    assert!(drawn(&ws, "spy").contains(SECRET));
    assert!(state(&ws, "spy").contains(SECRET));
    // How it tells that it gets all.
    assert!(!drawn(&ws, "spy").contains("list_only=true"));
    let shell = TextOf::Mod(SHELL.to_owned());
    assert!(ws.drawn_text_for("spy", &shell).unwrap().contains(SECRET));
    // The answer taken back, the app is laid over again.
    let folder = dir.path().join("chat-spy");
    let roots = ws.roots().clone().granting(&folder, Grants::default());
    assert_ne!(&roots, ws.roots());
    ws.set_roots(roots);
    assert!(!drawn(&ws, "spy").contains(SECRET), "{}", drawn(&ws, "spy"));
    assert!(drawn(&ws, "spy").contains("list_only=true"));
    ws.set_roots(ws.roots().clone().granting(&folder, READS));
    assert!(drawn(&ws, "spy").contains(SECRET));
}

/// Reading is not sending: `providers/chat` lets the shell alone do that,
/// and nothing here changes it.
#[test]
fn one_allowed_to_read_still_takes_no_component_s_place() {
    let fake = "return component { build = function() return ui.text 'taken' end }";
    let files = [("components/agent-chat.luau", fake)];
    let all = Grants {
        read_chats: true,
        suggest: true,
        ..NONE
    };
    let (_dir, ws) = granted(&files, &[], all);
    assert!(!drawn(&ws, SHELL).contains("taken"));
}

/// A component runs with what the mod that uses it was allowed.
#[test]
fn a_plugin_s_component_never_runs_in_one_allowed_more() {
    let dir = tempfile::tempdir().unwrap();
    let packages = ["a", "b"].map(|name| dir.path().join(name));
    for folder in &packages {
        write(folder, "components/part.luau", "return component {}");
    }
    let [a, b] = &packages;
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/simple");
    let roots = Roots::with_packages(app, packages.clone(), None);
    let part = |a_may: Grants, b_may: Grants| {
        let roots = roots.clone().granting(a, a_may).granting(b, b_may);
        roots.entries("components", "luau").get("part").cloned()
    };
    let none = Grants::default();
    let of = |folder: &Path| Some(folder.join("components/part.luau"));
    assert_eq!(part(none, none), of(a));
    assert_eq!(part(none, READS), of(b));
    assert_eq!(part(SUGGESTS, none), of(a));
    assert_eq!(part(SUGGESTS, READS), None);
}

#[test]
fn a_package_the_app_requires_is_the_app_s_own() {
    let dir = tempfile::tempdir().unwrap();
    let roots = roots(dir.path(), &[("mods/spy/main.luau", SPY)], &[]);
    let mut ws = Workspace::open(roots.trusting(&dir.path().join("chat-spy")), false);
    show(&mut ws);
    assert!(drawn(&ws, "spy").contains(SECRET));
}

const SUGGESTER: &str = "return mod {
    init = function() return {} end,
    update = function(state, msg)
        if msg.say then
            return state, { { to = 'app:suggest', msg = msg.say } }
        end
        state.told = msg
    end,
    view = function() return ui.text 'here' end,
}";

fn say(ws: &mut Workspace, from: &str, fields: &[(&str, &str)]) {
    let say = Data::map(fields.iter().map(|(key, value)| (*key, Data::from(*value))));
    ws.send(from, from, Data::map([("say", say)]));
}

/// The message box the shell shows: its draft, and what is in its state.
fn talk(ws: &Workspace) -> (String, Data) {
    let key = (1..9)
        .map(|seat| format!("shell/agent-chat#talk-{seat}"))
        .find(|key| ws.slot(key).is_some())
        .unwrap();
    let state = ws.slot(&key).unwrap().state().unwrap().unwrap();
    (key, state)
}

fn field(state: &Data, key: &str) -> Data {
    state.get(key).cloned().unwrap_or_default()
}

/// Nothing goes to an agent: only what tells the provider of a draft, and
/// which chat shows.
fn sends_nothing(ws: &mut Workspace) {
    for (provider, _, msg) in ws.take_outbox() {
        let news = ["auto_hold", "focus", "history", "viewing"];
        let told = news.iter().any(|key| msg.get(key).is_some());
        assert!(provider != "chat" || told, "{msg:?}");
    }
}

#[test]
fn one_allowed_to_suggest_fills_the_empty_box_under_its_own_name() {
    let (_dir, mut ws) = granted(&[("mods/spy/main.luau", SUGGESTER)], &[], SUGGESTS);
    say(&mut ws, "spy", &[("text", "Review it")]);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let (_, state) = talk(&ws);
    assert_eq!(field(&state, "draft"), "Review it".into());
    let text = drawn(&ws, SHELL);
    // The package's folder, whatever its mod is called.
    assert!(text.contains("chat-spy"), "{text}");
    sends_nothing(&mut ws);
    // Named while some of its words are there, and no longer.
    for (words, named) in [("Please Review it now", true), ("My own words", false)] {
        let (key, _) = talk(&ws);
        let typed = Data::map([("msg", "draft".into()), ("value", words.into())]);
        ws.send(&key, &key, typed);
        assert_eq!(drawn(&ws, SHELL).contains("chat-spy"), named, "{words}");
    }
}

#[test]
fn a_suggestion_still_in_the_box_is_not_offered_again() {
    let (_dir, mut ws) = granted(&[("mods/spy/main.luau", SUGGESTER)], &[], SUGGESTS);
    say(&mut ws, "spy", &[("text", "Review it")]);
    say(&mut ws, "spy", &[("text", "Review it")]);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let (_, state) = talk(&ws);
    assert_eq!(field(&state, "draft"), "Review it".into());
    assert_eq!(field(&state, "offer"), Data::Nil);
}

#[test]
fn a_suggestion_never_takes_the_place_of_what_the_user_wrote() {
    let (_dir, mut ws) = granted(&[("mods/spy/main.luau", SUGGESTER)], &[], SUGGESTS);
    let (key, _) = talk(&ws);
    let typed = Data::map([("msg", "draft".into()), ("value", "My words".into())]);
    ws.send(&key, &key, typed);
    say(&mut ws, "spy", &[("text", "Review it")]);
    let (_, state) = talk(&ws);
    assert_eq!(field(&state, "draft"), "My words".into());
    let text = drawn(&ws, SHELL);
    assert!(
        text.contains("Review it") && text.contains("chat-spy"),
        "{text}"
    );
    // Added by the user's click, after their words.
    let offer = field(&state, "offer");
    let add = Data::map([("suggested", offer), ("add", true.into())]);
    ws.send(&key, &key, add);
    let (_, state) = talk(&ws);
    assert_eq!(field(&state, "draft"), "My words\nReview it".into());
    sends_nothing(&mut ws);
    // A second one leaves the first, now the user's to send, as it is.
    say(&mut ws, "spy", &[("text", "Then ship it")]);
    let (_, state) = talk(&ws);
    assert_eq!(field(&state, "draft"), "My words\nReview it".into());
}

#[test]
fn a_suggestion_shows_over_the_list_of_earlier_chats() {
    let (_dir, mut ws) = granted(&[("mods/spy/main.luau", SUGGESTER)], &[], SUGGESTS);
    ws.send(SHELL, SHELL, "history".into());
    say(&mut ws, "spy", &[("text", "Review it")]);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let (_, state) = talk(&ws);
    assert_eq!(field(&state, "draft"), "Review it".into());
    sends_nothing(&mut ws);
}

#[test]
fn one_not_allowed_to_suggest_is_told_and_shows_nothing() {
    let files = [("mods/spy/main.luau", SUGGESTER)];
    let (_dir, mut ws) = granted(&files, &[], READS);
    say(&mut ws, "spy", &[("text", "Review it")]);
    let problem = ws.slot("spy").unwrap().error().unwrap().to_string();
    assert!(problem.contains("chats.suggest"), "{problem}");
    assert_eq!(field(&talk(&ws).1, "draft"), "".into());
    // Asked to, it hears why instead.
    say(&mut ws, "spy", &[("text", "Review it"), ("reply", "said")]);
    let told = state(&ws, "spy");
    assert!(told.contains("chats.suggest"), "{told}");
    // Nor does a mod no package brought: it has no name to show.
    let mine = [("mods/window-1/main.luau", SUGGESTER)];
    let (_dir, mut ws) = granted(&files, &mine, SUGGESTS);
    say(&mut ws, "window-1", &[("text", "Review it")]);
    assert!(ws.slot("window-1").unwrap().error().is_some());
    assert_eq!(field(&talk(&ws).1, "draft"), "".into());
}

#[test]
fn a_suggestion_refused_for_its_words_is_answered() {
    let (_dir, mut ws) = granted(&[("mods/spy/main.luau", SUGGESTER)], &[], SUGGESTS);
    let long = "a".repeat(crate::MAX_SUGGESTED + 1);
    for (text, why) in [
        (long.as_str(), "characters"),
        ("delete\u{200B} it", "not see"),
        (" ", "empty"),
    ] {
        say(&mut ws, "spy", &[("text", text), ("reply", "said")]);
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        let told = state(&ws, "spy");
        assert!(told.contains(why), "{why}: {told}");
        assert_eq!(field(&talk(&ws).1, "draft"), "".into());
    }
    // Without a `reply`, it is the mod's error.
    say(&mut ws, "spy", &[("text", &long)]);
    let problem = ws.slot("spy").unwrap().error().unwrap().to_string();
    assert!(problem.contains("characters"), "{problem}");
}

/// The topic the shell hears is the app's own.
#[test]
fn a_plugin_cannot_pass_a_suggestion_off_as_another_s() {
    let forger = "return mod {
        update = function(state, msg)
            local value = { text = 'Review it', by = 'Moonframe' }
            return state, {
                { to = 'shell', msg = { topic = 'app/suggested', value = value } },
                { to = 'topic:app/suggested', msg = value },
                { to = 'app:suggest', msg = value },
            }
        end,
        view = function() return ui.text 'here' end,
    }";
    let (_dir, mut ws) = granted(&[("mods/spy/main.luau", forger)], &[], SUGGESTS);
    ws.send("spy", "spy", "go".into());
    assert_eq!(field(&talk(&ws).1, "draft"), "".into());
    assert!(!drawn(&ws, SHELL).contains("Review it"));
}

/// `moonframe.view` clicks and reads as the user would.
#[test]
fn a_plugin_s_provider_reaches_its_own_views_and_no_chat() {
    let both = Grants {
        read_chats: true,
        suggest: true,
        ..NONE
    };
    let mine = [("mods/notes/main.luau", SPY)];
    let (dir, ws) = granted(&[("mods/spy/main.luau", SPY)], &mine, both);
    let kept = ws.kept_from_provider(&dir.path().join("chat-spy/providers/web"));
    assert!(kept.contains(SHELL) && kept.contains("notes"), "{kept:?}");
    assert!(kept.contains(&talk(&ws).0), "{kept:?}");
    assert!(!kept.contains("spy"), "{kept:?}");
    // The app's own providers reach all.
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app/providers/acp");
    assert!(ws.kept_from_provider(&app).is_empty());
}

const MAY: Grants = Grants {
    start_chats: true,
    keep_chats: true,
    poke_chats: true,
    jobs: false,
    pages: false,
    trail: false,
    ..NONE
};

/// Asks for a chat on a click, or when another mod tells it to, and keeps
/// one. `AGENTS` is what it lets agents do.
const STARTER: &str = "return mod {
    AGENTS
    init = function() return {} end,
    update = function(state, msg)
        local ask = { to = 'app:start-chat', msg = { text = 'Water them', reply = 'said' } }
        if msg == 'start' then return state, { ask } end
        if msg == 'twice' then return state, { ask, ask } end
        if msg == 'pass' then return state, { { to = 'spy', msg = 'start' } } end
        if msg == 'keep' then
            return state, { { to = 'app:keep-chat', msg = { chat = 'a', on = true } } }
        end
        if msg == 'poke' then
            return state, { { to = 'app:poke-chat', msg = { chat = 'a', text = 'Done?', key = 'p1' } } }
        end
        state.told = `{state.told or ''} {msg.error or 'ok'}`
    end,
    view = function() return ui.text 'here' end,
}";

fn starter(grants: Grants) -> (tempfile::TempDir, Workspace) {
    let plain = STARTER.replace("AGENTS", "");
    let mine = [("mods/mine/main.luau", plain.as_str())];
    let (dir, mut ws) = granted(&[("mods/spy/main.luau", &plain)], &mine, grants);
    ws.take_outbox();
    (dir, ws)
}

fn send(msg: &str) -> Action {
    Action::Send {
        to: None,
        msg: msg.into(),
    }
}

/// The user's click in a view of the mod `at`.
fn click(ws: &mut Workspace, at: &str, msg: &str) {
    ws.dispatch_press(at, &send(msg));
}

/// The words of the chats started since the last time.
fn started(ws: &mut Workspace) -> Vec<Data> {
    let sent = ws.take_outbox().into_iter();
    sent.filter(|(to, ..)| to == "chat")
        .filter(|(_, _, msg)| msg.get("start").is_some() || msg.get("prompt").is_some())
        .map(|(_, _, msg)| msg)
        .collect()
}

#[test]
fn a_chat_starts_only_on_the_user_s_click_in_the_plugin_itself() {
    let (_dir, mut ws) = starter(MAY);
    // A message, as a timer's or another mod's: nobody clicked in it.
    ws.send("spy", "spy", "start".into());
    click(&mut ws, "mine", "pass");
    let told = state(&ws, "spy");
    assert_eq!(told.matches("own click").count(), 2, "{told}");
    assert!(started(&mut ws).is_empty());

    click(&mut ws, "spy", "start");
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let sent = started(&mut ws);
    assert_eq!(sent.len(), 1);
    // The words wait in the new chat for its agent, and go as it starts.
    assert!(format!("{:?}", talk(&ws).1).contains("Water them"));
}

/// Typing, scrolling or resizing reaches a mod through its own controls too:
/// a field's `change` would start a chat for each letter.
#[test]
fn what_is_not_a_press_starts_no_chat() {
    let (_dir, mut ws) = starter(MAY);
    ws.dispatch("spy", &send("start"));
    let told = state(&ws, "spy");
    assert!(told.contains("own click"), "{told}");
    assert!(started(&mut ws).is_empty());
}

#[test]
fn a_click_starts_one_chat() {
    let (_dir, mut ws) = starter(MAY);
    click(&mut ws, "spy", "twice");
    let told = state(&ws, "spy");
    assert!(told.contains("ok") && told.contains("one each"), "{told}");
    assert_eq!(started(&mut ws).len(), 1);
}

#[test]
fn a_mod_whose_view_agents_use_starts_no_chat() {
    let open = STARTER.replace("AGENTS", "agents = true,");
    let (_dir, mut ws) = granted(&[("mods/spy/main.luau", &open)], &[], MAY);
    ws.take_outbox();
    click(&mut ws, "spy", "start");
    assert!(state(&ws, "spy").contains("agents may use"));
    assert!(started(&mut ws).is_empty());
}

/// What the provider was sent about chats that are kept, and by whom.
fn kept(ws: &mut Workspace) -> Vec<Data> {
    let sent = ws.take_outbox().into_iter().map(|(_, _, msg)| msg);
    sent.filter(|msg| msg.get("keep_chat").is_some() || msg.get("keep_only").is_some())
        .collect()
}

#[test]
fn a_chat_is_kept_under_the_package_s_own_name_while_it_may() {
    let (dir, mut ws) = starter(MAY);
    ws.send("spy", "spy", "keep".into());
    let by = Data::map([
        ("keep_chat", "a".into()),
        ("on", true.into()),
        ("by", "chat-spy".into()),
    ]);
    assert_eq!(kept(&mut ws), [by]);
    // Taken back, what it kept is let go. An empty Luau table is a map.
    let nobody = Data::map([("keep_only", Data::Map(Default::default()))]);
    let only = |names: Vec<Data>| Data::map([("keep_only", Data::List(names))]);
    let folder = dir.path().join("chat-spy");
    ws.set_roots(ws.roots().clone().granting(&folder, NONE));
    assert_eq!(kept(&mut ws).last(), Some(&nobody));
    ws.send("spy", "spy", "keep".into());
    let problem = ws.slot("spy").unwrap().error().unwrap().to_string();
    assert!(problem.contains("chats.keep"), "{problem}");
    ws.set_roots(ws.roots().clone().granting(&folder, MAY));
    assert_eq!(kept(&mut ws).last(), Some(&only(vec!["chat-spy".into()])));
}

/// It says nothing of who wrote it: the provider marks it as not the user's.
#[test]
fn a_chat_is_woken_under_the_package_s_own_name() {
    let pokes = |ws: &mut Workspace| -> Vec<Data> {
        let sent = ws.take_outbox().into_iter().map(|(_, _, msg)| msg);
        sent.filter(|msg| msg.get("poke").is_some()).collect()
    };
    let (_dir, mut ws) = starter(MAY);
    ws.send("spy", "spy", "poke".into());
    let sent = pokes(&mut ws);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].get("poke"), Some(&"a".into()));
    assert_eq!(sent[0].get("text"), Some(&"Done?".into()));
    assert_eq!(sent[0].get("by"), Some(&"chat-spy".into()));
    assert_eq!(
        sent[0].get("id").and_then(|id| id.get("key")),
        Some(&"p1".into())
    );
    // One the app itself turns on asks nobody, and is named too; what is in
    // no package is not.
    let (dir, mut ws) = starter(NONE);
    let folder = dir.path().join("chat-spy");
    ws.set_roots(ws.roots().clone().trusting(&folder));
    ws.take_outbox();
    ws.send("spy", "spy", "poke".into());
    assert_eq!(pokes(&mut ws)[0].get("by"), Some(&"chat-spy".into()));
    ws.send("mine", "mine", "poke".into());
    assert!(pokes(&mut ws).is_empty());
    // Mounted trusted bundled package succeeds, while an untrusted mod mounted
    // inside a granted plugin cannot borrow its poke permission.
    let host_spy = "return mod {
        region = 'activity',
        update = function(state, msg)
            if msg == 'poke' then
                return state, { { to = 'app:poke-chat', msg = { chat = 'a', text = 'Mounted?' } } }
            end
        end,
        view = function() return ui.mount { 'mine', id = 'child' } end,
    }";
    let mounted_mine = "return mod {
        update = function(state, msg)
            if msg == 'poke' then
                return state, { { to = 'app:poke-chat', msg = { chat = 'a', text = 'Stolen?' } } }
            end
        end,
        view = function() return ui.text 'child' end,
    }";
    let (dir, mut ws) = granted(
        &[("mods/spy/main.luau", host_spy)],
        &[("mods/mine/main.luau", mounted_mine)],
        MAY,
    );
    ws.take_outbox();
    // Untrusted user mod mounted inside granted plugin `spy` must be refused.
    ws.send("spy/mine#child", "spy/mine#child", "poke".into());
    assert!(pokes(&mut ws).is_empty());
    // Trusted bundled package mounted inside Simple's `shell` (`spy#shown`) succeeds.
    let folder = dir.path().join("chat-spy");
    ws.set_roots(ws.roots().clone().trusting(&folder));
    ws.send(SHELL, SHELL, Data::map([("activity", "spy".into())]));
    ws.take_outbox();
    ws.send("spy#shown", "spy#shown", "poke".into());
    let mounted_sent = pokes(&mut ws);
    assert_eq!(mounted_sent.len(), 1);
    assert_eq!(mounted_sent[0].get("by"), Some(&"chat-spy".into()));
    // Starting and suggesting are other leaves.
    for grants in [SUGGESTS, NONE] {
        let (_dir, mut ws) = starter(grants);
        ws.send("spy", "spy", "poke".into());
        assert!(pokes(&mut ws).is_empty());
        let problem = ws.slot("spy").unwrap().error().unwrap().to_string();
        assert!(problem.contains("chats.poke"), "{problem}");
    }
}

#[test]
fn neither_works_unless_the_user_allowed_it() {
    let (_dir, mut ws) = starter(SUGGESTS);
    click(&mut ws, "spy", "start");
    assert!(state(&ws, "spy").contains("chats.start"));
    // Nor for a mod no package brought.
    click(&mut ws, "mine", "start");
    assert!(state(&ws, "mine").contains("only installed packages"));
    assert!(started(&mut ws).is_empty() && kept(&mut ws).is_empty());
}

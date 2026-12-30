//! `past-offer` and `past-chats`: the chats of other apps in Simple.
use super::*;

const OFFER: &str = "shell/past-offer#offer";
const PAST: &str = "shell/past-chats#past";

fn open(dir: &Path) -> Workspace {
    write(
        dir,
        "main.luau",
        r#"
local past_chats = use "past-chats"
local past_offer = use "past-offer"
return mod {
    init = function() return { heard = {} } end,
    update = function(state, msg)
        table.insert(state.heard, msg)
        return state
    end,
    view = function(_, app)
        local apps = app.past and app.past.apps
        return ui.column {
            past_offer { id = "offer", apps = apps },
            past_chats { id = "past", apps = apps or {}, installed = { "claude" } },
        }
    end,
}
"#,
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let layers = [
        root.join("app"),
        root.join("examples/projects"),
        root.join("examples/plugins/past-chats"),
        root.join("apps/simple"),
        dir.to_owned(),
    ];
    let mut ws = Workspace::open(crate::Roots::new(layers), false);
    let asked = asked(&mut ws);
    assert_eq!(asked.len(), 1, "only the offer asks before the user does");
    assert_eq!(asked[0].0, OFFER);
    assert_eq!(asked[0].1, Data::map([("look", true.into())]));
    let app = |id: &str, name: &str| Data::map([("id", id.into()), ("name", name.into())]);
    let apps = vec![app("claude", "Claude Code"), app("pi", "Pi")];
    ws.set_host("past", Data::map([("apps", Data::List(apps))]));
    ws
}

/// What went to the provider, and from where.
fn asked(ws: &mut Workspace) -> Vec<(String, Data)> {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.take_outbox()
        .into_iter()
        .filter(|(to, ..)| to == "past")
        .map(|(_, from, msg)| (from, msg))
        .collect()
}

/// The one question `msg` makes the list ask.
fn question(ws: &mut Workspace, msg: Data) -> Data {
    ws.send("shell", PAST, msg);
    let mut asked = asked(ws);
    assert_eq!(asked.len(), 1);
    let (from, question) = asked.remove(0);
    assert_eq!(from, PAST);
    assert_eq!(question.get("list"), Some(&true.into()));
    question
}

fn answer(ws: &mut Workspace, to: &Data, titles: &[(&str, &str)], older: bool) {
    let rows = titles.iter().map(|(app, title)| {
        Data::map([
            ("app", (*app).into()),
            ("name", (*app).into()),
            ("session", (*title).into()),
            ("cwd", "/notes".into()),
            ("project", "notes".into()),
            ("title", (*title).into()),
            ("age", "2 h".into()),
        ])
    });
    let answer = Data::map([
        ("reply", to.get("id").unwrap().clone()),
        ("action", "list".into()),
        ("ok", true.into()),
        ("rows", Data::List(rows.collect())),
        ("more", false.into()),
        ("older", older.into()),
    ]);
    ws.send("provider:past", PAST, answer);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn shown(ws: &Workspace) -> String {
    format!("{:?}", ws.slot(PAST).unwrap().view().unwrap())
}

#[test]
fn nothing_is_asked_for_until_the_user_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = open(dir.path());
    assert!(shown(&ws).contains("Show My Chats"));
    let offer = ws.slot(OFFER).unwrap().view().unwrap();
    assert!(format!("{offer:?}").contains("from Claude Code or Pi"));
    // Typing or paging can't ask before that either.
    ws.send("shell", PAST, "more".into());
    ws.send("shell", PAST, Data::map([("select", "pi".into())]));
    assert!(asked(&mut ws).is_empty());

    let first = question(&mut ws, "allow".into());
    assert_eq!(first.get("app"), None);
    assert_eq!(first.get("search"), None);
    answer(
        &mut ws,
        &first,
        &[("claude", "Japan"), ("pi", "Talk")],
        false,
    );
    let view = shown(&ws);
    assert!(view.contains("Japan") && view.contains("Talk"));
    assert!(view.contains("pi is not installed"));
    assert!(!view.contains("claude is not installed"));
}

#[test]
fn the_list_narrows_and_an_old_answer_is_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = open(dir.path());
    let all = question(&mut ws, "allow".into());
    let pi = question(&mut ws, Data::map([("select", "pi".into())]));
    assert_eq!(pi.get("app"), Some(&"pi".into()));
    answer(&mut ws, &pi, &[("pi", "Talk")], false);
    answer(&mut ws, &all, &[("claude", "Japan")], false);
    assert!(shown(&ws).contains("Talk") && !shown(&ws).contains("Japan"));

    let typed = |text: &str| Data::map([("msg", "query".into()), ("value", text.into())]);
    let search = question(&mut ws, typed("  tax "));
    assert_eq!(search.get("search"), Some(&"tax".into()));
    assert_eq!(search.get("depth"), Some(&Data::Integer(1)));
    // One that stopped early says so, and goes further back.
    answer(&mut ws, &search, &[], true);
    assert!(shown(&ws).contains("Search Older"));
    let older = question(&mut ws, "older".into());
    assert_eq!(older.get("depth"), Some(&Data::Integer(2)));
    answer(&mut ws, &older, &[("pi", "Tax return")], false);
    assert!(shown(&ws).contains("Tax return") && !shown(&ws).contains("Search Older"));
}

#[test]
fn what_the_user_picks_goes_to_the_shell() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = open(dir.path());
    let row = Data::map([("app", "claude".into()), ("session", "s-1".into())]);
    question(&mut ws, "allow".into());
    ws.send("shell", PAST, Data::map([("open", row.clone())]));
    for click in ["past", "past-dismissed"] {
        ws.send(OFFER, OFFER, click.into());
    }
    assert!(asked(&mut ws).is_empty());
    let state = ws.slot("shell").unwrap().state().unwrap().unwrap();
    let Some(Data::List(heard)) = state.get("heard") else {
        panic!("{state:?}");
    };
    let picked = Data::map([("carry_on", row)]);
    assert_eq!(heard, &[picked, "past".into(), "past-dismissed".into()]);
}

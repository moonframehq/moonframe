//! The gallery and prompt builder both search this data, including in a
//! sealed app where the example profiles themselves are absent.

use {
    super::*,
    mlua::{Function, Lua, Table},
    std::collections::BTreeSet,
};

const SOURCE: &str = include_str!("../../../../app/components/app-recipes.luau");

/// Run the data component without any shell, UI, providers or other components.
fn catalogue() -> Lua {
    let lua = Lua::new();
    let build = lua
        .load(format!(
            "local function component(c) return c.build end\n{SOURCE}"
        ))
        .eval::<Function>()
        .unwrap();
    lua.globals().set("recipes", build).unwrap();
    lua
}

#[test]
fn the_shared_component_is_usable_from_a_window() {
    let dir = app(&[(
        "ideas",
        r#"local recipes = use "app-recipes"
return mod {
    view = function()
        local found = recipes { query = "split terminals", limit = 1 }
        return ui.panel { ui.text { found[1].id } }
    end,
}"#,
    )]);
    write(dir.path(), "components/app-recipes.luau", SOURCE);
    let mut ws = Workspace::open(dir.path(), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert_eq!(panel_text(&ws, "ideas"), "terminals");
    assert!(ws.take_outbox().is_empty());
}

#[test]
fn all_apps_are_searchable_and_their_suggested_components_exist() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let lua = catalogue();
    let all = lua
        .load("return recipes { query = '' }")
        .eval::<Vec<Table>>()
        .unwrap();
    let mut layers = vec![root.join("app"), root.join("apps/simple")];
    layers.extend(simple_manifest::packages(&root, None).unwrap());
    let mut sources = BTreeSet::new();
    let mut ids = BTreeSet::new();
    for recipe in all {
        let id = recipe.get::<String>("id").unwrap();
        assert!(!id.is_empty() && ids.insert(id.clone()), "{id}");
        for key in ["title", "prompt", "description"] {
            assert!(
                !recipe.get::<String>(key).unwrap().trim().is_empty(),
                "{id} {key}"
            );
        }
        let components = recipe.get::<Vec<String>>("components").unwrap();
        assert!(!components.is_empty(), "{id}");
        for component in components {
            assert!(
                layers.iter().any(|layer| {
                    layer
                        .join("components")
                        .join(format!("{component}.luau"))
                        .is_file()
                }),
                "{id} suggests missing component {component}",
            );
        }
        for source in recipe.get::<Vec<String>>("sources").unwrap() {
            assert!(root.join(&source).is_dir(), "missing source {source}");
            let name = source.rsplit('/').next().unwrap();
            assert_eq!(first(&lua, name), id, "{name}");
            assert!(sources.insert(source.clone()), "duplicate source {source}");
        }
    }
    assert!(sources.contains("app"));
    for parent in ["apps", "examples"] {
        for entry in fs::read_dir(root.join(parent)).unwrap() {
            let path = entry.unwrap().path();
            // Simple's player is the shell of the apps it exports, no app to recommend.
            if !path.is_dir() || path.ends_with("simple-player") {
                continue;
            }
            let manifest = path.join("moonframe.toml");
            let profile = manifest.exists()
                && fs::read_to_string(manifest)
                    .unwrap()
                    .lines()
                    .any(|line| line.trim() == "[app]");
            if parent == "apps" || profile || path.join("main.luau").is_file() {
                let relative = path
                    .strip_prefix(&root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                assert!(sources.contains(&relative), "missing recipe for {relative}");
            }
        }
    }
}

fn first(lua: &Lua, query: &str) -> String {
    lua.load("local rows = recipes { query = ..., limit = 1 }; return rows[1] and rows[1].id or ''")
        .call(query)
        .unwrap()
}

#[test]
fn choosing_a_gallery_prompt_retrieves_its_own_layout() {
    catalogue().load(r#"
        local wrong = {}
        for _, item in recipes { query = "" } do
            for _, query in { item.id, item.title, item.prompt } do
                local row = recipes { query = query, limit = 1 }[1]
                if not row or row.id ~= item.id then
                    table.insert(wrong, `{query} matched {row and row.id or "nothing"}, expected {item.id}`)
                end
            end
        end
        assert(#wrong == 0, table.concat(wrong, "\n"))
    "#).exec().unwrap();
}

#[test]
fn aliases_and_descriptions_rank_the_specific_layout_first() {
    let lua = catalogue();
    for (query, id) in [
        ("Inkwell", "audience"),
        ("Tandem", "helpdesk"),
        ("Tally", "sales"),
        ("Sorrel", "research"),
        ("Moonframe Demos", "gallery"),
        ("Moonframe Studio", "dashboard"),
        ("Moonca", "launcher"),
        (
            "Search installed applications with a keyboard shortcut",
            "launcher",
        ),
        ("Make an Alfred-style calculator and launcher", "launcher"),
        ("Show my download queue and seeding ratios", "torrents"),
        ("Manage my qBittorrent server", "torrents"),
        ("Browse my Downloads folder", "files"),
        ("Choose a receiver for a file shelf", "shelf"),
        ("Make a desktop with tiling windows", "desktop"),
        ("Organize my saved windows", "desktop"),
        ("Review my layout with Live Explorer", "inspector"),
        ("Inspect a row and edit spacing", "inspector"),
        ("Arrange album artwork with press notes", "artwork"),
        ("View a remote desktop", "machines"),
        ("kanb", "tasks"),
        ("A Linear-style backlog with milestones", "tasks"),
        ("  a CRM for tracking deals by STAGE! ", "sales"),
        ("an editable table like Airtable", "records"),
        (
            "a Slack clone with channels and a thread panel",
            "team-chat",
        ),
        ("private messages like Signal", "messages"),
        ("Browse my old emails in msgvault", "archive"),
        ("Finder with a preview", "files"),
        ("draw a flow chart with sticky notes", "diagram"),
        ("an Obsidian-like second brain", "knowledge"),
        ("look up pull requests awaiting my review", "reviews"),
        ("show the history of a git branch", "git"),
        ("a terminal per tab like Moonmux", "terminals"),
        ("give me a video player", "movies"),
        ("trim clips on a timeline", "video"),
        ("a local music player with a queue", "music"),
        ("Build a JMAP mailbox with unread threads", "mail"),
        ("A journal with wiki links and saved searches", "knowledge"),
        ("a walking tour of my saved places", "maps"),
        ("an IRC team chat with reactions", "team-chat"),
        ("a direct messaging app with contacts", "messages"),
        ("a multitrack timeline and media bin", "video"),
        ("a film collection with episode subtitles", "movies"),
        ("record audio from my microphone", "audio"),
        ("show the frame rate and a vectorscope", "scanner"),
        ("Show me where my disk space went", "storage"),
        ("watch my VM while it runs", "machines"),
        ("tomorrow’s rain forecast", "weather"),
        ("Can I have something like T3_Overview?", "transcripts"),
    ] {
        assert_eq!(first(&lua, query), id, "{query}");
    }
}

#[test]
fn no_match_and_limits_are_distinct_from_browsing_everything() {
    catalogue()
        .load(
            r#"
        local all = recipes { query = "" }
        local blank = recipes { query = "  \t " }
        assert(#blank == #all and #all > 0)
        for i, row in all do assert(blank[i].id == row.id) end
        for _, query in {
            "What is the capital of France?", "write a simple haiku", "week week week",
            "build a new app", "track the phases of the moon", "chairmail", "[.*]?",
        } do
            assert(#recipes { query = query } == 0, query)
        end
        for _, query in { "", "Kanban board with git commits and split terminals" } do
            local matches = recipes { query = query }
            local limited = recipes { query = query, limit = 2 }
            assert(#matches > #limited and #limited == 2)
            for i, row in limited do assert(row.id == matches[i].id) end
            assert(#recipes { query = query, limit = 0 } == 0)
            assert(#recipes { query = query, limit = -1 } == 0)
            table.clear(matches)
            assert(#recipes { query = query } > 0)
        end
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
#[ignore = "manual timing of the search used while typing in the gallery"]
fn recipe_search_cost() {
    let lua = catalogue();
    let run = lua
        .load(
            r#"
        return function(query)
            for _ = 1, 1000 do recipes { query = query, limit = 2 } end
        end
    "#,
        )
        .eval::<Function>()
        .unwrap();
    for query in [
        "",
        "kanb",
        "task board",
        "an agent workspace with terminals, git and a file tree",
    ] {
        let start = std::time::Instant::now();
        run.call::<()>(query).unwrap();
        eprintln!("{query:?} per search {:?}", start.elapsed() / 1000);
    }
}

#[test]
fn every_recipe_has_a_dedicated_interface_preview() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let preview =
        fs::read_to_string(root.join("apps/simple/components/recipe-preview.luau")).unwrap();
    let lua = catalogue();
    let all = lua
        .load("return recipes { query = '' }")
        .eval::<Vec<Table>>()
        .unwrap();
    for recipe in all {
        let id = recipe.get::<String>("id").unwrap();
        let plain = format!("\t{id} = {{");
        let bracketed = format!("\t[\"{id}\"] = {{");
        assert!(
            preview.contains(&plain) || preview.contains(&bracketed),
            "missing preview in recipe-preview.luau for recipe {id}"
        );
    }
}

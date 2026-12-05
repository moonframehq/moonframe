use super::*;

fn browser(keys: &str) -> Result<crate::Browser, String> {
    let source = format!(
        r#"return mod {{ view = function()
          return ui.browser {{ id = "reader", url = "https://news.example/", {keys} }} end }}"#
    );
    match view_of(&source)? {
        Node::Browser(browser) => Ok(browser),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_browser_reads_what_it_blocks_and_hides() {
    let read = browser(
        r##"block = { "DoubleClick.net", "ads.acme.example", "doubleclick.net" },
          hide = { ["*"] = { ".ad-slot" }, ["news.example"] = { "#cookie-dock", ".appeal" } }"##,
    )
    .unwrap();
    let block = read.block.as_deref().unwrap();
    // Lowercase, each once, in the order given.
    assert_eq!(block.hosts, ["doubleclick.net", "ads.acme.example"]);
    assert_eq!(block.hide, [
        (None, vec![".ad-slot".to_owned()]),
        (Some("news.example".to_owned()), vec![
            "#cookie-dock".to_owned(),
            ".appeal".to_owned()
        ]),
    ]);
    assert!(read.blocking);
    assert!(
        !browser(r#"block = { "ads.example" }, blocking = false"#)
            .unwrap()
            .blocking
    );
    // None at all: nothing to block.
    assert_eq!(browser("").unwrap().block, None);
    assert_eq!(browser("block = {}, hide = {}").unwrap().block, None);
}

#[test]
fn long_lists_and_strings_are_refused_before_they_are_copied() {
    // One long string, many times: refused by count or length, not copied.
    let many = |what: &str, count: usize| {
        format!(
            "(function() local t = {{}} for i = 1, {count} do t[i] = {what} end return t end)()"
        )
    };
    for (keys, said) in [
        (
            format!("block = {}", many(r#""ads.example""#, 20_001)),
            "more than 20000 hosts",
        ),
        (
            format!("block = {}", many(r#"string.rep("a", 16000)"#, 3)),
            "longer than 253 bytes",
        ),
        (
            format!(r#"hide = {{ ["*"] = {} }}"#, many(r#"".ad""#, 5_001)),
            "more than 5000 selectors",
        ),
        (
            format!(
                r#"hide = {{ ["*"] = {} }}"#,
                many(r#"string.rep("a", 16000)"#, 3)
            ),
            "at most 1024 bytes",
        ),
    ] {
        let error = browser(&keys).unwrap_err();
        assert!(error.contains(said), "{said}: {error}");
    }
}

#[test]
fn hosts_and_selectors_are_checked() {
    for (keys, said) in [
        (r#"block = { "https://ads.example" }"#, "not a host name"),
        (r#"block = { "ads..example" }"#, "not a host name"),
        (r#"block = { {} }"#, ""),
        (r#"block = "ads.example""#, ""),
        (
            r#"hide = { ["*"] = { "a { color: red }" } }"#,
            "without braces",
        ),
        (r#"hide = { ["*"] = { "" } }"#, "a CSS selector"),
        (
            r#"hide = { ["http://x"] = { ".ad" } }"#,
            "a site is a host name",
        ),
        (r#"hide = { ".ad" }"#, "hide maps a site"),
        (r#"blocking = "yes""#, ""),
    ] {
        let error = browser(keys).unwrap_err();
        assert!(error.contains(said), "{keys}: {error}");
    }
    // A folder app blocks nothing. Its folder is absolute on any platform:
    // Windows wants a drive.
    let folder = if cfg!(windows) {
        "C:/tmp/acme"
    } else {
        "/tmp/acme"
    };
    let source = format!(
        r#"return mod {{ view = function()
      return ui.browser {{ id = "app", folder = "{folder}", block = {{ "ads.example" }} }} end }}"#
    );
    assert!(
        view_of(&source)
            .unwrap_err()
            .contains("for web pages, not a folder app")
    );
}

#[test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn a_view_with_long_lists_draws_again_quickly() {
    // A mod builds its lists once, as it loads, and draws them each time.
    let shell = |keys: &str| {
        format!(
            r#"local HOSTS = {{}}
            for n = 1, 5000 do HOSTS[n] = "t" .. n .. ".ads.example" end
            local SLOTS = {{}}
            for n = 1, 500 do SLOTS[n] = ".slot-" .. n end
            return mod {{
              init = function() return {{ n = 0 }} end,
              update = function(state, msg) state.n += 1 end,
              view = function(state)
                return ui.column {{ ui.text {{ tostring(state.n) }},
                  ui.browser {{ id = "reader", url = "https://news.example/", {keys} }} }}
              end,
            }}"#
        )
    };
    let time = |keys: &str| {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "main.luau", &shell(keys));
        let mut workspace = Workspace::open(dir.path(), false);
        assert!(
            workspace.problems().is_empty(),
            "{:?}",
            workspace.problems()
        );
        let started = std::time::Instant::now();
        for _ in 0..50 {
            workspace.send("test", SHELL, Data::from("tick"));
        }
        started.elapsed() / 50
    };
    let without = time("");
    let with = time(r#"block = HOSTS, hide = { ["*"] = SLOTS }"#);
    println!(
        "an update and view: {without:?} without lists, {with:?} with 5,000 hosts and 500 selectors"
    );
}

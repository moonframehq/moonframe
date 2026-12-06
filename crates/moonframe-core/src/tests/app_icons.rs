//! Icons a host app ships beside Moonframe's: named `app-…`, checked only
//! for their shape, and looked up in the host's assets.
use {super::*, crate::IconName};

#[test]
fn an_app_icon_is_named_with_its_prefix() {
    let icon = IconName::new("app-sessions").unwrap();
    assert_eq!(icon.name(), "app-sessions");
    // With the folders' generation, so an edited one draws anew.
    assert!(icon.path().starts_with("icons/app-sessions.svg?"));
    // Not Moonframe's: no bundled name, so a backend without the host's
    // assets draws the placeholder rather than another icon.
    assert_eq!(icon.bundled(), None);
    // The placeholder is one Moonframe bundles.
    assert!(
        IconName::new(crate::MISSING_APP_ICON)
            .unwrap()
            .bundled()
            .is_some()
    );
    assert_eq!(
        IconName::new("app-pull-request-2").unwrap().name(),
        "app-pull-request-2"
    );
    assert_eq!(IconName::new("plus").unwrap().bundled(), Some("plus"));
}

#[test]
fn an_app_icon_takes_lowercase_words_joined_by_hyphens() {
    for name in [
        "app-",
        "app--sessions",
        "app-sessions-",
        "app-Sessions",
        "app-ses sions",
        "app-sessions.svg",
        "app-../secret",
        "app-é",
    ] {
        assert!(IconName::new(name).is_none(), "{name} was taken");
    }
    let long = format!("app-{}", "a".repeat(65));
    assert!(IconName::new(&long).is_none());
    assert!(IconName::new(&format!("app-{}", "a".repeat(64))).is_some());
}

#[test]
fn a_view_draws_an_app_icon_and_refuses_a_malformed_one() {
    let source = r#"return mod { view = function()
        return ui.row { ui.icon "app-sessions", ui.button { icon = "app-pulse", msg = "go" } }
    end }"#;
    let Node::Stack(row) = view_of(source).unwrap() else {
        panic!("expected a row");
    };
    let (Node::Icon(icon), Node::Button(button)) = (&row.children[0], &row.children[1]) else {
        panic!("unexpected children {:?}", row.children);
    };
    assert_eq!(icon.name.name(), "app-sessions");
    assert_eq!(button.icon.as_ref().map(IconName::name), Some("app-pulse"));
    let source = r#"return mod { view = function()
        return ui.row { ui.icon "app-Sessions" }
    end }"#;
    let dir = app(&[("bad", source)]);
    let workspace = Workspace::open(dir.path(), false);
    let error = broken(&workspace, "bad");
    assert!(error.contains("no icon named `app-Sessions`"), "{error}");
}

#[test]
fn the_apps_folders_ship_their_own_app_icons_a_higher_layer_over_a_lower() {
    let app = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    write(app.path(), "icons/app-share.svg", "<svg>app</svg>");
    write(app.path(), "icons/app-globe-up.svg", "<svg>app</svg>");
    // Not an app icon's name: left alone.
    write(app.path(), "icons/globe.svg", "<svg/>");
    write(user.path(), "icons/app-share.svg", "<svg>user</svg>");
    let roots = crate::Roots::new([app.path().to_owned(), user.path().to_owned()]);
    let files = crate::app_icon_files(&roots);
    let names: Vec<&str> = files.keys().map(String::as_str).collect();
    assert_eq!(names, ["app-globe-up", "app-share"]);
    assert!(files["app-share"].starts_with(user.path()));
}

#[test]
fn a_check_notes_the_app_icons_views_draw_and_nothing_else_does() {
    let source = r#"return mod { view = function()
        return ui.row { ui.icon "app-share", ui.icon "globe", ui.button { icon = "app-pulse", msg = "go" } }
    end }"#;
    // Not noting: nothing is kept.
    view_of(source).unwrap();
    assert!(crate::noted_app_icons().is_empty());
    crate::note_app_icons();
    view_of(source).unwrap();
    let noted: Vec<String> = crate::noted_app_icons().into_iter().collect();
    assert_eq!(noted, ["app-pulse", "app-share"]);
    // Taking them stops the noting.
    view_of(source).unwrap();
    assert!(crate::noted_app_icons().is_empty());
}

#[test]
fn a_single_mod_packages_icons_are_the_apps_too() {
    let app = tempfile::tempdir().unwrap();
    let package = tempfile::tempdir().unwrap();
    write(
        package.path(),
        "main.luau",
        "return mod { view = function() return ui.text 'x' end }",
    );
    write(package.path(), "icons/app-packaged.svg", "<svg/>");
    let roots = crate::Roots::new([app.path().to_owned()]).over(package.path().to_owned());
    assert!(crate::app_icon_files(&roots).contains_key("app-packaged"));
}

#[test]
fn an_oversized_icon_is_not_taken_and_says_why() {
    let app = tempfile::tempdir().unwrap();
    write(app.path(), "icons/app-small.svg", "<svg/>");
    let big = "x".repeat(usize::try_from(crate::MAX_APP_ICON_BYTES).unwrap() + 1);
    write(app.path(), "icons/app-huge.svg", &big);
    let read = crate::read_app_icons(&crate::Roots::new([app.path().to_owned()]));
    assert_eq!(
        read["app-small"].as_deref().ok(),
        Some(b"<svg/>".as_slice())
    );
    let problem = read["app-huge"].as_ref().unwrap_err();
    assert!(problem.contains("larger than 256 KiB"), "{problem}");
}

#[test]
fn a_change_to_the_folders_icons_gives_their_paths_a_new_generation() {
    let icon = IconName::new("app-generation").unwrap();
    let before = icon.path();
    crate::app_icons_changed();
    assert_ne!(icon.path(), before);
    // Moonframe's own stay as they were.
    let bundled = IconName::new("plus").unwrap();
    assert_eq!(bundled.path(), "icons/plus.svg");
}

#[test]
fn an_icon_is_shapes_alone_never_a_picture_or_an_address() {
    let app = tempfile::tempdir().unwrap();
    write(
        app.path(),
        "icons/app-shapes.svg",
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" stroke="currentColor"><path d="M2 2h20"/></svg>"#,
    );
    write(
        app.path(),
        "icons/app-picture.svg",
        r#"<svg><image href="huge.png" width="30000" height="30000"/></svg>"#,
    );
    write(
        app.path(),
        "icons/app-inline.svg",
        r#"<svg><use href="data:image/png;base64,AAAA"/></svg>"#,
    );
    write(app.path(), "icons/app-text.svg", "not an icon");
    let read = crate::read_app_icons(&crate::Roots::new([app.path().to_owned()]));
    assert!(read["app-shapes"].is_ok());
    let problem = |name: &str| read[name].as_ref().unwrap_err().clone();
    assert!(
        problem("app-picture").contains("<image"),
        "{}",
        problem("app-picture")
    );
    assert!(
        problem("app-inline").contains("data:"),
        "{}",
        problem("app-inline")
    );
    assert!(
        problem("app-text").contains("no SVG"),
        "{}",
        problem("app-text")
    );
}

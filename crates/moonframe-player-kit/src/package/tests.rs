use {super::*, crate::Identity, serde_json::json};

/// `Contents/Resources` of an app, in a folder of its own.
struct App(tempfile::TempDir);

const ID: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";

impl App {
    fn new() -> Self {
        let app = Self(tempfile::tempdir().unwrap());
        let identity: Identity = ID.parse().unwrap();
        for path in REQUIRED {
            app.write(path, "x");
        }
        app.write(
            MANIFEST,
            &format!(
                "[app]\nname = \"player-{ID}\"\ntitle = \"Sales\"\nversion = \"1.2.0\"\nicon = \
                 \"icon.png\"\nsingle_instance = true\n"
            ),
        );
        let info = Info {
            format: FORMAT,
            identity,
            title: "Sales".to_owned(),
            version: "1.2.0".to_owned(),
            build: 7,
            player: "1.11.0".to_owned(),
        };
        app.write(INFO, &serde_json::to_string(&info).unwrap());
        app.write(
            WINDOW_MAIN,
            "return mod { view = function() return ui.row {} end }",
        );
        app.write(
            PLIST,
            &format!(
                "<?xml version=\"1.0\"?><!DOCTYPE plist PUBLIC \"a\" \"b\"><plist><dict>\
                 <key>CFBundleIdentifier</key><string>{}</string>\
                 <key>CFBundleName</key>\n<string>Sales</string>\
                 <key>CFBundleShortVersionString</key><string>1.2.0</string>\
                 <key>CFBundleVersion</key><string>7</string></dict></plist>",
                identity.bundle_id()
            ),
        );
        app
    }

    fn resources(&self) -> PathBuf {
        self.0.path().join("Contents/Resources")
    }

    fn write(&self, path: &str, text: &str) {
        let path = match path.strip_prefix("../") {
            Some(beside) => self.0.path().join("Contents").join(beside),
            None => self.resources().join(path),
        };
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn edit(&self, path: &str, from: &str, to: &str) {
        let text = fs::read_to_string(self.resources().join(path)).unwrap();
        assert!(text.contains(from));
        self.write(path, &text.replace(from, to));
    }

    fn refusal(&self) -> ContentError {
        validate(&self.resources()).unwrap_err()
    }
}

#[test]
fn a_whole_app_opens_with_or_without_first_values() {
    let app = App::new();
    let package = validate(&app.resources()).unwrap();
    assert_eq!(package.info.build, 7);
    assert!(package.seed.is_none());
    app.write(SEED, "{\"#shown\":{\"n\":1}}");
    app.write("content/window/components/row.luau", "");
    let package = validate(&app.resources()).unwrap();
    assert_eq!(package.seed.unwrap().parts().len(), 1);
    assert!(package.window.join("main.luau").is_file());
}

#[test]
fn nothing_may_be_missing() {
    for path in REQUIRED {
        let app = App::new();
        fs::remove_file(app.resources().join(path)).unwrap();
        assert!(
            matches!(app.refusal(), ContentError::Missing(at) if at == *path),
            "{path}"
        );
    }
}

#[test]
fn nothing_may_be_added() {
    for path in [
        FORBIDDEN_STATE,
        "content/window/state.json",
        "content/window/photo.png",
        "content/window/provider/provider.toml",
        "app/mods/x/main.luau",
        "app/providers/git/provider.toml",
        "bundle/app/providers/git/provider.toml",
        "bundle/packages/x/main.luau",
        "app/components/deep/x.luau",
        "notes.txt",
    ] {
        let app = App::new();
        app.write(path, "{}");
        assert!(
            matches!(app.refusal(), ContentError::Unexpected(at) if at == path),
            "{path}"
        );
    }
}

#[test]
fn a_program_is_refused_by_what_it_is() {
    let app = App::new();
    app.write("app/components/x.luau", "#!/bin/sh\n");
    assert!(matches!(app.refusal(), ContentError::Program(_)));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        app.write("app/components/x.luau", "return 1");
        let path = app.resources().join("app/components/x.luau");
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(app.refusal(), ContentError::Program(_)));
    }
}

#[cfg(unix)]
#[test]
fn a_link_is_refused_where_a_file_belongs() {
    for path in ["content/window/style.luau", "content/window/components"] {
        let app = App::new();
        std::os::unix::fs::symlink("/", app.resources().join(path)).unwrap();
        assert!(
            matches!(app.refusal(), ContentError::Link(at) if at == path),
            "{path}"
        );
    }
}

#[test]
fn a_later_format_says_so_whatever_else_it_holds() {
    let app = App::new();
    app.write(INFO, "{\"format\":2,\"new\":true}");
    assert!(matches!(app.refusal(), ContentError::Format(2)));
    app.write(INFO, "{\"format\":1,\"new\":true}");
    assert!(matches!(app.refusal(), ContentError::Damaged { .. }));
}

#[test]
fn every_file_names_the_same_app() {
    for (path, from, to) in [
        (MANIFEST, "0f8fad5b", "1f8fad5b"),
        (MANIFEST, "Sales", "Costs"),
        (MANIFEST, "1.2.0", "1.3.0"),
        (INFO, "\"build\":7", "\"build\":8"),
        (INFO, "0f8fad5b", "1f8fad5b"),
        (PLIST, "dev.moonframe.app", "dev.moonframe"),
        (PLIST, "<string>1.2.0", "<string>1.2.1"),
        (PLIST, "<string>Sales", "<string>Costs"),
    ] {
        let app = App::new();
        app.edit(path, from, to);
        assert!(
            matches!(app.refusal(), ContentError::Disagrees { .. }),
            "{path} {to}"
        );
    }
}

#[test]
fn a_profile_may_ask_for_nothing_more() {
    for more in [
        "updates = \"a/b\"\n",
        "plugins = [\"./x\"]\n",
        "[bundle]\ncomponents = []\n",
    ] {
        let app = App::new();
        app.edit(
            MANIFEST,
            "single_instance = true\n",
            &format!("single_instance = true\n{more}"),
        );
        assert!(
            matches!(app.refusal(), ContentError::Damaged { .. }),
            "{more}"
        );
    }
}

#[test]
fn first_values_and_the_layout_are_checked_too() {
    let app = App::new();
    let board = json!({ "#shown/diagram-board#plan": { "board": "b1" } });
    app.write(SEED, &board.to_string());
    assert!(matches!(
        app.refusal(),
        ContentError::Seed(SeedError::LinkedBoard(_))
    ));
    fs::remove_file(app.resources().join(SEED)).unwrap();
    app.write(
        WINDOW_MAIN,
        "return mod {\ntab = { props = { window = false } }, view = 1 }",
    );
    let refused = app.refusal();
    assert_eq!(refused.location(), Some("content/window/main.luau:2"));
    assert!(refused.fix().is_some());
}

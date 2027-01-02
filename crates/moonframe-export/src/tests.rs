//! On a small kit whose player is a script, which says what each test needs.

use {
    super::*,
    crate::stage::assemble,
    moonframe_player_kit::{Identity, Seed},
    std::{
        collections::BTreeMap,
        fs,
        path::{Path, PathBuf},
    },
    tempfile::TempDir,
};

// keep-sorted start
#[cfg(target_os = "macos")]
mod mac;
mod publishing;
mod scanning;
mod staging;
// keep-sorted end

const ICON: &[u8] = include_bytes!("../../../assets/icon.png");
const MAIN: &str = "return mod { view = function() return ui.row {} end }";

/// A kit, a window and a place to work, in a folder of their own.
struct Desk(TempDir);

impl Desk {
    fn new() -> Self {
        Self::with_player("#!/bin/sh\nexit 1\n")
    }

    fn with_player(player: &str) -> Self {
        let desk = Self(tempfile::tempdir().unwrap());
        for (path, text) in [
            ("moonframe-player", player),
            ("LICENSE", "MIT"),
            ("app/style.luau", "return style {}"),
            ("app/components/records.luau", "return component {}"),
            (
                "bundle/app/components/board.luau",
                "local r = use 'records'",
            ),
            ("bundle/app/main.luau", "return mod {}"),
            ("bundle/app/style.luau", "return style {}"),
            ("bundle/app/moonframe.toml", "[app]\nname = \"kit\"\n"),
        ] {
            desk.write(&format!("kit/{path}"), text);
        }
        desk.seal();
        desk.write("window/main.luau", MAIN);
        desk
    }

    fn path(&self, path: &str) -> PathBuf {
        self.0.path().join(path)
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.path(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Lists the kit's files as they are now.
    fn seal(&self) {
        let _ = fs::remove_file(self.path("kit/kit.json"));
        let mut files = BTreeMap::new();
        let mut folders = vec![String::new()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(self.path("kit").join(&folder)).unwrap() {
                let entry = entry.unwrap();
                let name = format!("{folder}{}", entry.file_name().to_str().unwrap());
                if entry.path().is_dir() {
                    folders.push(format!("{name}/"));
                } else {
                    files.insert(name, digest(&entry.path()).unwrap().unwrap());
                }
            }
        }
        let listing = serde_json::json!({
            "player": "1.11.0", "format": 1, "architectures": ["arm64"],
            "components": ["board", "records"], "files": files,
        });
        self.write("kit/kit.json", &listing.to_string());
    }

    fn kit(&self) -> Kit {
        Kit::open(&self.path("kit"), &Cancel::default()).unwrap()
    }

    fn refused(&self) -> bool {
        let opened = Kit::open(&self.path("kit"), &Cancel::default());
        matches!(opened, Err(Error::Kit(_)))
    }

    fn work(&self) -> PathBuf {
        self.path("work")
    }

    /// What is left of the work done here.
    fn left(&self) -> usize {
        fs::read_dir(self.work()).map_or(0, Iterator::count)
    }
}

fn request(window: &Path) -> Request<'_> {
    Request {
        identity: "0f8fad5b-d9cb-469f-a165-70867728950e".parse().unwrap(),
        title: "Sales",
        version: "1.2.0",
        build: 7,
        icon_png: ICON,
        window,
        values: Values::BuiltIn,
    }
}

fn saved(text: &str) -> Values {
    Values::Saved(Seed::parse(text.as_bytes()).unwrap())
}

#[test]
fn a_kit_is_exactly_what_was_built() {
    let desk = Desk::new();
    let kit = desk.kit();
    assert_eq!(kit.player(), "1.11.0");
    assert!(kit.components().contains("board"));

    desk.write("kit/app/components/records.luau", "return 2");
    assert!(desk.refused(), "a changed file");
    // It was whole as it was opened, and is not as it is copied.
    let window = desk.path("window");
    let staged = assemble(&kit, &request(&window), &desk.work(), &Cancel::default());
    assert!(matches!(staged, Err(Error::Kit(_))));
    assert_eq!(desk.left(), 0);

    desk.seal();
    assert!(!desk.refused());
    desk.write("kit/app/components/extra.luau", "");
    assert!(desk.refused(), "an extra file");
    desk.seal();
    fs::remove_file(desk.path("kit/LICENSE")).unwrap();
    assert!(desk.refused(), "a missing file");
    desk.seal();
    let listing = fs::read_to_string(desk.path("kit/kit.json")).unwrap();
    desk.write(
        "kit/kit.json",
        &listing.replace("\"format\":1", "\"format\":2"),
    );
    assert!(desk.refused(), "another format");
}

#[test]
fn a_digest_reads_back_as_it_was_written() {
    let desk = Desk::new();
    let found = digest(&desk.path("window/main.luau")).unwrap().unwrap();
    assert_eq!(found.to_string().parse::<Digest>().unwrap(), found);
    let json = serde_json::to_string(&found).unwrap();
    assert_eq!(serde_json::from_str::<Digest>(&json).unwrap(), found);
    for odd in ["", "ab", &"A".repeat(64), &"é".repeat(32)] {
        assert!(odd.parse::<Digest>().is_err(), "{odd}");
    }
}

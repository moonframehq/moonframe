//! The example that maps Simple itself (`apps/simple/examples/stack`) says
//! what is true of the code: its files are there, what it quotes is in them,
//! and a crate it says another needs is one of its dependencies.

use super::*;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn window() -> String {
    fs::read_to_string(root().join("apps/simple/examples/stack/window/main.luau")).unwrap()
}

/// What stands between `open` and `close` in `text`.
fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let from = text.find(open)? + open.len();
    let end = text[from..].find(close)? + from;
    Some(&text[from..end])
}

#[test]
fn its_files_are_there_and_say_what_it_quotes() {
    let window = window();
    let mut quoted = 0;
    // Each part's text up to the path of the next.
    for part in window.split("path = \"").skip(1) {
        let path = part.split('"').next().unwrap();
        let file = fs::read_to_string(root().join(path))
            .unwrap_or_else(|error| panic!("the map names {path}: {error}"));
        let Some(rest) = part[path.len()..].strip_prefix("\", code = ") else {
            continue;
        };
        let code = between(rest, "[=[\n", "]=]").filter(|_| rest.starts_with("[=["));
        let code = code.or_else(|| between(rest, "[[\n", "]]")).unwrap();
        assert!(
            file.replace("\r\n", "\n")
                .contains(&code.replace("\r\n", "\n")),
            "{path} no longer says this, so quote it anew in the example:\n{code}"
        );
        quoted += 1;
    }
    assert!(quoted > 0);
}

#[test]
fn a_crate_needs_those_it_says() {
    let window = window();
    let packages = between(&window, "packages = {", "legend").unwrap();
    let mut links = 0;
    for link in packages.split("from = \"").skip(1) {
        let from = link.split('"').next().unwrap();
        let to = between(link, "to = \"", "\"").unwrap();
        let manifest = root().join("crates").join(from).join("Cargo.toml");
        let manifest = fs::read_to_string(manifest).unwrap();
        let needs = manifest.lines().any(|line| {
            line.strip_prefix(to)
                .is_some_and(|rest| rest.starts_with([' ', '.']))
        });
        assert!(needs, "{from} does not need {to}");
        links += 1;
    }
    assert!(links > 0);
}

#[test]
fn its_lines_join_parts_there_are() {
    let window = window();
    for end in ["from = \"", "to = \""] {
        for link in window.split(end).skip(1) {
            let id = link.split('"').next().unwrap();
            assert!(window.contains(&format!("\t[\"{id}\"] = {{")), "{id}");
        }
    }
}

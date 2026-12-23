//! Automated keymap clash, OS-reserved guard, drift, and hardcoded-shortcut
//! literal linter tests.

use {
    moonmail_core::keymap,
    std::{
        collections::BTreeSet,
        fs,
        path::{Path, PathBuf},
    },
};

fn app_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("app")
}

fn collect_luau_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_luau_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("luau") {
            out.push(path);
        }
    }
}

#[test]
fn keymap_has_zero_conflicts_and_passes_os_guards_on_every_platform() {
    let violations = keymap::validate_all_platforms();
    assert!(
        violations.is_empty(),
        "Keymap clash or OS-guard violations detected:\n{}",
        violations
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn luau_keymap_table_matches_rust_single_source_of_truth() {
    let path = app_dir().join("components/keymap.luau");
    // Git may check the file out with Windows line endings.
    let source = fs::read_to_string(&path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    let begin = "-- BEGIN GENERATED KEYMAP (moonmail-core/src/keymap.rs)\n";
    let end = "-- END GENERATED KEYMAP\n";
    let start_idx = source.find(begin);
    let end_idx = source.find(end);
    assert!(
        start_idx.is_some() && end_idx.is_some(),
        "components/keymap.luau is missing generated markers"
    );
    if let (Some(start), Some(finish)) = (start_idx, end_idx) {
        let actual = &source[start..finish + end.len()];
        let expected = keymap::render_luau_table();
        assert_eq!(
            actual, expected,
            "components/keymap.luau drifted from moonmail-core/src/keymap.rs"
        );
    }
}

#[test]
fn no_hardcoded_shortcut_literals_or_glyphs_outside_keymap() {
    let root = app_dir();
    let keymap_file = root.join("components/keymap.luau");
    let mut files = Vec::new();
    collect_luau_files(&root, &mut files);
    files.sort();
    assert!(!files.is_empty(), "expected Luau files under app/");

    let forbidden_glyphs = ['⌘', '⇧', '⌥', '⌃'];
    let mut violations = Vec::new();

    for file in files {
        if file == keymap_file {
            continue;
        }
        let rel = file.strip_prefix(&root).unwrap_or(&file).display();
        let Ok(content) = fs::read_to_string(&file) else {
            violations.push(format!("{rel}: could not read file"));
            continue;
        };
        for (idx, line) in content.lines().enumerate() {
            let line_no = idx + 1;
            let code = strip_luau_line_comment(line);
            if code.contains("shortcut = \"") || code.contains("shortcut=\"") {
                violations.push(format!(
                    "{rel}:{line_no}: hardcoded `shortcut = \"...\"` literal outside keymap"
                ));
            }
            for prefix in ["\"secondary-", "\"cmd-", "\"ctrl-", "\"alt-"] {
                if code.contains(prefix) {
                    violations.push(format!(
                        "{rel}:{line_no}: hardcoded chord literal `{prefix}...` outside keymap"
                    ));
                }
            }
            for glyph in forbidden_glyphs {
                if code.contains(glyph) {
                    violations.push(format!(
                        "{rel}:{line_no}: hardcoded shortcut glyph `{glyph}` outside keymap"
                    ));
                }
            }
        }
    }

    assert!(
        violations.is_empty(),
        "Found hardcoded shortcuts outside components/keymap.luau:\n{}",
        violations.join("\n")
    );
}

#[test]
fn all_luau_keymap_action_ids_exist_in_rust_table() {
    let root = app_dir();
    let keymap_file = root.join("components/keymap.luau");
    let mut files = Vec::new();
    collect_luau_files(&root, &mut files);
    files.sort();

    let known: BTreeSet<&str> = keymap::actions().iter().map(|a| a.id).collect();
    let mut referenced = BTreeSet::new();
    let mut unknown = Vec::new();

    for file in files {
        if file == keymap_file {
            continue;
        }
        let rel = file.strip_prefix(&root).unwrap_or(&file).display();
        let Ok(content) = fs::read_to_string(&file) else {
            continue;
        };
        for (idx, line) in content.lines().enumerate() {
            let code = strip_luau_line_comment(line);
            for id in extract_keymap_ids(code) {
                if !known.contains(id.as_str()) {
                    unknown.push(format!("{rel}:{}: unknown keymap action `{id}`", idx + 1));
                } else {
                    referenced.insert(id);
                }
            }
        }
    }

    assert!(
        unknown.is_empty(),
        "Found unknown keymap action IDs in Luau:\n{}",
        unknown.join("\n")
    );
    // Verify every single declared keymap action is actually wired in Luau.
    let unwired: Vec<&str> = keymap::ACTIONS
        .iter()
        .map(|entry| entry.id)
        .filter(|id| !referenced.contains(*id))
        .collect();
    assert!(
        unwired.is_empty(),
        "Keymap actions declared in Rust but never wired in Luau: {unwired:?}"
    );
}

/// Strip `-- ...` comments while ignoring `--` inside quoted strings.
fn strip_luau_line_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut in_quote = false;
    let mut escaped = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if in_quote {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_quote = false;
            }
        } else if b == b'"' {
            in_quote = true;
        } else if b == b'-' && i + 1 < bytes.len() && bytes[i + 1] == b'-' {
            return &line[..i];
        }
        i += 1;
    }
    line
}

/// Extract quoted action IDs passed to `key("...")`, `keymap { key = "..." }`,
/// `keymap { hint = "..." }`, `keymap { tip = ..., action = "..." }`, or `tip(..., "...")`.
fn extract_keymap_ids(code: &str) -> Vec<String> {
    let mut out = Vec::new();
    for needle in ["key(\"", "key = \"", "hint = \"", "action = \"", "hint(\""] {
        let mut rest = code;
        while let Some(pos) = rest.find(needle) {
            let after = &rest[pos + needle.len()..];
            if let Some(end) = after.find('"') {
                let candidate = &after[..end];
                // Only treat `<area>.<name>` identifiers as keymap action IDs
                // (provider messages use bare snake_case action names without `.`).
                if candidate.contains('.') && !candidate.contains(' ') {
                    out.push(candidate.to_owned());
                }
                rest = &after[end + 1..];
            } else {
                break;
            }
        }
    }
    out
}

//! What a window's source asks for that an app of its own does not have, found
//! without running it. The player holds the window to the same rules: this
//! says it early, and where.

use {
    crate::Kit,
    moonframe_player_kit::{
        layout_problems,
        luau::{Token, tokens},
    },
    serde::Serialize,
    std::{
        collections::BTreeMap,
        fs::{self, File},
        io::{self, Read as _},
        path::Path,
    },
};

/// One thing to change before the window can be exported.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Problem {
    /// In the window's folder: `components/chart.luau`.
    pub file: String,
    pub line: Option<usize>,
    pub message: String,
    pub fix: String,
}

/// The files of a window that an app holds, by their paths in its folder.
pub(crate) type Files = BTreeMap<String, String>;

const MAIN: &str = "main.luau";
const STYLE: &str = "style.luau";
const MAX_FILE: u64 = 1 << 20;
const MAX_FILES: usize = 256;

/// What `ui` has that needs files, the network, another program or another
/// mod (`moonframe-core`'s `node/read/confined.rs`, and maps, whose tiles are
/// fetched).
const REFUSED: &[&str] = &[
    // keep-sorted start
    "agent_map",
    "browser",
    "diagram",
    "document",
    "html",
    "image",
    "luau",
    "machine",
    "map",
    "mount",
    "region",
    "terminal",
    "tracks",
    "video",
    "view",
    "web_view",
    // keep-sorted end
];
/// The keys of `app` such a window reads (`moonframe-core`'s `received.rs`).
const SHARED: &[&str] = &["appearance", "dark", "window"];
/// The functions of a mod or a component that are given `app`.
const GIVEN: &[&str] = &["build", "init", "leave", "update", "view"];

/// All that keeps the window in `window` from being exported; empty when
/// nothing found here does.
pub fn scan(window: &Path, kit: &Kit) -> Vec<Problem> {
    match read(window) {
        Ok(files) => scan_files(&files, kit),
        Err(problem) => vec![problem],
    }
}

/// The window's source, and nothing else that is in its folder.
pub(crate) fn read(window: &Path) -> Result<Files, Problem> {
    let problem = |file: &str, message: String, fix: &str| Problem {
        file: file.to_owned(),
        line: None,
        message,
        fix: fix.to_owned(),
    };
    if window.join("provider").exists() {
        return Err(problem(
            "provider",
            "the window has a provider, and an app runs none".to_owned(),
            "remove it, and keep the data in the window\u{2019}s own state",
        ));
    }
    let mut names = vec![MAIN.to_owned(), STYLE.to_owned()];
    match fs::read_dir(window.join("components")) {
        Ok(entries) => {
            let found = entries.filter_map(|entry| entry.ok()?.file_name().into_string().ok());
            let luau = found.filter(|name| name.ends_with(".luau") && !name.starts_with('.'));
            names.extend(luau.map(|name| format!("components/{name}")));
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => {},
        Err(error) => {
            return Err(problem(
                "components",
                error.to_string(),
                "save the window again",
            ));
        },
    }
    if names.len() > MAX_FILES {
        return Err(problem(
            "components",
            format!("the window has more than {MAX_FILES} files"),
            "join some components",
        ));
    }
    let mut files = Files::new();
    for name in names {
        let path = window.join(&name);
        let about = match path.symlink_metadata() {
            Ok(about) => about,
            Err(error) if name == STYLE && error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(problem(&name, error.to_string(), "save the window again"));
            },
        };
        if !about.is_file() {
            let message = "it is a link or a folder, which an app cannot hold".to_owned();
            return Err(problem(&name, message, "put the file itself there"));
        }
        let mut text = String::new();
        File::open(&path)
            .and_then(|file| file.take(MAX_FILE + 1).read_to_string(&mut text))
            .map_err(|error| problem(&name, error.to_string(), "save the window again"))?;
        if text.len() as u64 > MAX_FILE {
            let message = "it is larger than 1 MB".to_owned();
            return Err(problem(&name, message, "split it, or keep less data in it"));
        }
        files.insert(name, text);
    }
    Ok(files)
}

pub(crate) fn scan_files(files: &Files, kit: &Kit) -> Vec<Problem> {
    let mut scan = Scan {
        files,
        kit,
        seen: BTreeMap::new(),
        problems: Vec::new(),
    };
    if let Some(main) = files.get(MAIN) {
        for finding in layout_problems(main) {
            scan.add(MAIN, finding.line, finding.message, finding.fix);
        }
    }
    // Every component: the app holds those nothing uses too.
    for (file, source) in files {
        match file
            .strip_prefix("components/")
            .and_then(|name| name.strip_suffix(".luau"))
        {
            Some(name) => scan.component(name),
            None => scan.source(file, source, true),
        }
    }
    let mut problems = scan.problems;
    problems.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
    problems.dedup();
    problems
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Seen {
    /// Being read: to meet it again is a cycle.
    Open,
    Done,
}

struct Scan<'a> {
    files: &'a Files,
    kit: &'a Kit,
    seen: BTreeMap<String, Seen>,
    problems: Vec<Problem>,
}

impl Scan<'_> {
    fn add(&mut self, file: &str, line: usize, message: String, fix: impl Into<String>) {
        self.problems.push(Problem {
            file: file.to_owned(),
            line: Some(line),
            message,
            fix: fix.into(),
        });
    }

    /// Reads the component `name` once, from where the window gets it: its own
    /// before the app's.
    fn component(&mut self, name: &str) {
        if self.seen.contains_key(name) {
            return;
        }
        let file = format!("components/{name}.luau");
        let own = self.files.get(&file);
        let Some(source) = own.cloned().or_else(|| self.kit.component(name)) else {
            return;
        };
        self.seen.insert(name.to_owned(), Seen::Open);
        self.source(&file, &source, own.is_some());
        self.seen.insert(name.to_owned(), Seen::Done);
    }

    /// `own` is the window's; the app's components were approved as the kit
    /// was built, and are only followed to the window's they may reach.
    fn source(&mut self, file: &str, source: &str, own: bool) {
        let all = match tokens(source) {
            Ok(all) => all,
            // The layout already says so.
            Err(_) if file == MAIN => return,
            Err(error) => return self.add(file, error.0, error.to_string(), "close it"),
        };
        for at in 0..all.len() {
            let name = all[at].name();
            let member = at > 0 && (all[at - 1].is(".") || all[at - 1].is(":"));
            if name == Some("use") && !member {
                self.import(file, &all, at, own);
            }
            if !own {
                continue;
            }
            match name {
                Some("ui") if !member => self.element(file, &all, at),
                Some("app") if !member => self.data(file, &all, at),
                _ => self.address(file, &all[at]),
            }
        }
    }

    fn import(&mut self, file: &str, all: &[Token], at: usize, own: bool) {
        let token = |at: usize| all.get(at);
        let is = |at: usize, symbol: &str| token(at).is_some_and(|token| token.is(symbol));
        // `{ use = name }` is a field, and no import.
        if at > 0 && ["{", ",", ";"].iter().any(|one| all[at - 1].is(one)) && is(at + 1, "=") {
            return;
        }
        let line = all[at].line;
        let literal = match token(at + 1) {
            Some(next) if next.is("(") && is(at + 3, ")") => token(at + 2),
            next => next,
        };
        let Some(name) = literal.and_then(Token::text) else {
            if own {
                let message = "a component is chosen by code, so it cannot be packed".to_owned();
                self.add(file, line, message, "name it in place: `use \"records\"`");
            }
            return;
        };
        let here = self.files.contains_key(&format!("components/{name}.luau"));
        if !here && !self.kit.components().contains(name) {
            if own {
                self.add(
                    file,
                    line,
                    format!("there is no component `{name}` for exported apps"),
                    "use another, or add one of that name to the window\u{2019}s own components",
                );
            }
            return;
        }
        // Only through one of the window's own can there be a cycle: what the
        // kit's use among themselves was tried as it was built.
        if self.seen.get(name) == Some(&Seen::Open) {
            let message =
                format!("the component `{name}` uses itself, directly or through another");
            let fix = "move what both need to a component of its own";
            if own {
                self.add(file, line, message, fix);
            } else if here {
                // The user has no file of the kit's to look in, only this one.
                self.add(&format!("components/{name}.luau"), 1, message, fix);
            }
            return;
        }
        self.component(name);
    }

    fn element(&mut self, file: &str, all: &[Token], at: usize) {
        let name = match &all[at + 1..] {
            [dot, name, ..] if dot.is(".") => name.name(),
            [open, name, ..] if open.is("[") => name.text(),
            _ => None,
        };
        let Some(name) = name.filter(|name| REFUSED.contains(name)) else {
            return;
        };
        let message = format!("`ui.{name}` does not work in an exported app");
        let fix = "draw it with rows, text, lists and charts, which work without a connection";
        self.add(file, all[at].line, message, fix);
    }

    /// `app.chat` in a function that is given `app`.
    fn data(&mut self, file: &str, all: &[Token], at: usize) {
        let key = match &all[at + 1..] {
            [dot, key, ..] if dot.is(".") => key.name(),
            [open, key, ..] if open.is("[") => key.text(),
            _ => None,
        };
        let Some(key) = key.filter(|key| !SHARED.contains(key)) else {
            return;
        };
        if !given(&all[..at]) {
            return;
        }
        self.add(
            file,
            all[at].line,
            format!("`app.{key}` comes from Simple, and is empty in an exported app"),
            "keep that data in the window\u{2019}s own state",
        );
    }

    /// A message to a provider or to the app.
    fn address(&mut self, file: &str, token: &Token) {
        let Some(text) = token.text() else {
            return;
        };
        let to = ["provider:", "provider/", "app:"]
            .iter()
            .find_map(|prefix| text.strip_prefix(prefix));
        let plain = |to: &str| {
            !to.is_empty()
                && to.bytes().all(|byte| {
                    byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"-_".contains(&byte)
                })
        };
        if to.is_some_and(plain) {
            self.add(
                file,
                token.line,
                format!("`{text}` is not there to answer in an exported app"),
                "remove the request, and let the window do it itself",
            );
        }
    }
}

/// Whether the `app` read after `before` is the one the host gives: the last
/// to name it is a function of the mod's that gets it, never as its first
/// argument. Another variable of that name is the window's own.
fn given(before: &[Token]) -> bool {
    for (at, token) in before.iter().enumerate().rev() {
        if token.name() != Some("app") || at == 0 {
            continue;
        }
        let list = before[..at]
            .iter()
            .rposition(|token| token.is("(") || token.is(")") || token.is("{") || token.is("="));
        let named = before[at - 1].name();
        if matches!(named, Some("local" | "for")) {
            return false;
        }
        let Some(open) = list.filter(|open| before[*open].is("(")) else {
            // `for _, app in apps`.
            let words = &before[at.saturating_sub(3)..at];
            if words.iter().any(|token| token.name() == Some("for")) {
                return false;
            }
            continue;
        };
        let head = &before[..open];
        // Its type arguments and name aside, a list of arguments follows
        // `function`.
        let starts = head
            .iter()
            .rposition(|token| token.name() == Some("function"));
        let Some(starts) = starts.filter(|starts| head.len() - starts <= 4) else {
            continue;
        };
        let first = at == open + 1;
        let field = match &head[..starts] {
            [.., name, equals] if equals.is("=") => name.name(),
            _ => None,
        };
        return !first && field.is_some_and(|field| GIVEN.contains(&field));
    }
    false
}

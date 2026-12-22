//! One reviewed Files edit, observed through two native test runtimes.
//! The same mounted instance is resized between observations. Never replace
//! the live workspace with a preview or a saved pre-edit workspace.

use {
    super::{ExplorerHost, FILE, FILES, GRANTS, ORIGINAL, apply_mode, copy, feed},
    moonframe_core::{Appearance, Data, SHELL, SemanticAction, Workspace},
    moonframe_providers::window_agent::{
        proposal::threshold::ThresholdMode,
        review::{ReviewController, ThresholdReviewAdapter},
    },
    serde_json::json,
    std::{fs, path::Path, thread},
    tempfile::TempDir,
};

const NARROW: i64 = 239;
const WIDE: i64 = 320;
const FILTER: &str = r#"placeholder = "Filter visible files""#;
const LOCAL_FILTER: &str = r#"placeholder = ui.t("filter-files")"#;
const BEFORE: &str = "local SIZE_MIN_WIDTH = 240";
const AFTER: &str = "local SIZE_MIN_WIDTH = 232";

const SHELL_SOURCE: &str = r#"return mod {
    init = function(previous)
        return previous or 239
    end,
    update = function(_, width)
        return width
    end,
    view = function(width)
        return ui.row {
            grow = true, gap = "none",
            ui.column {
                class = "pane", width = width, shrink = false,
                ui.mount {
                    "explorer", id = "files",
                    props = { framed = true, id = "files", paneWidth = width },
                },
            },
            ui.column {
                class = "companion", width = 320, shrink = false,
                ui.text { ui.t("files-heading") },
            },
        }
    end,
}"#;

#[derive(Clone, Copy, Debug)]
pub struct Case {
    pub dark: bool,
    pub locale: &'static str,
}

impl Case {
    pub fn appearance(self) -> Appearance {
        if self.dark {
            Appearance::Dark
        } else {
            Appearance::Light
        }
    }

    fn filter(self) -> &'static str {
        match self.locale {
            "en-US" => "Filter visible files",
            "fr" => "Filtrer les fichiers",
            _ => unreachable!(),
        }
    }

    fn heading(self) -> &'static str {
        match self.locale {
            "en-US" => "Project files",
            "fr" => "Fichiers du projet",
            _ => unreachable!(),
        }
    }

    pub fn initialize(self, ws: &mut Workspace) {
        ws.set_languages(&[self.locale]);
        feed(ws);
        assert_eq!(ws.locale(), self.locale);
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    }
}

/// Separate libtest cases keep one failed session from hiding other themes.
macro_rules! cases {
    ($run:ident) => {
        #[test]
        fn light_english() {
            $run(parity::Case {
                dark: false,
                locale: "en-US",
            });
        }

        #[test]
        fn dark_english() {
            $run(parity::Case {
                dark: true,
                locale: "en-US",
            });
        }

        #[test]
        fn light_french() {
            $run(parity::Case {
                dark: false,
                locale: "fr",
            });
        }

        #[test]
        fn dark_french() {
            $run(parity::Case {
                dark: true,
                locale: "fr",
            });
        }
    };
}

pub(crate) use cases;

fn source() -> String {
    assert_eq!(ORIGINAL.matches(FILTER).count(), 1);
    assert_eq!(ORIGINAL.matches(BEFORE).count(), 1);
    ORIGINAL.replacen(FILTER, LOCAL_FILTER, 1)
}

pub fn project() -> TempDir {
    let stage = super::project();
    let root = stage.path();
    fs::write(root.join(FILE), source()).unwrap();
    fs::write(root.join("main.luau"), SHELL_SOURCE).unwrap();
    for (locale, messages) in [
        (
            "en-US",
            "filter-files = Filter visible files\nfiles-heading = Project files\n",
        ),
        (
            "fr",
            "filter-files = Filtrer les fichiers\nfiles-heading = Fichiers du projet\n",
        ),
    ] {
        let dir = root.join("locales").join(locale);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("main.ftl"), messages).unwrap();
    }
    stage
}

#[derive(Clone, Copy)]
pub enum Key {
    Down,
    Enter,
    Up,
}

/// All fields are read from the host after settling. The checked Luau tree
/// supplies none of these values.
pub struct Draw {
    pub width: f32,
    pub dark: bool,
    pub labels: Vec<String>,
    pub focus_label: String,
    pub row_label: String,
}

pub trait Probe: ExplorerHost {
    const HOST: &'static str;

    fn press(&mut self, key: Key);
    fn observe(&mut self, selected: &str) -> Draw;
}

struct Semantic {
    width: i64,
    minimum: i64,
    shown: bool,
    selected: String,
    filter: String,
    locale: String,
    open: Vec<String>,
}

fn semantic(ws: &Workspace, later: bool) -> Semantic {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let owner = FILES.owner;
    let state = ws.slot(owner).unwrap().state().unwrap().unwrap();
    let selected = state.get("selected").and_then(Data::as_str).unwrap();
    assert_eq!(
        selected,
        if later {
            "docs/notes.txt"
        } else {
            "main.rs"
        }
    );
    assert_eq!(
        state.get("selectedRoot").and_then(Data::as_str),
        Some("/sample")
    );
    assert!(state.get("cursor").is_none());
    let folders = state.get("open").unwrap();
    let mut open = Vec::new();
    for folder in ["docs", "tests"] {
        let expanded = folders.get(folder);
        if later {
            assert_eq!(expanded, Some(&Data::Bool(true)));
            open.push(folder.to_owned());
        } else {
            assert!(expanded.is_none());
        }
    }

    let tree = ws
        .view_tree(owner, &|id| id == owner, &|_, _| None)
        .unwrap();
    assert!(!tree.truncated);
    let mut fields = tree.nodes.iter().filter(|node| node.role == "textbox");
    let field = fields.next().expect("Explorer filter");
    assert!(!field.disabled && fields.next().is_none());
    let mut selected_rows = tree.nodes.iter().filter(|node| node.selected);
    let row = selected_rows.next().expect("selected semantic row");
    assert!(selected_rows.next().is_none());
    assert_eq!(row.name, selected);
    assert!(!row.disabled && row.local_message);
    let action = row.semantic.as_ref().unwrap();
    assert_eq!(action.action, "explorer.select");
    assert_eq!(action.id, format!("/sample/{selected}"));

    let target = SemanticAction {
        action: "explorer.select".into(),
        id: "/sample/main.rs".into(),
    };
    let report = ws.explain_row(owner, &target, false).unwrap();
    let layout = report.get("declared").unwrap().get("layout").unwrap();
    assert_eq!(
        layout.get("feature").and_then(Data::as_str),
        Some("file_size")
    );
    assert_eq!(layout.get("input").and_then(Data::as_str), Some("prop"));
    let width = layout.get("width").and_then(Data::as_i64).unwrap();
    let minimum = layout.get("minimum").and_then(Data::as_i64).unwrap();
    let shown = layout.get("shown").and_then(Data::as_bool).unwrap();
    assert_eq!(shown, width >= minimum);
    Semantic {
        width,
        minimum,
        shown,
        selected: selected.to_owned(),
        filter: field.name.clone(),
        locale: ws.locale(),
        open,
    }
}

fn observe<H: Probe>(host: &mut H, case: Case, stage: &str, width: i64, edited: bool, later: bool) {
    let semantics = host.read(|ws| semantic(ws, later));
    assert_eq!(semantics.locale, case.locale);
    assert_eq!(semantics.width, width);
    assert_eq!(
        semantics.minimum,
        if edited {
            232
        } else {
            240
        }
    );
    assert_eq!(semantics.filter, case.filter());
    let draw = host.observe(&semantics.selected);
    assert_eq!(draw.width, width as f32);
    assert_eq!(draw.dark, case.dark);
    assert_eq!(draw.focus_label, semantics.filter);
    assert_eq!(draw.row_label, semantics.selected);
    let present = |text: &str| {
        let count = draw.labels.iter().filter(|label| *label == text).count();
        assert!(count <= 1, "duplicate label {text}");
        count == 1
    };
    assert!(present(case.heading()));
    assert!(present("main.rs"));
    assert_eq!(present("notes.txt"), later);
    assert_eq!(present("case.rs"), later);
    let size = present("12 KB");
    assert_eq!(size, semantics.shown, "{stage} {case:?} {width}");
    // Emit only after independent host and core assertions have succeeded.
    eprintln!(
        "\nHOST_PARITY {}",
        json!({
            "host": H::HOST,
            "locale": semantics.locale,
            "dark": draw.dark,
            "width": semantics.width,
            "stage": stage,
            "minimum": semantics.minimum,
            "shown": semantics.shown,
            "drawn_size": size,
            "selection": semantics.selected,
            "open": semantics.open,
            "filter": semantics.filter,
            "focused_textbox": draw.focus_label,
            "accessible_button": draw.row_label,
        })
    );
}

fn checkpoint<H: Probe>(host: &mut H, case: Case, stage: &str, edited: bool, later: bool) {
    // Observe the first settled narrow result before sending any resize.
    observe(host, case, stage, NARROW, edited, later);
    host.mutate(|ws| ws.send(SHELL, SHELL, Data::Integer(WIDE)));
    observe(host, case, stage, WIDE, edited, later);
    host.mutate(|ws| ws.send(SHELL, SHELL, Data::Integer(NARROW)));
}

fn review<H: Probe>(
    host: &mut H,
    root: &Path,
    mode: ThresholdMode,
    undo: bool,
) -> Option<ThresholdMode> {
    let (mut controller, job) = host.read(|ws| {
        let revision = ws.component_revision(FILES.owner, FILES).unwrap();
        let adapter = ThresholdReviewAdapter::new(
            mode,
            FILES.owner,
            revision,
            (!undo).then(|| "size".to_owned()),
            GRANTS.to_vec(),
            copy(),
        )
        .unwrap()
        .with_width_samples("paneWidth", vec![NARROW as u32, WIDE as u32]);
        let mut controller = ReviewController::new(adapter);
        let job = controller.prepare(ws).unwrap();
        (controller, job)
    });
    let checked = thread::spawn(move || job.run()).join().unwrap().unwrap();
    let dialog = host.read(|ws| {
        let (summary, preview) = controller.finish(ws, checked).unwrap();
        assert_eq!(summary.undo, undo);
        assert_eq!(summary.feature, "file_size");
        assert_eq!(
            (summary.from, summary.to),
            if undo {
                (232, 240)
            } else {
                (240, 232)
            }
        );
        for width in [NARROW, WIDE] {
            let label = format!("{width} pt");
            let mut items = summary.items.iter().filter(|item| item.label == label);
            let item = items.next().expect("missing reviewed width");
            assert!(items.next().is_none());
            let visible = width == WIDE || !undo;
            assert_eq!(
                item.detail,
                if visible {
                    "Size visible"
                } else {
                    "Size hidden"
                }
            );
            assert!(
                preview
                    .comparisons
                    .iter()
                    .any(|sample| i64::from(sample.width) == width)
            );
        }
        summary.to_data()
    });
    // Each renderer drives the real isolated confirm.luau approval shell.
    assert!(H::decide(dialog, true));
    let path = root.join(FILE);
    let original = source();
    let changed = original.replacen(BEFORE, AFTER, 1);
    let current = fs::read_to_string(&path).unwrap();
    assert_eq!(
        &current,
        if undo {
            &changed
        } else {
            &original
        }
    );
    let approved = host.read(|ws| controller.approve(ws, &current).unwrap());
    // Existing host implementations install the source watcher, commit the
    // token, wait for a full reload and settle the same window.
    host.publish(root, approved);
    controller.written().unwrap();
    let inverse = host.read(|ws| controller.loaded(ws).unwrap());
    assert_eq!(inverse.is_some(), !undo);
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        if undo {
            original
        } else {
            changed
        }
    );
    inverse
}

pub fn run<H: Probe>(host: &mut H, root: &Path, case: Case) {
    use Key::{Down, Enter, Up};

    checkpoint(host, case, "before", false, false);
    let inverse = review(host, root, apply_mode(&source()), false).unwrap();
    checkpoint(host, case, "applied", true, false);
    // No click or explicit focus request after initial setup. Open docs,
    // open tests, move back to notes.txt and select it through the filter.
    for key in [Down, Enter, Down, Down, Enter, Up, Enter] {
        host.press(key);
    }
    checkpoint(host, case, "worked", true, true);
    assert!(review(host, root, inverse, true).is_none());
    checkpoint(host, case, "undone", false, true);

    // A focused-looking field alone cannot establish keyboard delivery.
    host.press(Down);
    host.read(|ws| {
        let state = ws.slot(FILES.owner).unwrap().state().unwrap().unwrap();
        assert_eq!(state.get("cursor").and_then(Data::as_i64), Some(1));
        assert_eq!(
            state.get("selected").and_then(Data::as_str),
            Some("docs/notes.txt")
        );
        for folder in ["docs", "tests"] {
            assert_eq!(
                state.get("open").unwrap().get(folder),
                Some(&Data::Bool(true))
            );
        }
    });
    eprintln!(
        "\nHOST_PARITY_DONE {}",
        json!({"host": H::HOST, "dark": case.dark, "locale": case.locale})
    );
}

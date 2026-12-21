//! Explorer threshold-edit harness running through the exact same generic
//! [ReviewController] and shared `confirm.luau` review dialog as Relay on
//! both GPUI and Rune.

#[path = "host_parity.rs"]
pub mod parity;

use {
    super::WAIT,
    moonframe_core::{CaptureGrant, Data, SemanticAction, Workspace},
    moonframe_providers::window_agent::{
        proposal::threshold::{ThresholdGrant, ThresholdMode},
        review::{
            ApprovedReview, ReviewController, ReviewCopy, ReviewError, ThresholdReviewAdapter,
        },
    },
    std::{fs, path::Path, thread},
    tempfile::TempDir,
};

pub const FILE: &str = "mods/explorer/main.luau";
const ORIGINAL: &str = include_str!("../../../../app/mods/explorer/main.luau");

pub const FILES: CaptureGrant<'static> = CaptureGrant {
    owner: "explorer#files",
    inputs: &["files"],
};

const GRANTS: &[CaptureGrant<'static>] = &[FILES, CaptureGrant {
    owner: "explorer",
    inputs: &["files"],
}];

pub fn project() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::create_dir_all(root.join("mods/explorer")).unwrap();
    fs::create_dir(root.join("components")).unwrap();
    fs::write(root.join(FILE), ORIGINAL).unwrap();
    fs::copy(
        repo.join("app/components/file-icon.luau"),
        root.join("components/file-icon.luau"),
    )
    .unwrap();
    fs::copy(repo.join("app/style.luau"), root.join("style.luau")).unwrap();
    fs::write(
        root.join("main.luau"),
        r#"return mod {
            view = function()
                return ui.row {
                    grow = true, gap = "none",
                    ui.column { width = 239, shrink = false,
                        ui.mount { "explorer", id = "files", props = { framed = true, id = "files", paneWidth = 239 } },
                    },
                    ui.column { width = 240, shrink = false, ui.mount "explorer" },
                }
            end,
        }"#,
    )
    .unwrap();
    dir
}

pub fn feed(ws: &mut Workspace) {
    ws.set_host(
        "files",
        Data::map([
            ("root", "Sample".into()),
            ("path", "/sample".into()),
            ("available", true.into()),
            (
                "dirs",
                Data::map([
                    (
                        "",
                        Data::List(vec![
                            Data::map([("name", "docs".into()), ("dir", true.into())]),
                            Data::map([("name", "tests".into()), ("dir", true.into())]),
                            Data::map([("name", "main.rs".into()), ("size", 12000_i64.into())]),
                        ]),
                    ),
                    (
                        "docs",
                        Data::List(vec![Data::map([
                            ("name", "notes.txt".into()),
                            ("size", 728_i64.into()),
                        ])]),
                    ),
                    (
                        "tests",
                        Data::List(vec![Data::map([
                            ("name", "case.rs".into()),
                            ("size", 2500_i64.into()),
                        ])]),
                    ),
                ]),
            ),
        ]),
    );
    ws.send(
        FILES.owner,
        FILES.owner,
        Data::map([("select", "main.rs".into()), ("root", "/sample".into())]),
    );
}

pub trait ExplorerHost {
    fn read<R>(&mut self, f: impl FnOnce(&Workspace) -> R) -> R;
    fn mutate(&mut self, f: impl FnOnce(&mut Workspace));
    fn publish(&mut self, root: &Path, approved: ApprovedReview);
    fn decide(review: Data, accept: bool) -> bool;
    fn detail_visible(&mut self, label: &str) -> bool;
}

fn copy() -> ReviewCopy {
    ReviewCopy::new(
        "file sizes",
        "Checked widths",
        "Size visible",
        "Size hidden",
    )
}

fn apply_mode(source: &str) -> ThresholdMode {
    let target = SemanticAction {
        action: "explorer.select".into(),
        id: "/sample/main.rs".into(),
    };
    ThresholdMode::Apply(
        ThresholdGrant::new(
            "explorer",
            source,
            target,
            "file_size",
            "SIZE_MIN_WIDTH",
            240,
            &[("size", 232, "Show file sizes from 232 points")],
        )
        .unwrap(),
    )
}

pub fn publish_approved(root: &Path, approved: ApprovedReview) {
    let receipt = approved
        .commit(root.canonicalize().unwrap(), || {})
        .unwrap();
    assert_eq!(receipt.recv_timeout(WAIT).unwrap(), Ok(()));
}

pub fn run_reusable_review<H: ExplorerHost>(host: &mut H, root: &Path) {
    assert!(!host.detail_visible("12 KB"));
    let mut inverse: Option<ThresholdMode> = None;

    for step in ["reject", "conflict", "stale", "apply", "undo"] {
        let undo = step == "undo";
        let (mode, choice) = if undo {
            (inverse.take().unwrap(), None)
        } else {
            (apply_mode(ORIGINAL), Some("size".to_owned()))
        };
        let (mut controller, job) = host.read(|ws| {
            let rev = ws.component_revision(FILES.owner, FILES).unwrap();
            let adapter = ThresholdReviewAdapter::new(
                mode,
                FILES.owner,
                rev,
                choice,
                GRANTS.to_vec(),
                copy(),
            )
            .unwrap()
            .with_width_samples("paneWidth", vec![210, 239, 280]);
            let mut controller = ReviewController::new(adapter);
            let job = controller.prepare(ws).unwrap();
            (controller, job)
        });
        let checked = thread::spawn(move || job.run()).join().unwrap().unwrap();
        let review_data = host.read(|ws| {
            let (summary, _preview) = controller.finish(ws, checked).unwrap();
            assert_eq!(summary.items.len(), 3);
            assert_eq!(summary.items[1].label, "239 pt");
            assert_eq!(
                summary.items[1].detail,
                if undo {
                    "Size hidden"
                } else {
                    "Size visible"
                }
            );
            summary.to_data()
        });
        if step == "stale" {
            host.mutate(|ws| {
                let prior = ws.component_revision(FILES.owner, FILES).unwrap();
                ws.send(
                    "explorer",
                    "explorer",
                    Data::map([("collapse", true.into())]),
                );
                assert_eq!(ws.component_revision(FILES.owner, FILES).unwrap(), prior);
            });
        }
        let accepted = H::decide(review_data, step != "reject");
        assert_eq!(accepted, step != "reject");
        if !accepted {
            controller.reject();
        }
        let current = if step == "conflict" {
            "-- external edit\n".to_owned()
        } else {
            fs::read_to_string(root.join(FILE)).unwrap()
        };
        let result = host.read(|ws| controller.approve(ws, &current));
        match step {
            "reject" => {
                assert_eq!(result.err(), Some(ReviewError::Denied));
                assert_eq!(fs::read_to_string(root.join(FILE)).unwrap(), ORIGINAL);
            },
            "conflict" => {
                assert_eq!(result.err(), Some(ReviewError::Conflict));
                assert_eq!(fs::read_to_string(root.join(FILE)).unwrap(), ORIGINAL);
            },
            "stale" => {
                assert_eq!(result.err(), Some(ReviewError::Stale));
                assert_eq!(fs::read_to_string(root.join(FILE)).unwrap(), ORIGINAL);
            },
            "apply" => {
                host.publish(root, result.unwrap());
                controller.written().unwrap();
                inverse = host.read(|ws| controller.loaded(ws).unwrap());
                assert!(inverse.is_some());
                assert!(host.detail_visible("12 KB"));
                // Perform later user work that selective undo must preserve.
                host.mutate(|ws| {
                    for folder in ["docs", "tests"] {
                        ws.send(
                            FILES.owner,
                            FILES.owner,
                            Data::map([("toggle", folder.into()), ("root", "/sample".into())]),
                        );
                    }
                    ws.send(
                        FILES.owner,
                        FILES.owner,
                        Data::map([
                            ("select", "docs/notes.txt".into()),
                            ("root", "/sample".into()),
                        ]),
                    );
                });
            },
            "undo" => {
                host.publish(root, result.unwrap());
                controller.written().unwrap();
                let next = host.read(|ws| controller.loaded(ws).unwrap());
                assert!(next.is_none());
                assert!(!host.detail_visible("12 KB"));
                assert_eq!(fs::read_to_string(root.join(FILE)).unwrap(), ORIGINAL);
                host.read(|ws| {
                    let state = ws.slot(FILES.owner).unwrap().state().unwrap().unwrap();
                    assert_eq!(state.get("selected"), Some(&Data::from("docs/notes.txt")));
                    let open = state.get("open").unwrap();
                    assert_eq!(open.get("docs"), Some(&Data::Bool(true)));
                    assert_eq!(open.get("tests"), Some(&Data::Bool(true)));
                });
            },
            _ => unreachable!(),
        }
        eprintln!("explorer_reusable_review,step={step},ok=true");
    }
}
